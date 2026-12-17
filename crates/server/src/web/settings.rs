//! Personal settings: profile, look, password, API tokens.

use std::time::Instant;

use askama::Template;
use axum::Form;
use axum::extract::{Query, State};
use axum::response::{IntoResponse, Redirect, Response};
use serde::Deserialize;
use tabidachi_core::account::{self, Theme};

use super::session::WebUser;
use super::{ClientAddr, Nav, html};
use crate::AppState;
use crate::auth;
use crate::clock;
use crate::error::Error;
use crate::users;

type Page = Result<Response, Error>;

struct ThemeChoice {
    value: &'static str,
    label: &'static str,
    checked: bool,
}

#[derive(Template)]
#[template(path = "settings.html")]
struct SettingsPage {
    nav: Option<Nav>,
    email: String,
    name: String,
    tz: String,
    zones: Vec<String>,
    themes: Vec<ThemeChoice>,
    /// Trips: the agent column open, and the itinerary width.
    desk_open: bool,
    full_width: bool,
    notice: Option<&'static str>,
    tokens: Vec<TokenRow>,
    /// A token just made, shown this once.
    created: Option<String>,
    classes: Vec<(&'static str, &'static str)>,
    agents: Vec<super::agents::AgentRow>,
    profile: super::agents::ProfileView,
    /// Home (milestone 5): the default for new trips' routes.
    home: String,
    home_q: String,
    home_hits: Vec<crate::geo::Hit>,
    home_searched: bool,
    geo: bool,
}

struct TokenRow {
    id: uuid::Uuid,
    name: String,
    reads: String,
    state: String,
}

async fn render_page(st: &AppState, user: &WebUser, notice: Option<&'static str>, created: Option<String>) -> Page {
    render_with(st, user, notice, created, None).await
}

async fn render_with(
    st: &AppState,
    user: &WebUser,
    notice: Option<&'static str>,
    created: Option<String>,
    home_q: Option<String>,
) -> Page {
    let a = &user.account;
    let home: Option<(String, String)> =
        sqlx::query_as("SELECT p.name, p.area FROM users u JOIN places p ON p.id = u.home WHERE u.id = $1")
            .bind(a.id)
            .fetch_optional(&st.pool)
            .await?;
    let home_q = home_q.map(|q| q.trim().chars().take(200).collect::<String>()).filter(|q| !q.is_empty());
    let home_hits = match (&home_q, &st.geo) {
        (Some(q), Some(geo)) => geo.search(q, None).await.map_err(|e| Error::bad(format!("Sorry: {e}.")))?,
        _ => Vec::new(),
    };
    let when = |t: jiff::Timestamp| t.to_zoned_datetime(a.tz.clone()).strftime("%-d %b %Y, %H:%M").to_string();
    let tokens = crate::api_tokens::list(&st.pool, a.id)
        .await?
        .into_iter()
        .map(|t| TokenRow {
            id: t.id,
            name: t.name,
            reads: if t.classes.is_empty() {
                "Trips without private details".into()
            } else {
                format!(
                    "Trips with {}",
                    t.classes.iter().map(|c| c.label().to_lowercase()).collect::<Vec<_>>().join(", ")
                )
            },
            state: match t.last_used {
                Some(u) => format!("Last used {}", when(u)),
                None => format!("Made {}, not used yet", when(t.created_at)),
            },
        })
        .collect();
    html(SettingsPage {
        nav: Some(Nav::new(a, "settings")),
        email: a.email.clone(),
        name: a.name.clone(),
        tz: clock::zone_name(&a.tz).to_string(),
        zones: clock::zone_names(),
        themes: Theme::ALL
            .iter()
            .map(|t| ThemeChoice { value: t.as_str(), label: t.label(), checked: *t == a.theme })
            .collect(),
        desk_open: a.desk_open,
        full_width: a.trip_width == "full",
        notice,
        tokens,
        created,
        classes: super::tripview::classes(),
        agents: super::agents::rows(&crate::desk::agents::list(&st.pool, a.id).await?),
        profile: super::agents::profile_view(&crate::desk::agents::traveler::load(&st.pool, a.id).await?),
        home: home.map(|(n, a)| if a.is_empty() { n } else { format!("{n}, {a}") }).unwrap_or_default(),
        home_searched: home_q.is_some(),
        home_q: home_q.unwrap_or_default(),
        home_hits,
        geo: st.geo.is_some(),
    })
}

/// Home: a chosen search result, or `clear`.
pub async fn save_home(
    State(st): State<AppState>,
    user: WebUser,
    Form(f): Form<std::collections::HashMap<String, String>>,
) -> Page {
    let home = if f.contains_key("clear") {
        None
    } else {
        let get = |k: &str| f.get(k).map(String::as_str).unwrap_or("").trim().to_string();
        let lat: f64 = get("lat").parse().map_err(|_| Error::bad("That place is not usable; search again."))?;
        let lon: f64 = get("lon").parse().map_err(|_| Error::bad("That place is not usable; search again."))?;
        let name = get("name");
        if name.is_empty() || !(-90.0..=90.0).contains(&lat) || !(-180.0..=180.0).contains(&lon) {
            return Err(Error::bad("That place is not usable; search again."));
        }
        let osm_id: i64 = get("osm_id").parse().unwrap_or(0);
        Some(
            crate::desk::run::remember_place(
                &st.pool,
                user.account.id,
                &name,
                &get("area"),
                &get("country"),
                lat,
                lon,
                &get("osm_type"),
                osm_id,
                &get("wikidata"),
            )
            .await?,
        )
    };
    sqlx::query("UPDATE users SET home = $2 WHERE id = $1").bind(user.account.id).bind(home).execute(&st.pool).await?;
    Ok(Redirect::to("/settings?saved=home#home-title").into_response())
}

/// New token: `name` and a `class_<name>` field per class it may read.
/// The page answers directly (not a redirect): the token shows once.
pub async fn create_token(
    State(st): State<AppState>,
    user: WebUser,
    Form(f): Form<std::collections::HashMap<String, String>>,
) -> Page {
    let raw: Vec<String> = f.keys().filter_map(|k| k.strip_prefix("class_")).map(str::to_string).collect();
    let classes = crate::shares::parse_classes(&raw);
    let name = f.get("name").map(String::as_str).unwrap_or("");
    let token = crate::api_tokens::create(&st.pool, user.account.id, name, &classes).await.map_err(|e| match e {
        crate::trips::ChangeError::Refused(m) => Error::BadRequest(m),
        crate::trips::ChangeError::Db(e) => Error::Db(e),
        _ => Error::NotFound,
    })?;
    let mut r = render_page(&st, &user, None, Some(token)).await?;
    // Shown in place (the token appears once), but the address bar says
    // /settings: a reload must not land on this POST-only route.
    r.headers_mut().insert("hx-push-url", axum::http::HeaderValue::from_static("/settings"));
    Ok(r)
}

pub async fn revoke_token(
    State(st): State<AppState>,
    user: WebUser,
    headers: axum::http::HeaderMap,
    axum::extract::Path(id): axum::extract::Path<uuid::Uuid>,
) -> Page {
    if !crate::api_tokens::revoke(&st.pool, user.account.id, id).await? {
        return Err(Error::NotFound);
    }
    Ok(super::go(&headers, "/settings?saved=token#tokens-title"))
}

#[derive(Deserialize)]
pub struct Notice {
    saved: Option<String>,
    home_q: Option<String>,
}

pub async fn page(State(st): State<AppState>, user: WebUser, Query(q): Query<Notice>) -> Page {
    let notice = match q.saved.as_deref() {
        Some("profile") => Some("Profile saved."),
        Some("theme") => Some("Look saved."),
        Some("password") => Some("Password changed. Other browsers were signed out."),
        Some("token") => Some("Token revoked. It stops working at once."),
        Some("agent") => Some("Agent saved."),
        Some("agent-removed") => Some("Agent removed."),
        Some("traveler") => Some("Saved. Your agents read it with every ask."),
        Some("home") => Some("Home saved. New trips start and end there."),
        _ => None,
    };
    render_with(&st, &user, notice, None, q.home_q).await
}

#[derive(Deserialize)]
pub struct ProfileForm {
    name: String,
    tz: String,
}

pub async fn save_profile(State(st): State<AppState>, user: WebUser, Form(f): Form<ProfileForm>) -> Page {
    if clock::zone(&f.tz).is_none() {
        return Err(Error::bad("Pick a time zone from the list."));
    }
    sqlx::query("UPDATE users SET display_name = $2, tz = $3 WHERE id = $1")
        .bind(user.account.id)
        .bind(account::clean_name(&f.name))
        .bind(&f.tz)
        .execute(&st.pool)
        .await?;
    Ok(Redirect::to("/settings?saved=profile").into_response())
}

#[derive(Deserialize)]
pub struct ThemeForm {
    theme: String,
}

pub async fn save_theme(State(st): State<AppState>, user: WebUser, Form(f): Form<ThemeForm>) -> Page {
    let theme = Theme::parse(&f.theme);
    if theme.as_str() != f.theme {
        return Err(Error::bad("Pick one of the looks."));
    }
    sqlx::query("UPDATE users SET theme = $2 WHERE id = $1")
        .bind(user.account.id)
        .bind(theme.as_str())
        .execute(&st.pool)
        .await?;
    Ok(Redirect::to("/settings?saved=theme").into_response())
}

#[derive(Deserialize)]
pub struct LayoutForm {
    desk: String,
    width: String,
}

/// Trips: the agent column open or folded, centered or full.
pub async fn save_layout(State(st): State<AppState>, user: WebUser, Form(f): Form<LayoutForm>) -> Page {
    let width = match f.width.as_str() {
        "centered" | "full" => f.width.as_str(),
        _ => return Err(Error::bad("Pick centered or full width.")),
    };
    sqlx::query("UPDATE users SET desk_open = $2, trip_width = $3 WHERE id = $1")
        .bind(user.account.id)
        .bind(f.desk == "open")
        .bind(width)
        .execute(&st.pool)
        .await?;
    Ok(Redirect::to("/settings?saved=theme").into_response())
}

#[derive(Deserialize)]
pub struct PasswordForm {
    current: String,
    password: String,
    password2: String,
}

/// Needs the current password: a borrowed, unlocked browser must not be
/// enough to take the account over. Ends every other session.
pub async fn change_password(
    State(st): State<AppState>,
    ClientAddr(addr): ClientAddr,
    user: WebUser,
    Form(f): Form<PasswordForm>,
) -> Page {
    let a = &user.account;
    if !st.logins.allowed(addr, &a.email, Instant::now()) {
        return Err(Error::Busy("Too many failed attempts. Wait five minutes and try again.".into()));
    }
    if users::check_login(&st.pool, &a.email, &f.current).await?.is_none() {
        st.logins.failed(addr, &a.email, Instant::now());
        tokio::time::sleep(std::time::Duration::from_millis(400)).await;
        return Err(Error::bad("The current password is wrong."));
    }
    if f.password != f.password2 {
        return Err(Error::bad("The new passwords do not match."));
    }
    account::check_password(&f.password).map_err(Error::bad)?;
    sqlx::query("UPDATE users SET password_hash = $2 WHERE id = $1")
        .bind(a.id)
        .bind(auth::hash_password(&f.password))
        .execute(&st.pool)
        .await?;
    sqlx::query("DELETE FROM web_sessions WHERE user_id = $1 AND token_sha256 <> $2")
        .bind(a.id)
        .bind(auth::secret_hash(&user.token))
        .execute(&st.pool)
        .await?;
    Ok(Redirect::to("/settings?saved=password").into_response())
}
