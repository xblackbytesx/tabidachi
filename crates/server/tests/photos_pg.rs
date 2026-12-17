//! Photos (AGENTS.md, "Photos plan") against a stand-in for Wikipedia,
//! Commons and Wikidata: a new stop gets its banner, a plan with a place
//! gets that place's own photo (and a meal without one is never searched),
//! the picker offers six with more behind, an agent's photo for something
//! that has one waits to be used or not, and share links serve plan photos.

mod common;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::extract::{Query, State};
use axum::response::IntoResponse;
use axum::routing::get as get_route;
use common::{Db, get, post};
use tabidachi_server::auth::Role;
use tabidachi_server::covers::{Covers, Endpoints, Need};
use tabidachi_server::photos::{self, Job, Photos, Slot, Then, Want};
use tabidachi_server::{AppState, router, users};
use uuid::Uuid;

type Seen = Arc<Mutex<Vec<String>>>;

#[derive(Clone)]
struct Stand {
    base: String,
    seen: Seen,
    jpeg: Arc<Vec<u8>>,
}

fn file_answer(base: &str, name: &str, w: u32, h: u32, index: usize) -> serde_json::Value {
    serde_json::json!({
        "index": index,
        "title": format!("File:{name}"),
        "imageinfo": [{
            "thumburl": format!("{base}/img/thumb/a/ab/{name}/1920px-{name}"),
            "width": w, "height": h, "mime": "image/jpeg",
            "descriptionurl": format!("https://commons.example/wiki/File:{name}"),
            "extmetadata": {"Artist": {"value": "<a>A. Photographer</a>"}, "LicenseShortName": {"value": "CC BY-SA 4.0"}}
        }]
    })
}

async fn wiki(State(s): State<Stand>, Query(q): Query<std::collections::HashMap<String, String>>) -> impl IntoResponse {
    let mut keys: Vec<_> = q.iter().map(|(k, v)| format!("{k}={v}")).collect();
    keys.sort();
    s.seen.lock().unwrap().push(keys.join("&"));
    // Wikidata: Q1 names the temple's photo.
    if q.get("action").map(String::as_str) == Some("wbgetclaims") {
        let body = if q.get("entity").map(String::as_str) == Some("Q1") {
            serde_json::json!({"claims": {"P18": [{"mainsnak": {"datavalue": {"value": "Temple.jpg"}}}]}})
        } else {
            serde_json::json!({"claims": {}})
        };
        return axum::Json(body);
    }
    // Commons search: eight photos.
    if q.contains_key("gsrsearch") {
        let pages: Vec<_> = (1..=8).map(|n| file_answer(&s.base, &format!("Pick_{n}.jpg"), 1600, 1000, n)).collect();
        return axum::Json(serde_json::json!({"query": {"pages": pages}}));
    }
    let titles = q.get("titles").cloned().unwrap_or_default();
    // Commons: one file.
    if let Some(name) = titles.strip_prefix("File:") {
        let (w, h) = if name == "Temple.jpg" { (1000, 800) } else { (2400, 1400) };
        return axum::Json(serde_json::json!({"query": {"pages": [file_answer(&s.base, name, w, h, 1)]}}));
    }
    // Wikipedia: an article per town, nothing else.
    let page = match titles.as_str() {
        "Kyoto" => serde_json::json!({"title": "Kyoto", "pageimage": "Kyoto.jpg"}),
        "Nara" => serde_json::json!({"title": "Nara", "pageimage": "Nara.jpg"}),
        t => serde_json::json!({"title": t, "missing": true}),
    };
    axum::Json(serde_json::json!({"query": {"pages": [page]}}))
}

async fn img(State(s): State<Stand>) -> impl IntoResponse {
    ([(axum::http::header::CONTENT_TYPE, "image/jpeg")], s.jpeg.to_vec())
}

/// The stand-in, on a free port; its address.
async fn stand_in(seen: Seen) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let pic = image::RgbImage::from_fn(1280, 800, |x, y| image::Rgb([(x % 200) as u8, 90, (y % 200) as u8]));
    let mut jpeg = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 80).encode_image(&pic).unwrap();
    let s = Stand { base: base.clone(), seen, jpeg: Arc::new(jpeg) };
    let app =
        axum::Router::new().route("/w/api.php", get_route(wiki)).route("/img/{*rest}", get_route(img)).with_state(s);
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    base
}

async fn sign_in(app: &axum::Router, pool: &sqlx::PgPool, email: &str) -> (Uuid, String) {
    let id = users::create(pool, email, Role::User).await.unwrap();
    users::set_password(pool, email, "correct horse battery").await.unwrap();
    let s = post(app, "/login", &[("email", email), ("password", "correct horse battery")], None, false)
        .await
        .session()
        .unwrap();
    (id, s)
}

/// Until `sql` answers true, or panic after a while.
async fn until(pool: &sqlx::PgPool, sql: &str, id: Uuid, what: &str) {
    for _ in 0..200 {
        let done: bool =
            sqlx::query_scalar(sqlx::AssertSqlSafe(sql.to_string())).bind(id).fetch_one(pool).await.unwrap();
        if done {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("timed out waiting for {what}");
}

fn tokens(body: &str) -> Vec<String> {
    body.match_indices("name=\"pick\" value=\"").map(|(i, m)| body[i + m.len()..i + m.len() + 32].to_string()).collect()
}

#[tokio::test]
async fn photos_fill_pick_and_offer() {
    let Some(db) = Db::new().await else { return };
    let seen: Seen = Arc::default();
    let base = stand_in(seen.clone()).await;
    let api = format!("{base}/w/api.php");
    let ep = Endpoints {
        wikipedia: api.clone(),
        commons: api.clone(),
        wikidata: api,
        pexels: format!("{base}/pexels"),
        image_origins: vec![base.clone()],
    };
    let dir = std::env::temp_dir().join(format!("tabidachi-photos-{}", db.name));
    let covers = Arc::new(Covers::with_endpoints(None, ep).unwrap());
    let ph = Photos::start(db.pool.clone(), dir.clone(), covers, Duration::ZERO);
    let state = AppState {
        cookie_secure: false,
        data_dir: dir.clone(),
        photos: Some(ph.clone()),
        ..AppState::new(db.pool.clone(), &[9u8; 32])
    };
    let app = router(state.clone());
    let (ada_id, ada) = sign_in(&app, &db.pool, "ada@example.com").await;
    let (_, bob) = sign_in(&app, &db.pool, "bob@example.com").await;

    // A new stop: its banner arrives in the background.
    let trip_url = post(&app, "/trips", &[("place", "Kyoto"), ("nights", "2")], Some(&ada), false)
        .await
        .location()
        .unwrap()
        .to_string();
    let trip: Uuid = trip_url.trim_start_matches("/trips/").parse().unwrap();
    let stop: Uuid =
        sqlx::query_scalar("SELECT id FROM stops WHERE trip = $1").bind(trip).fetch_one(&db.pool).await.unwrap();
    until(&db.pool, "SELECT cover IS NOT NULL FROM stops WHERE id = $1", stop, "the stop's banner").await;
    let page = get(&app, &trip_url, Some(&ada)).await.body;
    assert!(page.contains("has-cover"), "the banner shows");

    // A plan at a place with a Wikidata id, and a meal without a place.
    let day: Uuid = sqlx::query_scalar("SELECT id FROM days WHERE trip = $1 ORDER BY idx LIMIT 1")
        .bind(trip)
        .fetch_one(&db.pool)
        .await
        .unwrap();
    let place = Uuid::new_v4();
    sqlx::query("INSERT INTO places (id, owner, name, lat, lon, osm_type, osm_id, wikidata) VALUES ($1, $2, 'Todai-ji', 34.68, 135.84, 'way', 1, 'Q1')")
        .bind(place)
        .bind(ada_id)
        .execute(&db.pool)
        .await
        .unwrap();
    let (temple, lunch) = (Uuid::new_v4(), Uuid::new_v4());
    for (id, kind, title, at, sort) in
        [(temple, "activity", "Morning at the temple", Some(place), 1i64), (lunch, "meal", "Lunch", None, 2)]
    {
        sqlx::query("INSERT INTO items (id, trip, day, kind, title, place, sort) VALUES ($1, $2, $3, $4, $5, $6, $7)")
            .bind(id)
            .bind(trip)
            .bind(day)
            .bind(kind)
            .bind(title)
            .bind(at)
            .bind(sort)
            .execute(&db.pool)
            .await
            .unwrap();
    }
    photos::fill_gaps(&state, ada_id, trip).await;
    until(&db.pool, "SELECT image IS NOT NULL FROM items WHERE id = $1", temple, "the temple's photo").await;
    // The queue is in order: once a later lookup is done, the meal's turn passed.
    let done = Uuid::new_v4();
    ph.queue(Job {
        owner: ada_id,
        trip,
        slot: Slot::Idea(done),
        want: Want::Search("nothing".into()),
        need: Need::Plan,
        then: Then::Fill,
    });
    tokio::time::sleep(Duration::from_millis(300)).await;
    let lunch_photo: bool = sqlx::query_scalar("SELECT image IS NOT NULL FROM items WHERE id = $1")
        .bind(lunch)
        .fetch_one(&db.pool)
        .await
        .unwrap();
    assert!(!lunch_photo, "a meal without a place gets no photo");
    {
        let seen = seen.lock().unwrap();
        assert!(seen.iter().any(|q| q.contains("entity=Q1")), "the place's Wikidata photo was asked for");
        assert!(!seen.iter().any(|q| q.contains("titles=Lunch")), "a meal's title is never searched");
        assert!(!seen.iter().any(|q| q.contains("gsrsearch=Morning")), "a plan's title never goes to a library search");
    }
    let page = get(&app, &trip_url, Some(&ada)).await.body;
    assert!(page.contains("class=\"item-photo\""), "the plan shows its photo");
    // No credit on the page: it rides along for the viewer, hidden behind (i).
    assert!(page.contains("data-view-credit=\"") && page.contains("A. Photographer"));
    assert!(
        !page.contains(">A. Photographer") && !page.contains("A. Photographer<"),
        "a credit is never shown as text on the page"
    );
    assert!(page.contains("id=\"photo-viewer\""), "the viewer is on the page");

    // The picker: six at a time, more behind; previews only to who searched.
    let base_url = format!("{trip_url}/items/{temple}/photo");
    let a = post(&app, &format!("{base_url}/find"), &[("q", "Todai-ji")], Some(&ada), true).await;
    assert_eq!(a.status, 200, "{}", a.body);
    let picks = tokens(&a.body);
    assert_eq!(picks.len(), 6, "six candidates");
    assert!(a.body.contains("More photos"));
    let more = post(&app, &format!("{base_url}/find"), &[("q", "Todai-ji"), ("page", "1")], Some(&ada), true).await;
    assert_eq!(tokens(&more.body).len(), 2, "the rest");
    assert!(!more.body.contains("More photos"));
    let pv = get(&app, &format!("{trip_url}/photos/{}", picks[0]), Some(&ada)).await;
    assert_eq!(pv.status, 200);
    assert_eq!(pv.headers.get("content-type").unwrap(), "image/jpeg");
    assert_eq!(get(&app, &format!("{trip_url}/photos/{}", picks[0]), Some(&bob)).await.status, 404);
    // Someone else's plan: not found.
    assert_eq!(post(&app, &format!("{base_url}/find"), &[("q", "x")], Some(&bob), true).await.status, 404);

    let old: Uuid =
        sqlx::query_scalar("SELECT image FROM items WHERE id = $1").bind(temple).fetch_one(&db.pool).await.unwrap();
    let a = post(&app, &format!("{base_url}/pick"), &[("pick", &picks[1])], Some(&ada), true).await;
    assert_eq!(a.status, 200, "{}", a.body);
    assert!(a.body.contains("Remove the photo"));
    let new: Uuid =
        sqlx::query_scalar("SELECT image FROM items WHERE id = $1").bind(temple).fetch_one(&db.pool).await.unwrap();
    assert_ne!(old, new);
    let gone: i64 =
        sqlx::query_scalar("SELECT count(*) FROM images WHERE id = $1").bind(old).fetch_one(&db.pool).await.unwrap();
    assert_eq!(gone, 0, "the replaced photo is collected");
    // An expired or made-up choice: refused.
    assert_eq!(post(&app, &format!("{base_url}/pick"), &[("pick", "nope")], Some(&ada), true).await.status, 400);

    // A share link serves the plan's photo.
    let a = post(&app, &format!("{trip_url}/share"), &[("name", "Mira")], Some(&ada), true).await;
    let i = a.body.find("/s/tbv_").expect("a new link");
    let link = &a.body[i..i + 3 + 4 + 43];
    let shared = get(&app, link, None).await.body;
    assert!(shared.contains("item-photo-large"), "read-only views show it larger");
    let served = get(&app, &format!("{link}/images/{new}/640"), None).await;
    assert_eq!(served.status, 200, "a plan photo through the share link");

    // An agent's photo for a stop that has one: offered, then used.
    let run_photo: Uuid =
        sqlx::query_scalar("SELECT cover FROM stops WHERE id = $1").bind(stop).fetch_one(&db.pool).await.unwrap();
    ph.queue(Job {
        owner: ada_id,
        trip,
        slot: Slot::Stop(stop),
        want: Want::Search("Nara".into()),
        need: Need::Banner,
        then: Then::Offer { run: None },
    });
    let mut pick = None;
    for _ in 0..200 {
        pick = sqlx::query_scalar::<_, Uuid>("SELECT id FROM photo_picks WHERE trip = $1")
            .bind(trip)
            .fetch_optional(&db.pool)
            .await
            .unwrap();
        if pick.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let pick = pick.expect("an offered photo");
    let still: Uuid =
        sqlx::query_scalar("SELECT cover FROM stops WHERE id = $1").bind(stop).fetch_one(&db.pool).await.unwrap();
    assert_eq!(still, run_photo, "an offer never replaces by itself");
    let page = get(&app, &format!("{trip_url}?ask=trip"), Some(&ada)).await.body;
    assert!(page.contains("found a new photo for"), "the offer waits in the column");
    assert_eq!(
        post(&app, &format!("{trip_url}/picks/{pick}"), &[("choice", "use")], Some(&bob), true).await.status,
        404
    );
    let a = post(&app, &format!("{trip_url}/picks/{pick}"), &[("choice", "use")], Some(&ada), true).await;
    assert_eq!(a.status, 200, "{}", a.body);
    let now: Uuid =
        sqlx::query_scalar("SELECT cover FROM stops WHERE id = $1").bind(stop).fetch_one(&db.pool).await.unwrap();
    assert_ne!(now, run_photo, "used");
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM photo_picks").fetch_one(&db.pool).await.unwrap();
    assert_eq!(left, 0);

    // Removing a plan's photo.
    let a = post(&app, &format!("{base_url}/remove"), &[], Some(&ada), true).await;
    assert_eq!(a.status, 200);
    let none: bool = sqlx::query_scalar("SELECT image IS NULL FROM items WHERE id = $1")
        .bind(temple)
        .fetch_one(&db.pool)
        .await
        .unwrap();
    assert!(none);

    let _ = std::fs::remove_dir_all(&dir);
    db.drop().await;
}
