//! Trips (the home page), sign in and out, and invites.

use std::time::Instant;

use askama::Template;
use axum::Form;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::http::header::SET_COOKIE;
use axum::response::{IntoResponse, Redirect, Response};
use serde::Deserialize;

use super::session::{self, WebUser};
use super::{ClientAddr, Nav, html, tripview};
use crate::AppState;
use crate::auth::Role;
use crate::error::Error;
use crate::trips;
use crate::users::{self, AcceptError};

type Page = Result<Response, Error>;

#[derive(Template)]
#[template(path = "trips.html")]
struct TripsPage {
    nav: Option<Nav>,
    first_name: String,
    groups: Vec<Group>,
    any: bool,
    /// The New trip sheet is open (`?new=1`; htmx fetches the same page).
    new: bool,
}

#[derive(Deserialize)]
pub struct TripsQuery {
    new: Option<u8>,
}

struct Group {
    title: &'static str,
    cards: Vec<Card>,
}

struct Card {
    id: uuid::Uuid,
    title: String,
    accent: String,
    cover: Option<uuid::Uuid>,
    when: String,
    route: String,
    nights: String,
    status: String,
}

/// Your trips: coming up (soonest first), dates open, then past (latest
/// first), with a form to start one.
pub async fn trips(State(st): State<AppState>, user: WebUser, Query(q): Query<TripsQuery>) -> Page {
    let a = &user.account;
    let first_name =
        if a.name.is_empty() { String::new() } else { a.name.split_whitespace().next().unwrap_or("").into() };
    let today = jiff::Timestamp::now().to_zoned_datetime(a.tz.clone()).date();
    let mut soon = Vec::new();
    let mut open = Vec::new();
    let mut past = Vec::new();
    for (n, t) in trips::list(&st.pool, a.id).await?.into_iter().enumerate() {
        let nights = tripview::plural(t.nights, "night", "nights");
        let route = match t.stops.len() {
            0 => String::new(),
            1..=4 => t.stops.join(" → "),
            k => format!("{} → … → {} ({k} stops)", t.stops[0], t.stops[k - 1]),
        };
        let accent = t.accent.clone().unwrap_or_else(|| tripview::accent_at(n).to_string());
        let mut card = Card {
            id: t.id,
            title: t.title,
            accent,
            cover: t.cover,
            when: String::new(),
            route,
            nights,
            status: String::new(),
        };
        match t.start_date {
            None => {
                card.when = "Dates open".into();
                open.push(card);
            }
            Some(start) => {
                let end = start.checked_add(jiff::Span::new().days(t.nights)).unwrap_or(start);
                card.when = tripview::date_range(start, end);
                let until = today.until(start).map_or(0, |s| s.get_days());
                if end < today {
                    card.status = "Past".into();
                    past.push((start, card));
                } else {
                    card.status = match until {
                        i32::MIN..=0 => "Underway".into(),
                        1 => "Tomorrow".into(),
                        2..=60 => format!("In {until} days"),
                        _ => format!("In {} weeks", until / 7),
                    };
                    soon.push(card);
                }
            }
        }
    }
    past.sort_by_key(|p| std::cmp::Reverse(p.0));
    let any = !(soon.is_empty() && open.is_empty() && past.is_empty());
    let groups = [("Coming up", soon), ("Dates open", open), ("Past trips", past.into_iter().map(|p| p.1).collect())]
        .into_iter()
        .filter(|g| !g.1.is_empty())
        .map(|(title, cards)| Group { title, cards })
        .collect();
    html(TripsPage { nav: Some(Nav::new(a, "trips")), first_name, groups, any, new: q.new == Some(1) })
}

#[derive(Template)]
#[template(path = "login.html")]
struct LoginPage {
    nav: Option<Nav>,
    email: String,
    error: Option<&'static str>,
}

pub async fn login_page() -> Page {
    html(LoginPage { nav: None, email: String::new(), error: None })
}

#[derive(Deserialize)]
pub struct LoginForm {
    email: String,
    password: String,
}

pub async fn login(State(st): State<AppState>, ClientAddr(addr): ClientAddr, Form(f): Form<LoginForm>) -> Page {
    let again = |error, status| -> Page {
        let mut r = html(LoginPage { nav: None, email: f.email.clone(), error: Some(error) })?;
        *r.status_mut() = status;
        Ok(r)
    };
    // Checked before Argon2 runs, so a blocked guesser costs no CPU.
    if !st.logins.allowed(addr, &f.email, Instant::now()) {
        return again("Too many failed attempts. Wait five minutes and try again.", StatusCode::TOO_MANY_REQUESTS);
    }
    match users::check_login(&st.pool, &f.email, &f.password).await? {
        Some(user) => {
            st.logins.succeeded(&f.email);
            let token = users::create_session(&st.pool, user).await?;
            Ok(([(SET_COOKIE, session::session_cookie(&token, st.cookie_secure))], Redirect::to("/")).into_response())
        }
        None => {
            st.logins.failed(addr, &f.email, Instant::now());
            // Same answer for unknown email, no password set, wrong password.
            tokio::time::sleep(std::time::Duration::from_millis(400)).await;
            again("Wrong email or password.", StatusCode::UNAUTHORIZED)
        }
    }
}

pub async fn logout(State(st): State<AppState>, user: WebUser) -> Page {
    users::end_session(&st.pool, &user.token).await?;
    Ok(([(SET_COOKIE, session::cookie("", 0, st.cookie_secure))], Redirect::to("/login")).into_response())
}

#[derive(Template)]
#[template(path = "invite.html")]
struct InvitePage {
    nav: Option<Nav>,
    token: String,
    valid: bool,
    admin: bool,
    email: String,
    name: String,
    error: Option<String>,
}

pub async fn invite_page(State(st): State<AppState>, Path(token): Path<String>) -> Page {
    let role = users::invite_role(&st.pool, &token).await?;
    let mut r = html(InvitePage {
        nav: None,
        valid: role.is_some(),
        admin: role == Some(Role::Admin),
        token,
        email: String::new(),
        name: String::new(),
        error: None,
    })?;
    if role.is_none() {
        *r.status_mut() = StatusCode::NOT_FOUND;
    }
    Ok(r)
}

#[derive(Deserialize)]
pub struct InviteForm {
    email: String,
    name: String,
    password: String,
    password2: String,
}

pub async fn accept_invite(State(st): State<AppState>, Path(token): Path<String>, Form(f): Form<InviteForm>) -> Page {
    let again = |error: String, valid: bool, status: StatusCode| -> Page {
        let mut r = html(InvitePage {
            nav: None,
            token: token.clone(),
            valid,
            admin: false,
            email: f.email.clone(),
            name: f.name.clone(),
            error: Some(error),
        })?;
        *r.status_mut() = status;
        Ok(r)
    };
    if f.password != f.password2 {
        return again("The passwords do not match.".into(), true, StatusCode::BAD_REQUEST);
    }
    match users::accept_invite(&st.pool, &token, &f.email, &f.name, &f.password).await {
        Ok(id) => {
            let token = users::create_session(&st.pool, id).await?;
            Ok(([(SET_COOKIE, session::session_cookie(&token, st.cookie_secure))], Redirect::to("/")).into_response())
        }
        Err(AcceptError::Input(m)) => again(m, true, StatusCode::BAD_REQUEST),
        Err(AcceptError::Invalid) => {
            again("This invite link is used up or has expired.".into(), false, StatusCode::NOT_FOUND)
        }
        Err(AcceptError::Db(e)) => Err(e.into()),
    }
}
