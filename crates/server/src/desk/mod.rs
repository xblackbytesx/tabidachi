//! The agent desk (AGENTS.md, milestone 4): agents people bring, the
//! clients that talk to them, and the runs that turn an ask into
//! proposals.

pub mod agents;
pub mod hermes;
pub mod ideas;
pub mod openai;
pub mod run;
pub mod sse;
pub mod tools;

use std::time::Duration;

use serde_json::Value;

pub const USER_AGENT: &str = concat!("Tabidachi/", env!("CARGO_PKG_VERSION"), " (self-hosted trip planner)");

/// JSON bodies without reqwest's `json` feature.
pub trait JsonBody {
    fn json_body(self, v: &Value) -> Self;
}

impl JsonBody for reqwest::RequestBuilder {
    fn json_body(self, v: &Value) -> Self {
        self.header(reqwest::header::CONTENT_TYPE, "application/json").body(v.to_string())
    }
}

/// The client for agents: no redirects (an address that redirects is
/// refused with a sentence), a connect timeout, no total timeout (answers
/// stream; the waits are per byte, see `openai::Waits`).
pub fn client() -> anyhow::Result<reqwest::Client> {
    #[allow(deprecated)] // ring, not aws-lc: see geo.rs.
    let _ = rustls::crypto::ring::default_provider().install_default();
    Ok(reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(10))
        .build()?)
}

/// Where the lookup tools get their answers; None turns a tool off.
#[derive(Debug, Clone, Default)]
pub struct Sources {
    /// `TABIDACHI_OVERPASS_URL`: `places_near`.
    pub overpass: Option<String>,
    /// `TABIDACHI_WIKIVOYAGE_URL`: `guide`.
    pub wikivoyage: Option<String>,
    /// `TABIDACHI_SEARXNG_URL`: `search`.
    pub searxng: Option<String>,
}

pub struct Desk {
    pub client: reqwest::Client,
    pub sources: Sources,
    pub waits: openai::Waits,
    /// Asks in progress, by run: dropping one cancels its request.
    pub running: std::sync::Mutex<std::collections::HashMap<uuid::Uuid, run::Running>>,
    /// Tool answers, a day per argument.
    pub cache: tools::Cache,
}

impl Desk {
    pub fn new(sources: Sources) -> anyhow::Result<Desk> {
        Ok(Desk {
            client: client()?,
            sources,
            waits: openai::Waits::default(),
            running: Default::default(),
            cache: Default::default(),
        })
    }
}

/// "Check connection": what the endpoint says about itself. Changes no
/// fact about the agent.
pub enum Checked {
    Models(Vec<String>),
    Hermes(String),
}

pub async fn check(
    client: &reqwest::Client,
    kind: agents::Kind,
    base: &str,
    key: Option<&str>,
) -> Result<Checked, String> {
    match kind {
        agents::Kind::OpenAi => openai::models(client, base, key).await.map(Checked::Models),
        agents::Kind::Hermes => hermes::check(client, &hermes::Endpoint { base, key }).await.map(Checked::Hermes),
    }
}
