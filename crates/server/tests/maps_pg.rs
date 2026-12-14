//! Static maps against a stand-in tile server: shown only where places
//! are, numbered like the timeline, tiles cached, owner only.

mod common;

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use axum::Router;
use axum::extract::State;
use axum::http::{StatusCode, header};
use axum::routing;
use common::{Db, get, post};
use tabidachi_server::auth::Role;
use tabidachi_server::{AppState, maps, router, users};

/// Every tile is the same light square; the server counts requests.
async fn fake_tiles() -> (String, Arc<AtomicUsize>) {
    let hits = Arc::new(AtomicUsize::new(0));
    let mut png = Vec::new();
    image::RgbImage::from_pixel(256, 256, image::Rgb([240, 238, 230]))
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .unwrap();
    let app = Router::new()
        .route(
            "/{z}/{x}/{y}",
            routing::get(|State((hits, png)): State<(Arc<AtomicUsize>, Vec<u8>)>| async move {
                hits.fetch_add(1, Ordering::SeqCst);
                ([(header::CONTENT_TYPE, "image/png")], png)
            }),
        )
        .with_state((hits.clone(), png));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (format!("http://{addr}"), hits)
}

async fn sign_in(app: &Router, pool: &sqlx::PgPool, email: &str) -> String {
    users::create(pool, email, Role::User).await.unwrap();
    users::set_password(pool, email, "correct horse battery").await.unwrap();
    post(app, "/login", &[("email", email), ("password", "correct horse battery")], None, false)
        .await
        .session()
        .unwrap()
}

fn ids(body: &str, prefix: &str) -> Vec<String> {
    body.match_indices(prefix).map(|(i, _)| body[i + prefix.len()..i + prefix.len() + 36].to_string()).collect()
}

/// The first `src` after `marker`.
fn src_after(body: &str, marker: &str) -> String {
    let i = body.find(marker).unwrap_or_else(|| panic!("no {marker}"));
    let s = &body[i..];
    let j = s.find("src=\"").unwrap() + 5;
    s[j..j + s[j..].find('"').unwrap()].replace("&amp;", "&")
}

/// Choose a place: (owner, name, lat, lon, osm id).
async fn place(
    app: &Router,
    s: &str,
    trip: &str,
    (owner, name, lat, lon, osm): (&str, &str, &str, &str, &str),
) -> String {
    let f = [("owner", owner), ("name", name), ("lat", lat), ("lon", lon), ("osm_type", "node"), ("osm_id", osm)];
    let a = post(app, &format!("{trip}/places"), &f, Some(s), true).await;
    assert_eq!(a.status, StatusCode::OK, "{}", a.body);
    a.body
}

#[tokio::test]
async fn maps_follow_the_places() {
    let Some(db) = Db::new().await else { return };
    let (url, tiles) = fake_tiles().await;
    let dir = std::env::temp_dir().join(format!("tabidachi-maps-{}", db.name));
    let state = AppState {
        cookie_secure: false,
        data_dir: dir.clone(),
        maps: Some(Arc::new(maps::Maps::new(&url, &dir).unwrap())),
        ..AppState::new(db.pool.clone(), &[9u8; 32])
    };
    let app = router(state);
    let ada = sign_in(&app, &db.pool, "ada@example.com").await;
    let bob = sign_in(&app, &db.pool, "bob@example.com").await;
    let trip = post(&app, "/trips", &[("place", "Kyoto"), ("nights", "2")], Some(&ada), false)
        .await
        .location()
        .unwrap()
        .to_string();
    let page = get(&app, &trip, Some(&ada)).await.body;
    let stop = ids(&page, "class=\"stop\" id=\"stop-")[0].clone();
    let day = ids(&page, "id=\"day-")[0].clone();
    assert!(!page.contains("class=\"map"), "no places, no maps");

    for line in ["09:00 Fushimi Inari", "13:00 lunch at Nishiki", "18:00 Gion walk"] {
        post(&app, &format!("{trip}/days/{day}/add"), &[("line", line)], Some(&ada), true).await;
    }
    let page = get(&app, &trip, Some(&ada)).await.body;
    let items = ids(&page, "id=\"item-");
    place(&app, &ada, &trip, (&format!("item:{}", items[0]), "Fushimi Inari-taisha", "34.9671", "135.7727", "1")).await;
    place(&app, &ada, &trip, (&format!("item:{}", items[2]), "Gion", "35.0037", "135.7788", "3")).await;
    let page = place(&app, &ada, &trip, (&format!("stop:{stop}"), "Kyoto", "35.0116", "135.7681", "4")).await;

    // Numbers follow the timeline and skip the plan without a place.
    let first = page.find(&format!("id=\"item-{}\"", items[0])).unwrap();
    let second = page.find(&format!("id=\"item-{}\"", items[1])).unwrap();
    let third = page.find(&format!("id=\"item-{}\"", items[2])).unwrap();
    assert!(page[first..second].contains("class=\"item-kind item-pin\" title=\"Marker 1 on the map\""));
    assert!(!page[second..third].contains("item-pin"));
    assert!(page[third..].contains("Marker 2 on the map"));
    assert!(page.contains("© OpenStreetMap contributors</a>"), "credited");

    let day_map = src_after(&page, "class=\"map day-map\"");
    let stop_map = src_after(&page, "class=\"map stop-map\"");
    assert!(day_map.starts_with(&format!("{trip}/maps/day/{day}?v=")));
    let a = get(&app, &day_map, Some(&ada)).await;
    assert_eq!(a.status, StatusCode::OK);
    assert_eq!(a.headers[header::CONTENT_TYPE], "image/jpeg");
    assert!(a.headers[header::CACHE_CONTROL].to_str().unwrap().contains("immutable"));
    let fetched = tiles.load(Ordering::SeqCst);
    assert!((1..=24).contains(&fetched), "{fetched} tiles");
    get(&app, &day_map, Some(&ada)).await;
    assert_eq!(tiles.load(Ordering::SeqCst), fetched, "tiles come from the disk cache the second time");
    assert_eq!(get(&app, &stop_map, Some(&ada)).await.status, StatusCode::OK);
    assert_eq!(get(&app, &day_map, Some(&bob)).await.status, StatusCode::NOT_FOUND);

    // A new place changes the picture's address.
    let page =
        place(&app, &ada, &trip, (&format!("item:{}", items[1]), "Nishiki Market", "35.0050", "135.7649", "2")).await;
    assert_ne!(src_after(&page, "class=\"map day-map\""), day_map);
    assert!(page.contains("Marker 3 on the map"));
    let _ = std::fs::remove_dir_all(&dir);
    db.drop().await;
}

#[tokio::test]
async fn maps_can_be_turned_off() {
    let Some(db) = Db::new().await else { return };
    let app = db.app();
    let ada = sign_in(&app, &db.pool, "ada@example.com").await;
    let trip = post(&app, "/trips", &[("place", "Kyoto")], Some(&ada), false).await.location().unwrap().to_string();
    let stop = ids(&get(&app, &trip, Some(&ada)).await.body, "class=\"stop\" id=\"stop-")[0].clone();
    let page = place(&app, &ada, &trip, (&format!("stop:{stop}"), "Kyoto", "35.0116", "135.7681", "4")).await;
    assert!(!page.contains("class=\"map"));
    assert_eq!(get(&app, &format!("{trip}/maps/stop/{stop}"), Some(&ada)).await.status, StatusCode::NOT_FOUND);
    db.drop().await;
}
