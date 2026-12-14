//! Share links: read-only views of one trip for people without an
//! account. A link names the private classes it shows (none by default);
//! its token (`tbv_`) is shown once and stored as SHA-256 only. A revoked
//! or expired link is the same as an unknown one.

use jiff::Timestamp;
use jiff_sqlx::ToSqlx;
use sqlx::PgPool;
use tabidachi_core::private::Class;
use tabidachi_core::secrets::{SHARE_PREFIX, is_shaped};
use uuid::Uuid;

use crate::auth::{new_secret, secret_hash};
use crate::trips::ChangeError;

/// Links one trip may have at once.
const MAX_LINKS: i64 = 50;

pub struct Link {
    pub id: Uuid,
    pub name: String,
    pub classes: Vec<Class>,
    pub expires_at: Option<Timestamp>,
    pub last_used: Option<Timestamp>,
}

/// What a valid token opens.
#[derive(Debug, Clone)]
pub struct Resolved {
    pub trip: Uuid,
    pub owner: Uuid,
    pub classes: Vec<Class>,
}

pub fn parse_classes(raw: &[String]) -> Vec<Class> {
    Class::ALL.iter().copied().filter(|c| raw.iter().any(|r| r == c.as_str())).collect()
}

fn class_names(c: &[Class]) -> Vec<String> {
    c.iter().map(|c| c.as_str().to_string()).collect()
}

/// A new link; returns its token, shown once.
pub async fn create(
    pool: &PgPool,
    owner: Uuid,
    trip: Uuid,
    name: &str,
    classes: &[Class],
    expires_at: Option<Timestamp>,
) -> Result<String, ChangeError> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 80 {
        return Err(ChangeError::Refused("Name the link (who it is for), in at most 80 characters.".into()));
    }
    let mine: Option<Uuid> = sqlx::query_scalar("SELECT id FROM trips WHERE id = $1 AND owner = $2")
        .bind(trip)
        .bind(owner)
        .fetch_optional(pool)
        .await?;
    if mine.is_none() {
        return Err(ChangeError::NotFound);
    }
    let open: i64 = sqlx::query_scalar("SELECT count(*) FROM trip_shares WHERE trip = $1 AND revoked_at IS NULL")
        .bind(trip)
        .fetch_one(pool)
        .await?;
    if open >= MAX_LINKS {
        return Err(ChangeError::Refused(format!("A trip has at most {MAX_LINKS} links; revoke one first.")));
    }
    let token = new_secret(SHARE_PREFIX);
    sqlx::query(
        "INSERT INTO trip_shares (id, trip, name, token_hash, classes, expires_at) VALUES ($1, $2, $3, $4, $5, $6)",
    )
    .bind(Uuid::new_v4())
    .bind(trip)
    .bind(name)
    .bind(secret_hash(&token))
    .bind(class_names(classes))
    .bind(expires_at.map(|t| t.to_sqlx()))
    .execute(pool)
    .await?;
    Ok(token)
}

/// A trip's links that are not revoked, newest first (expired ones too,
/// so they can be revoked and do not vanish unexplained).
pub async fn list(pool: &PgPool, owner: Uuid, trip: Uuid) -> Result<Vec<Link>, sqlx::Error> {
    type Row = (Uuid, String, Vec<String>, Option<jiff_sqlx::Timestamp>, Option<jiff_sqlx::Timestamp>);
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT s.id, s.name, s.classes, s.expires_at, s.last_used FROM trip_shares s JOIN trips t ON t.id = s.trip \
         WHERE s.trip = $1 AND t.owner = $2 AND s.revoked_at IS NULL ORDER BY s.created_at DESC, s.id",
    )
    .bind(trip)
    .bind(owner)
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(id, name, classes, exp, used)| Link {
            id,
            name,
            classes: parse_classes(&classes),
            expires_at: exp.map(|t| t.to_jiff()),
            last_used: used.map(|t| t.to_jiff()),
        })
        .collect())
}

pub async fn revoke(pool: &PgPool, owner: Uuid, trip: Uuid, id: Uuid) -> Result<bool, sqlx::Error> {
    let r = sqlx::query(
        "UPDATE trip_shares s SET revoked_at = now() FROM trips t \
         WHERE s.id = $1 AND s.trip = $2 AND t.id = s.trip AND t.owner = $3 AND s.revoked_at IS NULL",
    )
    .bind(id)
    .bind(trip)
    .bind(owner)
    .execute(pool)
    .await?;
    Ok(r.rows_affected() == 1)
}

/// The trip a token opens, if it is live. Marks the link used (at most
/// once a minute, so a page with many pictures is one write).
pub async fn resolve(pool: &PgPool, token: &str) -> Result<Option<Resolved>, sqlx::Error> {
    if !is_shaped(token, SHARE_PREFIX) {
        return Ok(None);
    }
    let row: Option<(Uuid, Uuid, Uuid, Vec<String>)> = sqlx::query_as(
        "SELECT s.id, s.trip, t.owner, s.classes FROM trip_shares s JOIN trips t ON t.id = s.trip \
         WHERE s.token_hash = $1 AND s.revoked_at IS NULL AND (s.expires_at IS NULL OR s.expires_at > now())",
    )
    .bind(secret_hash(token))
    .fetch_optional(pool)
    .await?;
    let Some((id, trip, owner, classes)) = row else { return Ok(None) };
    sqlx::query(
        "UPDATE trip_shares SET last_used = now() \
         WHERE id = $1 AND (last_used IS NULL OR last_used < now() - interval '1 minute')",
    )
    .bind(id)
    .execute(pool)
    .await?;
    Ok(Some(Resolved { trip, owner, classes: parse_classes(&classes) }))
}
