//! The read-only API, `/api/v1` (docs/api.md). Bearer tokens only, no
//! cookies; JSON answers and JSON errors; GET routes only, so it cannot
//! write by construction. A trip is the same document the export
//! downloads, with private values only in the token's classes.

use std::time::Instant;

use axum::Json;
use axum::Router;
use axum::extract::{FromRequestParts, Path, Request, State};
use axum::http::header::{AUTHORIZATION, CACHE_CONTROL, CONTENT_TYPE, WWW_AUTHENTICATE};
use axum::http::request::Parts;
use axum::http::{HeaderValue, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get};
use serde::Serialize;
use tabidachi_core::document::Document;
use tabidachi_core::private::Class;
use uuid::Uuid;

use crate::AppState;
use crate::api_tokens::{self, Bearer};
use crate::web::ClientAddr;
use crate::{exchange, shares, trips};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/trips", get(list))
        .route("/api/v1/trips/{id}", get(trip))
        .route("/api/v1/images/{id}/{width}", get(image))
        .route("/api/v1/share/{token}", get(share))
        .route("/api/v1", any(unknown))
        .route("/api/v1/{*rest}", any(unknown))
        .layer(middleware::from_fn(headers))
}

#[derive(Debug)]
pub enum ApiError {
    Unauthorized,
    NotFound,
    Busy,
    Server,
}

impl From<sqlx::Error> for ApiError {
    fn from(e: sqlx::Error) -> Self {
        tracing::error!(error = %e, "database error");
        ApiError::Server
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let (status, msg) = match self {
            ApiError::Unauthorized => {
                (StatusCode::UNAUTHORIZED, "A valid API token is required (Authorization: Bearer tbt_…).")
            }
            ApiError::NotFound => (StatusCode::NOT_FOUND, "Not found."),
            ApiError::Busy => (StatusCode::TOO_MANY_REQUESTS, "Too many requests; wait a minute."),
            ApiError::Server => (StatusCode::INTERNAL_SERVER_ERROR, "Something went wrong on the server."),
        };
        let mut r = (status, Json(serde_json::json!({ "error": msg }))).into_response();
        if status == StatusCode::UNAUTHORIZED {
            r.headers_mut().insert(WWW_AUTHENTICATE, HeaderValue::from_static("Bearer"));
        }
        r
    }
}

async fn headers(req: Request, next: Next) -> Response {
    let mut r = next.run(req).await;
    let h = r.headers_mut();
    h.insert("x-content-type-options", HeaderValue::from_static("nosniff"));
    h.entry(CACHE_CONTROL).or_insert(HeaderValue::from_static("no-store"));
    r
}

async fn unknown() -> ApiError {
    ApiError::NotFound
}

/// Every request is throttled per address before anything else.
fn throttle(st: &AppState, addr: &ClientAddr) -> Result<(), ApiError> {
    let key = addr.0.map_or_else(|| "public:unknown".to_string(), |a| format!("public:{a}"));
    if st.public.allow(&key, Instant::now()) { Ok(()) } else { Err(ApiError::Busy) }
}

/// A request with a live bearer token.
pub struct Authed(pub Bearer);

impl FromRequestParts<AppState> for Authed {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, st: &AppState) -> Result<Self, ApiError> {
        let addr = ClientAddr::from_request_parts(parts, st).await.unwrap_or(ClientAddr(None));
        throttle(st, &addr)?;
        let token = parts
            .headers
            .get(AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("Bearer "))
            .ok_or(ApiError::Unauthorized)?;
        api_tokens::resolve(&st.pool, token.trim()).await?.map(Authed).ok_or(ApiError::Unauthorized)
    }
}

#[derive(Serialize)]
pub struct TripSummary {
    pub id: Uuid,
    pub title: String,
    pub start_date: Option<jiff::civil::Date>,
    pub nights: i64,
    pub stops: Vec<String>,
}

async fn list(State(st): State<AppState>, Authed(b): Authed) -> Result<Json<serde_json::Value>, ApiError> {
    let trips: Vec<TripSummary> = trips::list(&st.pool, b.owner)
        .await?
        .into_iter()
        .map(|t| TripSummary { id: t.id, title: t.title, start_date: t.start_date, nights: t.nights, stops: t.stops })
        .collect();
    Ok(Json(serde_json::json!({ "trips": trips })))
}

fn scope(classes: &[Class]) -> Option<&[Class]> {
    if classes.is_empty() { None } else { Some(classes) }
}

async fn trip(State(st): State<AppState>, Authed(b): Authed, Path(id): Path<Uuid>) -> Result<Json<Document>, ApiError> {
    let t = trips::owned(&st.pool, b.owner, id).await?.ok_or(ApiError::NotFound)?;
    Ok(Json(exchange::document(&st.pool, &st.secrets, &t, b.owner, scope(&b.classes)).await?))
}

async fn image(
    State(st): State<AppState>,
    Authed(b): Authed,
    Path((id, width)): Path<(Uuid, u32)>,
) -> Result<Response, ApiError> {
    if !crate::images::WIDTHS.contains(&width) || trips::image_owner(&st.pool, id).await? != Some(b.owner) {
        return Err(ApiError::NotFound);
    }
    let bytes = tokio::fs::read(crate::images::path(&st.data_dir, id, width)).await.map_err(|_| ApiError::NotFound)?;
    Ok(([(CONTENT_TYPE, "image/jpeg"), (CACHE_CONTROL, "private, max-age=31536000, immutable")], bytes).into_response())
}

/// A shared trip as a document: the share link is the credential, so no
/// bearer token; private values in the link's classes only.
async fn share(
    State(st): State<AppState>,
    addr: ClientAddr,
    Path(token): Path<String>,
) -> Result<Json<Document>, ApiError> {
    throttle(&st, &addr)?;
    let r = shares::resolve(&st.pool, &token).await?.ok_or(ApiError::NotFound)?;
    let t = trips::for_sharing(trips::owned(&st.pool, r.owner, r.trip).await?.ok_or(ApiError::NotFound)?);
    Ok(Json(exchange::document(&st.pool, &st.secrets, &t, r.owner, scope(&r.classes)).await?))
}
