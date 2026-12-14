//! Admin: people and invites.

use askama::Template;
use axum::Form;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Redirect, Response};
use serde::Deserialize;
use uuid::Uuid;

use super::session::AdminUser;
use super::{Nav, html};
use crate::AppState;
use crate::auth::Role;
use crate::clock::{self, Ts};
use crate::error::Error;
use crate::users;

type Page = Result<Response, Error>;

#[derive(sqlx::FromRow)]
struct UserDb {
    id: Uuid,
    email: String,
    display_name: String,
    role: String,
    created_at: Ts,
    disabled_at: Option<Ts>,
}

struct PersonRow {
    id: Uuid,
    email: String,
    name: String,
    initial: String,
    admin: bool,
    since: String,
    disabled: bool,
    me: bool,
}

struct InviteRow {
    id: Uuid,
    admin: bool,
    note: String,
    expires: String,
}

#[derive(Template)]
#[template(path = "admin_people.html")]
struct PeoplePage {
    nav: Option<Nav>,
    people: Vec<PersonRow>,
    invites: Vec<InviteRow>,
}

pub async fn people(State(st): State<AppState>, AdminUser(me): AdminUser) -> Page {
    let me = me.account;
    let rows: Vec<UserDb> =
        sqlx::query_as("SELECT id, email, display_name, role, created_at, disabled_at FROM users ORDER BY created_at")
            .fetch_all(&st.pool)
            .await?;
    let people = rows
        .into_iter()
        .map(|r| {
            let name = if r.display_name.is_empty() { r.email.clone() } else { r.display_name };
            PersonRow {
                id: r.id,
                me: r.id == me.id,
                initial: tabidachi_core::account::initial(&name),
                name,
                email: r.email,
                admin: r.role == "admin",
                since: clock::day(r.created_at.to_jiff(), &me.tz),
                disabled: r.disabled_at.is_some(),
            }
        })
        .collect();
    let inv: Vec<(Uuid, String, String, Ts)> = sqlx::query_as(
        "SELECT id, role, note, expires_at FROM invites
          WHERE used_at IS NULL AND expires_at > now() ORDER BY created_at DESC",
    )
    .fetch_all(&st.pool)
    .await?;
    let invites = inv
        .into_iter()
        .map(|(id, role, note, expires)| InviteRow {
            id,
            admin: role == "admin",
            note,
            expires: clock::day(expires.to_jiff(), &me.tz),
        })
        .collect();
    html(PeoplePage { nav: Some(Nav::new(&me, "people")), people, invites })
}

#[derive(Template)]
#[template(path = "invite_created.html")]
struct InviteCreated {
    link: String,
    expires: String,
    admin: bool,
}

#[derive(Deserialize)]
pub struct InviteForm {
    role: String,
    note: String,
}

/// Answers with the link, swapped into the invite panel: it is shown once.
pub async fn create_invite(
    State(st): State<AppState>,
    AdminUser(me): AdminUser,
    headers: HeaderMap,
    Form(f): Form<InviteForm>,
) -> Page {
    let role = Role::parse(&f.role);
    let (token, expires) = users::create_invite(&st.pool, me.account.id, role, &f.note).await?;
    html(InviteCreated {
        link: format!("{}/invite/{token}", st.public_base(&headers)),
        expires: clock::day(expires.to_jiff(), &me.account.tz),
        admin: role == Role::Admin,
    })
}

pub async fn delete_invite(State(st): State<AppState>, _a: AdminUser, Path(id): Path<Uuid>) -> Page {
    sqlx::query("DELETE FROM invites WHERE id = $1 AND used_at IS NULL").bind(id).execute(&st.pool).await?;
    Ok(Redirect::to("/admin/people").into_response())
}

#[derive(Deserialize)]
pub struct RoleForm {
    role: String,
}

pub async fn set_role(
    State(st): State<AppState>,
    AdminUser(me): AdminUser,
    Path(id): Path<Uuid>,
    Form(f): Form<RoleForm>,
) -> Page {
    let role = Role::parse(&f.role);
    if role == Role::User && id == me.account.id && users::other_admins(&st.pool, id).await? == 0 {
        return Err(Error::bad("You are the only admin. Make someone else admin first."));
    }
    sqlx::query("UPDATE users SET role = $2 WHERE id = $1").bind(id).bind(role.as_str()).execute(&st.pool).await?;
    Ok(Redirect::to("/admin/people").into_response())
}

/// Disabling ends the person's sessions at once. Enabling lets them sign in
/// again.
pub async fn disable(State(st): State<AppState>, AdminUser(me): AdminUser, Path(id): Path<Uuid>) -> Page {
    if id == me.account.id {
        return Err(Error::bad("You cannot disable yourself."));
    }
    sqlx::query("UPDATE users SET disabled_at = now() WHERE id = $1 AND disabled_at IS NULL")
        .bind(id)
        .execute(&st.pool)
        .await?;
    sqlx::query("DELETE FROM web_sessions WHERE user_id = $1").bind(id).execute(&st.pool).await?;
    Ok(Redirect::to("/admin/people").into_response())
}

pub async fn enable(State(st): State<AppState>, _a: AdminUser, Path(id): Path<Uuid>) -> Page {
    sqlx::query("UPDATE users SET disabled_at = NULL WHERE id = $1").bind(id).execute(&st.pool).await?;
    Ok(Redirect::to("/admin/people").into_response())
}
