//! Tabidachi server library: the router and stores, split from `main` so
//! integration tests drive the real app.

pub mod api;
pub mod api_tokens;
pub mod auth;
pub mod clock;
pub mod config;
pub mod covers;
pub mod crypto;
pub mod desk;
pub mod error;
pub mod exchange;
pub mod geo;
pub mod images;
pub mod limits;
pub mod maps;
pub mod photos;
pub mod shares;
pub mod trips;
pub mod users;
pub mod web;

use std::sync::Arc;

use axum::Router;
use axum::extract::State;
use axum::http::HeaderMap;
use axum::routing::get;
use sqlx::PgPool;
use tower_http::catch_panic::CatchPanicLayer;
use tower_http::compression::CompressionLayer;
use tower_http::trace::TraceLayer;

pub static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!("./migrations");

#[derive(Clone)]
pub struct AppState {
    pub pool: PgPool,
    /// `Secure` flag on the session cookie.
    pub cookie_secure: bool,
    /// `TABIDACHI_PUBLIC_URL`, for invite links.
    pub public_url: Option<String>,
    /// Trust the right-most `X-Forwarded-For` entry (see `Config`).
    pub behind_proxy: bool,
    /// Login throttling, shared by every request.
    pub logins: Arc<limits::LoginLimiter>,
    /// Requests per address on routes without an account (share links, API).
    pub public: Arc<limits::Throttle>,
    /// Sealed values at rest: private trip values, agent credentials later.
    pub secrets: Arc<crypto::Secrets>,
    /// Place search; None when the operator turned it off.
    pub geo: Option<Arc<geo::Geo>>,
    /// Covers live here, under `images/`.
    pub data_dir: std::path::PathBuf,
    /// Cover photo search; None when the operator turned it off.
    /// Photo lookups (the finder and its background queue); None when
    /// cover search is off.
    pub photos: Option<Arc<photos::Photos>>,
    /// Static maps; None when the operator turned them off.
    pub maps: Option<Arc<maps::Maps>>,
    /// Agents: the client, the running asks, the tools' sources.
    pub desk: Arc<desk::Desk>,
}

impl AppState {
    pub fn new(pool: PgPool, secret_key: &[u8; 32]) -> Self {
        Self {
            pool,
            cookie_secure: true,
            public_url: None,
            behind_proxy: false,
            logins: Arc::default(),
            public: Arc::default(),
            secrets: Arc::new(crypto::Secrets::new(secret_key)),
            geo: None,
            data_dir: "/data".into(),
            photos: None,
            maps: None,
            desk: Arc::new(desk::Desk::new(desk::Sources::default()).expect("http client")),
        }
    }

    /// This server as invitees reach it.
    pub fn public_base(&self, headers: &HeaderMap) -> String {
        self.public_url.clone().unwrap_or_else(|| web::base_url(headers, self.cookie_secure))
    }
}

pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/healthz", get(healthz))
        .merge(web::routes())
        .merge(api::routes())
        .layer(CompressionLayer::new())
        // A bug in one request answers with the error page (and is logged)
        // instead of dropping the connection, which a proxy shows as a 502.
        .layer(CatchPanicLayer::custom(|_| {
            axum::response::IntoResponse::into_response(error::Error::Internal(anyhow::anyhow!("a request panicked")))
        }))
        .layer(TraceLayer::new_for_http())
        .with_state(state)
}

async fn healthz(State(st): State<AppState>) -> Result<&'static str, error::Error> {
    sqlx::query("SELECT 1").execute(&st.pool).await?;
    Ok("ok")
}
