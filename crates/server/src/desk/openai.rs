//! An OpenAI-compatible chat endpoint (llama-swap, Converge, Ollama,
//! OpenRouter, OpenAI, Gemini's compatible endpoint), streamed. Lesson kept
//! from tripsmith: a long wait for the first byte (cold model loads), a
//! short wait between bytes, no total deadline; dropping the future closes
//! the connection, which is how Stop cancels for real.

use std::time::Duration;

use serde_json::{Value, json};

use super::{JsonBody, sse};

/// Waits; the tests shorten them.
#[derive(Debug, Clone, Copy)]
pub struct Waits {
    pub first_byte: Duration,
    pub between: Duration,
    /// Hermes: how long without an event before Tabidachi asks Hermes how
    /// the run is. Never a deadline.
    pub status_every: Duration,
    /// Hermes: the pause before following a run again on a new connection.
    pub reconnect: Duration,
}

impl Default for Waits {
    fn default() -> Self {
        Waits {
            first_byte: Duration::from_secs(300),
            between: Duration::from_secs(60),
            status_every: Duration::from_secs(60),
            reconnect: Duration::from_secs(10),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    pub arguments: String,
}

/// One answer of the model.
#[derive(Debug, Clone, Default)]
pub struct Turn {
    pub content: String,
    pub tool_calls: Vec<ToolCall>,
    pub tokens_in: Option<i64>,
    pub tokens_out: Option<i64>,
}

pub struct Endpoint<'a> {
    pub base: &'a str,
    pub key: Option<&'a str>,
    pub model: &'a str,
}

fn auth(rb: reqwest::RequestBuilder, key: Option<&str>) -> reqwest::RequestBuilder {
    match key {
        Some(k) if !k.is_empty() => rb.bearer_auth(k),
        _ => rb,
    }
}

/// A status the person can act on, as a sentence.
pub fn status_text(s: reqwest::StatusCode, body: &str) -> String {
    let detail: String = serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|v| {
            v.pointer("/error/message")
                .or_else(|| v.get("error"))
                .or_else(|| v.get("detail"))
                .and_then(|m| m.as_str().map(str::to_string))
        })
        .unwrap_or_default()
        .chars()
        .take(300)
        .collect();
    let what = match s.as_u16() {
        401 | 403 => "The agent refused the key".to_string(),
        404 => "The agent has no such address or model".to_string(),
        429 => "The agent is busy or over its limit".to_string(),
        n if (300..400).contains(&n) => "The agent's address redirects; use the address it redirects to".to_string(),
        n => format!("The agent answered {n}"),
    };
    if detail.is_empty() { format!("{what}.") } else { format!("{what}: {detail}") }
}

pub fn send_error(e: &reqwest::Error) -> String {
    if e.is_connect() {
        "Could not connect to the agent's address.".into()
    } else if e.is_timeout() {
        "The agent did not answer in time.".into()
    } else {
        "The connection to the agent failed.".into()
    }
}

/// The models the endpoint lists (`GET {base}/models`).
pub async fn models(client: &reqwest::Client, base: &str, key: Option<&str>) -> Result<Vec<String>, String> {
    let r = auth(client.get(format!("{base}/models")), key)
        .timeout(Duration::from_secs(20))
        .send()
        .await
        .map_err(|e| send_error(&e))?;
    let status = r.status();
    let body = r.text().await.map_err(|e| send_error(&e))?;
    if !status.is_success() {
        return Err(status_text(status, &body));
    }
    let v: Value = serde_json::from_str(&body).map_err(|_| "The answer is not a model list.".to_string())?;
    let mut ids: Vec<String> = v
        .get("data")
        .and_then(Value::as_array)
        .ok_or("The answer is not a model list.")?
        .iter()
        .filter_map(|m| m.get("id").and_then(Value::as_str).map(str::to_string))
        .collect();
    ids.sort();
    ids.dedup();
    Ok(ids)
}

/// One streamed chat call. `on_text` gets the text as it arrives.
pub async fn chat(
    client: &reqwest::Client,
    ep: &Endpoint<'_>,
    messages: &[Value],
    tools: &Value,
    waits: Waits,
    on_text: &mut (dyn FnMut(&str) + Send),
) -> Result<Turn, String> {
    let mut body = json!({
        "model": ep.model,
        "messages": messages,
        "stream": true,
        "stream_options": {"include_usage": true},
    });
    if tools.as_array().is_some_and(|t| !t.is_empty()) {
        body["tools"] = tools.clone();
    }
    let req = auth(client.post(format!("{}/chat/completions", ep.base)), ep.key).json_body(&body).send();
    let mut resp = tokio::time::timeout(waits.first_byte, req)
        .await
        .map_err(|_| "The agent did not start answering within five minutes.".to_string())?
        .map_err(|e| send_error(&e))?;
    let status = resp.status();
    if !status.is_success() {
        let body = resp.text().await.unwrap_or_default();
        return Err(status_text(status, &body));
    }
    let streamed = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.starts_with("text/event-stream"));
    let mut turn = Turn::default();
    let mut calls: Vec<(String, String, String)> = Vec::new();
    if !streamed {
        // A server that ignores `stream`: one JSON answer.
        let text = tokio::time::timeout(waits.first_byte, resp.text())
            .await
            .map_err(|_| "The agent stopped answering.".to_string())?
            .map_err(|e| send_error(&e))?;
        let v: Value = serde_json::from_str(&text).map_err(|_| "The agent's answer is not JSON.".to_string())?;
        let msg = &v["choices"][0]["message"];
        if let Some(c) = msg["content"].as_str() {
            on_text(c);
            turn.content.push_str(c);
        }
        for (k, c) in msg["tool_calls"].as_array().into_iter().flatten().enumerate() {
            calls.push((
                c["id"].as_str().map(str::to_string).unwrap_or_else(|| format!("call_{k}")),
                c["function"]["name"].as_str().unwrap_or_default().to_string(),
                c["function"]["arguments"].as_str().unwrap_or_default().to_string(),
            ));
        }
        usage(&v, &mut turn);
    } else {
        let mut parser = sse::Parser::default();
        let mut first = true;
        'read: loop {
            let wait = if first { waits.first_byte } else { waits.between };
            let chunk = tokio::time::timeout(wait, resp.chunk())
                .await
                .map_err(|_| {
                    if first {
                        "The agent did not start answering within five minutes.".to_string()
                    } else {
                        "The agent went quiet for a minute in the middle of its answer.".to_string()
                    }
                })?
                .map_err(|e| send_error(&e))?;
            first = false;
            let events = match chunk {
                Some(c) => parser.push(&c)?,
                None => {
                    let rest = parser.finish();
                    if rest.is_empty() {
                        break;
                    }
                    rest
                }
            };
            for e in events {
                if e.data.trim() == "[DONE]" {
                    break 'read;
                }
                let Ok(v) = serde_json::from_str::<Value>(&e.data) else { continue };
                if let Some(err) = v.get("error") {
                    let m = err.get("message").and_then(Value::as_str).or(err.as_str()).unwrap_or("unknown error");
                    return Err(format!("The agent failed: {}", m.chars().take(300).collect::<String>()));
                }
                usage(&v, &mut turn);
                let delta = &v["choices"][0]["delta"];
                if let Some(c) = delta["content"].as_str()
                    && !c.is_empty()
                {
                    on_text(c);
                    turn.content.push_str(c);
                }
                for c in delta["tool_calls"].as_array().into_iter().flatten() {
                    let k = c["index"].as_u64().unwrap_or(calls.len() as u64) as usize;
                    while calls.len() <= k {
                        calls.push(Default::default());
                    }
                    if let Some(id) = c["id"].as_str() {
                        calls[k].0 = id.to_string();
                    }
                    if let Some(n) = c["function"]["name"].as_str() {
                        calls[k].1.push_str(n);
                    }
                    if let Some(a) = c["function"]["arguments"].as_str() {
                        calls[k].2.push_str(a);
                    }
                }
            }
        }
    }
    turn.tool_calls = calls
        .into_iter()
        .enumerate()
        .filter(|(_, c)| !c.1.is_empty())
        .map(|(k, (id, name, arguments))| ToolCall {
            id: if id.is_empty() { format!("call_{k}") } else { id },
            name,
            arguments,
        })
        .collect();
    Ok(turn)
}

fn usage(v: &Value, turn: &mut Turn) {
    if let Some(u) = v.get("usage").filter(|u| u.is_object()) {
        turn.tokens_in = u["prompt_tokens"].as_i64().or(turn.tokens_in);
        turn.tokens_out = u["completion_tokens"].as_i64().or(turn.tokens_out);
    }
}
