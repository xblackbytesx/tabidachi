//! Errors for browser pages. A refused action answers with a short notice
//! that HTMX swaps into the page's `#flash` box (`HX-Retarget`), so a failed
//! action never replaces a form with an error message. A plain browser
//! request (no script) gets the same notice wrapped in a small page by the
//! guard in `web`.

use axum::http::{HeaderValue, StatusCode};
use axum::response::{Html, IntoResponse, Response};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// Something the person can fix, as a sentence.
    #[error("{0}")]
    BadRequest(String),
    #[error("Not found.")]
    NotFound,
    #[error("{0}")]
    Forbidden(String),
    /// Too many attempts of a kind.
    #[error("{0}")]
    Busy(String),
    #[error(transparent)]
    Db(#[from] sqlx::Error),
    #[error(transparent)]
    Internal(#[from] anyhow::Error),
}

impl Error {
    pub fn bad(msg: impl Into<String>) -> Self {
        Error::BadRequest(msg.into())
    }

    pub fn parts(&self) -> (StatusCode, String) {
        match self {
            Error::BadRequest(m) => (StatusCode::BAD_REQUEST, m.clone()),
            Error::NotFound => (StatusCode::NOT_FOUND, self.to_string()),
            Error::Forbidden(m) => (StatusCode::FORBIDDEN, m.clone()),
            Error::Busy(m) => (StatusCode::TOO_MANY_REQUESTS, m.clone()),
            Error::Db(e) => {
                tracing::error!(error = %e, "database error");
                (StatusCode::INTERNAL_SERVER_ERROR, "Something went wrong on the server.".into())
            }
            Error::Internal(e) => {
                tracing::error!(error = %e, "internal error");
                (StatusCode::INTERNAL_SERVER_ERROR, "Something went wrong on the server.".into())
            }
        }
    }
}

impl IntoResponse for Error {
    fn into_response(self) -> Response {
        let (status, msg) = self.parts();
        let body = format!("<p class=\"notice notice-error\" role=\"alert\">{}</p>", escape(&msg));
        let mut r = (status, Html(body)).into_response();
        let h = r.headers_mut();
        h.insert("hx-retarget", HeaderValue::from_static("#flash"));
        h.insert("hx-reswap", HeaderValue::from_static("innerHTML"));
        // A refused boosted form must not leave its POST address in the
        // address bar: a reload there is a GET on a POST-only route (405).
        h.insert("hx-push-url", HeaderValue::from_static("false"));
        r
    }
}

pub fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_are_escaped_and_internals_hidden() {
        assert_eq!(escape("<b>&\"'"), "&lt;b&gt;&amp;&quot;&#39;");
        let (s, m) = Error::Internal(anyhow::anyhow!("password=hunter2")).parts();
        assert_eq!(s, StatusCode::INTERNAL_SERVER_ERROR);
        assert!(!m.contains("hunter2"));
    }
}
