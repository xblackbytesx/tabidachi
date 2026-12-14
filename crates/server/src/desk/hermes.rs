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

/// Starts a run; returns its id.
pub async fn start(client: &reqwest::Client, ep: &Endpoint<'_>, session: &str, input: &str) -> Result<String, String> {
    let rb = client
        .post(format!("{}/v1/runs", ep.base))
        .header("Idempotency-Key", uuid::Uuid::new_v4().to_string())
        .json_body(&json!({"input": input, "session_id": session}));
    let v = call(rb, ep.key).await?;
    v.get("run_id").and_then(Value::as_str).map(str::to_string).ok_or("Hermes started no run.".into())
}

pub async fn stop(client: &reqwest::Client, ep: &Endpoint<'_>, run: &str) {
    let r = call(client.post(format!("{}/v1/runs/{run}/stop", ep.base)).json_body(&json!({})), ep.key).await;
    if let Err(e) = r {
        tracing::info!(error = %e, "hermes stop");
    }
}

/// What a run shows on the way.
pub enum Step<'a> {
    Text(&'a str),
    Tool(&'a str),
    /// Hermes wants to run a command; Tabidachi declines (approvals belong
    /// in Hermes's own apps) and says so.
    Declined(&'a str),
}

/// Follows a run to its end; returns the whole answer.
pub async fn follow(
    client: &reqwest::Client,
    ep: &Endpoint<'_>,
    run: &str,
    waits: Waits,
    on: &mut (dyn FnMut(Step) + Send),
) -> Result<String, String> {
    let rb =
        auth(client.get(format!("{}/v1/runs/{run}/events", ep.base)), ep.key).header("Accept", "text/event-stream");
    let mut resp = tokio::time::timeout(waits.first_byte, rb.send())
        .await
        .map_err(|_| "Hermes did not answer within five minutes.".to_string())?
        .map_err(|e| send_error(&e))?;
    if !resp.status().is_success() {
        let s = resp.status();
        return Err(status_text(s, &resp.text().await.unwrap_or_default()));
    }
    let mut parser = sse::Parser::default();
    let mut text = String::new();
    // Hermes sends a keepalive every 10 s, so the between-wait holds even
    // while its tools work; the first wait covers a cold model.
    let mut first = true;
    loop {
        let wait = if first { waits.first_byte } else { waits.between.max(Duration::from_secs(30)) };
        let chunk = tokio::time::timeout(wait, resp.chunk())
            .await
            .map_err(|_| "Hermes went quiet.".to_string())?
            .map_err(|e| send_error(&e))?;
        first = false;
        let events = match chunk {
            Some(c) => parser.push(&c)?,
            None => {
                let rest = parser.finish();
                if rest.is_empty() {
                    return if text.is_empty() {
                        Err("Hermes ended the run without an answer.".into())
                    } else {
                        Ok(text)
                    };
                }
                rest
            }
        };
        for e in events {
            let Ok(v) = serde_json::from_str::<Value>(&e.data) else { continue };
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
                    return Ok(if out.trim().is_empty() { text } else { out.to_string() });
                }
                "run.failed" => {
                    let m: String = s("error").chars().take(300).collect();
                    return Err(if m.is_empty() {
                        "Hermes's run failed.".into()
                    } else {
                        format!("Hermes's run failed: {m}")
                    });
                }
                "run.cancelled" | "run.interrupted" => return Err("Hermes stopped the run.".into()),
                _ => {}
            }
        }
    }
}
