//! Accounts, sessions and invites: the store side. The rules (email shape,
//! password length) are `tabidachi_core::account`.

use anyhow::{Context, Result, bail};
use sqlx::PgPool;
use tabidachi_core::account::{self, Theme};
use tabidachi_core::secrets::{INVITE_PREFIX, SESSION_PREFIX, is_shaped};
use uuid::Uuid;

use crate::auth::{self, Role};
use crate::clock::{self, Ts};

pub const INVITE_DAYS: i64 = 7;
pub const SESSION_DAYS: i64 = 30;

/// The CLI's first admin (and any later one made there). No password yet:
/// `set_password` follows.
pub async fn create(pool: &PgPool, email: &str, role: Role) -> Result<Uuid> {
    let email = account::normalize_email(email).map_err(anyhow::Error::msg)?;
    let id = Uuid::new_v4();
    sqlx::query("INSERT INTO users (id, email, role) VALUES ($1, $2, $3)")
        .bind(id)
        .bind(&email)
        .bind(role.as_str())
        .execute(pool)
        .await
        .context("create user (does the email already exist?)")?;
    Ok(id)
}

/// Sets (or replaces) the password. Ends every session of the account.
pub async fn set_password(pool: &PgPool, email: &str, password: &str) -> Result<()> {
    account::check_password(password).map_err(anyhow::Error::msg)?;
    let id: Option<Uuid> = sqlx::query_scalar("UPDATE users SET password_hash = $2 WHERE email = $1 RETURNING id")
        .bind(email.trim().to_lowercase())
        .bind(auth::hash_password(password))
        .fetch_optional(pool)
        .await?;
    let Some(id) = id else { bail!("no user with email {email}") };
    sqlx::query("DELETE FROM web_sessions WHERE user_id = $1").bind(id).execute(pool).await?;
    Ok(())
}

/// Checks a login; returns the user id. Unknown, disabled and password-less
/// accounts still pay one Argon2 verification.
pub async fn check_login(pool: &PgPool, email: &str, password: &str) -> Result<Option<Uuid>, sqlx::Error> {
    let row: Option<(Uuid, Option<String>)> =
        sqlx::query_as("SELECT id, password_hash FROM users WHERE email = $1 AND disabled_at IS NULL")
            .bind(email.trim().to_lowercase())
            .fetch_optional(pool)
            .await?;
    match row {
        Some((id, Some(hash))) => Ok(auth::verify_password(password, &hash).then_some(id)),
        _ => {
            let _ = auth::verify_password(password, auth::DUMMY_HASH);
            Ok(None)
        }
    }
}

/// A new session; returns its token (the cookie value).
pub async fn create_session(pool: &PgPool, user: Uuid) -> Result<String, sqlx::Error> {
    let token = auth::new_secret(SESSION_PREFIX);
    sqlx::query("INSERT INTO web_sessions (token_sha256, user_id, expires_at) VALUES ($1, $2, $3)")
        .bind(auth::secret_hash(&token))
        .bind(user)
        .bind(clock::ts(clock::days_from_now(SESSION_DAYS)))
        .execute(pool)
        .await?;
    // Opportunistic cleanup keeps the table small without a scheduler.
    sqlx::query("DELETE FROM web_sessions WHERE expires_at < now()").execute(pool).await?;
    Ok(token)
}

pub async fn end_session(pool: &PgPool, token: &str) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM web_sessions WHERE token_sha256 = $1")
        .bind(auth::secret_hash(token))
        .execute(pool)
        .await?;
    Ok(())
}

/// The signed-in account behind a session token.
#[derive(Debug, Clone)]
pub struct Account {
    pub id: Uuid,
    pub email: String,
    pub name: String,
    pub role: Role,
    pub tz: clock::Tz,
    pub theme: Theme,
    /// Trips: the agent column open (else folded to a rail).
    pub desk_open: bool,
    /// Trips: `centered` (one column of days) or `full`.
    pub trip_width: String,
}

impl Account {
    pub fn is_admin(&self) -> bool {
        self.role == Role::Admin
    }

    /// Display name, else the email.
    pub fn label(&self) -> &str {
        if self.name.is_empty() { &self.email } else { &self.name }
    }
}

pub async fn by_session(pool: &PgPool, token: &str) -> Result<Option<Account>, sqlx::Error> {
    if !is_shaped(token, SESSION_PREFIX) {
        return Ok(None);
    }
    type Row = (Uuid, String, String, String, String, String, bool, String);
    let row: Option<Row> = sqlx::query_as(
        "SELECT u.id, u.email, u.display_name, u.role, u.tz, u.theme, u.desk_open, u.trip_width
           FROM web_sessions s JOIN users u ON u.id = s.user_id
          WHERE s.token_sha256 = $1 AND s.expires_at > now() AND u.disabled_at IS NULL",
    )
    .bind(auth::secret_hash(token))
    .fetch_optional(pool)
    .await?;
    Ok(row.map(|(id, email, name, role, tz, theme, desk_open, trip_width)| Account {
        id,
        email,
        name,
        role: Role::parse(&role),
        tz: clock::zone_or_utc(&tz),
        theme: Theme::parse(&theme),
        desk_open,
        trip_width,
    }))
}

/// Creates a one-time invite; returns the plaintext token for the link.
pub async fn create_invite(pool: &PgPool, by: Uuid, role: Role, note: &str) -> Result<(String, Ts)> {
    let token = auth::new_secret(INVITE_PREFIX);
    let expires = clock::ts(clock::days_from_now(INVITE_DAYS));
    sqlx::query(
        "INSERT INTO invites (id, token_sha256, role, note, created_by, expires_at) VALUES ($1, $2, $3, $4, $5, $6)",
    )
    .bind(Uuid::new_v4())
    .bind(auth::secret_hash(&token))
    .bind(role.as_str())
    .bind(note.trim().chars().take(80).collect::<String>())
    .bind(by)
    .bind(expires)
    .execute(pool)
    .await?;
    Ok((token, expires))
}

/// The role an invite grants, when it is still usable.
pub async fn invite_role(pool: &PgPool, token: &str) -> Result<Option<Role>, sqlx::Error> {
    if !is_shaped(token, INVITE_PREFIX) {
        return Ok(None);
    }
    let role: Option<String> = sqlx::query_scalar(
        "SELECT role FROM invites WHERE token_sha256 = $1 AND used_at IS NULL AND expires_at > now()",
    )
    .bind(auth::secret_hash(token))
    .fetch_optional(pool)
    .await?;
    Ok(role.map(|r| Role::parse(&r)))
}

#[derive(Debug)]
pub enum AcceptError {
    /// Used up, expired or never existed: one answer for all three.
    Invalid,
    /// Something the person can fix, in a sentence.
    Input(String),
    Db(sqlx::Error),
}

impl From<sqlx::Error> for AcceptError {
    fn from(e: sqlx::Error) -> Self {
        AcceptError::Db(e)
    }
}

/// Redeems an invite: claims it and creates the account in one transaction,
/// so two people racing on one link cannot both get in.
pub async fn accept_invite(
    pool: &PgPool,
    token: &str,
    email: &str,
    display_name: &str,
    password: &str,
) -> Result<Uuid, AcceptError> {
    if !is_shaped(token, INVITE_PREFIX) {
        return Err(AcceptError::Invalid);
    }
    let email = account::normalize_email(email).map_err(|e| AcceptError::Input(e.into()))?;
    account::check_password(password).map_err(|e| AcceptError::Input(e.into()))?;
    let hash = auth::hash_password(password);
    let mut tx = pool.begin().await?;
    let invite: Option<(Uuid, String)> = sqlx::query_as(
        "UPDATE invites SET used_at = now()
          WHERE token_sha256 = $1 AND used_at IS NULL AND expires_at > now()
          RETURNING id, role",
    )
    .bind(auth::secret_hash(token))
    .fetch_optional(&mut *tx)
    .await?;
    let Some((invite_id, role)) = invite else { return Err(AcceptError::Invalid) };
    let taken: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM users WHERE email = $1)")
        .bind(&email)
        .fetch_one(&mut *tx)
        .await?;
    if taken {
        // Dropping the transaction rolls back, so the invite stays usable
        // with another address.
        return Err(AcceptError::Input("An account with that email already exists.".into()));
    }
    let id = Uuid::new_v4();
    sqlx::query("INSERT INTO users (id, email, display_name, role, password_hash) VALUES ($1, $2, $3, $4, $5)")
        .bind(id)
        .bind(&email)
        .bind(account::clean_name(display_name))
        .bind(&role)
        .bind(hash)
        .execute(&mut *tx)
        .await
        // A racing sign-up with the same email lost to ours: the unique
        // index refuses it and everything rolls back.
        .map_err(|_| AcceptError::Input("An account with that email already exists.".into()))?;
    sqlx::query("UPDATE invites SET used_by = $2 WHERE id = $1").bind(invite_id).bind(id).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(id)
}

/// Active admins other than `except`. Guards against locking everyone out.
pub async fn other_admins(pool: &PgPool, except: Uuid) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar("SELECT count(*) FROM users WHERE role = 'admin' AND disabled_at IS NULL AND id <> $1")
        .bind(except)
        .fetch_one(pool)
        .await
}
