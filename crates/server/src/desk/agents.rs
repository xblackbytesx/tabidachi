//! Agents people bring (AGENTS.md, "Bring your own agent"): each person
//! sets up their own (milestone 4, choice 1). The facts (where it runs,
//! whether it reaches the web, what it may see) are declared, never
//! inferred from the URL; the key is sealed and never shown again.

use sqlx::PgPool;
use tabidachi_core::private::Class;
use uuid::Uuid;

use crate::crypto::Secrets;
use crate::shares::parse_classes;
use crate::trips::ChangeError;

const MAX_AGENTS: i64 = 20;
pub const MAX_NAME: usize = 60;
pub const MAX_URL: usize = 500;
pub const MAX_MODEL: usize = 200;
pub const MAX_KEY: usize = 4000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// An OpenAI-compatible endpoint: Tabidachi runs the loop.
    OpenAi,
    /// A Hermes agent through its native runs API: it runs its own loop.
    Hermes,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::OpenAi => "openai",
            Kind::Hermes => "hermes",
        }
    }

    pub fn parse(s: &str) -> Option<Kind> {
        match s {
            "openai" => Some(Kind::OpenAi),
            "hermes" => Some(Kind::Hermes),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Kind::OpenAi => "Model endpoint (OpenAI compatible)",
            Kind::Hermes => "Hermes agent",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Agent {
    pub id: Uuid,
    pub name: String,
    pub kind: Kind,
    pub base_url: String,
    pub model: String,
    pub has_key: bool,
    pub local: bool,
    pub web: bool,
    pub classes: Vec<Class>,
    pub is_default: bool,
}

impl Agent {
    /// The facts in a line: "Local, no web, sees every private detail".
    pub fn facts(&self) -> String {
        format!(
            "{}, {}, {}",
            if self.local { "Runs locally" } else { "Runs in the cloud" },
            if self.web { "reaches the web" } else { "no web" },
            sees(&self.classes)
        )
    }

    /// The honest warning (AGENTS.md, "Privacy"), for this agent's facts.
    pub fn warning(&self) -> &'static str {
        match (self.kind, self.web || !self.local) {
            (Kind::Hermes, _) => {
                "A Hermes agent uses its own tools, which Tabidachi cannot see or check: \
                 anything it is shown could end up in a search or on a web page. \
                 What it may see below is the only control."
            }
            (Kind::OpenAi, true) => {
                "An agent that calls tools or reaches the web can leak whatever it was shown, \
                 local or not. Tabidachi refuses its own tool calls that contain a private value, \
                 but a cloud service keeps what it is sent under its own terms."
            }
            (Kind::OpenAi, false) => {
                "A local model with only Tabidachi's tools is the safest kind: every tool call is \
                 checked for private values. It can still repeat what it was shown in its answers."
            }
        }
    }
}

pub fn sees(classes: &[Class]) -> String {
    match classes.len() {
        0 => "sees no private details".into(),
        n if n == Class::ALL.len() => "sees every private detail".into(),
        _ => format!("sees {}", classes.iter().map(|c| c.label().to_lowercase()).collect::<Vec<_>>().join(", ")),
    }
}

/// The classes an agent gets when the person keeps the defaults: a local
/// model endpoint sees everything; a cloud one, and any Hermes agent (its
/// own tools reach the web unseen), nothing.
pub fn default_classes(kind: Kind, local: bool) -> Vec<Class> {
    if kind == Kind::OpenAi && local { Class::ALL.to_vec() } else { Vec::new() }
}

/// What the form sends.
#[derive(Debug, Clone)]
pub struct Draft {
    pub name: String,
    pub kind: Kind,
    pub base_url: String,
    pub model: String,
    /// None keeps the stored key; Some("") removes it.
    pub key: Option<String>,
    pub local: bool,
    pub web: bool,
    pub classes: Vec<Class>,
    pub is_default: bool,
}

/// `http(s)://host[:port][/path]`, without credentials, query or fragment;
/// the trailing slash dropped. LAN addresses are fine: local agents are the
/// point.
pub fn clean_url(raw: &str) -> Result<String, String> {
    let raw = raw.trim().trim_end_matches('/');
    if raw.chars().count() > MAX_URL {
        return Err(format!("The address is longer than {MAX_URL} characters."));
    }
    let url = reqwest::Url::parse(raw).map_err(|_| "The address is not a web address.".to_string())?;
    if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() {
        return Err("The address must start with https:// (or http:// on your own network).".into());
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err("Put the key in the key field, not in the address.".into());
    }
    if url.query().is_some() || url.fragment().is_some() {
        return Err("The address can't have a ? or # part.".into());
    }
    Ok(raw.to_string())
}

fn check(d: &Draft) -> Result<(String, String, String), ChangeError> {
    let refuse = |m: &str| ChangeError::Refused(m.to_string());
    let name = d.name.split_whitespace().collect::<Vec<_>>().join(" ");
    if name.is_empty() || name.chars().count() > MAX_NAME {
        return Err(refuse(&format!("Name the agent, in at most {MAX_NAME} characters.")));
    }
    let url = clean_url(&d.base_url).map_err(ChangeError::Refused)?;
    let model = d.model.trim().to_string();
    if model.chars().count() > MAX_MODEL {
        return Err(refuse("The model name is too long."));
    }
    if d.kind == Kind::OpenAi && model.is_empty() {
        return Err(refuse("Name the model to use (Check connection lists them)."));
    }
    if d.key.as_ref().is_some_and(|k| k.trim().chars().count() > MAX_KEY) {
        return Err(refuse("The key is too long."));
    }
    Ok((name, url, model))
}

type Row = (Uuid, String, String, String, String, bool, String, bool, Vec<String>, bool);
macro_rules! columns {
    () => {
        "id, name, kind, base_url, model, key_sealed IS NOT NULL, location, web, classes, is_default"
    };
}

fn agent(r: Row) -> Option<Agent> {
    let (id, name, kind, base_url, model, has_key, location, web, classes, is_default) = r;
    Some(Agent {
        id,
        name,
        kind: Kind::parse(&kind)?,
        base_url,
        model,
        has_key,
        local: location == "local",
        web,
        classes: parse_classes(&classes),
        is_default,
    })
}

pub async fn list(pool: &PgPool, owner: Uuid) -> Result<Vec<Agent>, sqlx::Error> {
    let rows: Vec<Row> = sqlx::query_as(concat!(
        "SELECT ",
        columns!(),
        " FROM agents WHERE owner = $1 ORDER BY is_default DESC, lower(name), id"
    ))
    .bind(owner)
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().filter_map(agent).collect())
}

pub async fn get(pool: &PgPool, owner: Uuid, id: Uuid) -> Result<Option<Agent>, sqlx::Error> {
    let row: Option<Row> = sqlx::query_as(concat!("SELECT ", columns!(), " FROM agents WHERE id = $1 AND owner = $2"))
        .bind(id)
        .bind(owner)
        .fetch_optional(pool)
        .await?;
    Ok(row.and_then(agent))
}

/// The agent to ask: the one named, else the default, else the only one.
pub async fn pick(pool: &PgPool, owner: Uuid, id: Option<Uuid>) -> Result<Option<Agent>, sqlx::Error> {
    if let Some(id) = id {
        return get(pool, owner, id).await;
    }
    Ok(list(pool, owner).await?.into_iter().next())
}

fn key_aad(id: Uuid) -> Vec<u8> {
    let mut v = id.as_bytes().to_vec();
    v.extend_from_slice(b"/agent-key");
    v
}

/// The key in the clear, for a request to the agent; None for no key (or
/// one that no longer opens).
pub async fn key(pool: &PgPool, secrets: &Secrets, owner: Uuid, id: Uuid) -> Result<Option<String>, sqlx::Error> {
    let sealed: Option<Option<Vec<u8>>> =
        sqlx::query_scalar("SELECT key_sealed FROM agents WHERE id = $1 AND owner = $2")
            .bind(id)
            .bind(owner)
            .fetch_optional(pool)
            .await?;
    Ok(sealed.flatten().and_then(|s| secrets.open(&s, &key_aad(id)).ok()))
}

/// Creates (id None) or updates an agent; returns its id. The first agent
/// becomes the default.
pub async fn save(
    pool: &PgPool,
    secrets: &Secrets,
    owner: Uuid,
    id: Option<Uuid>,
    d: &Draft,
) -> Result<Uuid, ChangeError> {
    let (name, url, model) = check(d)?;
    let classes: Vec<String> = d.classes.iter().map(|c| c.as_str().to_string()).collect();
    let location = if d.local { "local" } else { "cloud" };
    let mut tx = pool.begin().await?;
    // The Ask sheet picks agents by name, so two may not share one.
    let taken: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM agents WHERE owner = $1 AND lower(name) = lower($2) AND id IS DISTINCT FROM $3)",
    )
    .bind(owner)
    .bind(&name)
    .bind(id)
    .fetch_one(&mut *tx)
    .await?;
    if taken {
        return Err(ChangeError::Refused(format!(
            "You already have an agent called {name}; give this one another name."
        )));
    }
    let id = match id {
        Some(id) => {
            let r = sqlx::query(
                "UPDATE agents SET name = $3, kind = $4, base_url = $5, model = $6, location = $7, web = $8, \
                 classes = $9, updated_at = now() WHERE id = $1 AND owner = $2",
            )
            .bind(id)
            .bind(owner)
            .bind(&name)
            .bind(d.kind.as_str())
            .bind(&url)
            .bind(&model)
            .bind(location)
            .bind(d.web)
            .bind(&classes)
            .execute(&mut *tx)
            .await?;
            if r.rows_affected() == 0 {
                return Err(ChangeError::NotFound);
            }
            id
        }
        None => {
            let n: i64 = sqlx::query_scalar("SELECT count(*) FROM agents WHERE owner = $1")
                .bind(owner)
                .fetch_one(&mut *tx)
                .await?;
            if n >= MAX_AGENTS {
                return Err(ChangeError::Refused(format!("You have {MAX_AGENTS} agents; remove one first.")));
            }
            let id = Uuid::new_v4();
            sqlx::query(
                "INSERT INTO agents (id, owner, name, kind, base_url, model, location, web, classes, is_default) \
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)",
            )
            .bind(id)
            .bind(owner)
            .bind(&name)
            .bind(d.kind.as_str())
            .bind(&url)
            .bind(&model)
            .bind(location)
            .bind(d.web)
            .bind(&classes)
            .bind(n == 0)
            .execute(&mut *tx)
            .await?;
            id
        }
    };
    if let Some(k) = &d.key {
        let k = k.trim();
        let sealed = (!k.is_empty()).then(|| secrets.seal(k, &key_aad(id)));
        sqlx::query("UPDATE agents SET key_sealed = $2 WHERE id = $1").bind(id).bind(sealed).execute(&mut *tx).await?;
    }
    if d.is_default {
        sqlx::query("UPDATE agents SET is_default = false WHERE owner = $1 AND id <> $2 AND is_default")
            .bind(owner)
            .bind(id)
            .execute(&mut *tx)
            .await?;
        sqlx::query("UPDATE agents SET is_default = true WHERE id = $1").bind(id).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(id)
}

/// Removes an agent; its runs keep its name. Another becomes the default.
pub async fn remove(pool: &PgPool, owner: Uuid, id: Uuid) -> Result<bool, sqlx::Error> {
    let mut tx = pool.begin().await?;
    let r =
        sqlx::query("DELETE FROM agents WHERE id = $1 AND owner = $2").bind(id).bind(owner).execute(&mut *tx).await?;
    sqlx::query(
        "UPDATE agents SET is_default = true WHERE id = (SELECT id FROM agents WHERE owner = $1 ORDER BY created_at, id LIMIT 1) \
         AND NOT EXISTS (SELECT 1 FROM agents WHERE owner = $1 AND is_default)",
    )
    .bind(owner)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(r.rows_affected() == 1)
}

pub mod traveler {
    //! The traveler profile, one per person.

    use sqlx::PgPool;
    use tabidachi_core::traveler::Traveler;
    use uuid::Uuid;

    pub async fn load(pool: &PgPool, user: Uuid) -> Result<Traveler, sqlx::Error> {
        let body: Option<serde_json::Value> =
            sqlx::query_scalar("SELECT body FROM traveler_profiles WHERE user_id = $1")
                .bind(user)
                .fetch_optional(pool)
                .await?;
        Ok(body.and_then(|b| serde_json::from_value(b).ok()).unwrap_or_default())
    }

    pub async fn save(pool: &PgPool, user: Uuid, t: Traveler) -> Result<(), sqlx::Error> {
        let body = serde_json::to_value(t.cleaned()).unwrap_or_default();
        sqlx::query(
            "INSERT INTO traveler_profiles (user_id, body) VALUES ($1, $2) \
             ON CONFLICT (user_id) DO UPDATE SET body = $2, updated_at = now()",
        )
        .bind(user)
        .bind(body)
        .execute(pool)
        .await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_are_plain_bases() {
        assert_eq!(clean_url(" http://llama.lan:8080/v1/ ").unwrap(), "http://llama.lan:8080/v1");
        assert_eq!(clean_url("https://hermes.example.com/p/travel").unwrap(), "https://hermes.example.com/p/travel");
        assert!(clean_url("ftp://x").is_err());
        assert!(clean_url("https://user:pw@x.example").is_err());
        assert!(clean_url("https://x.example/v1?key=1").is_err());
        assert!(clean_url("not a url").is_err());
    }

    #[test]
    fn defaults_follow_the_contract() {
        assert_eq!(default_classes(Kind::OpenAi, true).len(), Class::ALL.len());
        assert!(default_classes(Kind::OpenAi, false).is_empty());
        assert!(default_classes(Kind::Hermes, true).is_empty(), "Hermes's own tools are unseen");
    }
}
