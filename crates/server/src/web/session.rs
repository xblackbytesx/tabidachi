//! The session cookie and the extractors for signed-in pages.
//!
//! Cookies are random 256-bit values stored only as SHA-256, `HttpOnly`,
//! `SameSite=Strict`, `Secure` unless configured off. Cross-site writes are
//! also refused by the Origin check in `web`.

use axum::extract::FromRequestParts;
use axum::http::header::COOKIE;
use axum::http::request::Parts;
use axum::response::{IntoResponse, Redirect, Response};

use crate::AppState;
use crate::error::Error;
use crate::users::{self, Account, SESSION_DAYS};

pub const COOKIE_NAME: &str = "tabidachi_session";

pub fn cookie(value: &str, max_age: i64, secure: bool) -> String {
    format!(
        "{COOKIE_NAME}={value}; Path=/; Max-Age={max_age}; HttpOnly; SameSite=Strict{}",
        if secure { "; Secure" } else { "" }
    )
}

/// The cookie for a new session.
pub fn session_cookie(token: &str, secure: bool) -> String {
    cookie(token, SESSION_DAYS * 86_400, secure)
}

pub fn session_token(parts: &Parts) -> Option<String> {
    parts
        .headers
        .get_all(COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|kv| kv.trim().split_once('='))
        .find(|(k, _)| *k == COOKIE_NAME)
        .map(|(_, v)| v.to_string())
}

/// A signed-in person. Missing or expired sessions go to /login.
pub struct WebUser {
    pub account: Account,
    pub token: String,
}

pub struct ToLogin {
    htmx: bool,
}

impl IntoResponse for ToLogin {
    fn into_response(self) -> Response {
        if self.htmx {
            // A redirect would be followed by the XHR and swapped into the
            // page; tell HTMX to navigate the whole page instead.
            ([("hx-redirect", "/login")], "").into_response()
        } else {
            Redirect::to("/login").into_response()
        }
    }
}

impl FromRequestParts<AppState> for WebUser {
    type Rejection = ToLogin;

    async fn from_request_parts(parts: &mut Parts, st: &AppState) -> Result<Self, Self::Rejection> {
        let htmx = parts.headers.contains_key("hx-request");
        let token = session_token(parts).ok_or(ToLogin { htmx })?;
        let account = users::by_session(&st.pool, &token).await.ok().flatten().ok_or(ToLogin { htmx })?;
        Ok(WebUser { account, token })
    }
}

/// A signed-in admin. Anyone else gets 403.
pub struct AdminUser(pub WebUser);

pub enum AdminRejection {
    Login(ToLogin),
    Forbidden,
}

impl IntoResponse for AdminRejection {
    fn into_response(self) -> Response {
        match self {
            AdminRejection::Login(l) => l.into_response(),
            AdminRejection::Forbidden => Error::Forbidden("Only an admin can do that.".into()).into_response(),
        }
    }
}

impl FromRequestParts<AppState> for AdminUser {
    type Rejection = AdminRejection;

    async fn from_request_parts(parts: &mut Parts, st: &AppState) -> Result<Self, Self::Rejection> {
        let u = WebUser::from_request_parts(parts, st).await.map_err(AdminRejection::Login)?;
        if u.account.is_admin() { Ok(AdminUser(u)) } else { Err(AdminRejection::Forbidden) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cookie_flags() {
        assert_eq!(
            cookie("abc", 60, true),
            "tabidachi_session=abc; Path=/; Max-Age=60; HttpOnly; SameSite=Strict; Secure"
        );
        assert!(!cookie("abc", 60, false).contains("Secure"));
    }
}
