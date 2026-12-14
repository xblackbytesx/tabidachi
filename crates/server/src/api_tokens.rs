//! Bearer tokens for the read-only API (`tbt_`): named, scoped to the
//! private classes they may read (none by default), shown once, stored as
//! SHA-256 only.

use jiff::Timestamp;
use sqlx::PgPool;
use tabidachi_core::private::Class;
use tabidachi_core::secrets::{API_PREFIX, is_shaped};
use uuid::Uuid;

use crate::auth::{new_secret, secret_hash};
use crate::shares::parse_classes;
use crate::trips::ChangeError;

/// Tokens one person may have at once.
const MAX_TOKENS: i64 = 20;

pub struct Token {
    pub id: Uuid,
    pub name: String,
    pub classes: Vec<Class>,
    pub last_used: Option<Timestamp>,
    pub created_at: Timestamp,
}

/// Whose a valid token is and what it may read.
#[derive(Debug, Clone)]
pub struct Bearer {
    pub owner: Uuid,
    pub classes: Vec<Class>,
}

pub async fn create(pool: &PgPool, owner: Uuid, name: &str, classes: &[Class]) -> Result<String, ChangeError> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 80 {
        return Err(ChangeError::Refused("Name the token (what uses it), in at most 80 characters.".into()));
    }
    let open: i64 = sqlx::query_scalar("SELECT count(*) FROM api_tokens WHERE owner = $1 AND revoked_at IS NULL")
        .bind(owner)
        .fetch_one(pool)
        .await?;
    if open >= MAX_TOKENS {
        return Err(ChangeError::Refused(format!("You have {MAX_TOKENS} tokens; revoke one first.")));
    }
    let token = new_secret(API_PREFIX);
    let names: Vec<String> = classes.iter().map(|c| c.as_str().to_string()).collect();
    sqlx::query("INSERT INTO api_tokens (id, owner, name, token_hash, classes) VALUES ($1, $2, $3, $4, $5)")
        .bind(Uuid::new_v4())
        .bind(owner)
        .bind(name)
        .bind(secret_hash(&token))
        .bind(names)
        .execute(pool)
        .await?;
    Ok(token)
}

pub async fn list(pool: &PgPool, owner: Uuid) -> Result<Vec<Token>, sqlx::Error> {
    type Row = (Uuid, String, Vec<String>, Option<jiff_sqlx::Timestamp>, jiff_sqlx::Timestamp);
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT id, name, classes, last_used, created_at FROM api_tokens \
         WHERE owner = $1 AND revoked_at IS NULL ORDER BY created_at DESC, id",
    )
    .bind(owner)
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(id, name, classes, used, created)| Token {
            id,
            name,
            classes: parse_classes(&classes),
            last_used: used.map(|t| t.to_jiff()),
            created_at: created.to_jiff(),
        })
        .collect())
}

pub async fn revoke(pool: &PgPool, owner: Uuid, id: Uuid) -> Result<bool, sqlx::Error> {
    let r = sqlx::query("UPDATE api_tokens SET revoked_at = now() WHERE id = $1 AND owner = $2 AND revoked_at IS NULL")
        .bind(id)
        .bind(owner)
        .execute(pool)
        .await?;
    Ok(r.rows_affected() == 1)
}

/// The account behind a token, if the token is live and the account is
/// not disabled. Marks it used at most once a minute.
pub async fn resolve(pool: &PgPool, token: &str) -> Result<Option<Bearer>, sqlx::Error> {
    if !is_shaped(token, API_PREFIX) {
        return Ok(None);
    }
    let row: Option<(Uuid, Uuid, Vec<String>)> = sqlx::query_as(
        "SELECT k.id, k.owner, k.classes FROM api_tokens k JOIN users u ON u.id = k.owner \
         WHERE k.token_hash = $1 AND k.revoked_at IS NULL AND u.disabled_at IS NULL",
    )
    .bind(secret_hash(token))
    .fetch_optional(pool)
    .await?;
    let Some((id, owner, classes)) = row else { return Ok(None) };
    sqlx::query(
        "UPDATE api_tokens SET last_used = now() \
         WHERE id = $1 AND (last_used IS NULL OR last_used < now() - interval '1 minute')",
    )
    .bind(id)
    .execute(pool)
    .await?;
    Ok(Some(Bearer { owner, classes: parse_classes(&classes) }))
}
