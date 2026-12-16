//! A Hermes agent (Nous Research's Hermes Agent) through its native API, as
//! SlopBuddy uses it: a session per ask (`POST /api/sessions`), a run in it
//! (`POST /v1/runs` with an `Idempotency-Key`), its events over SSE
//! (`GET /v1/runs/{id}/events`), and `POST /v1/runs/{id}/stop`. Hermes runs
//! its own loop with its own tools; Tabidachi only reads the answer.

use std::time::Duration;

use serde_json::{Value, json};

use super::openai::{Waits, send_error, status_text};
use super::{JsonBody, sse};

/// What Tabidachi needs a Hermes to offer.
pub const REQUIRED: [&str; 4] = ["run_submission", "run_events_sse", "run_stop", "session_resources"];

pub struct Endpoint<'a> {
    pub base: &'a str,
    pub key: Option<&'a str>,
}

fn auth(rb: reqwest::RequestBuilder, key: Option<&str>) -> reqwest::RequestBuilder {
    match key {
        Some(k) if !k.is_empty() => rb.bearer_auth(k),
        _ => rb,
    }
}

async fn call(rb: reqwest::RequestBuilder, key: Option<&str>) -> Result<Value, String> {
    let r = auth(rb, key).timeout(Duration::from_secs(30)).send().await.map_err(|e| send_error(&e))?;
    let status = r.status();
    let body = r.text().await.map_err(|e| send_error(&e))?;
    if !status.is_success() {
        return Err(status_text(status, &body));
    }
    serde_json::from_str(&body).map_err(|_| "Hermes's answer is not JSON.".to_string())
}

/// Checks `/v1/capabilities`: refused without auth or a needed feature.
/// Returns a line for the form ("Hermes, model ...").
pub async fn check(client: &reqwest::Client, ep: &Endpoint<'_>) -> Result<String, String> {
    let v = call(client.get(format!("{}/v1/capabilities", ep.base)), ep.key).await?;
    if v.pointer("/auth/required").and_then(Value::as_bool) != Some(true) {
        return Err("This Hermes does not require a key (API_SERVER_KEY); anyone who reaches it could use it. \
                    Set a key in Hermes first."
            .into());
    }
    let missing: Vec<&str> = REQUIRED
        .into_iter()
        .filter(|f| v.pointer(&format!("/features/{f}")).and_then(Value::as_bool) != Some(true))
        .collect();
    if !missing.is_empty() {
        return Err(format!("This Hermes lacks {}; update Hermes.", missing.join(", ")));
    }
    let model = v.get("model").and_then(Value::as_str).unwrap_or("its default model");
    Ok(format!("Hermes is ready, using {model}."))
}

/// A new session titled after the ask; returns its id.
pub async fn session(client: &reqwest::Client, ep: &Endpoint<'_>, title: &str) -> Result<String, String> {
    let t: String = format!("Tabidachi: {title}").chars().take(80).collect();
    let v = call(client.post(format!("{}/api/sessions", ep.base)).json_body(&json!({"title": t})), ep.key).await?;
    v.pointer("/session/id").and_then(Value::as_str).map(str::to_string).ok_or("Hermes made no session.".into())
}

/// How a refused start begins when Hermes runs as many runs as it allows
/// (`gateway.api_server.max_concurrent_runs`, 429): the panel then lists
/// the asks Hermes still runs for Tabidachi.
pub const FULL: &str = "Hermes is running as many asks as it takes at once";

/// Starts a run; returns its id.
pub async fn start(client: &reqwest::Client, ep: &Endpoint<'_>, session: &str, input: &str) -> Result<String, String> {
    let rb = client
        .post(format!("{}/v1/runs", ep.base))
        .header("Idempotency-Key", uuid::Uuid::new_v4().to_string())
        .json_body(&json!({"input": input, "session_id": session}));
    let r = auth(rb, ep.key).timeout(Duration::from_secs(30)).send().await.map_err(|e| send_error(&e))?;
    let status = r.status();
    let body = r.text().await.map_err(|e| send_error(&e))?;
    if status.as_u16() == 429 {
        let why = status_text(status, &body);
        let why = why.split_once(": ").map(|(_, d)| d.trim_end_matches('.')).unwrap_or("");
        return Err(if why.is_empty() { format!("{FULL}.") } else { format!("{FULL} ({why}).") });
    }
    if !status.is_success() {
        return Err(status_text(status, &body));
    }
    let v: Value = serde_json::from_str(&body).map_err(|_| "Hermes's answer is not JSON.".to_string())?;
    v.get("run_id").and_then(Value::as_str).map(str::to_string).ok_or("Hermes started no run.".into())
}

/// Asks Hermes to stop a run (a hard interrupt; Hermes has no force).
pub async fn stop(client: &reqwest::Client, ep: &Endpoint<'_>, run: &str) {
    let r = call(client.post(format!("{}/v1/runs/{run}/stop", ep.base)).json_body(&json!({})), ep.key).await;
    if let Err(e) = r {
        tracing::info!(error = %e, "hermes stop");
    }
}

/// A run as Hermes sees it (`GET /v1/runs/{id}`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State {
    /// `queued`, `running`, `waiting_for_approval`, `stopping`.
    Active(String),
    Completed(String),
    Failed(String),
    /// `cancelled` or `interrupted`.
    Stopped,
    /// Hermes no longer knows the run (it restarted, or swept it).
    Gone,
}

impl State {
    /// The word stored on the ask (`agent_runs.remote_status`).
    pub fn word(&self) -> &str {
        match self {
            State::Active(s) => s,
            State::Completed(_) => "completed",
            State::Failed(_) => "failed",
            State::Stopped => "cancelled",
            State::Gone => "gone",
        }
    }
}

/// Statuses after which Hermes holds nothing for the run.
pub fn ended(word: &str) -> bool {
    matches!(word, "completed" | "failed" | "cancelled" | "interrupted" | "gone")
}

/// Hermes's words for a run still going, for the panel.
pub fn says(word: &str) -> &'static str {
    match word {
        "queued" => "Hermes has it queued.",
        "waiting_for_approval" => "Hermes is waiting for an approval.",
        "stopping" => "Hermes is stopping it.",
        "" => "",
        _ => "Hermes says it is running.",
    }
}

pub const GONE: &str = "Hermes no longer knows this run; it may have restarted. Ask again.";

pub async fn status(client: &reqwest::Client, ep: &Endpoint<'_>, run: &str) -> Result<State, String> {
    let r = auth(client.get(format!("{}/v1/runs/{run}", ep.base)), ep.key)
        .timeout(Duration::from_secs(20))
        .send()
        .await
        .map_err(|e| send_error(&e))?;
    let code = r.status();
    let body = r.text().await.map_err(|e| send_error(&e))?;
    if code.as_u16() == 404 {
        return Ok(State::Gone);
    }
    if !code.is_success() {
        return Err(status_text(code, &body));
    }
    let v: Value = serde_json::from_str(&body).map_err(|_| "Hermes's answer is not JSON.".to_string())?;
    let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    Ok(match s("status").as_str() {
        "completed" => State::Completed(s("output")),
        "failed" => State::Failed(s("error")),
        "cancelled" | "interrupted" => State::Stopped,
        "" => State::Active("running".into()),
        other => State::Active(other.to_string()),
    })
}

/// What a run shows on the way.
pub enum Step<'a> {
    Text(&'a str),
    Tool(&'a str),
    /// Hermes wants to run a command; Tabidachi declines (approvals belong
    /// in Hermes's own apps) and says so.
    Declined(&'a str),
    /// Any other named event: Hermes moves.
    Event(&'a str),
    /// What Hermes said when asked about the run.
    Status(&'a State),
}

fn failed(m: &str) -> String {
    let m: String = m.chars().take(300).collect();
    if m.is_empty() { "Hermes's run failed.".into() } else { format!("Hermes's run failed: {m}") }
}

/// How a run ended, read from Hermes's status.
fn end(state: State, text: String) -> Result<String, String> {
    match state {
        State::Active(_) => unreachable!("only ended states end a run"),
        State::Completed(out) => {
            if out.trim().is_empty() && text.is_empty() {
                Err("Hermes ended the run without an answer.".into())
            } else {
                Ok(if out.trim().is_empty() { text } else { out })
            }
        }
        State::Failed(m) => Err(failed(&m)),
        State::Stopped => Err("Hermes stopped the run.".into()),
        State::Gone => Err(GONE.into()),
    }
}

/// Why a connection to the events ended without the run's end.
enum Broke {
    /// Asking Hermes about the run decides what comes next.
    Ask,
    /// The run ended, as its events said.
    Ended(Result<String, String>),
}

/// Follows a run to its end; returns the whole answer.
///
/// There is no deadline: a run may take as long as Hermes needs. What ends
/// the wait is Hermes itself. While no event comes (keepalives prove only
/// that Hermes is reachable), Tabidachi asks Hermes about the run every
/// `waits.status_every`; when Hermes says it ended, or no longer knows it,
/// the follow ends with that. A dropped stream is picked up again from the
/// last event seen (Hermes replays from `Last-Event-ID`) while Hermes says
/// the run goes on.
pub async fn follow(
    client: &reqwest::Client,
    ep: &Endpoint<'_>,
    run: &str,
    waits: Waits,
    on: &mut (dyn FnMut(Step) + Send),
) -> Result<String, String> {
    let mut seq: u64 = 0;
    let mut text = String::new();
    let mut quiet = tokio::time::Instant::now();
    loop {
        match connection(client, ep, run, waits, &mut seq, &mut text, &mut quiet, on).await {
            Broke::Ended(r) => return r,
            Broke::Ask => {}
        }
        let state = status(client, ep, run).await?;
        on(Step::Status(&state));
        if let State::Active(_) = state {
            tokio::time::sleep(waits.reconnect).await;
            quiet = tokio::time::Instant::now();
            continue;
        }
        return end(state, text);
    }
}

#[allow(clippy::too_many_arguments)]
async fn connection(
    client: &reqwest::Client,
    ep: &Endpoint<'_>,
    run: &str,
    waits: Waits,
    seq: &mut u64,
    text: &mut String,
    quiet: &mut tokio::time::Instant,
    on: &mut (dyn FnMut(Step) + Send),
) -> Broke {
    let mut rb =
        auth(client.get(format!("{}/v1/runs/{run}/events", ep.base)), ep.key).header("Accept", "text/event-stream");
    if *seq > 0 {
        rb = rb.header("Last-Event-ID", seq.to_string());
    }
    let Ok(Ok(mut resp)) = tokio::time::timeout(waits.first_byte, rb.send()).await else { return Broke::Ask };
    if !resp.status().is_success() {
        return Broke::Ask;
    }
    let mut parser = sse::Parser::default();
    loop {
        // Hermes sends a keepalive every 10 s; a connection silent for
        // longer is asked about.
        let wait = waits.between.max(Duration::from_secs(30)).min(waits.status_every);
        let chunk = match tokio::time::timeout(wait, resp.chunk()).await {
            Ok(Ok(c)) => c,
            _ => return Broke::Ask,
        };
        let events = match chunk {
            Some(c) => match parser.push(&c) {
                Ok(e) => e,
                Err(e) => return Broke::Ended(Err(e)),
            },
            None => {
                let rest = parser.finish();
                if rest.is_empty() {
                    return Broke::Ask;
                }
                rest
            }
        };
        if events.is_empty() && quiet.elapsed() >= waits.status_every {
            // Keepalives only: ask Hermes how the run is.
            *quiet = tokio::time::Instant::now();
            if let Ok(state) = status(client, ep, run).await {
                on(Step::Status(&state));
                if !matches!(state, State::Active(_)) {
                    return Broke::Ended(end(state, std::mem::take(text)));
                }
            }
        }
        for e in events {
            let Ok(v) = serde_json::from_str::<Value>(&e.data) else { continue };
            if let Some(n) =
                v.get("seq").and_then(Value::as_u64).or_else(|| e.id.as_deref().and_then(|i| i.parse().ok()))
            {
                if n <= *seq {
                    continue;
                }
                *seq = n;
            }
            *quiet = tokio::time::Instant::now();
            let name = v.get("event").and_then(Value::as_str).or(e.event.as_deref()).unwrap_or("");
            let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("");
            match name {
                "message.delta" => {
                    let d = s("delta");
                    text.push_str(d);
                    on(Step::Text(d));
                }
                "tool.started" => {
                    let t = if s("tool").is_empty() { s("tool_name") } else { s("tool") };
                    on(Step::Tool(if t.is_empty() { "a tool" } else { t }));
                }
                "approval.request" => {
                    let body = json!({"choice": "deny", "request_id": v.get("request_id")});
                    let _ =
                        call(client.post(format!("{}/v1/runs/{run}/approval", ep.base)).json_body(&body), ep.key).await;
                    on(Step::Declined(if s("description").is_empty() { s("command") } else { s("description") }));
                }
                "run.completed" => {
                    let out = s("output");
                    on(Step::Status(&State::Completed(String::new())));
                    let t = std::mem::take(text);
                    return Broke::Ended(Ok(if out.trim().is_empty() { t } else { out.to_string() }));
                }
                "run.failed" => {
                    on(Step::Status(&State::Failed(String::new())));
                    return Broke::Ended(Err(failed(s("error"))));
                }
                "run.cancelled" | "run.interrupted" => {
                    on(Step::Status(&State::Stopped));
                    return Broke::Ended(Err("Hermes stopped the run.".into()));
                }
                "" => {}
                other => on(Step::Event(other)),
            }
        }
    }
}
