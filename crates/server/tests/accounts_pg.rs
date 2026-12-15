//! Milestone 1 end to end through the real router: the CLI's first admin,
//! sign in, invites, roles, settings, and the guard.

mod common;

use axum::http::StatusCode;
use common::{Db, get, post};
use tabidachi_server::auth::Role;
use tabidachi_server::users;

const PASSWORD: &str = "correct horse battery";

async fn admin_session(db: &Db, app: &axum::Router) -> String {
    users::create(&db.pool, "Admin@Example.com", Role::Admin).await.unwrap();
    users::set_password(&db.pool, "admin@example.com", PASSWORD).await.unwrap();
    let r = post(app, "/login", &[("email", "admin@example.com"), ("password", PASSWORD)], None, false).await;
    assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.body);
    r.session().expect("a session cookie")
}

/// The invite token inside the created-invite fragment.
fn invite_token(body: &str) -> String {
    let at = body.find("/invite/tbi_").expect("an invite link") + "/invite/".len();
    body[at..].split(['<', '"']).next().unwrap().to_string()
}

#[tokio::test]
async fn sign_in_out_and_the_pages() {
    let Some(db) = Db::new().await else { return };
    let app = db.app();

    let r = get(&app, "/", None).await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);
    assert_eq!(r.location(), Some("/login"));

    users::create(&db.pool, "admin@example.com", Role::Admin).await.unwrap();
    let r = post(&app, "/login", &[("email", "admin@example.com"), ("password", PASSWORD)], None, false).await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED, "no password set yet: no way in");

    users::set_password(&db.pool, "admin@example.com", PASSWORD).await.unwrap();
    let r = post(&app, "/login", &[("email", "admin@example.com"), ("password", "wrong password")], None, false).await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
    assert!(r.body.contains("Wrong email or password."));
    assert!(r.session().is_none());

    let r = post(&app, "/login", &[("email", " ADMIN@example.com"), ("password", PASSWORD)], None, false).await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);
    let s = r.session().unwrap();

    for path in ["/", "/settings", "/admin/people", "/design"] {
        let r = get(&app, path, Some(&s)).await;
        assert_eq!(r.status, StatusCode::OK, "{path}");
        let csp = r.headers.get("content-security-policy").unwrap().to_str().unwrap();
        assert!(csp.contains("script-src 'self'") && !csp.contains("unsafe-inline"), "{path}: {csp}");
        assert!(!r.body.contains("{{") && !r.body.contains("{%"), "{path}: unrendered template syntax");
    }
    assert!(get(&app, "/", Some(&s)).await.body.contains("Where to next?"));

    assert_eq!(get(&app, "/healthz", None).await.body, "ok");
    let gone = get(&app, "/nowhere", Some(&s)).await;
    assert_eq!(gone.status, StatusCode::NOT_FOUND);
    let trip = get(&app, "/trips/00000000-0000-0000-0000-000000000000", Some(&s)).await;
    assert_eq!(trip.status, StatusCode::NOT_FOUND);
    assert!(trip.body.contains("<h1 id=\"error-title\">Nothing here</h1>"), "{}", trip.body);
    assert_eq!(get(&app, "/static/app.css", None).await.status, StatusCode::OK);

    let r = post(&app, "/logout", &[], Some(&s), false).await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);
    assert_eq!(get(&app, "/", Some(&s)).await.status, StatusCode::SEE_OTHER, "the session is gone");
    db.drop().await;
}

#[tokio::test]
async fn invites_work_once_and_make_travelers() {
    let Some(db) = Db::new().await else { return };
    let app = db.app();
    let admin = admin_session(&db, &app).await;

    let r = post(&app, "/admin/invites", &[("note", "Mia"), ("role", "user")], Some(&admin), true).await;
    assert_eq!(r.status, StatusCode::OK);
    let token = invite_token(&r.body);
    assert!(r.body.contains("http://trips.test/invite/tbi_"), "a full link: {}", r.body);
    assert!(get(&app, "/admin/people", Some(&admin)).await.body.contains("Mia"), "listed as open");

    assert_eq!(get(&app, &format!("/invite/{token}"), None).await.status, StatusCode::OK);
    assert_eq!(get(&app, "/invite/tbi_nonsense", None).await.status, StatusCode::NOT_FOUND);

    let path = format!("/invite/{token}");
    let form = |p2: &'static str| {
        [("email", "mia@example.com"), ("name", "Mia Jansen"), ("password", "a long password"), ("password2", p2)]
    };
    let r = post(&app, &path, &form("something else"), None, false).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    assert!(r.body.contains("do not match"));

    let r = post(&app, &path, &form("a long password"), None, false).await;
    assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.body);
    let mia = r.session().unwrap();
    assert!(get(&app, "/", Some(&mia)).await.body.contains("Where to next, Mia?"));

    let r = post(&app, &path, &form("a long password"), None, false).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND, "used up");

    // A traveler is not an admin, and the page says so through #flash.
    let r = get(&app, "/admin/people", Some(&mia)).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    let r = post(&app, "/admin/invites", &[("note", ""), ("role", "admin")], Some(&mia), true).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    assert_eq!(r.headers.get("hx-retarget").unwrap(), "#flash");
    db.drop().await;
}

#[tokio::test]
async fn an_email_already_taken_keeps_the_invite_usable() {
    let Some(db) = Db::new().await else { return };
    let app = db.app();
    let admin = admin_session(&db, &app).await;
    let r = post(&app, "/admin/invites", &[("note", ""), ("role", "user")], Some(&admin), true).await;
    let path = format!("/invite/{}", invite_token(&r.body));
    let taken = [
        ("email", "admin@example.com"),
        ("name", ""),
        ("password", "a long password"),
        ("password2", "a long password"),
    ];
    let r = post(&app, &path, &taken, None, false).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    assert!(r.body.contains("already exists"));
    let fresh =
        [("email", "new@example.com"), ("name", ""), ("password", "a long password"), ("password2", "a long password")];
    assert_eq!(post(&app, &path, &fresh, None, false).await.status, StatusCode::SEE_OTHER);
    db.drop().await;
}

#[tokio::test]
async fn admins_cannot_lock_everyone_out() {
    let Some(db) = Db::new().await else { return };
    let app = db.app();
    let admin = admin_session(&db, &app).await;
    let me: uuid::Uuid = sqlx::query_scalar("SELECT id FROM users").fetch_one(&db.pool).await.unwrap();

    let r = post(&app, &format!("/admin/people/{me}/role"), &[("role", "user")], Some(&admin), true).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    assert!(r.body.contains("only admin"));
    let r = post(&app, &format!("/admin/people/{me}/disable"), &[], Some(&admin), true).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);

    // Another person, disabled: signed out at once.
    let other = users::create(&db.pool, "other@example.com", Role::User).await.unwrap();
    users::set_password(&db.pool, "other@example.com", PASSWORD).await.unwrap();
    let r = post(&app, "/login", &[("email", "other@example.com"), ("password", PASSWORD)], None, false).await;
    let theirs = r.session().unwrap();
    assert_eq!(
        post(&app, &format!("/admin/people/{other}/disable"), &[], Some(&admin), false).await.status,
        StatusCode::SEE_OTHER
    );
    assert_eq!(get(&app, "/", Some(&theirs)).await.status, StatusCode::SEE_OTHER);
    let r = post(&app, "/login", &[("email", "other@example.com"), ("password", PASSWORD)], None, false).await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED, "disabled accounts cannot sign in");
    db.drop().await;
}

#[tokio::test]
async fn settings_change_the_look_and_the_password() {
    let Some(db) = Db::new().await else { return };
    let app = db.app();
    let s = admin_session(&db, &app).await;

    assert!(!get(&app, "/", Some(&s)).await.body.contains("data-theme"), "system by default");
    let r = post(&app, "/settings/theme", &[("theme", "light")], Some(&s), false).await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);
    assert!(get(&app, "/", Some(&s)).await.body.contains("<html lang=\"en\" data-theme=\"light\">"));
    let r = post(&app, "/settings/theme", &[("theme", "neon")], Some(&s), true).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);

    let r = post(&app, "/settings/profile", &[("name", "  Ada  "), ("tz", "Asia/Tokyo")], Some(&s), false).await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);
    let page = get(&app, "/settings", Some(&s)).await.body;
    assert!(page.contains("value=\"Ada\"") && page.contains("<option value=\"Asia/Tokyo\" selected>"));
    let r = post(&app, "/settings/profile", &[("name", "Ada"), ("tz", "Mars/Olympus")], Some(&s), true).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);

    // A second browser, signed out by the password change; this one stays.
    let other = post(&app, "/login", &[("email", "admin@example.com"), ("password", PASSWORD)], None, false)
        .await
        .session()
        .unwrap();
    let change =
        |current| [("current", current), ("password", "an even longer one"), ("password2", "an even longer one")];
    let r = post(&app, "/settings/password", &change("not it at all"), Some(&s), true).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    let r = post(&app, "/settings/password", &change(PASSWORD), Some(&s), false).await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);
    assert_eq!(get(&app, "/", Some(&s)).await.status, StatusCode::OK);
    assert_eq!(get(&app, "/", Some(&other)).await.status, StatusCode::SEE_OTHER);
    db.drop().await;
}

#[tokio::test]
async fn cross_site_writes_are_refused() {
    let Some(db) = Db::new().await else { return };
    let app = db.app();
    let req = axum::http::Request::post("/login")
        .header("host", "trips.test")
        .header("origin", "https://evil.test")
        .header("content-type", "application/x-www-form-urlencoded")
        .body(axum::body::Body::from("email=a%40b.cd&password=x"))
        .unwrap();
    let res = tower::ServiceExt::oneshot(app, req).await.unwrap();
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
    db.drop().await;
}

#[tokio::test]
async fn a_refused_form_without_script_gets_a_whole_page() {
    let Some(db) = Db::new().await else { return };
    let app = db.app();
    let s = admin_session(&db, &app).await;
    let r = post(&app, "/settings/theme", &[("theme", "neon")], Some(&s), false).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    assert!(r.body.starts_with("<!doctype html>") && r.body.contains("Pick one of the looks."));
    db.drop().await;
}
