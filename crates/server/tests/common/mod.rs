//! Shared harness: a fresh database per test (dropped at the end) and the
//! real router.
#![allow(dead_code)]

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt as _;
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use tabidachi_server::{AppState, MIGRATOR, router};
use tower::ServiceExt as _;
use uuid::Uuid;

pub struct Db {
    pub pool: PgPool,
    admin: PgPool,
    pub name: String,
}

impl Db {
    /// None (and a SKIP line) when `TABIDACHI_TEST_DATABASE_URL` is unset.
    pub async fn new() -> Option<Db> {
        let Ok(base) = std::env::var("TABIDACHI_TEST_DATABASE_URL") else {
            eprintln!("SKIP: TABIDACHI_TEST_DATABASE_URL unset");
            return None;
        };
        let admin = PgPoolOptions::new().max_connections(1).connect(&base).await.unwrap();
        let name = format!("tabidachi_test_{}", Uuid::new_v4().simple());
        sqlx::query(sqlx::AssertSqlSafe(format!("CREATE DATABASE {name}"))).execute(&admin).await.unwrap();
        let url = format!("{}/{name}", base.rsplit_once('/').unwrap().0);
        let pool = PgPoolOptions::new().max_connections(4).connect(&url).await.unwrap();
        MIGRATOR.run(&pool).await.unwrap();
        Some(Db { pool, admin, name })
    }

    pub fn app(&self) -> Router {
        router(AppState { cookie_secure: false, ..AppState::new(self.pool.clone(), &[9u8; 32]) })
    }

    /// Drop the database. Call at the end of every test.
    pub async fn drop(self) {
        self.pool.close().await;
        sqlx::query(sqlx::AssertSqlSafe(format!("DROP DATABASE IF EXISTS {} WITH (FORCE)", self.name)))
            .execute(&self.admin)
            .await
            .unwrap();
    }
}

pub struct Answer {
    pub status: StatusCode,
    pub headers: axum::http::HeaderMap,
    pub body: String,
}

impl Answer {
    /// The session token a `Set-Cookie` header carries, if any.
    pub fn session(&self) -> Option<String> {
        self.headers
            .get_all(header::SET_COOKIE)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .find_map(|c| c.strip_prefix("tabidachi_session="))
            .map(|c| c.split(';').next().unwrap().to_string())
            .filter(|t| !t.is_empty())
    }

    pub fn location(&self) -> Option<&str> {
        self.headers.get(header::LOCATION).and_then(|v| v.to_str().ok())
    }
}

pub async fn send(app: &Router, req: Request<Body>) -> Answer {
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let headers = res.headers().clone();
    let body = res.into_body().collect().await.unwrap().to_bytes();
    Answer { status, headers, body: String::from_utf8_lossy(&body).into_owned() }
}

pub async fn get(app: &Router, path: &str, session: Option<&str>) -> Answer {
    let mut req = Request::get(path).header(header::HOST, "trips.test");
    if let Some(s) = session {
        req = req.header(header::COOKIE, format!("tabidachi_session={s}"));
    }
    send(app, req.body(Body::empty()).unwrap()).await
}

/// A form post from this site (`Origin` matches `Host`), optionally as HTMX.
pub async fn post(app: &Router, path: &str, form: &[(&str, &str)], session: Option<&str>, htmx: bool) -> Answer {
    let body: String = form.iter().map(|(k, v)| format!("{}={}", enc(k), enc(v))).collect::<Vec<_>>().join("&");
    let mut req = Request::post(path)
        .header(header::HOST, "trips.test")
        .header(header::ORIGIN, "http://trips.test")
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded");
    if let Some(s) = session {
        req = req.header(header::COOKIE, format!("tabidachi_session={s}"));
    }
    if htmx {
        req = req.header("hx-request", "true");
    }
    send(app, req.body(Body::from(body)).unwrap()).await
}

/// An HTMX post from inside the itinerary, which names its tab.
#[allow(dead_code)]
pub async fn post_on(app: &Router, path: &str, form: &[(&str, &str)], session: &str, tab: &str) -> Answer {
    let body: String = form.iter().map(|(k, v)| format!("{}={}", enc(k), enc(v))).collect::<Vec<_>>().join("&");
    let req = Request::post(path)
        .header(header::HOST, "trips.test")
        .header(header::ORIGIN, "http://trips.test")
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .header(header::COOKIE, format!("tabidachi_session={session}"))
        .header("hx-request", "true")
        .header("tabidachi-tab", tab);
    send(app, req.body(Body::from(body)).unwrap()).await
}

fn enc(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            b' ' => "+".into(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}
