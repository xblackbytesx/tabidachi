//! The read-only API as a client sees it: tokens from Settings, bearer
//! auth, JSON answers and errors, scopes by private class, no writes.

mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use common::{Answer, Db, get, post, send};
use tabidachi_server::auth::Role;
use tabidachi_server::users;

const KANSAI: &str = include_str!("../../core/fixtures/v1/kansai.json");

async fn signed_in(db: &Db, email: &str) -> String {
    users::create(&db.pool, email, Role::User).await.unwrap();
    users::set_password(&db.pool, email, "correct horse battery").await.unwrap();
    let a = post(&db.app(), "/login", &[("email", email), ("password", "correct horse battery")], None, false).await;
    a.session().expect("signed in")
}

async fn api(app: &axum::Router, method: &str, path: &str, auth: Option<&str>) -> Answer {
    let mut req = Request::builder().method(method).uri(path).header(header::HOST, "trips.test");
    if let Some(a) = auth {
        req = req.header(header::AUTHORIZATION, a);
    }
    send(app, req.body(Body::empty()).unwrap()).await
}

fn json(a: &Answer) -> serde_json::Value {
    serde_json::from_str(&a.body).unwrap_or_else(|e| panic!("not JSON ({e}): {}", a.body))
}

/// Import the fixture through the pages; returns the trip id.
async fn import(db: &Db, s: &str) -> String {
    let app = db.app();
    let b = "XtabidachiBoundary";
    let body = format!("--{b}\r\nContent-Disposition: form-data; name=\"text\"\r\n\r\n{KANSAI}\r\n--{b}--\r\n");
    let req = Request::post("/trips/import")
        .header(header::HOST, "trips.test")
        .header(header::ORIGIN, "http://trips.test")
        .header(header::CONTENT_TYPE, format!("multipart/form-data; boundary={b}"))
        .header(header::COOKIE, format!("tabidachi_session={s}"))
        .body(Body::from(body))
        .unwrap();
    let a = send(&app, req).await;
    let a = post(&app, a.location().unwrap(), &[], Some(s), false).await;
    a.location().unwrap().trim_start_matches("/trips/").to_string()
}

fn token_in(body: &str) -> String {
    let i = body.find("tbt_").expect("the new token on the page");
    body[i..i + 4 + 43].to_string()
}

#[tokio::test]
async fn the_api_reads_trips_with_a_token_and_nothing_else() {
    let Some(db) = Db::new().await else { return };
    let app = db.app();
    let s = signed_in(&db, "ada@example.com").await;
    let trip = import(&db, &s).await;

    // A token from Settings that may read flight numbers, shown once.
    let a = post(&app, "/settings/tokens", &[("name", "Phone"), ("class_flight_numbers", "on")], Some(&s), false).await;
    assert_eq!(a.status, StatusCode::OK, "{}", a.body);
    let token = token_in(&a.body);
    let bearer = format!("Bearer {token}");
    let settings = get(&app, "/settings", Some(&s)).await;
    assert!(settings.body.contains("Phone") && !settings.body.contains(&token), "listed, never shown again");

    let a = api(&app, "GET", "/api/v1/trips", Some(&bearer)).await;
    assert_eq!(a.status, StatusCode::OK, "{}", a.body);
    assert_eq!(a.headers.get(header::CONTENT_TYPE).unwrap(), "application/json");
    let list = json(&a);
    assert_eq!(list["trips"][0]["title"], "Kansai in spring");
    assert_eq!(list["trips"][0]["stops"], serde_json::json!(["Kyoto", "Osaka"]));
    assert!(a.headers.get(header::SET_COOKIE).is_none());

    // The trip document, private values in the token's classes only.
    let a = api(&app, "GET", &format!("/api/v1/trips/{trip}"), Some(&bearer)).await;
    let doc = json(&a);
    assert_eq!(doc["format"], "tabidachi-trip");
    assert_eq!(doc["private_included"], true);
    assert!(a.body.contains("KL867") && !a.body.contains("4021-338-1170"), "{}", a.body);
    assert_eq!(doc["phrasebooks"][0]["language"], "Japanese");

    // Without a token, with a bad one, or with only a cookie: 401 in JSON.
    for auth in [None, Some("Bearer tbt_nope"), Some("Basic abc")] {
        let a = api(&app, "GET", "/api/v1/trips", auth).await;
        assert_eq!(a.status, StatusCode::UNAUTHORIZED, "{auth:?}");
        assert_eq!(a.headers.get(header::WWW_AUTHENTICATE).unwrap(), "Bearer");
        assert!(json(&a)["error"].as_str().unwrap().contains("token"));
    }
    let req = Request::get("/api/v1/trips")
        .header(header::HOST, "trips.test")
        .header(header::COOKIE, format!("tabidachi_session={s}"))
        .body(Body::empty())
        .unwrap();
    assert_eq!(send(&app, req).await.status, StatusCode::UNAUTHORIZED, "cookies do not open the API");

    // Read-only by construction; unknown paths are JSON 404s.
    assert_eq!(api(&app, "POST", "/api/v1/trips", Some(&bearer)).await.status, StatusCode::METHOD_NOT_ALLOWED);
    assert_eq!(
        api(&app, "DELETE", &format!("/api/v1/trips/{trip}"), Some(&bearer)).await.status,
        StatusCode::METHOD_NOT_ALLOWED
    );
    let a = api(&app, "GET", "/api/v1/nothing", Some(&bearer)).await;
    assert_eq!(a.status, StatusCode::NOT_FOUND);
    assert_eq!(json(&a)["error"], "Not found.");

    // Someone else's token sees neither the trip nor its pictures.
    let eve = signed_in(&db, "eve@example.com").await;
    let eve_token = token_in(&post(&app, "/settings/tokens", &[("name", "Eve")], Some(&eve), false).await.body);
    let eve_bearer = format!("Bearer {eve_token}");
    assert_eq!(
        api(&app, "GET", &format!("/api/v1/trips/{trip}"), Some(&eve_bearer)).await.status,
        StatusCode::NOT_FOUND
    );
    let a = api(&app, "GET", "/api/v1/trips", Some(&eve_bearer)).await;
    assert_eq!(json(&a)["trips"], serde_json::json!([]));
    let stray = format!("/api/v1/images/{}/640", uuid::Uuid::new_v4());
    assert_eq!(api(&app, "GET", &stray, Some(&bearer)).await.status, StatusCode::NOT_FOUND);

    // A share link as a document, without a token, in its own classes.
    let a =
        post(&app, &format!("/trips/{trip}/share"), &[("name", "Mira"), ("class_booking_refs", "on")], Some(&s), true)
            .await;
    let i = a.body.find("/s/tbv_").unwrap();
    let link = &a.body[i + 3..i + 3 + 4 + 43];
    let a = api(&app, "GET", &format!("/api/v1/share/{link}"), None).await;
    assert_eq!(a.status, StatusCode::OK, "{}", a.body);
    assert!(a.body.contains("4021-338-1170") && !a.body.contains("KL867"));
    assert_eq!(api(&app, "GET", "/api/v1/share/tbv_nope", None).await.status, StatusCode::NOT_FOUND);

    // Revoked: the token stops at once.
    let id: uuid::Uuid =
        sqlx::query_scalar("SELECT id FROM api_tokens WHERE name = 'Phone'").fetch_one(&db.pool).await.unwrap();
    let a = post(&app, &format!("/settings/tokens/{id}/revoke"), &[], Some(&s), false).await;
    assert_eq!(a.status, StatusCode::SEE_OTHER);
    assert_eq!(api(&app, "GET", "/api/v1/trips", Some(&bearer)).await.status, StatusCode::UNAUTHORIZED);
    db.drop().await;
}
