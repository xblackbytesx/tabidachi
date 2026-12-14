//! Cover uploads: stored re-encoded, served to their owner only, the
//! stop's accent taken from the picture, files gone with the cover.

mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use common::{Db, get, post, send};
use tabidachi_server::auth::Role;
use tabidachi_server::{AppState, router, users};

/// A JPEG with an EXIF segment carrying a made-up GPS marker.
fn photo() -> Vec<u8> {
    let img = image::RgbImage::from_fn(1400, 800, |x, _| {
        if x < 500 { image::Rgb([30, 90, 200]) } else { image::Rgb([150, 150, 150]) }
    });
    let mut clean = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut clean, 90).encode_image(&img).unwrap();
    let exif = b"Exif\0\0GPSLatitude 52.37 home";
    let mut out = clean[..2].to_vec();
    out.extend_from_slice(&[0xFF, 0xE1]);
    out.extend_from_slice(&((exif.len() + 2) as u16).to_be_bytes());
    out.extend_from_slice(exif);
    out.extend_from_slice(&clean[2..]);
    out
}

async fn upload(app: &axum::Router, path: &str, session: &str, bytes: &[u8]) -> common::Answer {
    let b = "XtabidachiBoundary";
    let mut body = format!("--{b}\r\nContent-Disposition: form-data; name=\"photo\"; filename=\"p.jpg\"\r\nContent-Type: image/jpeg\r\n\r\n").into_bytes();
    body.extend_from_slice(bytes);
    body.extend_from_slice(format!("\r\n--{b}--\r\n").as_bytes());
    let req = Request::post(path)
        .header(header::HOST, "trips.test")
        .header(header::ORIGIN, "http://trips.test")
        .header(header::CONTENT_TYPE, format!("multipart/form-data; boundary={b}"))
        .header(header::COOKIE, format!("tabidachi_session={session}"))
        .header("hx-request", "true")
        .body(Body::from(body))
        .unwrap();
    send(app, req).await
}

async fn sign_in(app: &axum::Router, pool: &sqlx::PgPool, email: &str) -> String {
    users::create(pool, email, Role::User).await.unwrap();
    users::set_password(pool, email, "correct horse battery").await.unwrap();
    post(app, "/login", &[("email", email), ("password", "correct horse battery")], None, false)
        .await
        .session()
        .unwrap()
}

#[tokio::test]
async fn uploads_are_private_clean_and_collected() {
    let Some(db) = Db::new().await else { return };
    let dir = std::env::temp_dir().join(format!("tabidachi-covers-{}", db.name));
    let state = AppState { cookie_secure: false, data_dir: dir.clone(), ..AppState::new(db.pool.clone(), &[9u8; 32]) };
    let app = router(state);
    let ada = sign_in(&app, &db.pool, "ada@example.com").await;
    let bob = sign_in(&app, &db.pool, "bob@example.com").await;
    let trip = post(&app, "/trips", &[("place", "Kyoto"), ("nights", "2")], Some(&ada), false)
        .await
        .location()
        .unwrap()
        .to_string();
    let page = get(&app, &trip, Some(&ada)).await.body;
    let i = page.find("class=\"stop\" id=\"stop-").unwrap() + 22;
    let stop = &page[i..i + 36];

    // Not a picture: refused, nothing stored.
    let a = upload(&app, &format!("{trip}/stops/{stop}/cover/upload"), &ada, b"<svg/>").await;
    assert_eq!(a.status, StatusCode::BAD_REQUEST);
    // Someone else's stop: not found.
    let a = upload(&app, &format!("{trip}/stops/{stop}/cover/upload"), &bob, &photo()).await;
    assert_eq!(a.status, StatusCode::NOT_FOUND);

    let a = upload(&app, &format!("{trip}/stops/{stop}/cover/upload"), &ada, &photo()).await;
    assert_eq!(a.status, StatusCode::OK, "{}", a.body);
    assert!(a.body.contains("Remove the photo") && a.body.contains("has-cover"));
    let (img, accent): (uuid::Uuid, String) =
        sqlx::query_as("SELECT id, accent FROM images").fetch_one(&db.pool).await.unwrap();
    assert!(a.body.contains(&format!("data-accent=\"{accent}\"")), "the stop takes the picture's accent");
    let rgb = tabidachi_core::color::parse_hex(&accent).unwrap();
    assert!(rgb[2] > rgb[0], "blue part wins: {accent}");

    let served = get(&app, &format!("/images/{img}/640"), Some(&ada)).await;
    assert_eq!(served.status, StatusCode::OK);
    assert_eq!(served.headers[header::CONTENT_TYPE], "image/jpeg");
    assert!(!served.body.contains("GPSLatitude"), "metadata stripped");
    assert_eq!(get(&app, &format!("/images/{img}/640"), Some(&bob)).await.status, StatusCode::NOT_FOUND);
    assert_eq!(get(&app, &format!("/images/{img}/333"), Some(&ada)).await.status, StatusCode::NOT_FOUND);
    assert!(get(&app, "/", Some(&ada)).await.body.contains(&format!("/images/{img}/640")), "the trip card shows it");

    // Replacing collects the old picture; removing collects the new one.
    upload(&app, &format!("{trip}/stops/{stop}/cover/upload"), &ada, &photo()).await;
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM images").fetch_one(&db.pool).await.unwrap();
    assert_eq!(n, 1);
    assert!(!dir.join("images").join(format!("{img}-640.jpg")).exists());
    let a = post(&app, &format!("{trip}/stops/{stop}/cover/remove"), &[], Some(&ada), true).await;
    assert_eq!(a.status, StatusCode::OK);
    assert!(!a.body.contains("has-cover"));
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM images").fetch_one(&db.pool).await.unwrap();
    assert_eq!(n, 0);
    assert_eq!(std::fs::read_dir(dir.join("images")).unwrap().count(), 0, "no files left");
    let _ = std::fs::remove_dir_all(&dir);
    db.drop().await;
}
