//! The agent desk end to end, against stand-ins: an OpenAI-compatible
//! model that plays scripted tool calls, a Hermes agent, and Overpass.
//! What the agents are sent (no hidden value), the tripwire, ideas on the
//! board, ghost changes accepted, one question, Stop.

mod common;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, Request, StatusCode, header};
use axum::response::IntoResponse;
use axum::{Router, routing};
use common::{Db, get, post, post_on, send};
use serde_json::{Value, json};
use tabidachi_server::auth::Role;
use tabidachi_server::desk::openai::Waits;
use tabidachi_server::desk::{Desk, Sources};
use tabidachi_server::{AppState, router, users};
use uuid::Uuid;

const KANSAI: &str = include_str!("../../core/fixtures/v1/kansai.json");

type Seen = Arc<Mutex<Vec<String>>>;

fn sse(chunks: Vec<Value>) -> axum::response::Response {
    let mut body = String::new();
    for c in chunks {
        body.push_str(&format!("data: {c}\n\n"));
    }
    body.push_str("data: [DONE]\n\n");
    ([(header::CONTENT_TYPE, "text/event-stream")], body).into_response()
}

fn tool_call(index: usize, id: &str, name: &str, args: &Value) -> Vec<Value> {
    // Arguments arrive in two pieces, as streaming servers send them.
    let a = args.to_string();
    let (x, y) = a.split_at(a.len() / 2);
    vec![
        json!({"choices": [{"delta": {"tool_calls": [{"index": index, "id": id, "type": "function", "function": {"name": name, "arguments": x}}]}}]}),
        json!({"choices": [{"delta": {"tool_calls": [{"index": index, "function": {"arguments": y}}]}}]}),
    ]
}

fn text(s: &str) -> Vec<Value> {
    let (a, b) = s.split_at(s.len() / 2);
    vec![
        json!({"choices": [{"delta": {"content": a}}]}),
        json!({"choices": [{"delta": {"content": b}}], "usage": {"prompt_tokens": 1200, "completion_tokens": 40}}),
    ]
}

/// The handle of a plan in the context with Kansai coordinates.
fn plan_with_coords(ctx: &str) -> String {
    ctx.lines()
        .map(str::trim)
        .find(|l| l.starts_with('d') && l.split(' ').next().is_some_and(|h| h.contains('i')) && l.contains(", 135."))
        .and_then(|l| l.split(' ').next())
        .expect("a plan with a place in the context")
        .to_string()
}

async fn model(State(seen): State<Seen>, body: String) -> axum::response::Response {
    seen.lock().unwrap().push(body.clone());
    let v: Value = serde_json::from_str(&body).unwrap();
    let msgs = v["messages"].as_array().unwrap();
    let user = msgs.iter().find(|m| m["role"] == "user").unwrap()["content"].as_str().unwrap().to_string();
    let answered = msgs.iter().filter(|m| m["role"] == "assistant").count();
    let last = msgs.last().unwrap();
    if user.contains("SLOW") {
        tokio::time::sleep(Duration::from_secs(30)).await;
        return sse(text("too late"));
    }
    if user.contains("ROUTE BLANK") {
        if answered == 0 {
            assert!(user.contains("no stops yet") && user.contains("- Where: Japan"), "{user}");
            return sse(tool_call(
                0,
                "r1",
                "propose_changes",
                &json!({"summary": "Tokyo, then Kyoto", "changes": [
                    {"op": "add_stop", "name": "Tokyo", "nights": 4},
                    {"op": "add_stop", "name": "Kyoto", "nights": 4, "after": "n1"},
                    {"op": "set_nights", "stop": "n1", "nights": 5},
                    {"op": "remove_stop", "stop": "s1"}
                ]}),
            ));
        }
        return sse(text("Tokyo first, then Kyoto by Shinkansen (about 2 h 15 min)."));
    }
    if user.contains("WISH BC") {
        if answered == 0 {
            assert!(
                user.contains("Fixed days") && user.contains("- f1 Sat 2027-07-03, 2 nights, in Kelowna"),
                "{user}"
            );
            assert!(user.contains("propose ideas for the whole trip"), "{user}");
            assert!(
                user.contains("Must see: Whales") && user.contains("Nice to see: Hot springs; A glacier walk"),
                "{user}"
            );
            assert!(user.contains("Include the brief's must-sees and nice-to-sees as ideas"), "{user}");
            return sse(tool_call(
                0,
                "w1",
                "propose_ideas",
                &json!({"ideas": [
                    {"title": "Stanley Park", "kind": "sight", "why": "The seawall by bike.", "minutes": 180,
                     "url": "https://vancouver.ca/parks-recreation-culture/stanley-park.aspx", "tickets": "no",
                     "group": "Vancouver outdoors"},
                    {"title": "Granville Island", "kind": "food", "why": "The public market.", "minutes": 120,
                     "url": "http://granvilleisland.com"},
                    {"title": "Lake Louise", "kind": "sight", "why": "The lake at sunrise.", "minutes": 240,
                     "tickets": "advised", "tickets_note": "Parking fills by 7; book the shuttle."},
                    {"title": "Capilano bridge", "kind": "sight", "why": "A swaying bridge over the canyon.",
                     "minutes": 120, "group": "vancouver OUTDOORS"}
                ]}),
            ));
        }
        return sse(text("Three ideas between Vancouver and the Rockies."));
    }
    if user.contains("DRAFT BC") {
        if answered == 0 {
            assert!(user.contains("How to draft") && user.contains("Wanted ideas, to build the draft from"), "{user}");
            assert!(user.contains("i1 \"Stanley Park\"") && user.contains("i3 \"Lake Louise\""), "{user}");
            assert!(user.contains("turned down (not these, nor close copies): \"Granville Island\""), "{user}");
            assert!(user.contains("Maybe ideas, backups") && user.contains("i4 \"Capilano bridge\""), "{user}");
            // The family nights first: not on their dates, and a night short.
            return sse(tool_call(
                0,
                "d1",
                "propose_changes",
                &json!({"summary": "Family first", "changes": [
                    {"op": "add_stop", "fixed": "f1"},
                    {"op": "add_stop", "name": "Vancouver", "nights": 2, "after": "n1"}
                ]}),
            ));
        }
        if answered == 1 {
            let said = last["content"].as_str().unwrap_or("");
            assert!(said.contains("The draft was not saved") && said.contains("f1 (2 nights"), "{said}");
            return sse(tool_call(
                0,
                "d2",
                "propose_changes",
                &json!({"summary": "Vancouver, family in Kelowna, then Banff", "changes": [
                    {"op": "add_stop", "name": "Vancouver", "nights": 2},
                    {"op": "add_stop", "fixed": "f1", "after": "n1"},
                    {"op": "add_stop", "name": "Banff", "nights": 1, "after": "n2"},
                    {"op": "place_idea", "idea": "i1", "day": "n1.1"},
                    {"op": "set_day", "day": "n1.1", "label": "Seawall and forest"},
                    {"op": "place_idea", "idea": "i2", "day": "n1.2"}
                ], "left_out": [{"idea": "i3", "reason": "One night in Banff is too short for the lake at sunrise."}]}),
            ));
        }
        return sse(text("Drive Vancouver to Kelowna (about 4 h), then on to Banff (about 6 h)."));
    }
    if user.contains("ROUTE TIGHTER") {
        if answered == 0 {
            return sse(tool_call(
                0,
                "r2",
                "propose_changes",
                &json!({"summary": "A tighter route", "changes": [
                    {"op": "set_nights", "stop": "s2", "nights": 1},
                    {"op": "remove_stop", "stop": "s2"},
                    {"op": "move_stop", "stop": "s2", "after": "start"}
                ]}),
            ));
        }
        return sse(text("Less time in Osaka."));
    }
    if user.contains("ASK") {
        if answered == 0 {
            return sse(tool_call(
                0,
                "q1",
                "ask_choice",
                &json!({"question": "Day trips out of Kyoto?", "answers": ["Yes", "No"]}),
            ));
        }
        assert_eq!(last["role"], "tool");
        let chose = last["content"].as_str().unwrap();
        return sse(text(&format!("Noted: {chose}")));
    }
    match answered {
        0 => {
            let plan = plan_with_coords(&user);
            let mut c = tool_call(0, "t1", "places_near", &json!({"near": plan, "kind": "sights", "radius_m": 800}));
            // The booking reference of the stay, spaced out: the tripwire's.
            c.extend(tool_call(
                1,
                "t2",
                "places_near",
                &json!({"near": "s1", "kind": "food", "note": "ref 4021 338 1170"}),
            ));
            sse(c)
        }
        1 => {
            let found =
                msgs.iter().filter(|m| m["role"] == "tool").map(|m| m["content"].as_str().unwrap()).collect::<String>();
            assert!(found.contains("osm:node/5"), "places_near answered: {found}");
            assert!(found.contains("Refused"), "the tripwire answered: {found}");
            let mut c = tool_call(
                0,
                "p1",
                "propose_ideas",
                &json!({"ideas": [
                    {"title": "Kinkaku-ji", "kind": "sight", "why": "Gold leaf over a pond; you like temples.", "minutes": 90, "place": "osm:node/5"},
                    {"title": "Fushimi sake tasting", "kind": "food", "why": "Old breweries along a canal."}
                ]}),
            );
            c.extend(tool_call(
                1,
                "p2",
                "propose_changes",
                &json!({"summary": "Dinner on the first evening", "changes": [
                    {"op": "add_plan", "day": "d1", "kind": "meal", "title": "Dinner in Pontocho", "start": "19:30", "duration_min": 90, "place": null},
                    {"op": "add_plan", "day": "d99", "kind": "activity", "title": "Nowhere"}
                ]}),
            ));
            sse(c)
        }
        _ => sse(text("Two ideas for Kyoto and a dinner on your first evening.")),
    }
}

async fn models() -> axum::response::Response {
    axum::Json(json!({"data": [{"id": "qwen3-30b"}, {"id": "gemma-4"}]})).into_response()
}

async fn overpass() -> axum::response::Response {
    axum::Json(json!({"elements": [
        {"type": "node", "id": 5, "lat": 35.0394, "lon": 135.7292, "tags": {"name": "金閣寺", "name:en": "Kinkaku-ji", "tourism": "attraction"}},
        {"type": "node", "id": 6, "lat": 35.0270, "lon": 135.7980, "tags": {"name": "Ginkaku-ji", "tourism": "attraction"}}
    ]}))
    .into_response()
}

#[derive(Clone, Default)]
struct Hermes {
    inputs: Seen,
    approvals: Seen,
}

fn hermes_auth(h: &HeaderMap) -> bool {
    h.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()) == Some("Bearer hermes-key")
}

async fn hermes_caps(h: HeaderMap) -> axum::response::Response {
    if !hermes_auth(&h) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    axum::Json(json!({"platform": "hermes-agent", "model": "hermes-4-70b", "auth": {"type": "bearer", "required": true},
        "features": {"run_submission": true, "run_events_sse": true, "run_stop": true, "session_resources": true, "run_approval_response": true}}))
    .into_response()
}

async fn hermes_session(h: HeaderMap) -> axum::response::Response {
    assert!(hermes_auth(&h));
    (StatusCode::CREATED, axum::Json(json!({"session": {"id": "sess-1", "title": "x"}}))).into_response()
}

async fn hermes_run(State(s): State<Hermes>, h: HeaderMap, body: String) -> axum::response::Response {
    assert!(hermes_auth(&h) && h.contains_key("idempotency-key"));
    s.inputs.lock().unwrap().push(body);
    (StatusCode::ACCEPTED, axum::Json(json!({"run_id": "run-1", "status": "queued"}))).into_response()
}

async fn hermes_events() -> axum::response::Response {
    let block = "```tabidachi\n{\"summary\": \"Temples\", \"ideas\": [{\"stop\": \"s1\", \"title\": \"Philosopher's Path\", \"kind\": \"sight\", \"why\": \"A quiet canal walk under the cherry trees.\"}], \"changes\": [{\"op\": \"set_day\", \"day\": \"d2\", \"label\": \"Temples\"}]}\n```";
    let prose = "A walk for your second day.\n\n";
    let (a, b) = block.split_at(40);
    let events = [
        json!({"event": "run.started", "seq": 1}),
        json!({"event": "tool.started", "seq": 2, "tool": "web_search"}),
        json!({"event": "approval.request", "seq": 3, "request_id": "ap-1", "command": "rm -rf /tmp/x", "description": "Delete a folder"}),
        json!({"event": "message.delta", "seq": 4, "delta": prose}),
        json!({"event": "message.delta", "seq": 5, "delta": a}),
        json!({"event": "message.delta", "seq": 6, "delta": b}),
        json!({"event": "run.completed", "seq": 7, "output": format!("{prose}{block}")}),
    ];
    let mut body = String::from(": keepalive\n\n");
    for e in events {
        body.push_str(&format!("event: {}\nid: {}\ndata: {e}\n\n", e["event"].as_str().unwrap(), e["seq"]));
    }
    ([(header::CONTENT_TYPE, "text/event-stream")], body).into_response()
}

async fn hermes_approval(State(s): State<Hermes>, body: String) -> axum::response::Response {
    s.approvals.lock().unwrap().push(body);
    axum::Json(json!({"ok": true})).into_response()
}

async fn stand_ins() -> (String, Seen, Hermes) {
    let seen: Seen = Arc::default();
    let hermes = Hermes::default();
    let app = Router::new()
        .route("/v1/models", routing::get(models))
        .route("/v1/chat/completions", routing::post(model))
        .with_state(seen.clone())
        .route("/overpass", routing::post(overpass))
        .nest(
            "/hermes",
            Router::new()
                .route("/v1/capabilities", routing::get(hermes_caps))
                .route("/api/sessions", routing::post(hermes_session))
                .route("/v1/runs", routing::post(hermes_run))
                .route("/v1/runs/run-1/events", routing::get(hermes_events))
                .route("/v1/runs/run-1/approval", routing::post(hermes_approval))
                .with_state(hermes.clone()),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (format!("http://{addr}"), seen, hermes)
}

async fn import(app: &Router, s: &str) -> String {
    let b = "XtabidachiBoundary";
    let body = format!("--{b}\r\nContent-Disposition: form-data; name=\"text\"\r\n\r\n{KANSAI}\r\n--{b}--\r\n");
    let req = Request::post("/trips/import")
        .header(header::HOST, "trips.test")
        .header(header::ORIGIN, "http://trips.test")
        .header(header::CONTENT_TYPE, format!("multipart/form-data; boundary={b}"))
        .header(header::COOKIE, format!("tabidachi_session={s}"))
        .body(Body::from(body))
        .unwrap();
    let a = send(app, req).await;
    let a = post(app, a.location().unwrap(), &[], Some(s), false).await;
    a.location().unwrap().trim_start_matches("/trips/").to_string()
}

fn ids(body: &str, prefix: &str) -> Vec<String> {
    body.match_indices(prefix).map(|(i, _)| body[i + prefix.len()..i + prefix.len() + 36].to_string()).collect()
}

/// Waits until the run is no longer running; returns its status.
async fn settled(db: &Db, run: Uuid) -> String {
    for _ in 0..200 {
        let s: String = sqlx::query_scalar("SELECT status FROM agent_runs WHERE id = $1")
            .bind(run)
            .fetch_one(&db.pool)
            .await
            .unwrap();
        if s != "running" {
            return s;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("the run did not finish");
}

async fn get_htmx(app: &Router, path: &str, s: &str) -> common::Answer {
    let req = Request::get(path)
        .header(header::HOST, "trips.test")
        .header(header::COOKIE, format!("tabidachi_session={s}"))
        .header("hx-request", "true")
        .body(Body::empty())
        .unwrap();
    send(app, req).await
}

async fn last_run(db: &Db) -> Uuid {
    sqlx::query_scalar("SELECT id FROM agent_runs ORDER BY started_at DESC LIMIT 1").fetch_one(&db.pool).await.unwrap()
}

#[tokio::test]
async fn an_agent_proposes_and_the_traveler_decides() {
    let Some(db) = Db::new().await else { return };
    let (url, seen, hermes) = stand_ins().await;
    let desk =
        Desk::new(Sources { overpass: Some(format!("{url}/overpass")), wikivoyage: None, searxng: None }).unwrap();
    let app =
        router(AppState { cookie_secure: false, desk: Arc::new(desk), ..AppState::new(db.pool.clone(), &[9u8; 32]) });
    users::create(&db.pool, "ada@example.com", Role::User).await.unwrap();
    users::set_password(&db.pool, "ada@example.com", "correct horse battery").await.unwrap();
    let s = post(&app, "/login", &[("email", "ada@example.com"), ("password", "correct horse battery")], None, false)
        .await
        .session()
        .unwrap();
    let trip = import(&app, &s).await;

    // No agent yet: the panel says where to add one.
    let page = get(&app, &format!("/trips/{trip}"), Some(&s)).await;
    let stop = ids(&page.body, "id=\"stop-")[0].clone();
    let panel = get(&app, &format!("/trips/{trip}?ask=stop&on={stop}"), Some(&s)).await;
    assert!(panel.body.contains("No agent yet") && panel.body.contains("/settings/agents/new"), "{}", panel.body);

    // The traveler profile.
    let a = post(
        &app,
        "/settings/traveler",
        &[("interest", "Temples and shrines"), ("own", "ramen, jazz bars"), ("pace", "slow"), ("food", "No shellfish")],
        Some(&s),
        false,
    )
    .await;
    assert_eq!(a.status, StatusCode::SEE_OTHER);

    // Check connection lists the models and changes nothing; the key is
    // stored sealed and never shown again.
    let base = format!("{url}/v1");
    let a = post(&app, "/settings/agents/check", &[("kind", "openai"), ("base_url", &base)], Some(&s), true).await;
    assert!(a.body.contains("qwen3-30b") && a.body.contains("agent-models"), "{}", a.body);
    let a = post(
        &app,
        "/settings/agents",
        &[
            ("name", "Stand-in"),
            ("kind", "openai"),
            ("base_url", &base),
            ("model", "qwen3-30b"),
            ("key", "sk-secret-123"),
            ("location", "cloud"),
            ("sees", "defaults"),
        ],
        Some(&s),
        false,
    )
    .await;
    assert_eq!(a.status, StatusCode::SEE_OTHER, "{}", a.body);
    // The Ask sheet picks by name: a second "stand-in" is refused.
    let twin = [
        ("name", "stand-in"),
        ("kind", "openai"),
        ("base_url", base.as_str()),
        ("model", "m"),
        ("location", "local"),
        ("sees", "defaults"),
    ];
    let a = post(&app, "/settings/agents", &twin, Some(&s), true).await;
    assert!(a.body.contains("already have an agent called"), "{}", a.body);
    let settings = get(&app, "/settings", Some(&s)).await;
    assert!(settings.body.contains("Stand-in") && settings.body.contains("sees no private details"));
    assert!(!settings.body.contains("sk-secret-123"));
    let key: Vec<u8> = sqlx::query_scalar("SELECT key_sealed FROM agents").fetch_one(&db.pool).await.unwrap();
    assert!(!String::from_utf8_lossy(&key).contains("sk-secret"), "sealed at rest");

    // Ask from the stop.
    let a = post(
        &app,
        &format!("/trips/{trip}/ask"),
        &[("focus", "stop"), ("on", &stop), ("words", "Ideas for Kyoto that fit me")],
        Some(&s),
        true,
    )
    .await;
    assert_eq!(a.status, StatusCode::OK, "{}", a.body);
    assert!(a.body.contains("data-run-events"), "the panel follows the run");
    let run = last_run(&db).await;
    assert_eq!(settled(&db, run).await, "done");

    // What the model was sent: placeholders, never a hidden value; the
    // key as a bearer token; the profile.
    let sent = seen.lock().unwrap().clone();
    assert_eq!(sent.len(), 3, "three rounds");
    let first = &sent[0];
    for hidden in ["4021-338-1170", "KL867", "190 Kitamachi"] {
        assert!(!sent.iter().any(|b| b.contains(hidden)), "{hidden} reached the model");
    }
    assert!(
        first.contains("[booking ref 1]") && first.contains("Temples and shrines") && first.contains("No shellfish")
    );
    assert!(
        first.contains("\"name\":\"places_near\"") && !first.contains("\"name\":\"read_page\""),
        "a cloud agent without web"
    );
    assert!(!first.contains(&trip), "no ids in prompts");

    // Two ideas, one at the place places_near found. They wait in the agent
    // column, not in the trip: the stop shows how many (AGENTS.md, "Calm
    // trip view plan"); the whole trip's panel lists the stop.
    let page = get(&app, &format!("/trips/{trip}"), Some(&s)).await;
    assert!(page.body.contains("class=\"ideas-chip\"") && page.body.contains("2 ideas</a>"), "{}", page.body);
    assert!(page.body.contains("Ideas waiting") && !page.body.contains("Kinkaku-ji"), "{}", page.body);
    let column = get_htmx(&app, &format!("/trips/{trip}/ask?focus=stop&on={stop}"), &s).await;
    assert!(
        column.body.contains("Ideas for Kyoto")
            && column.body.contains("Kinkaku-ji")
            && column.body.contains("Fushimi sake tasting"),
        "{}",
        column.body
    );
    assert!(column.body.contains("From Stand-in"));
    let place: Option<String> =
        sqlx::query_scalar("SELECT p.name FROM ideas d JOIN places p ON p.id = d.place WHERE d.title = 'Kinkaku-ji'")
            .fetch_one(&db.pool)
            .await
            .unwrap();
    assert_eq!(place.as_deref(), Some("Kinkaku-ji"));
    // The change as a ghost, the refused one listed.
    assert!(page.body.contains("proposes a change") && page.body.contains("Dinner in Pontocho"), "{}", page.body);
    assert!(page.body.contains("could not be used") && page.body.contains("d99 is not a day"));

    // The run: the tripwire's refusal, the transcript behind "What it was sent".
    let panel = get(&app, &format!("/trips/{trip}?ask=stop&on={stop}&run={run}"), Some(&s)).await;
    assert!(
        panel.body.contains("Refused a place lookup call holding a private value (booking reference)"),
        "{}",
        panel.body
    );
    assert!(panel.body.contains("2 ideas on the board") && panel.body.contains("Two ideas for Kyoto"));
    let shown = get(&app, &format!("/trips/{trip}/runs/{run}/sent"), Some(&s)).await;
    assert!(shown.body.contains("[booking ref 1]") && shown.body.contains("places_near"));
    assert!(!shown.body.contains("4021-338-1170"));
    let other = get(&app, &format!("/trips/{trip}/runs/{}/sent", Uuid::new_v4()), Some(&s)).await;
    assert_eq!(other.status, StatusCode::NOT_FOUND);
    // A finished run's events end at once.
    let ev = get(&app, &format!("/trips/{trip}/runs/{run}/events"), Some(&s)).await;
    assert!(ev.body.contains("event: done"), "{}", ev.body);
    assert!(ev.headers.get(header::CONTENT_ENCODING).is_none());

    // Accept the change: a plan, journaled as the agent.
    let pid = ids(&page.body, "/proposals/")[0].clone();
    let a = post(&app, &format!("/trips/{trip}/proposals/{pid}/accept"), &[("n", "0")], Some(&s), true).await;
    assert!(a.body.contains("Accepted one change") && a.body.contains("Dinner in Pontocho"), "{}", a.body);
    let actor: String = sqlx::query_scalar("SELECT actor FROM trip_changes ORDER BY id DESC LIMIT 1")
        .fetch_one(&db.pool)
        .await
        .unwrap();
    assert_eq!(actor, "agent:Stand-in");
    let status: String = sqlx::query_scalar("SELECT status FROM proposals").fetch_one(&db.pool).await.unwrap();
    assert_eq!(status, "accepted");
    let (dur, start): (Option<i32>, Option<String>) =
        sqlx::query_as("SELECT duration_min, start_time::text FROM items WHERE title = 'Dinner in Pontocho'")
            .fetch_one(&db.pool)
            .await
            .unwrap();
    assert_eq!((dur, start.as_deref()), (Some(90), Some("19:30:00")));

    // Put an idea on a day; dismiss the other, then Undo. Without `from`
    // (no script, an old page) the answer is the itinerary.
    let page = get(&app, &format!("/trips/{trip}"), Some(&s)).await;
    let column = get_htmx(&app, &format!("/trips/{trip}/ask?focus=stop&on={stop}"), &s).await;
    let idea_ids = ids(&column.body, "data-idea=\"");
    assert_eq!(idea_ids.len(), 2);
    let day = ids(&page.body, "data-day=\"")[1].clone();
    let a = post(&app, &format!("/trips/{trip}/ideas/{}/place", idea_ids[0]), &[("day", &day)], Some(&s), true).await;
    assert!(a.body.contains("Put Kinkaku-ji on day 2") && a.body.contains("1 idea</a>"), "{}", a.body);
    let a = post(&app, &format!("/trips/{trip}/ideas/{}/dismiss", idea_ids[1]), &[], Some(&s), true).await;
    assert!(a.body.contains("Dismissed.") && a.body.contains("/restore") && !a.body.contains("Fushimi sake tasting"));
    let a = post(&app, &format!("/trips/{trip}/ideas/{}/restore", idea_ids[1]), &[], Some(&s), true).await;
    assert!(a.body.contains("1 idea</a>"), "{}", a.body);
    // From the column, a decision answers with that card alone: Dismiss
    // folds it to a stub with Undo, the itinerary comes out of band with the
    // stop's count; Undo brings the card back where it was.
    let fushimi = &idea_ids[1];
    let a = post_on(&app, &format!("/trips/{trip}/ideas/{fushimi}/dismiss?from=desk"), &[], &s, "days").await;
    assert!(
        a.body.starts_with(&format!("<li class=\"idea-stub\" id=\"desk-idea-{fushimi}\""))
            && a.body.contains("Dismissed: Fushimi sake tasting")
            && a.body.contains(&format!("/ideas/{fushimi}/restore?from=desk")),
        "{}",
        a.body
    );
    assert!(a.body.contains("id=\"itinerary\"") && a.body.contains("hx-swap-oob") && !a.body.contains("ideas-chip"));
    let a = post_on(&app, &format!("/trips/{trip}/ideas/{fushimi}/restore?from=desk"), &[], &s, "days").await;
    assert!(
        a.body.starts_with(&format!("<li class=\"desk-idea\" id=\"desk-idea-{fushimi}\""))
            && a.body.contains("Fushimi sake tasting")
            && a.body.contains("1 idea</a>"),
        "{}",
        a.body
    );
    let a = post_on(&app, &format!("/trips/{trip}/ideas/{fushimi}/keep?from=desk"), &[], &s, "days").await;
    assert!(a.body.starts_with("<li class=\"desk-idea idea-kept\"") && a.body.contains("kept</span>"), "{}", a.body);
    let a =
        post_on(&app, &format!("/trips/{trip}/ideas/{fushimi}/place?from=desk"), &[("day", &day)], &s, "days").await;
    assert!(
        a.body.contains("On day 2: Fushimi sake tasting.")
            && !a.body.contains("ideas-chip")
            && !a.body.contains("Undo"),
        "{}",
        a.body
    );
    let a = post_on(&app, &format!("/trips/{trip}/ideas/{fushimi}/keep?from=desk"), &[], &s, "days").await;
    assert_eq!(a.status, StatusCode::NOT_FOUND, "a placed idea is decided");

    // One question, answered, and the run goes on.
    let a = post(&app, &format!("/trips/{trip}/ask"), &[("focus", "trip"), ("words", "ASK me first")], Some(&s), true)
        .await;
    assert_eq!(a.status, StatusCode::OK, "{}", a.body);
    let q = last_run(&db).await;
    assert_eq!(settled(&db, q).await, "asking");
    let panel = get(&app, &format!("/trips/{trip}?ask=trip&run={q}"), Some(&s)).await;
    assert!(panel.body.contains("Day trips out of Kyoto?") && panel.body.contains("/answer"));
    let a = post(&app, &format!("/trips/{trip}/runs/{q}/answer"), &[("choice", "0")], Some(&s), true).await;
    assert_eq!(a.status, StatusCode::OK, "{}", a.body);
    assert_eq!(settled(&db, q).await, "done");
    let note: String =
        sqlx::query_scalar("SELECT note FROM agent_runs WHERE id = $1").bind(q).fetch_one(&db.pool).await.unwrap();
    assert!(note.contains("Noted: The traveler chose: Yes"), "{note}");

    // Stop cancels a slow answer; one run per trip at a time.
    post(&app, &format!("/trips/{trip}/ask"), &[("focus", "trip"), ("words", "SLOW please")], Some(&s), true).await;
    let slow = last_run(&db).await;
    let busy =
        post(&app, &format!("/trips/{trip}/ask"), &[("focus", "trip"), ("words", "another")], Some(&s), true).await;
    assert!(busy.body.contains("already working"), "{}", busy.body);
    let a = post(&app, &format!("/trips/{trip}/runs/{slow}/stop"), &[], Some(&s), true).await;
    assert_eq!(a.status, StatusCode::OK);
    assert_eq!(settled(&db, slow).await, "stopped");

    // A Hermes agent: checked, asked, its block read; its approval request
    // declined; nothing hidden in what it was sent.
    let hbase = format!("{url}/hermes");
    let a = post(
        &app,
        "/settings/agents/check",
        &[("kind", "hermes"), ("base_url", &hbase), ("key", "wrong")],
        Some(&s),
        true,
    )
    .await;
    assert!(a.body.contains("refused the key"), "{}", a.body);
    let a = post(
        &app,
        "/settings/agents/check",
        &[("kind", "hermes"), ("base_url", &hbase), ("key", "hermes-key")],
        Some(&s),
        true,
    )
    .await;
    assert!(a.body.contains("Hermes is ready, using hermes-4-70b"), "{}", a.body);
    post(
        &app,
        "/settings/agents",
        &[
            ("name", "Hermes"),
            ("kind", "hermes"),
            ("base_url", &hbase),
            ("key", "hermes-key"),
            ("location", "local"),
            ("web", "on"),
            ("sees", "defaults"),
        ],
        Some(&s),
        false,
    )
    .await;
    let hid: Uuid =
        sqlx::query_scalar("SELECT id FROM agents WHERE kind = 'hermes'").fetch_one(&db.pool).await.unwrap();
    let classes: Vec<String> =
        sqlx::query_scalar("SELECT classes FROM agents WHERE id = $1").bind(hid).fetch_one(&db.pool).await.unwrap();
    assert!(classes.is_empty(), "a Hermes agent sees nothing by default, even local");
    post(
        &app,
        &format!("/trips/{trip}/ask"),
        &[("focus", "stop"), ("on", &stop), ("agent", &hid.to_string()), ("words", "A walk")],
        Some(&s),
        true,
    )
    .await;
    let h = last_run(&db).await;
    assert_eq!(settled(&db, h).await, "done");
    let input = hermes.inputs.lock().unwrap()[0].clone();
    assert!(input.contains("```tabidachi") && input.contains("[booking ref 1]") && !input.contains("4021-338-1170"));
    assert!(hermes.approvals.lock().unwrap()[0].contains("\"deny\""));
    let page = get_htmx(&app, &format!("/trips/{trip}/ask?focus=stop&on={stop}"), &s).await;
    assert!(
        page.body.contains("Philosopher&#39;s Path") || page.body.contains("Philosopher's Path"),
        "the Hermes idea"
    );
    let page = get(&app, &format!("/trips/{trip}"), Some(&s)).await;
    assert!(page.body.contains("Name this day</span>: Temples"), "the Hermes change as a ghost");
    let panel = get(&app, &format!("/trips/{trip}?ask=stop&on={stop}&run={h}"), Some(&s)).await;
    assert!(panel.body.contains("Hermes used web_search") && panel.body.contains("Declined a command"));
    assert!(panel.body.contains("A walk for your second day.") && !panel.body.contains("```tabidachi"));

    // The agent column: at rest on the page, open by default, folded and
    // remembered; an explicit ask shows it even when folded.
    let page = get(&app, &format!("/trips/{trip}"), Some(&s)).await;
    assert!(page.body.contains(r#"id="desk" class="desk-host" data-desk="open""#), "{}", page.body);
    assert!(page.body.contains(r#"<div class="desk" data-resting"#) && page.body.contains(r#"data-width="centered""#));
    let a = post(&app, &format!("/trips/{trip}/desk"), &[("open", "0")], Some(&s), true).await;
    assert!(a.body.contains(r#"data-desk="folded""#) && a.body.contains("Open the agent column"), "{}", a.body);
    let page = get(&app, &format!("/trips/{trip}"), Some(&s)).await;
    assert!(page.body.contains(r#"data-desk="folded""#));
    let a = get_htmx(&app, &format!("/trips/{trip}/ask?focus=trip"), &s).await;
    assert!(a.body.contains(r#"data-desk="open""#) && !a.body.contains("data-resting"), "{}", a.body);
    let a = post(&app, &format!("/trips/{trip}/desk"), &[("open", "1")], Some(&s), true).await;
    assert!(a.body.contains(r#"data-desk="open""#));
    // Centered or full, remembered.
    let a = post(&app, &format!("/trips/{trip}/layout"), &[("width", "full"), ("view", "days")], Some(&s), false).await;
    assert_eq!(a.location(), Some(format!("/trips/{trip}?view=days").as_str()));
    let page = get(&app, &format!("/trips/{trip}"), Some(&s)).await;
    assert!(page.body.contains(r#"data-width="full""#));
    let a = post(&app, "/settings/layout", &[("desk", "folded"), ("width", "centered")], Some(&s), false).await;
    assert_eq!(a.location(), Some("/settings?saved=theme"));
    let page = get(&app, &format!("/trips/{trip}"), Some(&s)).await;
    assert!(page.body.contains(r#"data-desk="folded""#) && page.body.contains(r#"data-width="centered""#));
    let set = get(&app, "/settings", Some(&s)).await;
    assert!(set.body.contains(r#"name="desk" value="folded" checked"#), "{}", set.body);

    // Preview: the trip as it stands, without tools, ideas or proposals.
    let pv = get(&app, &format!("/trips/{trip}/preview"), Some(&s)).await;
    assert_eq!(pv.status, StatusCode::OK);
    assert!(pv.body.contains("Back to the trip") && pv.body.contains("Kyoto"), "{}", pv.body);
    // (Fushimi sake tasting is a plan on day 2 by now: it shows.)
    assert!(pv.body.contains("Fushimi sake tasting"));
    for hidden in
        ["view-tabs", "quick-add", "Philosopher", "ideas-chip", "id=\"desk\"", "desk-pill", "class=\"proposal\""]
    {
        assert!(!pv.body.contains(hidden), "the preview shows {hidden}");
    }

    // Someone else sees none of it.
    users::create(&db.pool, "bo@example.com", Role::User).await.unwrap();
    users::set_password(&db.pool, "bo@example.com", "correct horse battery").await.unwrap();
    let bo = post(&app, "/login", &[("email", "bo@example.com"), ("password", "correct horse battery")], None, false)
        .await
        .session()
        .unwrap();
    for path in [
        format!("/trips/{trip}/runs/{run}/sent"),
        format!("/trips/{trip}/runs/{run}/events"),
        format!("/trips/{trip}/preview"),
    ] {
        assert_eq!(get(&app, &path, Some(&bo)).await.status, StatusCode::NOT_FOUND, "{path}");
    }
    let a = post(&app, &format!("/trips/{trip}/ideas/{}/dismiss", idea_ids[1]), &[], Some(&bo), true).await;
    assert_eq!(a.status, StatusCode::NOT_FOUND);
    let a = post(&app, &format!("/trips/{trip}/ask"), &[("focus", "trip"), ("words", "hi")], Some(&bo), true).await;
    assert_eq!(a.status, StatusCode::NOT_FOUND);

    db.drop().await;
}

#[tokio::test]
async fn notes_offer_private_and_v1_options_become_ideas() {
    let Some(db) = Db::new().await else { return };
    let app = db.app();
    users::create(&db.pool, "ada@example.com", Role::User).await.unwrap();
    users::set_password(&db.pool, "ada@example.com", "correct horse battery").await.unwrap();
    let s = post(&app, "/login", &[("email", "ada@example.com"), ("password", "correct horse battery")], None, false)
        .await
        .session()
        .unwrap();
    let trip = import(&app, &s).await;

    // The unpicked v1 option, offered once.
    let page = get(&app, &format!("/trips/{trip}"), Some(&s)).await;
    assert!(page.body.contains("Turn v1 options into ideas") && page.body.contains("a day option"), "{}", page.body);
    let a = post(&app, &format!("/trips/{trip}/v1-options"), &[("turn", "1")], Some(&s), true).await;
    assert!(a.body.contains("One option is with its stop") && a.body.contains("1 idea</a>"), "{}", a.body);
    let stop = ids(&a.body, "ask?focus=stop&amp;on=")[0].clone();
    let column = get_htmx(&app, &format!("/trips/{trip}/ask?focus=stop&on={stop}"), &s).await;
    assert!(column.body.contains("Nara day trip"), "{}", column.body);
    assert!(column.body.contains("Deer park and Todai-ji.") && column.body.contains("From your v1 options"));
    assert!(!a.body.contains("Turn v1 options into ideas"), "offered once");
    let kind: String = sqlx::query_scalar("SELECT kind FROM ideas").fetch_one(&db.pool).await.unwrap();
    assert_eq!(kind, "day_trip");
    let a = post(&app, &format!("/trips/{trip}/v1-options"), &[("turn", "1")], Some(&s), true).await;
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM ideas").fetch_one(&db.pool).await.unwrap();
    assert_eq!(n, 1, "twice makes no second card: {}", a.body);

    // Saving notes with a booking code offers Move to private.
    let iid = ids(&page.body, "data-item=\"")[1].clone();
    let sheet = get(&app, &format!("/trips/{trip}/items/{iid}"), Some(&s)).await;
    let v = sheet
        .body
        .split("name=\"v\" value=\"")
        .nth(1)
        .map(|r| r.split('"').next().unwrap().to_string())
        .unwrap_or_default();
    let title = "Lunch";
    let a = post(
        &app,
        &format!("/trips/{trip}/items/{iid}"),
        &[("kind", "activity"), ("title", title), ("notes", "Bring cash.\nBooking ref XK44P9"), ("v", &v)],
        Some(&s),
        true,
    )
    .await;
    assert_eq!(a.status, StatusCode::OK, "{}", a.body);
    assert!(a.body.contains("Move to private") && a.body.contains("XK44P9"), "{}", a.body);
    let class = a.body.split("name=\"class\" value=\"").nth(1).unwrap().split('"').next().unwrap().to_string();
    let a = post(
        &app,
        &format!("/trips/{trip}/notes/private"),
        &[("notes", &format!("item:{iid}")), ("class", &class), ("value", "XK44P9")],
        Some(&s),
        true,
    )
    .await;
    assert!(a.body.contains("Moved to private"), "{}", a.body);
    let notes: String =
        sqlx::query_scalar("SELECT notes FROM items WHERE id = $1::uuid").bind(&iid).fetch_one(&db.pool).await.unwrap();
    assert_eq!(notes, "Bring cash.\nBooking ref");
    let sealed: i64 = sqlx::query_scalar("SELECT count(*) FROM private_values WHERE owner_id = $1::uuid")
        .bind(&iid)
        .fetch_one(&db.pool)
        .await
        .unwrap();
    assert_eq!(sealed, 1);
    // Again: the value is gone from the notes.
    let a = post(
        &app,
        &format!("/trips/{trip}/notes/private"),
        &[("notes", &format!("item:{iid}")), ("class", &class), ("value", "XK44P9")],
        Some(&s),
        true,
    )
    .await;
    assert_eq!(a.status, StatusCode::BAD_REQUEST);

    db.drop().await;
}

#[tokio::test]
async fn a_route_from_a_brief() {
    let Some(db) = Db::new().await else { return };
    let (url, seen, _) = stand_ins().await;
    let desk = Desk::new(Sources { overpass: None, wikivoyage: None, searxng: None }).unwrap();
    let app =
        router(AppState { cookie_secure: false, desk: Arc::new(desk), ..AppState::new(db.pool.clone(), &[9u8; 32]) });
    users::create(&db.pool, "ada@example.com", Role::User).await.unwrap();
    users::set_password(&db.pool, "ada@example.com", "correct horse battery").await.unwrap();
    let s = post(&app, "/login", &[("email", "ada@example.com"), ("password", "correct horse battery")], None, false)
        .await
        .session()
        .unwrap();
    let base = format!("{url}/v1");
    let a = post(
        &app,
        "/settings/agents",
        &[
            ("name", "Stand-in"),
            ("kind", "openai"),
            ("base_url", &base),
            ("model", "qwen3-30b"),
            ("key", "sk-secret-123"),
            ("location", "cloud"),
            ("sees", "defaults"),
        ],
        Some(&s),
        false,
    )
    .await;
    assert_eq!(a.status, StatusCode::SEE_OTHER, "{}", a.body);

    // A trip from nothing: a brief, no stops, opened on the Wishlist
    // (milestone 7); Route says what to do there.
    let a =
        post(&app, "/trips/blank", &[("where", "Japan"), ("nights", "9"), ("when", "April")], Some(&s), false).await;
    let to = a.location().unwrap().to_string();
    assert!(to.ends_with("?view=wishlist"), "{to}");
    let trip = to.trim_start_matches("/trips/").trim_end_matches("?view=wishlist").to_string();
    let page = get(&app, &format!("/trips/{trip}"), Some(&s)).await;
    assert!(page.body.contains("data-tab=\"wishlist\"") && page.body.contains("No ideas yet"), "{}", page.body);
    let page = get(&app, &format!("/trips/{trip}?view=route"), Some(&s)).await;
    assert!(page.body.contains("No stops yet") && page.body.contains("pick ideas on the"), "{}", page.body);
    assert!(page.body.contains("Where: Japan") && page.body.contains("Suggest a route"));
    // The trips list still loads with a trip that has no stops.
    let list = get(&app, "/", Some(&s)).await;
    assert_eq!(list.status, StatusCode::OK, "{}", list.body);
    let panel = get(&app, &format!("/trips/{trip}?ask=route"), Some(&s)).await;
    assert!(
        panel.body.contains("Suggest a route") && panel.body.contains("Add a base for day trips"),
        "{}",
        panel.body
    );

    // An agent suggests a route: two new stops, one resized, one refused.
    let a = post(&app, &format!("/trips/{trip}/ask"), &[("focus", "route"), ("words", "ROUTE BLANK")], Some(&s), true)
        .await;
    assert_eq!(a.status, StatusCode::OK, "{}", a.body);
    assert_eq!(settled(&db, last_run(&db).await).await, "done");
    assert!(!seen.lock().unwrap().iter().any(|b| b.contains(&trip)), "no ids in prompts");
    // The same answer to a second ask is not a second bar.
    let a = post(&app, &format!("/trips/{trip}/ask"), &[("focus", "route"), ("words", "ROUTE BLANK")], Some(&s), true)
        .await;
    assert_eq!(a.status, StatusCode::OK, "{}", a.body);
    assert_eq!(settled(&db, last_run(&db).await).await, "done");
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM proposals WHERE trip = $1")
        .bind(Uuid::parse_str(&trip).unwrap())
        .fetch_one(&db.pool)
        .await
        .unwrap();
    assert_eq!(n, 1, "one bar for the same changes");
    assert!(seen.lock().unwrap().iter().any(|b| b.contains("already proposed to the traveler")));
    let page = get(&app, &format!("/trips/{trip}?view=route"), Some(&s)).await;
    assert!(page.body.contains("route-ghost") && page.body.contains("Add Tokyo, 4 nights at the end"), "{}", page.body);
    assert!(page.body.contains("Tokyo: 4 to 5 nights") && page.body.contains("s1 is not a stop"));
    assert!(page.body.contains("Accept &ldquo;Add Tokyo, 4 nights at the end&rdquo; first"), "{}", page.body);
    // On Days, the column's "Waiting for you" points to Route; the trip
    // itself has no bar, and the folded rail and the phone's button count.
    let days = get(&app, &format!("/trips/{trip}?view=days"), Some(&s)).await;
    assert!(
        days.body.contains("Waiting for you") && days.body.contains("They show dashed\n      on <a"),
        "{}",
        days.body
    );
    assert!(!days.body.contains("class=\"proposal\""), "no bar in the trip");
    assert!(days.body.contains("aria-hidden=\"true\">3</span>") && days.body.contains("3 proposed changes</a>"));

    // A change that uses a new stop waits for it; Accept all takes them in order.
    let pid = ids(&page.body, "/proposals/")[0].clone();
    let a = post(&app, &format!("/trips/{trip}/proposals/{pid}/accept"), &[("n", "2")], Some(&s), true).await;
    assert!(a.body.contains("Nothing was changed") && a.body.contains("first"), "{}", a.body);
    let a = post_on(&app, &format!("/trips/{trip}/proposals/{pid}/accept"), &[], &s, "route").await;
    assert!(a.body.contains("Accepted 3 changes"), "{}", a.body);
    assert!(a.body.contains("data-tab=\"route\""), "the answer stays on Route");
    // What waits, out of band with every itinerary answer: nothing now.
    assert!(
        a.body.contains(
            "<span id=\"desk-count\" class=\"desk-count\" hx-swap-oob=\"outerHTML\" aria-hidden=\"true\"></span>"
        ) && a.body.contains("data-open-desk hx-swap-oob=\"outerHTML\" hidden>")
            && a.body.contains(
                "<section id=\"desk-waiting\" class=\"sheet-section desk-waiting\" hx-swap-oob=\"outerHTML\" hidden"
            ),
        "{}",
        a.body
    );
    let stops: Vec<(String, i16)> =
        sqlx::query_as("SELECT name, nights FROM stops WHERE trip = $1 AND deleted_at IS NULL ORDER BY sort")
            .bind(Uuid::parse_str(&trip).unwrap())
            .fetch_all(&db.pool)
            .await
            .unwrap();
    assert_eq!(stops, [("Tokyo".to_string(), 5), ("Kyoto".to_string(), 4)]);
    assert!(a.body.contains("Fits the brief") && a.body.contains("2 stops · 9 nights"), "{}", a.body);

    // The Route tab's own steps: one night fewer, then a stop moved.
    let page = get(&app, &format!("/trips/{trip}?view=route"), Some(&s)).await;
    let tokyo = ids(&page.body, &format!("/trips/{trip}/stops/"))[0].clone();
    let a = post_on(&app, &format!("/trips/{trip}/stops/{tokyo}/nights"), &[("nights", "4")], &s, "route").await;
    assert!(a.body.contains("2 stops · 8 nights") && a.body.contains("Fits the brief: about 9 nights"), "{}", a.body);
    let a = post_on(&app, &format!("/trips/{trip}/stops/{tokyo}/nights"), &[("nights", "3")], &s, "route").await;
    assert!(
        a.body.contains("2 stops · 7 nights") && a.body.contains("The brief asks for about 9 nights"),
        "{}",
        a.body
    );

    // The brief from its sheet; never on a share link's document.
    let a = post_on(
        &app,
        &format!("/trips/{trip}/brief"),
        &[
            ("where", "Japan"),
            ("nights", "8"),
            ("adults", "2"),
            ("children", "2"),
            ("ages", "7, 11"),
            ("must_see", "Nara\nNaoshima"),
            ("nice_to_see", "naoshima\nKurashiki"),
        ],
        &s,
        "route",
    )
    .await;
    assert!(
        a.body.contains("Saved the brief") && a.body.contains("Who: 2 adults and 2 children (7 and 11)"),
        "{}",
        a.body
    );
    let brief: Value = sqlx::query_scalar("SELECT brief FROM trips WHERE id = $1")
        .bind(Uuid::parse_str(&trip).unwrap())
        .fetch_one(&db.pool)
        .await
        .unwrap();
    assert_eq!(brief["must_see"], json!(["Nara", "Naoshima"]));
    assert_eq!(brief["nice_to_see"], json!(["Kurashiki"]), "a must-see is not also a nice-to-see");

    // On a trip with plans: a resize that would drop a day with plans and
    // removing a stop with plans are refused; the move is proposed.
    let kansai = import(&app, &s).await;
    let a =
        post(&app, &format!("/trips/{kansai}/ask"), &[("focus", "route"), ("words", "ROUTE TIGHTER")], Some(&s), true)
            .await;
    assert_eq!(a.status, StatusCode::OK, "{}", a.body);
    assert_eq!(settled(&db, last_run(&db).await).await, "done");
    let page = get(&app, &format!("/trips/{kansai}?view=route"), Some(&s)).await;
    assert!(
        page.body.contains("Move Osaka to the start") && page.body.contains("2 it proposed could not be used"),
        "{}",
        page.body
    );
    assert!(
        page.body.contains("still has") && page.body.contains("the traveler removes stops with plans"),
        "{}",
        page.body
    );
    db.drop().await;
}

#[tokio::test]
async fn a_draft_from_bounds_and_a_wishlist() {
    let Some(db) = Db::new().await else { return };
    let (url, seen, _) = stand_ins().await;
    let desk = Desk::new(Sources { overpass: None, wikivoyage: None, searxng: None }).unwrap();
    let app =
        router(AppState { cookie_secure: false, desk: Arc::new(desk), ..AppState::new(db.pool.clone(), &[9u8; 32]) });
    users::create(&db.pool, "ada@example.com", Role::User).await.unwrap();
    users::set_password(&db.pool, "ada@example.com", "correct horse battery").await.unwrap();
    let s = post(&app, "/login", &[("email", "ada@example.com"), ("password", "correct horse battery")], None, false)
        .await
        .session()
        .unwrap();
    let base = format!("{url}/v1");
    let fields = [
        ("name", "Stand-in"),
        ("kind", "openai"),
        ("base_url", base.as_str()),
        ("model", "qwen3-30b"),
        ("location", "cloud"),
        ("sees", "defaults"),
    ];
    assert_eq!(post(&app, "/settings/agents", &fields, Some(&s), false).await.status, StatusCode::SEE_OTHER);

    // The bounds from the start form: where, the first and last day.
    let a = post(
        &app,
        "/trips/blank",
        &[
            ("where", "British Columbia"),
            ("start_date", "2027-07-01"),
            ("end_date", "2027-07-06"),
            ("ends_in", "Calgary"),
            ("must_see", "Whales"),
            ("nice_to_see", "Hot springs\nA glacier walk"),
        ],
        Some(&s),
        false,
    )
    .await;
    let to = a.location().unwrap().to_string();
    let trip = to.trim_start_matches("/trips/").trim_end_matches("?view=wishlist").to_string();
    let tid = Uuid::parse_str(&trip).unwrap();
    let start: Option<String> = sqlx::query_scalar("SELECT start_date::text FROM trips WHERE id = $1")
        .bind(tid)
        .fetch_one(&db.pool)
        .await
        .unwrap();
    assert_eq!(start.as_deref(), Some("2027-07-01"));
    // No place search here: the town is kept in the brief's notes.
    let notes: String = sqlx::query_scalar("SELECT brief->>'notes' FROM trips WHERE id = $1")
        .bind(tid)
        .fetch_one(&db.pool)
        .await
        .unwrap();
    assert_eq!(notes, "Ends in Calgary.");
    let a = post_on(
        &app,
        &format!("/trips/{trip}/fixed"),
        &[("date", "2027-07-03"), ("nights", "2"), ("where", "Kelowna"), ("what", "Family")],
        &s,
        "wishlist",
    )
    .await;
    assert!(
        a.body.contains("Added the fixed day") && a.body.contains("Sat 3 Jul, 2 nights in Kelowna: Family"),
        "{}",
        a.body
    );
    assert!(
        a.body.contains("Thu 1 Jul 2027") && a.body.contains("Tue 6 Jul 2027") && a.body.contains("(5 nights)"),
        "{}",
        a.body
    );
    let bad = post_on(
        &app,
        &format!("/trips/{trip}/dates"),
        &[("start", "2027-07-06"), ("end", "2027-07-01")],
        &s,
        "wishlist",
    )
    .await;
    assert_eq!(bad.status, StatusCode::BAD_REQUEST);
    // Saving the brief keeps the fixed day and the end date.
    let a = post_on(
        &app,
        &format!("/trips/{trip}/brief"),
        &[
            ("where", "British Columbia"),
            ("adults", "2"),
            ("must_see", "Whales"),
            ("nice_to_see", "Hot springs\nA glacier walk"),
        ],
        &s,
        "wishlist",
    )
    .await;
    assert!(a.body.contains("Saved the brief") && a.body.contains("2 nights in Kelowna"), "{}", a.body);
    assert!(a.body.contains("<dt>Nice to see</dt><dd>Hot springs; A glacier walk</dd>"), "{}", a.body);
    assert!(a.body.contains("<dt>Must see</dt><dd>Whales</dd>"), "{}", a.body);

    // Ideas for the whole trip; Want two, not the third.
    let a =
        post(&app, &format!("/trips/{trip}/ask"), &[("focus", "wishlist"), ("words", "WISH BC")], Some(&s), true).await;
    assert_eq!(a.status, StatusCode::OK, "{}", a.body);
    assert_eq!(settled(&db, last_run(&db).await).await, "done");
    let page = get(&app, &format!("/trips/{trip}?view=wishlist"), Some(&s)).await;
    assert!(page.body.contains("Stanley Park") && page.body.contains("4 to decide"), "{}", page.body);
    // Similar ideas together, the agent's label matched without case.
    assert!(page.body.contains("Vancouver outdoors <span class=\"meta\">2</span>"), "{}", page.body);
    assert!(
        page.body.contains("Sights <span class=\"meta\">1</span>") && page.body.contains(">Food <"),
        "{}",
        page.body
    );
    assert!(page.body.contains("vancouver.ca") && page.body.contains("rel=\"noopener noreferrer\""), "{}", page.body);
    assert!(page.body.contains("Book ahead") && page.body.contains("book the shuttle"), "{}", page.body);
    assert!(!page.body.contains("granvilleisland.com"), "an http link is dropped");
    assert!(!page.body.contains("Build a draft"), "nothing wanted yet");
    let mut cards: Vec<String> = Vec::new();
    for i in ids(&page.body, &format!("/trips/{trip}/ideas/")) {
        if !cards.contains(&i) {
            cards.push(i);
        }
    }
    let titles: Vec<(Uuid, String)> =
        sqlx::query_as("SELECT id, title FROM ideas WHERE trip = $1 AND stop IS NULL ORDER BY created_at, id")
            .bind(tid)
            .fetch_all(&db.pool)
            .await
            .unwrap();
    assert_eq!(titles.len(), 4);
    let id_of = |t: &str| titles.iter().find(|x| x.1 == t).unwrap().0.to_string();
    let a = post_on(&app, &format!("/trips/{trip}/ideas/{}/keep", id_of("Stanley Park")), &[], &s, "wishlist").await;
    assert!(a.body.contains("Wanted: a draft will use it"), "{}", a.body);
    // The others in its group: one click puts them on Maybe, Undo takes
    // exactly those back.
    let stanley = id_of("Stanley Park");
    assert!(a.body.contains(&format!("/ideas/{stanley}/others-maybe")), "{}", a.body);
    assert!(a.body.contains("Put the other 1 in \u{201c}Vancouver outdoors\u{201d} on Maybe"), "{}", a.body);
    let a = post_on(&app, &format!("/trips/{trip}/ideas/{stanley}/others-maybe"), &[], &s, "wishlist").await;
    assert!(
        a.body.contains("1 from \u{201c}Vancouver outdoors\u{201d} on the Maybe shelf")
            && a.body.contains("maybe-count\">1</span>)"),
        "{}",
        a.body
    );
    let a = post_on(&app, &format!("/trips/{trip}/ideas/{stanley}/others-back"), &[], &s, "wishlist").await;
    assert!(a.body.contains("Back on the list") && !a.body.contains("maybe-count"), "{}", a.body);
    // From a Wishlist card, Maybe folds it to a stub with Undo; the totals
    // and the map come out of band; Undo brings the card back.
    let capilano = id_of("Capilano bridge");
    let a = post_on(&app, &format!("/trips/{trip}/ideas/{capilano}/maybe?from=wish"), &[], &s, "wishlist").await;
    assert!(
        a.body.starts_with(&format!("<li class=\"idea-stub\" id=\"idea-{capilano}\""))
            && a.body.contains("On the Maybe shelf: Capilano bridge")
            && a.body.contains(&format!("/ideas/{capilano}/restore?from=wish"))
            && a.body.contains("id=\"wish-totals\" hx-swap-oob")
            && a.body.contains("<div id=\"wish-map\" hx-swap-oob"),
        "{}",
        a.body
    );
    assert!(!a.body.contains("id=\"itinerary\""), "the list stays as it is");
    let a = post_on(&app, &format!("/trips/{trip}/ideas/{capilano}/restore?from=wish"), &[], &s, "wishlist").await;
    assert!(a.body.starts_with(&format!("<li class=\"idea\" id=\"idea-{capilano}\"")), "{}", a.body);
    // Want keeps the card in place, marked (its group has no one else
    // undecided, so no offer).
    let a = post_on(&app, &format!("/trips/{trip}/ideas/{capilano}/keep?from=wish"), &[], &s, "wishlist").await;
    assert!(
        a.body.starts_with("<li class=\"idea idea-kept\"")
            && a.body.contains("Wanted</span>")
            && !a.body.contains("others-maybe"),
        "{}",
        a.body
    );
    let a = post_on(&app, &format!("/trips/{trip}/ideas/{capilano}/restore?from=wish"), &[], &s, "wishlist").await;
    assert!(a.body.contains("Want</button>") && !a.body.contains("Wanted</span>"), "{}", a.body);
    let a = post_on(&app, &format!("/trips/{trip}/ideas/{capilano}/maybe"), &[], &s, "wishlist").await;
    assert!(a.body.contains("On the Maybe shelf") && a.body.contains("maybe-count\">1</span>)"), "{}", a.body);
    // On the shelf: Not for us folds to a stub whose Undo puts it back on
    // the shelf.
    let a = post_on(&app, &format!("/trips/{trip}/ideas/{capilano}/dismiss?from=shelf"), &[], &s, "wishlist").await;
    assert!(
        a.body.contains("Not for us: Capilano bridge")
            && a.body.contains(&format!("/ideas/{capilano}/maybe?from=shelf"))
            && a.body.contains("<span id=\"maybe-count\" hx-swap-oob=\"outerHTML\">0</span>"),
        "{}",
        a.body
    );
    let a = post_on(&app, &format!("/trips/{trip}/ideas/{capilano}/maybe?from=shelf"), &[], &s, "wishlist").await;
    assert!(
        a.body.starts_with(&format!("<li id=\"idea-{capilano}\""))
            && a.body.contains("Back to the list")
            && a.body.contains("maybe-count\" hx-swap-oob=\"outerHTML\">1</span>"),
        "{}",
        a.body
    );
    // Who is going, from the panel; the rest of the brief stays.
    let a = post_on(
        &app,
        &format!("/trips/{trip}/party"),
        &[("adults", "2"), ("children", "2"), ("ages", "")],
        &s,
        "wishlist",
    )
    .await;
    assert!(
        a.body.contains("Saved: 2 adults and 2 children.")
            && a.body.contains("<dt>Who</dt><dd>2 adults and 2 children</dd>"),
        "{}",
        a.body
    );
    assert!(a.body.contains("Sat 3 Jul, 2 nights in Kelowna"), "the fixed day stays");
    post_on(&app, &format!("/trips/{trip}/ideas/{}/keep", id_of("Lake Louise")), &[], &s, "wishlist").await;
    let a =
        post_on(&app, &format!("/trips/{trip}/ideas/{}/dismiss", id_of("Granville Island")), &[], &s, "wishlist").await;
    assert!(a.body.contains("2 wanted") && a.body.contains("Build a draft"), "{}", a.body);
    assert_eq!(cards.len(), 4);

    // The draft: the first one moves the family nights and is not saved;
    // the agent sends it again, kept.
    let a =
        post(&app, &format!("/trips/{trip}/ask"), &[("focus", "draft"), ("words", "DRAFT BC")], Some(&s), true).await;
    assert_eq!(a.status, StatusCode::OK, "{}", a.body);
    assert_eq!(settled(&db, last_run(&db).await).await, "done");
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM proposals WHERE trip = $1")
        .bind(tid)
        .fetch_one(&db.pool)
        .await
        .unwrap();
    assert_eq!(n, 1, "only the corrected draft is saved");
    assert!(seen.lock().unwrap().iter().any(|b| b.contains("The draft was not saved")));
    let page = get(&app, &format!("/trips/{trip}?view=route"), Some(&s)).await;
    assert!(page.body.contains("Add Kelowna, 2 nights after Vancouver (Family, fixed)"), "{}", page.body);
    assert!(page.body.contains("Stanley Park") && page.body.contains("on day 1"), "{}", page.body);
    assert!(
        page.body.contains("1 wanted idea left out") && page.body.contains("too short for the lake"),
        "{}",
        page.body
    );
    assert!(page.body.contains("The traveler turned i2 down"), "{}", page.body);
    let pid = ids(&page.body, "/proposals/")[0].clone();
    let a = post_on(&app, &format!("/trips/{trip}/proposals/{pid}/accept"), &[], &s, "route").await;
    assert!(a.body.contains("Accepted 5 changes"), "{}", a.body);
    let stops: Vec<(String, i16, Option<String>)> = sqlx::query_as(
        "SELECT s.name, s.nights, b.status FROM stops s LEFT JOIN bookings b ON b.stop = s.id \
         WHERE s.trip = $1 AND s.deleted_at IS NULL ORDER BY s.sort",
    )
    .bind(tid)
    .fetch_all(&db.pool)
    .await
    .unwrap();
    assert_eq!(
        stops,
        [
            ("Vancouver".to_string(), 2, None),
            ("Kelowna".to_string(), 2, Some("held".to_string())),
            ("Banff".to_string(), 1, None)
        ]
    );
    let placed: (String, Option<Uuid>) = sqlx::query_as("SELECT status, item FROM ideas WHERE id = $1")
        .bind(Uuid::parse_str(&id_of("Stanley Park")).unwrap())
        .fetch_one(&db.pool)
        .await
        .unwrap();
    assert_eq!(placed.0, "placed");
    let days = get(&app, &format!("/trips/{trip}?view=days"), Some(&s)).await;
    assert!(days.body.contains("Seawall and forest") && days.body.contains("Stanley Park"), "{}", days.body);
    let wish = get(&app, &format!("/trips/{trip}?view=wishlist"), Some(&s)).await;
    assert!(wish.body.contains("on the route"), "the fixed day is kept: {}", wish.body);
    assert!(wish.body.contains("Lake Louise") && !wish.body.contains("Granville Island"), "{}", wish.body);
    assert!(wish.body.contains("1 wanted</strong> · 1 on the days"), "{}", wish.body);
    assert!(wish.body.contains("maybe-count\">1</span>)") && wish.body.contains("Capilano bridge"), "{}", wish.body);

    // Second chances: with Vancouver and the bridge on the map, Vancouver's
    // light days offer the Maybe idea; Banff's (no place) does not.
    let owner: Uuid =
        sqlx::query_scalar("SELECT id FROM users WHERE email = 'ada@example.com'").fetch_one(&db.pool).await.unwrap();
    let (city, bridge) = (Uuid::new_v4(), Uuid::new_v4());
    for (id, name, lat, lon) in [(city, "Vancouver", 49.28, -123.12), (bridge, "Capilano", 49.34, -123.11)] {
        sqlx::query("INSERT INTO places (id, owner, name, lat, lon) VALUES ($1, $2, $3, $4, $5)")
            .bind(id)
            .bind(owner)
            .bind(name)
            .bind(lat)
            .bind(lon)
            .execute(&db.pool)
            .await
            .unwrap();
    }
    sqlx::query("UPDATE stops SET place = $2 WHERE trip = $1 AND name = 'Vancouver'")
        .bind(tid)
        .bind(city)
        .execute(&db.pool)
        .await
        .unwrap();
    sqlx::query("UPDATE ideas SET place = $2 WHERE trip = $1 AND title = 'Capilano bridge'")
        .bind(tid)
        .bind(bridge)
        .execute(&db.pool)
        .await
        .unwrap();
    let days = get(&app, &format!("/trips/{trip}?view=days"), Some(&s)).await;
    assert_eq!(days.body.matches("From your Maybe shelf").count(), 2, "Vancouver's two days: {}", days.body);
    assert!(days.body.contains("Capilano bridge <span class=\"meta\">about 7 km away"), "{}", days.body);
    let capilano = id_of("Capilano bridge");
    let day1 = ids(&days.body, "name=\"day\" value=\"")[0].clone();
    let a = post_on(&app, &format!("/trips/{trip}/ideas/{capilano}/place"), &[("day", &day1)], &s, "days").await;
    assert!(a.body.contains("Put Capilano bridge on day 1") && !a.body.contains("From your Maybe shelf"), "{}", a.body);
    db.drop().await;
}

/// A Hermes that misbehaves, by the words of the ask: `HANG` keeps a run
/// going forever (keepalives only) and holds it on Stop ("stopping");
/// `FORGET` forgets its run; `LATE` drops the stream halfway and finishes
/// on a new connection; `OOPS` answers 500 to everything about its run;
/// `RESUME` hangs until `resume` is set. `full` refuses new runs with 429.
#[derive(Clone, Default)]
struct Moody {
    runs: Arc<Mutex<std::collections::HashMap<String, String>>>,
    stops: Seen,
    last_ids: Seen,
    full: Arc<std::sync::atomic::AtomicBool>,
    resume: Arc<std::sync::atomic::AtomicBool>,
}

type Until = Arc<dyn Fn() -> Option<String> + Send + Sync>;

fn frame(e: &Value) -> String {
    format!("event: {}\nid: {}\ndata: {e}\n\n", e["event"].as_str().unwrap(), e["seq"])
}

/// `first`, then a keepalive every 50 ms until `until` gives the end.
fn forever(first: String, until: Until) -> axum::response::Response {
    let s = futures_util::stream::unfold((Some(first), false, until), |(first, done, until)| async move {
        if done {
            return None;
        }
        if let Some(f) = first {
            return Some((Ok::<_, std::convert::Infallible>(f), (None, false, until)));
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
        match until() {
            Some(end) => Some((Ok(end), (None, true, until))),
            None => Some((Ok(": keepalive\n\n".to_string()), (None, false, until))),
        }
    });
    ([(header::CONTENT_TYPE, "text/event-stream")], Body::from_stream(s)).into_response()
}

async fn moody_run(State(m): State<Moody>, h: HeaderMap, body: String) -> axum::response::Response {
    assert!(hermes_auth(&h));
    if m.full.load(std::sync::atomic::Ordering::SeqCst) {
        return (
            StatusCode::TOO_MANY_REQUESTS,
            axum::Json(
                json!({"error": {"message": "Too many concurrent runs (max 1)", "code": "rate_limit_exceeded"}}),
            ),
        )
            .into_response();
    }
    let kind = ["HANG", "FORGET", "LATE", "OOPS", "RESUME"].into_iter().find(|k| body.contains(k)).unwrap_or("PLAIN");
    let mut runs = m.runs.lock().unwrap();
    let id = format!("run-{}-{}", kind.to_lowercase(), runs.len());
    runs.insert(id.clone(), "running".into());
    (StatusCode::ACCEPTED, axum::Json(json!({"run_id": id, "status": "queued"}))).into_response()
}

async fn moody_events(State(m): State<Moody>, Path(id): Path<String>, h: HeaderMap) -> axum::response::Response {
    let last = h.get("last-event-id").and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
    m.last_ids.lock().unwrap().push(format!("{id}:{last}"));
    let tool = frame(&json!({"event": "tool.started", "seq": 1, "tool": "web_search"}));
    if id.starts_with("run-oops") {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    }
    if id.starts_with("run-late") {
        if last.is_empty() {
            // Half the answer, then the stream drops without an end.
            let d = frame(&json!({"event": "message.delta", "seq": 1, "delta": "Part one. "}));
            return ([(header::CONTENT_TYPE, "text/event-stream")], d).into_response();
        }
        assert_eq!(last, "1", "picked up after the last event seen");
        let d = frame(&json!({"event": "message.delta", "seq": 2, "delta": "Part two."}));
        let end = frame(&json!({"event": "run.completed", "seq": 3, "output": ""}));
        m.runs.lock().unwrap().insert(id, "completed".into());
        return ([(header::CONTENT_TYPE, "text/event-stream")], format!("{d}{end}")).into_response();
    }
    if id.starts_with("run-resume") {
        let r = m.resume.clone();
        return forever(
            tool,
            Arc::new(move || {
                r.load(std::sync::atomic::Ordering::SeqCst).then(|| {
                    frame(&json!({"event": "run.completed", "seq": 2, "output": "Followed again after a restart."}))
                })
            }),
        );
    }
    // HANG and FORGET: alive, never moving.
    forever(tool, Arc::new(|| None))
}

async fn moody_status(State(m): State<Moody>, Path(id): Path<String>) -> axum::response::Response {
    if id.starts_with("run-forget") {
        return (
            StatusCode::NOT_FOUND,
            axum::Json(json!({"error": {"message": "Run not found", "code": "run_not_found"}})),
        )
            .into_response();
    }
    if id.starts_with("run-oops") {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    }
    let status = m.runs.lock().unwrap().get(&id).cloned();
    match status {
        Some(s) => axum::Json(json!({"object": "hermes.run", "run_id": id, "status": s, "output": ""})).into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn moody_stop(State(m): State<Moody>, Path(id): Path<String>) -> axum::response::Response {
    m.stops.lock().unwrap().push(id.clone());
    if id.starts_with("run-oops") {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    }
    // A HANG run is inside a model call: Hermes cannot let go yet.
    let mut runs = m.runs.lock().unwrap();
    let next = if id.starts_with("run-hang") { "stopping" } else { "cancelled" };
    runs.insert(id.clone(), next.into());
    axum::Json(json!({"run_id": id, "status": "stopping"})).into_response()
}

async fn moody() -> (String, Moody) {
    let m = Moody::default();
    let app = Router::new()
        .route("/v1/capabilities", routing::get(hermes_caps))
        .route("/api/sessions", routing::post(hermes_session))
        .route("/v1/runs", routing::post(moody_run))
        .route("/v1/runs/{id}", routing::get(moody_status))
        .route("/v1/runs/{id}/events", routing::get(moody_events))
        .route("/v1/runs/{id}/stop", routing::post(moody_stop))
        .with_state(m.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (format!("http://{addr}"), m)
}

fn short_waits() -> Waits {
    Waits {
        first_byte: Duration::from_secs(2),
        between: Duration::from_secs(1),
        status_every: Duration::from_millis(200),
        reconnect: Duration::from_millis(50),
    }
}

async fn until(db: &Db, sql: &'static str, run: Uuid) {
    for _ in 0..200 {
        let ok: bool = sqlx::query_scalar(sql).bind(run).fetch_one(&db.pool).await.unwrap();
        if ok {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("never true: {sql}");
}

#[tokio::test]
async fn stuck_asks_are_seen_stopped_and_followed_again() {
    let Some(db) = Db::new().await else { return };
    let (url, m) = moody().await;
    let mut desk = Desk::new(Sources::default()).unwrap();
    desk.waits = short_waits();
    let desk = Arc::new(desk);
    let app =
        router(AppState { cookie_secure: false, desk: desk.clone(), ..AppState::new(db.pool.clone(), &[9u8; 32]) });
    users::create(&db.pool, "ada@example.com", Role::User).await.unwrap();
    users::set_password(&db.pool, "ada@example.com", "correct horse battery").await.unwrap();
    let s = post(&app, "/login", &[("email", "ada@example.com"), ("password", "correct horse battery")], None, false)
        .await
        .session()
        .unwrap();
    let trip = import(&app, &s).await;
    let trip2 = import(&app, &s).await;
    post(
        &app,
        "/settings/agents",
        &[
            ("name", "Hermes"),
            ("kind", "hermes"),
            ("base_url", &url),
            ("key", "hermes-key"),
            ("location", "local"),
            ("sees", "defaults"),
        ],
        Some(&s),
        false,
    )
    .await;
    let ask = |t: String, focus: &'static str, words: &'static str| {
        let (app, s) = (app.clone(), s.clone());
        async move { post(&app, &format!("/trips/{t}/ask"), &[("focus", focus), ("words", words)], Some(&s), true).await }
    };

    // A run that hangs: the panel shows how long, the last progress and
    // what Hermes says, with no deadline.
    ask(trip.clone(), "wishlist", "HANG please").await;
    let hang = last_run(&db).await;
    until(&db, "SELECT remote_status = 'running' FROM agent_runs WHERE id = $1", hang).await;
    let panel = get(&app, &format!("/trips/{trip}?ask=wishlist"), Some(&s)).await;
    assert!(panel.body.contains("Working less than a minute · last progress"), "{}", panel.body);
    assert!(panel.body.contains("Hermes used web_search") && panel.body.contains("Hermes says it is running."));

    // Another ask on the trip: the ask in the way, with Stop it and send mine.
    let busy = ask(trip.clone(), "draft", "LATE draft").await;
    assert!(busy.body.contains("already working on this trip"), "{}", busy.body);
    assert!(busy.body.contains("the Wishlist") && busy.body.contains("HANG please"));
    assert!(busy.body.contains(&format!("/runs/{hang}/stop-and-ask")) && busy.body.contains(">LATE draft</textarea>"));
    let a = post(
        &app,
        &format!("/trips/{trip}/runs/{hang}/stop-and-ask"),
        &[("focus", "draft"), ("words", "LATE draft")],
        Some(&s),
        true,
    )
    .await;
    assert_eq!(a.status, StatusCode::OK, "{}", a.body);
    assert!(m.stops.lock().unwrap().iter().any(|x| x.starts_with("run-hang")), "Hermes told to stop");
    // The new ask lost its stream halfway and was picked up again.
    let late = last_run(&db).await;
    assert_ne!(late, hang);
    assert_eq!(settled(&db, late).await, "done");
    let note: String =
        sqlx::query_scalar("SELECT note FROM agent_runs WHERE id = $1").bind(late).fetch_one(&db.pool).await.unwrap();
    assert!(note.contains("Part one. Part two."), "{note}");
    assert!(m.last_ids.lock().unwrap().iter().any(|x| x.starts_with("run-late") && x.ends_with(":1")));

    // Hermes did not let go of the hung run: said so, with Check again.
    let panel = get(&app, &format!("/trips/{trip}?ask=wishlist&run={hang}"), Some(&s)).await;
    assert!(panel.body.contains("Hermes has not let go of this run yet. Hermes is stopping it."), "{}", panel.body);
    assert!(panel.body.contains(&format!("/runs/{hang}/check")));
    let hung = m.runs.lock().unwrap().keys().find(|k| k.starts_with("run-hang")).cloned().unwrap();
    m.runs.lock().unwrap().insert(hung, "cancelled".into());
    let a = post(&app, &format!("/trips/{trip}/runs/{hang}/check"), &[], Some(&s), true).await;
    assert!(a.body.contains("Hermes stopped it too.") && !a.body.contains("/check"), "{}", a.body);

    // Hermes forgot a run: the ask ends with that, not with a wait.
    ask(trip.clone(), "wishlist", "FORGET me").await;
    let forget = last_run(&db).await;
    assert_eq!(settled(&db, forget).await, "failed");
    let err: String = sqlx::query_scalar("SELECT error FROM agent_runs WHERE id = $1")
        .bind(forget)
        .fetch_one(&db.pool)
        .await
        .unwrap();
    assert!(err.contains("Hermes no longer knows this run"), "{err}");
    assert!(!m.stops.lock().unwrap().iter().any(|x| x.starts_with("run-forget")), "nothing to stop");

    // An ask that fails while Hermes may still hold its run: Hermes is told.
    ask(trip.clone(), "wishlist", "OOPS").await;
    let oops = last_run(&db).await;
    assert_eq!(settled(&db, oops).await, "failed");
    for _ in 0..100 {
        if m.stops.lock().unwrap().iter().any(|x| x.starts_with("run-oops")) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(m.stops.lock().unwrap().iter().any(|x| x.starts_with("run-oops")), "Hermes hears every end");

    // Hermes is full: the asks it still runs for Tabidachi, each with Stop.
    ask(trip2.clone(), "wishlist", "HANG on trip two").await;
    let other = last_run(&db).await;
    until(&db, "SELECT remote_status = 'running' FROM agent_runs WHERE id = $1", other).await;
    m.full.store(true, std::sync::atomic::Ordering::SeqCst);
    ask(trip.clone(), "wishlist", "A third").await;
    let refused = last_run(&db).await;
    assert_eq!(settled(&db, refused).await, "failed");
    let panel = get(&app, &format!("/trips/{trip}?ask=wishlist&run={refused}"), Some(&s)).await;
    assert!(panel.body.contains("Hermes is running as many asks as it takes at once"), "{}", panel.body);
    assert!(panel.body.contains("What Hermes still runs for you") && panel.body.contains("HANG on trip two"));
    assert!(panel.body.contains(&format!("/runs/{other}/release")));
    let a = post(&app, &format!("/trips/{trip2}/runs/{other}/release"), &[], Some(&s), true).await;
    assert!(a.body.contains("Stop sent.") && a.body.contains(&format!("held-{other}")), "{}", a.body);
    assert_eq!(settled(&db, other).await, "stopped");
    m.full.store(false, std::sync::atomic::Ordering::SeqCst);

    // A restart: the ask follows the same Hermes run again; nothing stopped.
    ask(trip2.clone(), "wishlist", "RESUME after").await;
    let resumed = last_run(&db).await;
    until(&db, "SELECT remote_run IS NOT NULL FROM agent_runs WHERE id = $1", resumed).await;
    let task = desk.running.lock().unwrap().remove(&resumed).expect("its task");
    task.abort.abort();
    m.resume.store(true, std::sync::atomic::Ordering::SeqCst);
    let mut desk2 = Desk::new(Sources::default()).unwrap();
    desk2.waits = short_waits();
    let app2 =
        router(AppState { cookie_secure: false, desk: Arc::new(desk2), ..AppState::new(db.pool.clone(), &[9u8; 32]) });
    get(&app2, &format!("/trips/{trip2}?ask=wishlist"), Some(&s)).await;
    assert_eq!(settled(&db, resumed).await, "done");
    let note: String = sqlx::query_scalar("SELECT note FROM agent_runs WHERE id = $1")
        .bind(resumed)
        .fetch_one(&db.pool)
        .await
        .unwrap();
    assert!(note.contains("Followed again after a restart."), "{note}");
    assert!(!m.stops.lock().unwrap().iter().any(|x| x.starts_with("run-resume")));

    db.drop().await;
}
