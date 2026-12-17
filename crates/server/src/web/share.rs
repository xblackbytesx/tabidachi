//! `/s/{token}`: a shared trip, read-only, for people without an account.
//! The itinerary markup without controls; covers and maps through the
//! link's own URLs; private values only for the link's classes. Not
//! indexed, no referrer, throttled per address; a dead link is a 404 like
//! an unknown one.

use std::time::Instant;

use askama::Template;
use axum::extract::{Path, State};
use axum::http::HeaderValue;
use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE};
use axum::response::{IntoResponse, Response};
use uuid::Uuid;

use super::tripview::{self, TripView};
use super::{ClientAddr, Nav};
use crate::AppState;
use crate::error::Error;
use crate::shares::{self, Resolved};
use crate::trips;

type Page = Result<Response, Error>;

#[derive(Template)]
#[template(path = "share.html")]
struct SharePage {
    nav: Option<Nav>,
    t: TripView,
    oob: bool,
    phrasebooks: Vec<super::extras::BookView>,
}

/// The throttle, then the link. Both failures look like nothing is there,
/// except the throttle, which says to wait.
pub(super) async fn gate(st: &AppState, addr: ClientAddr, token: &str) -> Result<Resolved, Error> {
    let key = addr.0.map_or_else(|| "public:unknown".to_string(), |a| format!("public:{a}"));
    if !st.public.allow(&key, Instant::now()) {
        return Err(Error::Busy("Too many requests; wait a minute.".into()));
    }
    shares::resolve(&st.pool, token).await?.ok_or(Error::NotFound)
}

/// Headers every share response carries.
fn private_page(mut r: Response, cache: &'static str) -> Response {
    let h = r.headers_mut();
    h.insert("x-robots-tag", HeaderValue::from_static("noindex, nofollow"));
    h.insert("referrer-policy", HeaderValue::from_static("no-referrer"));
    h.insert(CACHE_CONTROL, HeaderValue::from_static(cache));
    r
}

/// The trip as the link shows it.
async fn shared_view(st: &AppState, token: &str, r: &Resolved) -> Result<TripView, Error> {
    let mut l = super::trip::load_plain(st, r.owner, r.trip).await?;
    l.trip = trips::for_sharing(l.trip);
    // Values in the link's classes in the clear, the rest masked.
    if !r.classes.is_empty() {
        let open = trips::opened(&st.pool, &st.secrets, r.trip).await?;
        for m in l.private.iter_mut().filter(|m| r.classes.contains(&m.class)) {
            if let Some(o) = open.iter().find(|o| o.id == m.id) {
                m.masked = o.value.clone();
            }
        }
    }
    Ok(tripview::build(&tripview::Inputs {
        trip: &l.trip,
        versions: &l.versions,
        private: &l.private,
        places: &l.places,
        covers: &l.covers,
        focus_day: None,
        maps: l.maps,
        surface: tripview::Surface::share(token),
    }))
}

pub async fn page(State(st): State<AppState>, addr: ClientAddr, Path(token): Path<String>) -> Page {
    let r = gate(&st, addr, &token).await?;
    let t = shared_view(&st, &token, &r).await?;
    let phrasebooks = super::extras::books(&st, r.trip).await?;
    let html = SharePage { nav: None, t, oob: false, phrasebooks }
        .render()
        .map_err(|e| Error::Internal(anyhow::anyhow!("template: {e}")))?;
    Ok(private_page(axum::response::Html(html).into_response(), "private, no-store"))
}

/// A cover of one of the trip's stops, and nothing else.
pub async fn image(
    State(st): State<AppState>,
    addr: ClientAddr,
    Path((token, img, width)): Path<(String, Uuid, u32)>,
) -> Page {
    let r = gate(&st, addr, &token).await?;
    let used: Option<Uuid> = sqlx::query_scalar(
        "SELECT id FROM stops WHERE trip = $1 AND cover = $2 AND deleted_at IS NULL \
             UNION ALL SELECT id FROM items WHERE trip = $1 AND image = $2 AND deleted_at IS NULL LIMIT 1",
    )
    .bind(r.trip)
    .bind(img)
    .fetch_optional(&st.pool)
    .await?;
    if used.is_none() || !crate::images::WIDTHS.contains(&width) {
        return Err(Error::NotFound);
    }
    let bytes = tokio::fs::read(crate::images::path(&st.data_dir, img, width)).await.map_err(|_| Error::NotFound)?;
    Ok(private_page(([(CONTENT_TYPE, "image/jpeg")], bytes).into_response(), "private, max-age=86400"))
}

pub async fn map(
    State(st): State<AppState>,
    addr: ClientAddr,
    Path((token, what, oid)): Path<(String, String, Uuid)>,
) -> Page {
    let r = gate(&st, addr, &token).await?;
    let maps = st.maps.clone().ok_or(Error::NotFound)?;
    let t = shared_view(&st, &token, &r).await?;
    let spec = super::trip::map_spec(&t, &what, oid).ok_or(Error::NotFound)?;
    let jpeg = maps.render(spec).await.map_err(|e| {
        tracing::warn!(error = %e, "map not drawn");
        Error::NotFound
    })?;
    Ok(private_page(([(CONTENT_TYPE, "image/jpeg")], jpeg).into_response(), "private, max-age=86400"))
}
