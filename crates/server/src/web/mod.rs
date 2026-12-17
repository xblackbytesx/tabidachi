//! The website: server-rendered askama pages, enhanced with HTMX.
//!
//! No inline script or style anywhere (the CSP forbids both); HTMX and the
//! small `app.js` are served from here, and HTMX's inline indicator styles
//! and eval-based features are turned off in `base.html`.

mod admin;
mod agents;
mod design;
mod desk;
mod exchange;
mod extras;
mod pages;
pub mod route;
pub mod session;
mod settings;
mod share;
pub(crate) mod trip;
pub mod tripview;
pub mod wishlist;

use std::net::{IpAddr, SocketAddr};
use std::sync::LazyLock;

use axum::Router;
use axum::extract::{ConnectInfo, DefaultBodyLimit, FromRequestParts, Request};
use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE, ETAG, HOST, IF_NONE_MATCH, ORIGIN};
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use sha2::{Digest, Sha256};

use crate::AppState;
use crate::error::Error;
use crate::users::Account;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/", get(pages::trips))
        .route("/login", get(pages::login_page).post(pages::login))
        .route("/logout", post(pages::logout))
        .route("/invite/{token}", get(pages::invite_page).post(pages::accept_invite))
        .route("/settings", get(settings::page))
        .route("/settings/profile", post(settings::save_profile))
        .route("/settings/theme", post(settings::save_theme))
        .route("/settings/layout", post(settings::save_layout))
        .route("/settings/home", post(settings::save_home))
        .route("/settings/password", post(settings::change_password))
        .route("/settings/tokens", post(settings::create_token))
        .route("/settings/tokens/{id}/revoke", post(settings::revoke_token))
        .route("/settings/traveler", post(agents::save_traveler))
        .route("/settings/agents", post(agents::create))
        .route("/settings/agents/new", get(agents::new_page))
        .route("/settings/agents/check", post(agents::check))
        .route("/settings/agents/{id}", get(agents::edit_page).post(agents::update))
        .route("/settings/agents/{id}/remove", post(agents::remove))
        .route("/admin/people", get(admin::people))
        .route("/admin/invites", post(admin::create_invite))
        .route("/admin/invites/{id}/delete", post(admin::delete_invite))
        .route("/admin/people/{id}/role", post(admin::set_role))
        .route("/admin/people/{id}/disable", post(admin::disable))
        .route("/admin/people/{id}/enable", post(admin::enable))
        .route("/trips", post(trip::create))
        .route(
            "/trips/import",
            get(exchange::start).post(exchange::upload).layer(DefaultBodyLimit::max(exchange::BODY_LIMIT)),
        )
        .route("/trips/import/{id}", get(exchange::preview).post(exchange::confirm))
        .route("/trips/import/{id}/cancel", post(exchange::cancel))
        .route("/trips/{id}/export", get(exchange::export))
        .route("/trips/{id}/share", get(trip::share_page).post(trip::create_share))
        .route("/trips/{id}/share/{sid}/revoke", post(trip::revoke_share))
        .route("/s/{token}", get(share::page))
        .route("/s/{token}/images/{img}/{width}", get(share::image))
        .route("/s/{token}/maps/{what}/{oid}", get(share::map))
        .route("/trips/{id}", get(trip::page))
        .route("/trips/{id}/delete", post(trip::delete))
        .route("/trips/{id}/ask", get(desk::panel).post(desk::ask))
        .route("/trips/{id}/runs/{run}/events", get(desk::events))
        .route("/trips/{id}/desk", post(desk::fold))
        .route("/trips/{id}/layout", post(trip::save_layout))
        .route("/trips/{id}/preview", get(trip::preview))
        .route("/trips/{id}/runs/{run}/stop", post(desk::stop))
        .route("/trips/{id}/runs/{run}/stop-and-ask", post(desk::stop_and_ask))
        .route("/trips/{id}/runs/{run}/check", post(desk::check))
        .route("/trips/{id}/runs/{run}/release", post(desk::release))
        .route("/trips/{id}/runs/{run}/answer", post(desk::answer))
        .route("/trips/{id}/runs/{run}/sent", get(desk::sent))
        .route("/trips/{id}/ideas/{idea}/place", post(desk::put_on))
        .route("/trips/{id}/ideas/{idea}/keep", post(desk::keep))
        .route("/trips/{id}/ideas/{idea}/dismiss", post(desk::dismiss))
        .route("/trips/{id}/ideas/{idea}/maybe", post(desk::maybe))
        .route("/trips/{id}/ideas/{idea}/others-maybe", post(desk::others_maybe))
        .route("/trips/{id}/ideas/{idea}/others-back", post(desk::others_back))
        .route("/trips/{id}/ideas/{idea}/restore", post(desk::restore))
        .route("/trips/{id}/proposals/{pid}/accept", post(desk::accept))
        .route("/trips/{id}/proposals/{pid}/dismiss", post(desk::dismiss_proposal))
        .route("/trips/{id}/picks/{pid}", post(desk::decide_pick))
        .route("/trips/{id}/v1-options", post(desk::v1_options))
        .route("/trips/{id}/head", get(trip::head_page).post(trip::save_head))
        .route("/trips/{id}/stops", post(trip::add_stop))
        .route("/trips/{id}/stops/{sid}", post(trip::save_stop))
        .route("/trips/{id}/stops/{sid}/move", post(trip::move_stop))
        .route("/trips/{id}/stops/{sid}/nights", post(trip::set_nights))
        .route("/trips/{id}/brief", get(trip::brief_page).post(trip::save_brief))
        .route("/trips/{id}/dates", post(trip::save_dates))
        .route("/trips/{id}/party", post(trip::save_party))
        .route("/trips/{id}/fixed", post(trip::add_fixed))
        .route("/trips/{id}/fixed/{n}/remove", post(trip::remove_fixed))
        .route("/trips/blank", post(trip::create_blank))
        .route("/trips/{id}/stops/{sid}/remove", post(trip::remove_stop))
        .route("/trips/{id}/stops/{sid}/restore", post(trip::restore_stop))
        .route("/trips/{id}/stops/{sid}/stay", get(trip::stay_page).post(trip::save_stay))
        .route("/trips/{id}/days/{did}", post(trip::save_day))
        .route("/trips/{id}/days/{did}/add", post(trip::quick_add))
        .route("/trips/{id}/items/{iid}", get(trip::item_page).post(trip::save_item))
        .route("/trips/{id}/items/{iid}/move", post(trip::move_item))
        .route("/trips/{id}/items/{iid}/remove", post(trip::remove_item))
        .route("/trips/{id}/items/{iid}/restore", post(trip::restore_item))
        .route("/trips/{id}/places/search", get(trip::search_places))
        .route("/trips/{id}/places", post(trip::choose_place))
        .route("/trips/{id}/places/clear", post(trip::clear_place))
        .route("/trips/{id}/stops/{sid}/tz", post(trip::set_zone))
        .route("/trips/{id}/stops/{sid}/cover", get(trip::cover_page))
        .route("/trips/{id}/stops/{sid}/cover/find", post(trip::find_cover))
        .route(
            "/trips/{id}/stops/{sid}/cover/upload",
            post(trip::upload_cover).layer(DefaultBodyLimit::max(crate::images::MAX_BYTES + 64 * 1024)),
        )
        .route("/trips/{id}/stops/{sid}/cover/pick", post(trip::pick_cover))
        .route("/trips/{id}/stops/{sid}/cover/remove", post(trip::remove_cover))
        .route("/trips/{id}/items/{iid}/photo", get(trip::item_photo_page))
        .route("/trips/{id}/items/{iid}/photo/find", post(trip::find_item_photo))
        .route("/trips/{id}/items/{iid}/photo/pick", post(trip::pick_item_photo))
        .route(
            "/trips/{id}/items/{iid}/photo/upload",
            post(trip::upload_item_photo).layer(DefaultBodyLimit::max(crate::images::MAX_BYTES + 64 * 1024)),
        )
        .route("/trips/{id}/items/{iid}/photo/remove", post(trip::remove_item_photo))
        .route("/trips/{id}/photos/{token}", get(trip::photo_preview))
        .route("/images/{img}/{width}", get(trip::image))
        .route("/trips/{id}/maps/{what}/{oid}", get(trip::map))
        .route("/trips/{id}/private", post(trip::add_private))
        .route("/trips/{id}/notes/private", post(trip::notes_to_private))
        .route("/trips/{id}/private/{pid}/remove", post(trip::remove_private))
        .route("/trips/{id}/private/{pid}/reveal", post(trip::reveal))
        .route("/design", get(design::page))
        .route("/static/app.css", get(|h: HeaderMap| asset(h, &CSS, "text/css")))
        .route("/static/app.js", get(|h: HeaderMap| asset(h, &JS, "text/javascript")))
        .route("/static/htmx.min.js", get(|h: HeaderMap| asset(h, &HTMX, "text/javascript")))
        .route("/static/icon.svg", get(|h: HeaderMap| asset(h, &ICON, "image/svg+xml")))
        .fallback(not_found)
        .layer(DefaultBodyLimit::max(64 * 1024))
        .layer(middleware::from_fn(guard))
}

/// An embedded static file with its ETag, computed once.
pub struct Asset {
    body: &'static [u8],
    etag: String,
}

fn embed(body: &'static [u8]) -> Asset {
    Asset { body, etag: format!("\"{}\"", &hex::encode(Sha256::digest(body))[..16]) }
}

static CSS: LazyLock<Asset> = LazyLock::new(|| embed(include_bytes!("../../static/app.css")));
static JS: LazyLock<Asset> = LazyLock::new(|| embed(include_bytes!("../../static/app.js")));
/// htmx 2.0.11, vendored; its sha256 is checked by `tests/ui_rules.rs`.
static HTMX: LazyLock<Asset> = LazyLock::new(|| embed(include_bytes!("../../static/htmx.min.js")));
static ICON: LazyLock<Asset> = LazyLock::new(|| embed(include_bytes!("../../static/icon.svg")));

/// `no-cache` + ETag: a deploy is picked up on the next page view, and every
/// other view is a 304 with no body.
async fn asset(headers: HeaderMap, a: &Asset, content_type: &'static str) -> Response {
    let etag = HeaderValue::from_str(&a.etag).expect("hex etag");
    let common = [(CACHE_CONTROL, HeaderValue::from_static("no-cache")), (ETAG, etag)];
    if headers.get(IF_NONE_MATCH).is_some_and(|v| v.as_bytes() == a.etag.as_bytes()) {
        return (StatusCode::NOT_MODIFIED, common).into_response();
    }
    (common, [(CONTENT_TYPE, HeaderValue::from_static(content_type))], a.body).into_response()
}

async fn not_found() -> Response {
    Error::NotFound.into_response()
}

/// Nothing external: every byte the pages use comes from this server.
pub const CSP: &str = "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self'; \
     connect-src 'self'; form-action 'self'; frame-ancestors 'none'; base-uri 'none'";

/// Refuses cross-site writes (Origin must name this host when sent) and sets
/// the page security headers. SameSite=Strict cookies already stop most
/// CSRF; this is the second lock. Every method except GET/HEAD counts as a
/// write, since HTMX can send DELETE and PUT.
async fn guard(req: Request, next: Next) -> Response {
    if !matches!(*req.method(), Method::GET | Method::HEAD)
        && let Some(origin) = req.headers().get(ORIGIN).and_then(|v| v.to_str().ok())
    {
        let host = req.headers().get(HOST).and_then(|v| v.to_str().ok()).unwrap_or("");
        let origin_host = origin.split("://").nth(1).unwrap_or("");
        if origin_host != host {
            return (StatusCode::FORBIDDEN, "cross-site request refused").into_response();
        }
    }
    let htmx = is_htmx(req.headers());
    let mut resp = next.run(req).await;
    if !htmx && resp.headers().contains_key("hx-retarget") {
        resp = error_page(resp).await;
    }
    let h = resp.headers_mut();
    h.insert("content-security-policy", HeaderValue::from_static(CSP));
    h.insert("x-content-type-options", HeaderValue::from_static("nosniff"));
    // Not `no-referrer`: under it browsers send `Origin: null` on every form
    // POST (Fetch spec), which the check above refuses. `same-origin` keeps
    // the real Origin on our own posts and still sends nothing cross-site.
    // Share views set their own (`no-referrer`: the token is in the URL).
    if !h.contains_key("referrer-policy") {
        h.insert("referrer-policy", HeaderValue::from_static("same-origin"));
    }
    resp
}

/// An error notice (see `error::Error`) reached a plain browser request (no
/// script): wrap it in a minimal page with a way back.
async fn error_page(resp: Response) -> Response {
    let status = resp.status();
    let bytes = axum::body::to_bytes(resp.into_body(), 64 * 1024).await.unwrap_or_default();
    let notice = String::from_utf8_lossy(&bytes);
    let title = match status {
        StatusCode::NOT_FOUND => "Nothing here",
        StatusCode::FORBIDDEN => "Not open to you",
        StatusCode::TOO_MANY_REQUESTS => "A moment, please",
        s if s.is_server_error() => "Something went wrong",
        _ => "That did not work",
    };
    // The sign-in card's look: the horizon, the mark, a heading, the notice.
    let page = format!(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" \
         content=\"width=device-width, initial-scale=1\"><title>{title} · Tabidachi</title><link rel=\"stylesheet\" \
         href=\"/static/app.css\"></head><body><main class=\"bare-page\"><section class=\"sign-in\" \
         aria-labelledby=\"error-title\"><div class=\"horizon\" aria-hidden=\"true\"></div>\
         <header class=\"sign-in-head\"><a class=\"brand-mark\" href=\"/\"><svg class=\"icon\" viewBox=\"0 0 24 24\" \
         aria-hidden=\"true\" focusable=\"false\"><path d=\"M5 16.5a7 7 0 0 1 14 0\"/><path d=\"M2.5 16.5h19M6 20h12M12 \
         6.5V4M6.3 9 4.9 7.6M17.7 9l1.4-1.4\"/></svg><span>Tabidachi</span></a><h1 id=\"error-title\">{title}</h1>\
         </header>{notice}<p>Use your browser's back button, or <a href=\"/\">go to your trips</a>.</p></section></main>\
         </body></html>"
    );
    (status, axum::response::Html(page)).into_response()
}

/// What every signed-in page needs for the shell.
pub struct Nav {
    pub label: String,
    pub initial: String,
    pub admin: bool,
    /// The section whose link is marked current.
    pub active: &'static str,
    /// `data-theme` on `<html>`; None follows the device.
    pub theme: Option<&'static str>,
}

impl Nav {
    pub fn new(a: &Account, active: &'static str) -> Self {
        Nav {
            label: a.label().to_string(),
            initial: tabidachi_core::account::initial(a.label()),
            admin: a.is_admin(),
            active,
            theme: a.theme.attr(),
        }
    }

    /// `aria-current` for a section's link.
    pub fn on(&self, section: &str) -> &'static str {
        if self.active == section { "page" } else { "false" }
    }
}

pub fn html(t: impl askama::Template) -> Result<Response, Error> {
    t.render()
        .map(|s| axum::response::Html(s).into_response())
        .map_err(|e| Error::Internal(anyhow::anyhow!("template: {e}")))
}

/// After a form that leads somewhere else: a full navigation for HTMX
/// (`hx-location`, so the address bar and history name the new page, not
/// the form's POST address), a 303 for a browser without script.
pub fn go(headers: &HeaderMap, to: &str) -> Response {
    if is_htmx(headers) {
        return ([("hx-location", to)], "").into_response();
    }
    axum::response::Redirect::to(to).into_response()
}

/// Whether the request came from HTMX (fragment) or a full page load.
pub fn is_htmx(headers: &HeaderMap) -> bool {
    headers.contains_key("hx-request")
}

/// This server's own base URL as the browser sees it (invite links).
pub fn base_url(headers: &HeaderMap, secure: bool) -> String {
    let host = headers.get(HOST).and_then(|v| v.to_str().ok()).unwrap_or("localhost");
    format!("{}://{host}", if secure { "https" } else { "http" })
}

/// The client's address, for login throttling. Behind a proxy (declared with
/// `TABIDACHI_BEHIND_PROXY`) it is the right-most `X-Forwarded-For` entry:
/// the one the proxy itself appended, which a client cannot forge. Otherwise
/// the socket peer. None in tests, which have neither.
pub struct ClientAddr(pub Option<IpAddr>);

impl FromRequestParts<AppState> for ClientAddr {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(parts: &mut Parts, st: &AppState) -> Result<Self, Self::Rejection> {
        let peer = parts.extensions.get::<ConnectInfo<SocketAddr>>().map(|c| c.0.ip());
        if !st.behind_proxy {
            return Ok(ClientAddr(peer));
        }
        Ok(ClientAddr(forwarded_for(&parts.headers).or(peer)))
    }
}

fn forwarded_for(headers: &HeaderMap) -> Option<IpAddr> {
    // Several headers are one list, in order; the last entry of the last one
    // is what the nearest proxy added.
    headers
        .get_all("x-forwarded-for")
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
        .next_back()
        .and_then(|s| s.trim().parse().ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forwarded_for_takes_the_proxys_entry() {
        let mut h = HeaderMap::new();
        assert_eq!(forwarded_for(&h), None);
        h.append("x-forwarded-for", HeaderValue::from_static("6.6.6.6, 203.0.113.7"));
        assert_eq!(forwarded_for(&h), "203.0.113.7".parse().ok());
        h.append("x-forwarded-for", HeaderValue::from_static("198.51.100.2"));
        assert_eq!(forwarded_for(&h), "198.51.100.2".parse().ok());
        h.append("x-forwarded-for", HeaderValue::from_static("not-an-ip"));
        assert_eq!(forwarded_for(&h), None, "garbage counts as unknown, not as the forged entry");
    }
}
