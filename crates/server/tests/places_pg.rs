//! Place search against a stand-in Nominatim: what is sent, caching,
//! choosing a place for a plan and a stop, and the zone suggestion.

mod common;

use std::sync::{Arc, Mutex};

use axum::Router;
use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing;
use common::{Db, get, post};
use tabidachi_server::auth::Role;
use tabidachi_server::{AppState, geo, router, users};

type Seen = Arc<Mutex<Vec<(String, String)>>>;

/// A Nominatim that knows two places and remembers every request.
async fn fake_nominatim() -> (String, Seen) {
    let seen: Seen = Arc::default();
    let app = Router::new()
        .route(
            "/search",
            routing::get(|State(seen): State<Seen>, h: HeaderMap, Query(q): Query<Vec<(String, String)>>| async move {
                let ua = h.get("user-agent").and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
                let query = q.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("&");
                seen.lock().unwrap().push((query, ua));
                r#"[{"name":"Fushimi Inari-taisha","display_name":"x","lat":"34.9671","lon":"135.7727","osm_type":"way","osm_id":123,
                     "address":{"suburb":"Fukakusa","city":"Kyoto","country":"Japan"}},
                    {"name":"Kyoto","display_name":"x","lat":"35.0116","lon":"135.7681","osm_type":"relation","osm_id":357794,
                     "address":{"state":"Kyoto Prefecture","country":"Japan"}}]"#
            }),
        )
        .with_state(seen.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (format!("http://{addr}"), seen)
}

fn ids(body: &str, prefix: &str) -> Vec<String> {
    body.match_indices(prefix).map(|(i, _)| body[i + prefix.len()..i + prefix.len() + 36].to_string()).collect()
}

#[tokio::test]
async fn search_choose_and_suggest_a_zone() {
    let Some(db) = Db::new().await else { return };
    let (url, seen) = fake_nominatim().await;
    let state = AppState {
        cookie_secure: false,
        geo: Some(Arc::new(geo::Geo::new(&url).unwrap())),
        ..AppState::new(db.pool.clone(), &[9u8; 32])
    };
    let app = router(state);
    users::create(&db.pool, "ada@example.com", Role::User).await.unwrap();
    users::set_password(&db.pool, "ada@example.com", "correct horse battery").await.unwrap();
    let s = post(&app, "/login", &[("email", "ada@example.com"), ("password", "correct horse battery")], None, false)
        .await
        .session()
        .unwrap();
    let trip = post(&app, "/trips", &[("place", "Kyoto"), ("nights", "2")], Some(&s), false).await;
    let trip = trip.location().unwrap().to_string();
    let page = get(&app, &trip, Some(&s)).await.body;
    let stop = ids(&page, "class=\"stop\" id=\"stop-")[0].clone();
    let day = ids(&page, "id=\"day-")[0].clone();

    // A typed plan sends nothing anywhere.
    post(&app, &format!("{trip}/days/{day}/add"), &[("line", "09:00 dinner with Marco at Fushimi")], Some(&s), true)
        .await;
    assert!(seen.lock().unwrap().is_empty(), "quick add must not look anything up");

    // The stop: search, choose; its zone is offered, not applied.
    let q = format!("{trip}/places/search?q=Kyoto&for=stop:{stop}");
    let hits = get(&app, &q, Some(&s)).await;
    assert_eq!(hits.status, StatusCode::OK, "{}", hits.body);
    assert!(hits.body.contains("Fushimi Inari-taisha") && hits.body.contains("© OpenStreetMap contributors"));
    {
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 1);
        assert!(seen[0].0.contains("q=Kyoto") && seen[0].0.contains("format=jsonv2"));
        assert!(seen[0].1.starts_with("Tabidachi/"), "names the software: {}", seen[0].1);
        assert!(
            !seen[0].1.contains('@') && !seen[0].1.contains("trips.test"),
            "and nothing about the person or server"
        );
    }
    get(&app, &q, Some(&s)).await;
    assert_eq!(seen.lock().unwrap().len(), 1, "the same search comes from the cache");
    let choose = [
        ("owner", format!("stop:{stop}")),
        ("name", "Kyoto".into()),
        ("area", "Kyoto Prefecture".into()),
        ("country", "Japan".into()),
        ("lat", "35.0116".into()),
        ("lon", "135.7681".into()),
        ("osm_type", "relation".into()),
        ("osm_id", "357794".into()),
    ];
    let form: Vec<(&str, &str)> = choose.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let a = post(&app, &format!("{trip}/places"), &form, Some(&s), true).await;
    assert_eq!(a.status, StatusCode::OK, "{}", a.body);
    assert!(a.body.contains("Kyoto, Kyoto Prefecture"));
    assert!(a.body.contains("Use Asia/Tokyo?"), "suggested");
    assert!(!a.body.contains("· Asia/Tokyo<"), "not applied by itself");
    let a = post(&app, &format!("{trip}/stops/{stop}/tz"), &[("tz", "Asia/Tokyo")], Some(&s), true).await;
    assert!(a.body.contains("· Asia/Tokyo") && !a.body.contains("Use Asia/Tokyo?"));

    // A plan: searching near the stop biases the results toward it.
    let item = ids(&a.body, "id=\"item-")[0].clone();
    get(&app, &format!("{trip}/places/search?q=Fushimi&for=item:{item}"), Some(&s)).await;
    assert!(seen.lock().unwrap()[1].0.contains("viewbox="), "biased to the stop's area");
    let mut form = form.clone();
    let owner = format!("item:{item}");
    form[0] = ("owner", &owner);
    form[1] = ("name", "Fushimi Inari-taisha");
    form[2] = ("area", "Fukakusa");
    form[6] = ("osm_type", "way");
    form[7] = ("osm_id", "123");
    let a = post(&app, &format!("{trip}/places"), &form, Some(&s), true).await;
    assert!(a.body.contains("class=\"sheet\"") && a.body.contains("Fushimi Inari-taisha, Fukakusa"));
    // Chosen twice, stored once.
    post(&app, &format!("{trip}/places"), &form, Some(&s), true).await;
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM places").fetch_one(&db.pool).await.unwrap();
    assert_eq!(n, 2);
    let a = post(&app, &format!("{trip}/places/clear"), &[("owner", &owner)], Some(&s), true).await;
    assert!(a.body.contains("No place on the map yet"));
    db.drop().await;
}

#[tokio::test]
async fn search_can_be_turned_off() {
    let Some(db) = Db::new().await else { return };
    let app = db.app();
    users::create(&db.pool, "ada@example.com", Role::User).await.unwrap();
    users::set_password(&db.pool, "ada@example.com", "correct horse battery").await.unwrap();
    let s = post(&app, "/login", &[("email", "ada@example.com"), ("password", "correct horse battery")], None, false)
        .await
        .session()
        .unwrap();
    let trip = post(&app, "/trips", &[("place", "Kyoto")], Some(&s), false).await.location().unwrap().to_string();
    let stop = ids(&get(&app, &trip, Some(&s)).await.body, "class=\"stop\" id=\"stop-")[0].clone();
    let a = get(&app, &format!("{trip}/places/search?q=Kyoto&for=stop:{stop}"), Some(&s)).await;
    assert_eq!(a.status, StatusCode::BAD_REQUEST);
    assert!(a.body.contains("turned off"));
    db.drop().await;
}
