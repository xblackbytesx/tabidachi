//! The agent panel (AGENTS.md, milestone 4, "The panel"): opened as the
//! sheet from what you are looking at, with preset asks you can edit, the
//! run as it streams (server-sent events of rendered HTML, inserted by
//! app.js), and "What it was sent".

use std::collections::HashMap;
use std::convert::Infallible;
use std::time::Duration;

use askama::Template;
use axum::Form;
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Redirect, Response};
use serde::Deserialize;
use serde_json::Value;
use tabidachi_core::agent::Focus;
use tabidachi_core::trip::Trip;
use uuid::Uuid;

use super::session::WebUser;
use super::{Nav, html, is_htmx};
use crate::AppState;
use crate::desk::agents::{self, Agent};
use crate::desk::hermes;
use crate::desk::run::{self, Line, Live, Question, StartError, Transcript};
use crate::error::Error;
use crate::trips;

type Page = Result<Response, Error>;

pub struct AgentOption {
    pub id: Uuid,
    pub name: String,
    pub selected: bool,
}

pub struct LineView {
    pub class: &'static str,
    pub text: String,
}

pub struct QuestionView {
    pub question: String,
    pub answers: Vec<(usize, String)>,
    pub chosen: Option<String>,
}

/// One run as the panel shows it.
pub struct RunView {
    pub trip: Uuid,
    pub id: Uuid,
    pub agent: String,
    pub ask: String,
    pub status: String,
    pub status_label: &'static str,
    pub paragraphs: Vec<String>,
    pub lines: Vec<LineView>,
    pub error: Option<String>,
    pub question: Option<QuestionView>,
    pub live: bool,
    pub when: String,
    /// The panel's address, fetched again when the run ends.
    pub panel: String,
    /// While it runs: "Working 1 h 12 min · last progress 40 min ago: ...".
    pub working: String,
    /// What Hermes last said about its run, as a sentence; empty for none.
    pub remote: String,
    /// Hermes still holds the run after the ask ended: offer "Check again".
    pub held: bool,
}

/// An ask Hermes still runs for this person, listed when Hermes is full.
pub struct HeldView {
    pub trip: Uuid,
    pub id: Uuid,
    pub ask: String,
    pub trip_title: String,
    pub says: &'static str,
}

#[derive(Template)]
#[template(path = "_held.html")]
pub struct HeldPart {
    pub h: HeldView,
    pub stopped: bool,
}

/// The agent column (AGENTS.md, "Trip layout plan"): from 72rem a third
/// column on a trip, folded to a rail on request; narrower, the panel is
/// an overlay shown only when asked for (`resting` hides it there).
pub struct DeskView {
    pub trip: Uuid,
    pub open: bool,
    pub resting: bool,
    /// An ask is working or waiting for an answer on the trip: the rail's dot.
    pub busy: bool,
    pub s: Option<AskSheet>,
}

#[derive(Template)]
#[template(path = "_desk.html")]
pub struct DeskPart {
    pub d: DeskView,
}

/// Whether an ask is working or waiting on the trip, and on what.
async fn going(st: &AppState, trip: Uuid) -> Result<Option<(String, Option<Uuid>)>, sqlx::Error> {
    sqlx::query_as(
        "SELECT focus_kind, focus_id FROM agent_runs WHERE trip = $1 AND status IN ('running', 'asking') \
         ORDER BY started_at DESC LIMIT 1",
    )
    .bind(trip)
    .fetch_optional(&st.pool)
    .await
}

/// The column as an answer to an explicit ask: open and shown.
async fn shown(st: &AppState, trip: Uuid, sheet: AskSheet) -> Page {
    let busy = going(st, trip).await?.is_some();
    html(DeskPart { d: DeskView { trip, open: true, resting: false, busy, s: Some(sheet) } })
}

/// The column as the trip page opens it: the ask that is going, else the
/// tab's panel, resting (an overlay below 72rem only when asked for).
pub async fn resting(st: &AppState, user: &WebUser, trip: &Trip, tab: &str, open: bool) -> Result<DeskView, Error> {
    let going = going(st, trip.id).await?;
    let focus = going.as_ref().and_then(|(k, on)| Focus::parse(k, *on)).unwrap_or(match tab {
        "wishlist" => Focus::Wishlist,
        "route" => Focus::Route,
        _ => Focus::Trip,
    });
    let s = ask_sheet(st, user, trip, focus, None, None).await?;
    Ok(DeskView { trip: trip.id, open, resting: true, busy: going.is_some(), s })
}

#[derive(Deserialize)]
pub struct FoldForm {
    open: Option<String>,
}

/// Open or fold the column; remembered on the account.
pub async fn fold(
    State(st): State<AppState>,
    user: WebUser,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
    Form(f): Form<FoldForm>,
) -> Page {
    let trip = trips::owned(&st.pool, user.account.id, id).await?.ok_or(Error::NotFound)?;
    let open = f.open.as_deref() == Some("1");
    sqlx::query("UPDATE users SET desk_open = $2 WHERE id = $1")
        .bind(user.account.id)
        .bind(open)
        .execute(&st.pool)
        .await?;
    if !is_htmx(&headers) {
        return Ok(Redirect::to(&format!("/trips/{id}")).into_response());
    }
    let tab = super::trip::tab_name(&headers, &trip);
    html(DeskPart { d: resting(&st, &user, &trip, tab, open).await? })
}

/// The ask in the way of a new one, with what to do about it.
pub struct Blocked {
    pub run: RunView,
    /// Where it was asked: "the Wishlist".
    pub place: &'static str,
}

#[derive(Template)]
#[template(path = "_run.html")]
pub struct RunPart {
    pub r: RunView,
}

pub struct RunRow {
    pub id: Uuid,
    pub ask: String,
    pub agent: String,
    pub status_label: &'static str,
    pub when: String,
}

pub struct AskSheet {
    pub trip: Uuid,
    pub focus: &'static str,
    pub on: Option<Uuid>,
    pub about: String,
    pub agents: Vec<AgentOption>,
    pub agent: Option<AgentInfo>,
    pub presets: Vec<String>,
    pub run: Option<RunView>,
    pub earlier: Vec<RunRow>,
    /// An ask refused because another runs: that one, and the words.
    pub blocked: Option<Box<Blocked>>,
    pub words: String,
    /// Hermes was full: the asks it still runs for this person. None when
    /// the shown run was not refused for that.
    pub held: Option<Vec<HeldView>>,
    /// Proposals waiting for a decision (AGENTS.md, "Calm trip view plan").
    pub waiting: Vec<ProposalBar>,
    /// On a stop: its ideas, as cards in the column.
    pub ideas: Vec<IdeaCard>,
    /// On the whole trip: the stops with ideas waiting.
    pub idea_stops: Vec<IdeaStop>,
}

/// A stop with ideas waiting, for the whole trip's panel.
pub struct IdeaStop {
    pub id: Uuid,
    pub name: String,
    pub count: usize,
}

impl AskSheet {
    /// The open changes over all waiting proposals.
    pub fn changes(&self) -> usize {
        self.waiting.iter().map(|p| p.open).sum()
    }
}

impl DeskView {
    pub fn changes(&self) -> usize {
        self.s.as_ref().map_or(0, |s| s.changes())
    }

    /// For the empty "Waiting for you" a column without a panel still has.
    pub fn none_waiting(&self) -> &'static [ProposalBar] {
        &[]
    }
}

pub struct AgentInfo {
    pub name: String,
    pub facts: String,
    pub warning: &'static str,
}

fn status_label(s: &str) -> &'static str {
    match s {
        "running" => "Working",
        "asking" => "Waiting for your answer",
        "done" => "Done",
        "failed" => "Did not finish",
        "stopped" => "Stopped",
        _ => "",
    }
}

fn paragraphs(text: &str) -> Vec<String> {
    tabidachi_core::agent::proposal::prose_of(text)
        .split("\n\n")
        .map(|p| p.trim().to_string())
        .filter(|p| !p.is_empty())
        .collect()
}

fn line_views(lines: &[Line]) -> Vec<LineView> {
    lines
        .iter()
        .map(|l| match l {
            Line::Tool(t) => LineView { class: "run-line", text: t.clone() },
            Line::Refused(t) => LineView { class: "run-line run-refused", text: t.clone() },
            Line::Declined(t) => LineView { class: "run-line run-refused", text: t.clone() },
            Line::Result(t) => LineView { class: "run-line run-result", text: t.clone() },
        })
        .collect()
}

/// What a focus is called in the panel, and its presets.
fn about(trip: &Trip, focus: Focus) -> Option<(String, Vec<String>)> {
    Some(match focus {
        Focus::Trip => (
            "the whole trip".into(),
            vec![
                "Look over the trip: anything missing, or a day that is too full?".into(),
                "Day trip ideas from the places where I stay".into(),
                "Find photos for the stops and plans without one".into(),
            ],
        ),
        Focus::Route => {
            let mut p = Vec::new();
            if trip.route().is_empty() {
                p.push("Suggest a route".to_string());
            } else {
                p.push("Is this route realistic?".into());
                p.push("Fewer hotel changes".into());
            }
            if let Some(n) = trip.brief.nights {
                p.push(match trip.brief.nights_max {
                    Some(m) => format!("Fit it into {n} to {m} nights"),
                    None => format!("Fit it into about {n} nights"),
                });
            }
            p.push("Add a base for day trips".into());
            ("the route".into(), p)
        }
        Focus::Wishlist => {
            let mut p = vec!["Ideas along the way".to_string(), "More like the ones I want".into()];
            if let Some(f) = trip.brief.fixed.first() {
                p.push(format!("Day trips from {}", f.place_name));
            }
            p.push("Something for a rainy day".into());
            ("the wishlist".into(), p)
        }
        Focus::Draft => (
            "a first draft".into(),
            vec!["Build a draft from the ideas I want".into(), "Build a slow draft: fewer hotel changes".into()],
        ),
        Focus::Stop(s) => {
            let n = trip.stop(s).filter(|s| !s.deleted)?.name.trim().to_string();
            (
                n.clone(),
                vec![
                    format!("Ideas for {n} that fit me"),
                    "Things to do near where I stay".into(),
                    format!("A rainy day in {n}"),
                    "Where to eat near where I stay".into(),
                ],
            )
        }
        Focus::Day(d) => {
            let day = trip.ordered_days().into_iter().find(|x| x.id == d)?;
            let name = match trip.date_of(day) {
                Some(date) => format!("Day {}, {}", day.index + 1, date.strftime("%a %-d %b")),
                None => format!("Day {}", day.index + 1),
            };
            (
                name,
                vec![
                    "Fill this day".into(),
                    "Fill the afternoon".into(),
                    "Something for the evening".into(),
                    "A slower version of this day".into(),
                ],
            )
        }
        Focus::Item(i) => {
            let t = trip.item(i).filter(|i| !i.deleted)?.title.trim().to_string();
            (
                t.clone(),
                vec![
                    format!("Alternatives to {t}"),
                    format!("What else is near {t}"),
                    format!("Where to eat near {t}"),
                ],
            )
        }
    })
}

#[derive(sqlx::FromRow)]
struct RunDbRow {
    id: Uuid,
    agent_name: String,
    ask: String,
    status: String,
    error: Option<String>,
    note: String,
    question: Option<Value>,
    started_at: jiff_sqlx::Timestamp,
    focus_kind: String,
    focus_id: Option<Uuid>,
    agent: Option<Uuid>,
    remote_status: String,
}

async fn run_rows(st: &AppState, trip: Uuid, focus: Focus) -> Result<Vec<RunDbRow>, sqlx::Error> {
    sqlx::query_as(
        "SELECT id, agent_name, ask, status, error, note, question, started_at, focus_kind, focus_id, agent, \
         remote_status FROM agent_runs \
         WHERE trip = $1 AND focus_kind = $2 AND focus_id IS NOT DISTINCT FROM $3 ORDER BY started_at DESC, id LIMIT 12",
    )
    .bind(trip)
    .bind(focus.as_str())
    .bind(focus.id())
    .fetch_all(&st.pool)
    .await
}

async fn run_row(st: &AppState, run: Uuid) -> Result<Option<RunDbRow>, sqlx::Error> {
    sqlx::query_as(
        "SELECT id, agent_name, ask, status, error, note, question, started_at, focus_kind, focus_id, agent, \
         remote_status FROM agent_runs WHERE id = $1",
    )
    .bind(run)
    .fetch_optional(&st.pool)
    .await
}

/// "12 min", "1 h 12 min", "less than a minute".
fn span(from: jiff::Timestamp, to: jiff::Timestamp) -> String {
    let m = to.duration_since(from).as_secs().max(0) / 60;
    match m {
        0 => "less than a minute".into(),
        1..60 => format!("{m} min"),
        _ if m % 60 == 0 => format!("{} h", m / 60),
        _ => format!("{} h {} min", m / 60, m % 60),
    }
}

/// The progress line of a run going on.
fn working(l: &Live, now: jiff::Timestamp) -> String {
    let long = span(l.since, now);
    match l.progress_at {
        None => format!("Working {long} · nothing from the agent yet"),
        Some(at) if l.progress.is_empty() => format!("Working {long} · last progress {} ago", span(at, now)),
        Some(at) => format!("Working {long} · last progress {} ago: {}", span(at, now), l.progress),
    }
}

/// What Hermes last said, for an ask that ended: empty unless Hermes still
/// holds the run (`held`) or stopped it after a Stop.
fn after_end(status: &str, word: &str) -> (String, bool) {
    if word.is_empty() || status == "running" {
        return (String::new(), false);
    }
    if !hermes::ended(word) {
        return (
            format!(
                "Hermes has not let go of this run yet. {} It may be inside a model call; if it stays this way, \
                 restarting Hermes ends it.",
                hermes::says(word)
            ),
            true,
        );
    }
    match (status, word) {
        ("stopped", "cancelled" | "interrupted") => ("Hermes stopped it too.".into(), false),
        _ => (String::new(), false),
    }
}

fn place_of(kind: &str) -> &'static str {
    match kind {
        "trip" => "the whole trip",
        "route" => "the Route",
        "wishlist" => "the Wishlist",
        "draft" => "the first draft",
        "stop" => "a stop",
        "day" => "a day",
        _ => "a plan",
    }
}

fn when(t: jiff::Timestamp, tz: &jiff::tz::TimeZone) -> String {
    t.to_zoned_datetime(tz.clone()).strftime("%-d %b, %H:%M").to_string()
}

fn view_of(st: &AppState, trip: Uuid, row: &RunDbRow, tz: &jiff::tz::TimeZone) -> RunView {
    let RunDbRow { id, agent_name, ask, status, error, note, question, started_at, focus_kind, focus_id, .. } = row;
    let live: Option<Live> = st.desk.running.lock().ok().and_then(|m| m.get(id).map(|r| r.live.borrow().clone()));
    let q: Option<Question> = question.clone().and_then(|q| serde_json::from_value(q).ok());
    let (text, lines) = match &live {
        Some(l) => (l.note.clone(), l.lines.clone()),
        None => (note.clone(), Vec::new()),
    };
    let going = live.as_ref().filter(|_| status == "running");
    let (remote, held) = match going {
        Some(l) => (hermes::says(&l.remote).to_string(), false),
        None => after_end(status, &row.remote_status),
    };
    RunView {
        trip,
        id: *id,
        agent: agent_name.clone(),
        ask: ask.clone(),
        status: status.clone(),
        status_label: status_label(status),
        paragraphs: paragraphs(&text),
        lines: line_views(&lines),
        error: error.clone(),
        question: q.map(|q| QuestionView {
            chosen: q.chosen.and_then(|c| q.answers.get(c).cloned()),
            answers: q.answers.into_iter().enumerate().collect(),
            question: q.question,
        }),
        live: going.is_some(),
        when: when(started_at.to_jiff(), tz),
        panel: panel_url(trip, focus_kind, *focus_id, *id),
        working: going.map(|l| working(l, jiff::Timestamp::now())).unwrap_or_default(),
        remote,
        held,
    }
}

/// The asks Hermes still runs for this person on an agent, as Hermes
/// says now; those it no longer holds are marked so.
async fn held_by(st: &AppState, user: Uuid, agent: Uuid) -> Result<Vec<HeldView>, Error> {
    let Some(a) = agents::get(&st.pool, user, agent).await? else { return Ok(Vec::new()) };
    let key = agents::key(&st.pool, &st.secrets, user, a.id).await?;
    let ep = hermes::Endpoint { base: &a.base_url, key: key.as_deref() };
    let rows: Vec<(Uuid, Uuid, String, String, String)> = sqlx::query_as(
        "SELECT r.id, r.trip, r.ask, t.title, r.remote_run FROM agent_runs r JOIN trips t ON t.id = r.trip \
         WHERE r.user_id = $1 AND r.agent = $2 AND r.remote_run IS NOT NULL \
         AND r.remote_status NOT IN ('completed', 'failed', 'cancelled', 'interrupted', 'gone') \
         ORDER BY r.started_at DESC LIMIT 10",
    )
    .bind(user)
    .bind(agent)
    .fetch_all(&st.pool)
    .await?;
    let mut out = Vec::new();
    for (id, trip, ask, trip_title, remote) in rows {
        let Ok(state) = hermes::status(&st.desk.client, &ep, &remote).await else { continue };
        run::set_remote(&st.pool, id, state.word()).await;
        if let hermes::State::Active(w) = &state {
            out.push(HeldView { trip, id, ask, trip_title, says: hermes::says(w) });
        }
    }
    Ok(out)
}

/// The lines of a finished run come from its transcript.
async fn with_lines(st: &AppState, user: Uuid, mut v: RunView) -> RunView {
    if !v.live
        && v.lines.is_empty()
        && let Ok(Some(t)) = run::transcript(st, user, v.trip, v.id).await
    {
        v.lines = line_views(&t.lines);
    }
    v
}

pub async fn ask_sheet(
    st: &AppState,
    user: &WebUser,
    trip: &Trip,
    focus: Focus,
    agent: Option<Uuid>,
    run: Option<Uuid>,
) -> Result<Option<AskSheet>, Error> {
    let Some((about, mut presets)) = about(trip, focus) else { return Ok(None) };
    if st.photos.is_none() {
        presets.retain(|p| !p.starts_with("Find photos"));
    }
    run::settle(st, trip.id).await?;
    let list = agents::list(&st.pool, user.account.id).await?;
    let chosen: Option<&Agent> = agent.and_then(|a| list.iter().find(|x| x.id == a)).or(list.first());
    let tz = &user.account.tz;
    let rows = run_rows(st, trip.id, focus).await?;
    // The run shown: the one asked for, else one still going or waiting.
    let current = rows
        .iter()
        .find(|r| Some(r.id) == run)
        .or_else(|| rows.iter().find(|r| r.status == "running" || r.status == "asking"));
    let run_view = match current {
        Some(r) => Some(with_lines(st, user.account.id, view_of(st, trip.id, r, tz)).await),
        None => None,
    };
    let held = match current {
        Some(r) if r.error.as_deref().is_some_and(|e| e.starts_with(hermes::FULL)) => match r.agent {
            Some(a) => Some(held_by(st, user.account.id, a).await?),
            None => Some(Vec::new()),
        },
        _ => None,
    };
    let shown = run_view.as_ref().map(|r| r.id);
    let waiting = bars(
        trip,
        &crate::desk::ideas::pending(&st.pool, trip.id).await?,
        crate::photos::picks(&st.pool, trip.id).await?,
    );
    let ideas = match focus {
        Focus::Stop(s) => super::trip::stop_ideas(st, user.account.id, trip.id, s).await?,
        _ => Vec::new(),
    };
    let idea_stops = match focus {
        Focus::Trip => {
            let board = crate::desk::ideas::board(&st.pool, trip.id).await?;
            trip.route()
                .iter()
                .map(|s| IdeaStop {
                    id: s.id,
                    name: s.name.trim().to_string(),
                    count: board.iter().filter(|c| c.stop == Some(s.id) && c.status != "placed").count(),
                })
                .filter(|s| s.count > 0)
                .collect()
        }
        _ => Vec::new(),
    };
    Ok(Some(AskSheet {
        trip: trip.id,
        focus: focus.as_str(),
        on: focus.id(),
        about,
        agents: list
            .iter()
            .map(|a| AgentOption { id: a.id, name: a.name.clone(), selected: Some(a.id) == chosen.map(|c| c.id) })
            .collect(),
        agent: chosen.map(|a| AgentInfo { name: a.name.clone(), facts: a.facts(), warning: a.warning() }),
        presets,
        run: run_view,
        earlier: rows
            .iter()
            .filter(|r| Some(r.id) != shown)
            .map(|r| RunRow {
                id: r.id,
                ask: r.ask.clone(),
                agent: r.agent_name.clone(),
                status_label: status_label(&r.status),
                when: when(r.started_at.to_jiff(), tz),
            })
            .collect(),
        blocked: None,
        words: String::new(),
        held,
        waiting,
        ideas,
        idea_stops,
    }))
}

#[derive(Deserialize)]
pub struct AskQuery {
    focus: String,
    on: Option<Uuid>,
    agent: Option<Uuid>,
    run: Option<Uuid>,
}

fn panel_url(trip: Uuid, kind: &str, on: Option<Uuid>, run: Uuid) -> String {
    let on = on.map(|o| format!("&on={o}")).unwrap_or_default();
    format!("/trips/{trip}/ask?focus={kind}{on}&run={run}")
}

fn focus_of(kind: &str, on: Option<Uuid>) -> Result<Focus, Error> {
    Focus::parse(kind, on).ok_or(Error::NotFound)
}

fn page_url(trip: Uuid, focus: Focus, run: Option<Uuid>) -> String {
    let mut u = format!("/trips/{trip}?ask={}", focus.as_str());
    if let Some(on) = focus.id() {
        u.push_str(&format!("&on={on}"));
    }
    if let Some(r) = run {
        u.push_str(&format!("&run={r}"));
    }
    u
}

/// The panel: a fragment for HTMX, the trip page with it open otherwise.
pub async fn panel(
    State(st): State<AppState>,
    user: WebUser,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
    Query(q): Query<AskQuery>,
) -> Page {
    let focus = focus_of(&q.focus, q.on)?;
    if !is_htmx(&headers) {
        return Ok(Redirect::to(&page_url(id, focus, q.run)).into_response());
    }
    let trip = trips::owned(&st.pool, user.account.id, id).await?.ok_or(Error::NotFound)?;
    let sheet = ask_sheet(&st, &user, &trip, focus, q.agent, q.run).await?.ok_or(Error::NotFound)?;
    shown(&st, id, sheet).await
}

async fn answer_panel(
    st: &AppState,
    user: &WebUser,
    headers: &HeaderMap,
    trip: Uuid,
    focus: Focus,
    run: Option<Uuid>,
) -> Page {
    if !is_htmx(headers) {
        return Ok(Redirect::to(&page_url(trip, focus, run)).into_response());
    }
    let t = trips::owned(&st.pool, user.account.id, trip).await?.ok_or(Error::NotFound)?;
    let sheet = ask_sheet(st, user, &t, focus, None, run).await?.ok_or(Error::NotFound)?;
    shown(st, trip, sheet).await
}

fn start_error(e: StartError) -> Error {
    match e {
        StartError::NotFound => Error::NotFound,
        StartError::Refused(m) => Error::BadRequest(m),
        StartError::Busy(_) => {
            Error::BadRequest("An agent is already working on this trip; wait for it or stop it.".into())
        }
        StartError::Db(e) => Error::Db(e),
    }
}

pub async fn ask(
    State(st): State<AppState>,
    user: WebUser,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
    Form(f): Form<HashMap<String, String>>,
) -> Page {
    let on = f.get("on").and_then(|v| v.parse().ok());
    let focus = focus_of(f.get("focus").map(String::as_str).unwrap_or(""), on)?;
    let agent = f.get("agent").and_then(|v| v.parse().ok());
    let words = f.get("words").map(String::as_str).unwrap_or("");
    match run::start(&st, user.account.id, id, agent, focus, words).await {
        Ok(run) => answer_panel(&st, &user, &headers, id, focus, Some(run)).await,
        Err(StartError::Busy(other)) => blocked_panel(&st, &user, &headers, id, focus, agent, words, other).await,
        Err(e) => Err(start_error(e)),
    }
}

/// The panel when an ask is refused because another runs on the trip:
/// that ask, with Stop it and Stop it and send mine.
#[allow(clippy::too_many_arguments)]
async fn blocked_panel(
    st: &AppState,
    user: &WebUser,
    headers: &HeaderMap,
    trip: Uuid,
    focus: Focus,
    agent: Option<Uuid>,
    words: &str,
    other: Uuid,
) -> Page {
    if !is_htmx(headers) {
        return Ok(Redirect::to(&page_url(trip, focus, Some(other))).into_response());
    }
    let t = trips::owned(&st.pool, user.account.id, trip).await?.ok_or(Error::NotFound)?;
    let mut sheet = ask_sheet(st, user, &t, focus, agent, None).await?.ok_or(Error::NotFound)?;
    if let Some(row) = run_row(st, other).await? {
        let place = place_of(&row.focus_kind);
        let v = view_of(st, trip, &row, &user.account.tz);
        // Shown once, in the notice, not again below it.
        if sheet.run.as_ref().is_some_and(|r| r.id == other) {
            sheet.run = None;
        }
        sheet.blocked = Some(Box::new(Blocked { run: v, place }));
    }
    sheet.words = words.to_string();
    shown(st, trip, sheet).await
}

/// Stops the ask in the way, then sends the new words; nothing queues.
pub async fn stop_and_ask(
    State(st): State<AppState>,
    user: WebUser,
    headers: HeaderMap,
    Path((id, run)): Path<(Uuid, Uuid)>,
    Form(f): Form<HashMap<String, String>>,
) -> Page {
    run_focus(&st, user.account.id, id, run).await?;
    let on = f.get("on").and_then(|v| v.parse().ok());
    let focus = focus_of(f.get("focus").map(String::as_str).unwrap_or(""), on)?;
    let agent = f.get("agent").and_then(|v| v.parse().ok());
    let words = f.get("words").map(String::as_str).unwrap_or("");
    run::stop(&st, user.account.id, id, run).await?;
    match run::start(&st, user.account.id, id, agent, focus, words).await {
        Ok(new) => answer_panel(&st, &user, &headers, id, focus, Some(new)).await,
        Err(StartError::Busy(other)) => blocked_panel(&st, &user, &headers, id, focus, agent, words, other).await,
        Err(e) => Err(start_error(e)),
    }
}

/// Asks Hermes again how a run it held is.
pub async fn check(
    State(st): State<AppState>,
    user: WebUser,
    headers: HeaderMap,
    Path((id, run)): Path<(Uuid, Uuid)>,
) -> Page {
    let focus = run_focus(&st, user.account.id, id, run).await?;
    run::check(&st, user.account.id, id, run).await?;
    answer_panel(&st, &user, &headers, id, focus, Some(run)).await
}

/// Stop for an ask in the list of what Hermes still runs: answers with
/// its row, as Hermes now says.
pub async fn release(
    State(st): State<AppState>,
    user: WebUser,
    headers: HeaderMap,
    Path((id, run)): Path<(Uuid, Uuid)>,
) -> Page {
    let focus = run_focus(&st, user.account.id, id, run).await?;
    run::stop(&st, user.account.id, id, run).await?;
    if !is_htmx(&headers) {
        return Ok(Redirect::to(&page_url(id, focus, Some(run))).into_response());
    }
    let row: (String, String, String) = sqlx::query_as(
        "SELECT r.ask, t.title, r.remote_status FROM agent_runs r JOIN trips t ON t.id = r.trip WHERE r.id = $1",
    )
    .bind(run)
    .fetch_one(&st.pool)
    .await?;
    let says = if hermes::ended(&row.2) { "Hermes let go of it." } else { hermes::says(&row.2) };
    html(HeldPart { h: HeldView { trip: id, id: run, ask: row.0, trip_title: row.1, says }, stopped: true })
}

async fn run_focus(st: &AppState, user: Uuid, trip: Uuid, run: Uuid) -> Result<Focus, Error> {
    let row: Option<(String, Option<Uuid>)> = sqlx::query_as(
        "SELECT r.focus_kind, r.focus_id FROM agent_runs r JOIN trips t ON t.id = r.trip \
         WHERE r.id = $1 AND r.trip = $2 AND t.owner = $3",
    )
    .bind(run)
    .bind(trip)
    .bind(user)
    .fetch_optional(&st.pool)
    .await?;
    let (k, on) = row.ok_or(Error::NotFound)?;
    focus_of(&k, on)
}

/// Stop. From the notice of an ask in the way, `focus` and `on` name the
/// panel to answer with (the one the new ask came from).
pub async fn stop(
    State(st): State<AppState>,
    user: WebUser,
    headers: HeaderMap,
    Path((id, run)): Path<(Uuid, Uuid)>,
    Form(f): Form<HashMap<String, String>>,
) -> Page {
    let own = run_focus(&st, user.account.id, id, run).await?;
    run::stop(&st, user.account.id, id, run).await?;
    let back = f.get("focus").and_then(|k| focus_of(k, f.get("on").and_then(|v| v.parse().ok())).ok());
    match back {
        Some(focus) if focus != own => answer_panel(&st, &user, &headers, id, focus, None).await,
        _ => answer_panel(&st, &user, &headers, id, own, Some(run)).await,
    }
}

pub async fn answer(
    State(st): State<AppState>,
    user: WebUser,
    headers: HeaderMap,
    Path((id, run)): Path<(Uuid, Uuid)>,
    Form(f): Form<HashMap<String, String>>,
) -> Page {
    let focus = run_focus(&st, user.account.id, id, run).await?;
    let chosen: usize = f.get("choice").and_then(|c| c.parse().ok()).ok_or_else(|| Error::bad("Pick an answer."))?;
    run::answer(&st, user.account.id, id, run, chosen).await.map_err(start_error)?;
    answer_panel(&st, &user, &headers, id, focus, Some(run)).await
}

/// The run as it goes: an `update` event with the rendered run whenever it
/// changes (at most a few a second), then `done`. A run that is not going
/// answers `done` at once.
pub async fn events(State(st): State<AppState>, user: WebUser, Path((id, run)): Path<(Uuid, Uuid)>) -> Page {
    run_focus(&st, user.account.id, id, run).await?;
    let rx = st.desk.running.lock().ok().and_then(|m| m.get(&run).map(|r| r.live.subscribe()));
    let base = sqlx::query_as::<_, (String, String, String, Option<Uuid>, jiff_sqlx::Timestamp)>(
        "SELECT agent_name, ask, focus_kind, focus_id, started_at FROM agent_runs WHERE id = $1",
    )
    .bind(run)
    .fetch_one(&st.pool)
    .await?;
    let tz = user.account.tz.clone();
    let render = move |l: &Live| -> String {
        let v = RunView {
            trip: id,
            id: run,
            agent: base.0.clone(),
            ask: base.1.clone(),
            status: "running".into(),
            status_label: status_label("running"),
            paragraphs: paragraphs(&l.note),
            lines: line_views(&l.lines),
            error: None,
            question: None,
            live: true,
            when: when(base.4.to_jiff(), &tz),
            panel: panel_url(id, &base.2, base.3, run),
            working: working(l, jiff::Timestamp::now()),
            remote: hermes::says(&l.remote).to_string(),
            held: false,
        };
        RunPart { r: v }.render().unwrap_or_default()
    };
    let stream = futures_util::stream::unfold((rx, false), move |(rx, ended)| {
        let render = render.clone();
        async move {
            if ended {
                return None;
            }
            let Some(mut rx) = rx else {
                return Some((Ok::<_, Infallible>(Event::default().event("done").data("done")), (None, true)));
            };
            // Coalesce bursts of tokens into one update; render again now
            // and then even without news, so "last progress" stays true.
            tokio::time::sleep(Duration::from_millis(200)).await;
            let changed = match tokio::time::timeout(Duration::from_secs(30), rx.changed()).await {
                Ok(c) => c,
                Err(_) => Ok(()),
            };
            let l = rx.borrow_and_update().clone();
            if changed.is_err() || l.done {
                return Some((Ok(Event::default().event("done").data("done")), (None, true)));
            }
            let html = render(&l);
            Some((Ok(Event::default().event("update").data(html)), (Some(rx), false)))
        }
    });
    let mut r = Sse::new(stream).keep_alive(KeepAlive::default()).into_response();
    r.headers_mut().insert("cache-control", axum::http::HeaderValue::from_static("no-store"));
    // Proxies must not buffer or compress it (Traefik: see deploy/README.md).
    r.headers_mut().insert("x-accel-buffering", axum::http::HeaderValue::from_static("no"));
    Ok(r)
}

pub struct SentMessage {
    pub role: &'static str,
    pub text: String,
    pub calls: Vec<String>,
}

#[derive(Template)]
#[template(path = "run_sent.html")]
struct SentPage {
    nav: Option<Nav>,
    title: String,
    agent: String,
    ask: String,
    sees: String,
    back: String,
    messages: Vec<SentMessage>,
}

/// "What it was sent": every message of the run in order, as the agent
/// got them (tool results included), and its answers.
pub async fn sent(State(st): State<AppState>, user: WebUser, Path((id, run)): Path<(Uuid, Uuid)>) -> Page {
    let focus = run_focus(&st, user.account.id, id, run).await?;
    let trip = trips::owned(&st.pool, user.account.id, id).await?.ok_or(Error::NotFound)?;
    let (agent, ask, agent_id): (String, String, Option<Uuid>) =
        sqlx::query_as("SELECT agent_name, ask, agent FROM agent_runs WHERE id = $1")
            .bind(run)
            .fetch_one(&st.pool)
            .await?;
    let t: Transcript = run::transcript(&st, user.account.id, id, run).await?.unwrap_or_default();
    let sees = match agent_id {
        Some(a) => {
            agents::get(&st.pool, user.account.id, a).await?.map(|a| agents::sees(&a.classes)).unwrap_or_default()
        }
        None => String::new(),
    };
    let messages = t
        .messages
        .iter()
        .map(|m| {
            let role = match m["role"].as_str() {
                Some("system") => "The rules it was given",
                Some("user") => "What it was sent",
                Some("assistant") => "What it answered",
                Some("tool") => "What a tool gave back",
                _ => "Message",
            };
            let calls = m["tool_calls"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|c| {
                    format!(
                        "{}({})",
                        c["function"]["name"].as_str().unwrap_or("?"),
                        c["function"]["arguments"].as_str().unwrap_or("")
                    )
                })
                .collect();
            SentMessage { role, text: m["content"].as_str().unwrap_or("").to_string(), calls }
        })
        .collect();
    html(SentPage {
        nav: Some(Nav::new(&user.account, "trips")),
        title: trip.title.clone(),
        agent,
        ask,
        sees,
        back: page_url(id, focus, Some(run)),
        messages,
    })
}

// ---------------------------------------------------------------- the board and the ghosts

/// An idea card on a stop's board.
pub struct IdeaCard {
    pub id: Uuid,
    pub title: String,
    pub kind: &'static str,
    pub why: String,
    pub minutes: String,
    pub notes: String,
    pub place: String,
    pub image: Option<Uuid>,
    pub source: String,
    pub kept: bool,
    /// The stop's days for "Put on": (id, label).
    pub days: Vec<(Uuid, String)>,
    /// The day "Put on" offers first: the one with the plans nearest the
    /// idea, else the least full (milestone 7).
    pub pick: Option<Uuid>,
    pub link: Option<super::wishlist::Link>,
    pub tickets: &'static str,
    pub tickets_needed: bool,
    pub tickets_note: String,
}

impl IdeaCard {
    pub fn picks(&self, day: &Uuid) -> bool {
        self.pick == Some(*day)
    }
}

/// One proposed change, shown in its day.
pub struct Ghost {
    pub proposal: Uuid,
    pub n: usize,
    /// add, edit, move, remove or day
    pub kind: &'static str,
    /// The verb, highlighted: "Add", "Change", "Name this day".
    pub what: String,
    pub time: String,
    pub title: String,
    pub detail: String,
    pub agent: String,
    /// Why it no longer applies, when it does not.
    pub problem: Option<String>,
}

/// A pending proposal, in the agent column.
pub struct ProposalBar {
    pub id: Uuid,
    pub agent: String,
    pub summary: String,
    pub open: usize,
    /// Of the open changes, those to the route (shown on the Route tab).
    pub route: usize,
    pub refused: Vec<String>,
    /// A draft's wanted ideas it did not place: "Title: why".
    pub left_out: Vec<String>,
    /// An agent's photo for something that has one (Photos plan): this
    /// bar is that offer, not a proposal.
    pub photo: Option<PhotoOffer>,
}

pub struct PhotoOffer {
    pub image: Uuid,
    pub name: String,
    pub item: bool,
}

impl ProposalBar {
    fn of_pick(p: crate::photos::Pick) -> Self {
        ProposalBar {
            id: p.id,
            agent: p.agent,
            summary: String::new(),
            open: 1,
            route: 0,
            refused: Vec::new(),
            left_out: Vec::new(),
            photo: Some(PhotoOffer { image: p.image, name: p.name, item: p.item }),
        }
    }
}

/// What the agent desk adds to the editor's view of a trip.
#[derive(Default)]
pub struct Overlay {
    cards: Vec<crate::desk::ideas::Card>,
    proposals: Vec<crate::desk::ideas::Proposal>,
    picks: Vec<crate::photos::Pick>,
    /// Places of the cards and plans: label, latitude, longitude.
    places: HashMap<Uuid, (String, f64, f64)>,
    /// Unselected options in the trip's kept v1 file, not yet offered.
    v1_options: usize,
    maps: bool,
    /// Trip ideas already on a day, for the Wishlist.
    placed: usize,
}

/// A Maybe idea close to a day's plans or stop, offered there.
pub struct Nearby {
    pub idea: Uuid,
    pub title: String,
    /// "about 12 km away".
    pub distance: String,
}

/// A day with less than this much planned shows Maybe ideas nearby.
const ROOM_MINUTES: u32 = 300;
/// How far a Maybe idea may be from the day's plans or stop.
const NEARBY_KM: f64 = 30.0;

/// The proposals with changes left, summed up: what the column's "Waiting
/// for you" shows.
pub fn bars(trip: &Trip, ps: &[crate::desk::ideas::Proposal], picks: Vec<crate::photos::Pick>) -> Vec<ProposalBar> {
    let mut out: Vec<ProposalBar> = ps
        .iter()
        .filter_map(|p| {
            let open: Vec<_> =
                p.changes.iter().enumerate().filter(|(n, _)| !p.accepted.contains(&(*n as i32))).map(|x| x.1).collect();
            if open.is_empty() {
                return None;
            }
            let route = open
                .iter()
                .filter(|c| c.day_refs.first().is_some_and(|(_, r)| trip.stop(r.stop).is_none()) || c.is_route())
                .count();
            Some(ProposalBar {
                id: p.id,
                agent: p.agent.clone(),
                summary: p.summary.clone(),
                open: open.len(),
                route,
                refused: p.refused.iter().map(|(_, r)| r.clone()).collect(),
                left_out: p.left_out.iter().map(|(t, r)| format!("{t}: {r}")).collect(),
                photo: None,
            })
        })
        .collect();
    out.extend(picks.into_iter().map(ProposalBar::of_pick));
    out
}

pub async fn overlay(st: &AppState, t: &Trip) -> Result<Overlay, sqlx::Error> {
    let trip = t.id;
    let board = crate::desk::ideas::board(&st.pool, trip).await?;
    let placed = board.iter().filter(|c| c.stop.is_none() && c.status == "placed").count();
    let cards: Vec<_> = board.into_iter().filter(|c| c.status != "placed").collect();
    let mut ids: Vec<Uuid> = cards.iter().filter_map(|c| c.place).collect();
    ids.extend(t.items.iter().filter(|i| !i.deleted).filter_map(|i| i.place));
    ids.extend(t.route().iter().filter_map(|s| s.place));
    let places: Vec<(Uuid, String, String, f64, f64)> =
        sqlx::query_as("SELECT id, name, area, lat, lon FROM places WHERE id = ANY($1)")
            .bind(&ids)
            .fetch_all(&st.pool)
            .await?;
    Ok(Overlay {
        maps: st.maps.is_some(),
        placed,
        cards,
        proposals: crate::desk::ideas::pending(&st.pool, trip).await?,
        picks: crate::photos::picks(&st.pool, trip).await?,
        v1_options: crate::desk::ideas::v1_options(st, t).await?.map_or(0, |(_, o)| o.len()),
        places: places
            .into_iter()
            .map(|(id, name, area, lat, lon)| {
                (id, (if area.is_empty() { name } else { format!("{name}, {area}") }, lat, lon))
            })
            .collect(),
    })
}

pub(super) fn minutes_label(m: Option<i16>) -> String {
    match m {
        Some(m) if m >= 60 && m % 60 == 0 => format!("about {} h", m / 60),
        Some(m) if m >= 60 => format!("about {} h {} min", m / 60, m % 60),
        Some(m) if m > 0 => format!("about {m} min"),
        _ => String::new(),
    }
}

fn hm(t: Option<jiff::civil::Time>) -> String {
    t.map(super::tripview::hhmm).unwrap_or_default()
}

/// Fills the view's boards, ghosts and proposal bars.
pub fn apply(t: &mut super::tripview::TripView, trip: &Trip, o: &Overlay) {
    use tabidachi_core::ops::Op;
    t.v1_options = o.v1_options;
    let day_no = |d: Uuid| trip.day(d).map(|d| d.index + 1).unwrap_or(0);
    for s in &mut t.stops {
        let days: Vec<(Uuid, String)> = s
            .days
            .iter()
            .map(|d| {
                (
                    d.id,
                    format!(
                        "Day {}{}",
                        d.number,
                        if d.date.is_empty() { String::new() } else { format!(", {}", d.date) }
                    ),
                )
            })
            .collect();
        let at = |p: Option<Uuid>| p.and_then(|p| o.places.get(&p)).map(|x| (x.1, x.2));
        // "Put on" offers the day whose plans are nearest the idea, else
        // the least full one, earliest first (milestone 7).
        let pick = |idea: Option<(f64, f64)>| -> Option<Uuid> {
            let near = |d: Uuid| -> Option<f64> {
                let i = idea?;
                trip.day_items(d)
                    .iter()
                    .filter_map(|x| at(x.place))
                    .map(|p| tabidachi_core::agent::km(i, p))
                    .min_by(f64::total_cmp)
            };
            let load = |d: Uuid| tabidachi_core::agent::draft::day_minutes(trip, d);
            let ids: Vec<Uuid> = days.iter().map(|d| d.0).collect();
            ids.iter()
                .filter_map(|d| near(*d).map(|k| (*d, k)))
                .min_by(|a, b| a.1.total_cmp(&b.1).then(load(a.0).cmp(&load(b.0))))
                .map(|x| x.0)
                .or_else(|| ids.iter().copied().min_by_key(|d| load(*d)))
        };
        s.ideas = o
            .cards
            .iter()
            .filter(|c| c.stop == Some(s.id))
            .map(|c| IdeaCard {
                pick: pick(at(c.place)),
                link: super::wishlist::Link::of(&c.url),
                tickets: c.tickets.label(),
                tickets_needed: c.tickets == tabidachi_core::agent::Tickets::Required,
                tickets_note: c.tickets_note.clone(),
                id: c.id,
                title: c.title.clone(),
                kind: c.kind.label(),
                why: c.why.clone(),
                minutes: minutes_label(c.minutes),
                notes: c.notes.clone(),
                place: c.place.and_then(|p| o.places.get(&p)).map(|p| p.0.clone()).unwrap_or_default(),
                image: c.image,
                source: c.source.clone(),
                kept: c.status == "kept",
                days: days.clone(),
            })
            .collect();
    }
    let mut ghosts: HashMap<Uuid, Vec<Ghost>> = HashMap::new();
    // Proposed stops (where they go, whether at the start) and marks on stops.
    let mut adds: Vec<(Option<Uuid>, bool, super::route::RouteRow)> = Vec::new();
    let mut marks: Vec<(Uuid, super::route::RouteGhost)> = Vec::new();
    for p in &o.proposals {
        let problems = crate::desk::ideas::still_applies(trip, &p.changes);
        for (n, c) in p.changes.iter().enumerate() {
            if p.accepted.contains(&(n as i32)) {
                continue;
            }
            let problem = problems.get(n).cloned().flatten();
            let waits = c
                .needs
                .iter()
                .find(|d| !p.accepted.contains(&(**d as i32)))
                .and_then(|d| p.changes.get(*d))
                .map(|d| d.text.clone());
            let g = |kind| super::route::RouteGhost {
                proposal: p.id,
                n,
                kind,
                text: c.text.clone(),
                agent: p.agent.clone(),
                problem: problem.clone(),
                waits: waits.clone(),
            };
            // A plan on a day of a stop the same proposal adds shows under
            // that proposed stop on Route (milestone 7: drafts).
            if let Some((_, r)) = c.day_refs.first()
                && trip.stop(r.stop).is_none()
            {
                marks.push((r.stop, g("plan")));
                continue;
            }
            if c.is_route() {
                match c.ops.first() {
                    Some(Op::AddStop { id, name, nights, after, .. }) => {
                        let start = c.ops.iter().any(|o| matches!(o, Op::MoveStop { after: None, .. }));
                        adds.push((
                            *after,
                            start,
                            super::route::RouteRow {
                                id: *id,
                                number: 0,
                                name: name.trim().to_string(),
                                nights: *nights,
                                nights_label: format!("{nights} night{}", if *nights == 1 { "" } else { "s" }),
                                dates: String::new(),
                                accent: String::new(),
                                stay: String::new(),
                                held: false,
                                plans: String::new(),
                                leg: String::new(),
                                version: 0,
                                earlier_after: None,
                                later_after: None,
                                ghost: Some(g("add")),
                                marks: Vec::new(),
                            },
                        ));
                    }
                    Some(Op::SetStop { id, .. }) => marks.push((*id, g("nights"))),
                    Some(Op::MoveStop { id, .. }) => marks.push((*id, g("move"))),
                    Some(Op::RemoveStop { id }) => marks.push((*id, g("remove"))),
                    _ => {}
                }
                continue;
            }
            let ghost = |kind: &'static str, day: Uuid, time: String, title: String, detail: String| {
                let what = match kind {
                    "add" => "Add",
                    "move" => "Move",
                    "remove" => "Remove",
                    _ => "Change",
                };
                (
                    day,
                    Ghost {
                        proposal: p.id,
                        n,
                        kind,
                        what: what.to_string(),
                        time,
                        title,
                        detail,
                        agent: p.agent.clone(),
                        problem: problem.clone(),
                    },
                )
            };
            // A plan on a day of a stop added since: on that stop's real day.
            let ops =
                if c.day_refs.is_empty() { c.ops.clone() } else { c.bound(trip).unwrap_or_else(|_| c.ops.clone()) };
            let duration = ops.iter().find_map(|o| match o {
                Op::SetItem(x) => x.duration_min.flatten(),
                _ => None,
            });
            let (day, g) = match ops.first() {
                Some(Op::AddItem { day, start, end, title, notes, kind, .. }) => {
                    let mut d = vec![kind.label().to_string()];
                    if let Some(m) = duration {
                        d.push(minutes_label(Some(m as i16)));
                    }
                    if !notes.trim().is_empty() {
                        d.push(notes.trim().to_string());
                    }
                    let time = match (start, end) {
                        (Some(_), Some(_)) => format!("{}-{}", hm(*start), hm(*end)),
                        _ => hm(*start),
                    };
                    ghost("add", *day, time, title.clone(), d.join(" · "))
                }
                Some(Op::SetItem(x)) => {
                    let Some(i) = trip.item(x.id) else { continue };
                    let mut d = Vec::new();
                    if let Some(tl) = &x.title {
                        d.push(format!("renamed {tl}"));
                    }
                    if let Some(s) = x.start {
                        d.push(match s {
                            Some(s) => format!("starts {}", super::tripview::hhmm(s)),
                            None => "no start time".into(),
                        });
                    }
                    if let Some(e) = x.end {
                        d.push(match e {
                            Some(e) => format!("ends {}", super::tripview::hhmm(e)),
                            None => "no end time".into(),
                        });
                    }
                    if let Some(m) = x.duration_min {
                        d.push(m.map(|m| minutes_label(Some(m as i16))).unwrap_or_else(|| "no duration".into()));
                    }
                    if x.place.is_some() {
                        d.push("another place".into());
                    }
                    if let Some(n) = &x.notes {
                        d.push(if n.trim().is_empty() {
                            "notes cleared".into()
                        } else {
                            format!("notes: {}", n.trim())
                        });
                    }
                    if let Some(o) = x.optional {
                        d.push(if o { "marked maybe".into() } else { "no longer maybe".into() });
                    }
                    if let Some(k) = x.kind {
                        d.push(format!("now a {}", k.label().to_lowercase()));
                    }
                    ghost("edit", i.day, hm(i.start), i.title.clone(), d.join(" · "))
                }
                Some(Op::MoveItem { id, day, .. }) => {
                    let Some(i) = trip.item(*id) else { continue };
                    ghost("move", *day, hm(i.start), i.title.clone(), format!("moved here from day {}", day_no(i.day)))
                }
                Some(Op::RemoveItem { id }) => {
                    let Some(i) = trip.item(*id) else { continue };
                    ghost("remove", i.day, hm(i.start), i.title.clone(), "taken off this day".into())
                }
                Some(Op::SetDay { id, label, notes }) => {
                    // "Name this day: Temples, slowly", "New notes for this day".
                    let notes = notes.as_ref().map(|n| n.trim().to_string());
                    let (what, title, detail) = match (label.as_ref().map(|l| l.trim()), notes) {
                        (Some(""), n) => ("Clear", "this day's name".to_string(), n.map(|n| format!("notes: {n}"))),
                        (Some(l), n) => ("Name this day", l.to_string(), n.map(|n| format!("notes: {n}"))),
                        (None, Some(n)) if n.is_empty() => ("Clear", "this day's notes".to_string(), None),
                        (None, Some(n)) => ("New notes", "for this day".to_string(), Some(n)),
                        (None, None) => continue,
                    };
                    let (day, mut g) = ghost("day", *id, String::new(), title, detail.unwrap_or_default());
                    g.what = what.to_string();
                    (day, g)
                }
                _ => continue,
            };
            ghosts.entry(day).or_default().push(g);
        }
    }
    t.proposals = bars(trip, &o.proposals, o.picks.clone());
    for d in t.stops.iter_mut().flat_map(|s| s.days.iter_mut()).chain(t.home.iter_mut()) {
        if let Some(g) = ghosts.remove(&d.id) {
            d.ghosts = g;
        }
    }
    // Second chances: on a day with room, the Maybe ideas close to its
    // plans or its stop, nearest first.
    let at = |p: Option<Uuid>| p.and_then(|p| o.places.get(&p)).map(|x| (x.1, x.2));
    let maybes: Vec<(&crate::desk::ideas::Card, (f64, f64))> = o
        .cards
        .iter()
        .filter(|c| c.stop.is_none() && c.status == "maybe")
        .filter_map(|c| at(c.place).map(|p| (c, p)))
        .collect();
    if !maybes.is_empty() {
        for d in t.stops.iter_mut().flat_map(|s| s.days.iter_mut()) {
            if tabidachi_core::agent::draft::day_minutes(trip, d.id) >= ROOM_MINUTES {
                continue;
            }
            let stop_place = trip.day(d.id).and_then(|x| x.stop).and_then(|s| trip.stop(s)).and_then(|s| s.place);
            let spots: Vec<(f64, f64)> =
                trip.day_items(d.id).iter().filter_map(|i| at(i.place)).chain(at(stop_place)).collect();
            let mut near: Vec<(f64, &crate::desk::ideas::Card)> = maybes
                .iter()
                .filter_map(|(c, p)| {
                    let k = spots.iter().map(|s| tabidachi_core::agent::km(*s, *p)).fold(f64::INFINITY, f64::min);
                    (k <= NEARBY_KM).then_some((k, *c))
                })
                .collect();
            near.sort_by(|a, b| a.0.total_cmp(&b.0));
            d.maybe_nearby = near
                .into_iter()
                .take(2)
                .map(|(k, c)| Nearby {
                    idea: c.id,
                    title: c.title.clone(),
                    distance: format!("{} away", tabidachi_core::agent::km_text(k)),
                })
                .collect();
        }
    }
    let rows = &mut t.route.rows;
    for (after, start, row) in adds {
        let at = match after {
            _ if start => 0,
            Some(a) => rows.iter().position(|r| r.id == a).map_or(rows.len(), |k| k + 1),
            None => rows.len(),
        };
        rows.insert(at, row);
    }
    for (id, g) in marks {
        if let Some(r) = rows.iter_mut().find(|r| r.id == id) {
            r.marks.push(g);
        }
    }
    t.wishlist = super::wishlist::build(&o.cards, &o.places, &t.bounds, o.maps, super::tripview::rgb(&t.accent));
    t.wishlist.placed = o.placed;
}

// ---------------------------------------------------------------- deciding

/// Where a decision was made (AGENTS.md, "Calm trip view plan"): `desk`
/// (a stop's ideas in the column), `wish` (a Wishlist card) or `shelf`
/// (the Maybe shelf). Given, an HTMX answer is that card alone, or a
/// one-line stub with Undo when it left the list; without, the itinerary.
#[derive(Deserialize, Default)]
pub struct Decide {
    from: Option<String>,
}

impl Decide {
    fn place(&self, headers: &HeaderMap) -> Option<&'static str> {
        if !is_htmx(headers) {
            return None;
        }
        match self.from.as_deref() {
            Some("desk") => Some("desk"),
            Some("wish") => Some("wish"),
            Some("shelf") => Some("shelf"),
            _ => None,
        }
    }
}

async fn idea_title(st: &AppState, trip: Uuid, idea: Uuid) -> Result<String, Error> {
    let t: Option<String> = sqlx::query_scalar("SELECT title FROM ideas WHERE trip = $1 AND id = $2")
        .bind(trip)
        .bind(idea)
        .fetch_optional(&st.pool)
        .await?;
    Ok(t.unwrap_or_default())
}

fn stub(text: String, undo: Option<String>) -> super::trip::Stub {
    super::trip::Stub { text, undo }
}

pub async fn put_on(
    State(st): State<AppState>,
    user: WebUser,
    headers: HeaderMap,
    Path((id, idea)): Path<(Uuid, Uuid)>,
    Query(q): Query<Decide>,
    Form(f): Form<HashMap<String, String>>,
) -> Page {
    let day: Uuid = f.get("day").and_then(|d| d.parse().ok()).ok_or_else(|| Error::bad("Pick a day."))?;
    let after = f.get("after").and_then(|a| a.parse().ok());
    let item = crate::desk::ideas::place(&st, user.account.id, id, idea, day, after).await.map_err(change_error)?;
    let trip = trips::owned(&st.pool, user.account.id, id).await?.ok_or(Error::NotFound)?;
    let title = trip.item(item).map(|i| i.title.clone()).unwrap_or_default();
    let n = trip.day(day).map(|d| d.index + 1).unwrap_or(0);
    if let Some(from) = q.place(&headers) {
        let s = stub(format!("On day {n}: {title}."), None);
        return super::trip::decided(&st, &headers, user.account.id, id, idea, from, s, None).await;
    }
    super::trip::after_desk(
        &st,
        &headers,
        user.account.id,
        id,
        format!("Put {title} on day {n}."),
        None,
        format!("item-{item}"),
    )
    .await
}

pub async fn keep(
    State(st): State<AppState>,
    user: WebUser,
    headers: HeaderMap,
    Path((id, idea)): Path<(Uuid, Uuid)>,
    Query(q): Query<Decide>,
) -> Page {
    if !crate::desk::ideas::set_status(&st.pool, user.account.id, id, idea, "kept").await? {
        return Err(Error::NotFound);
    }
    let for_trip: Option<Option<Uuid>> =
        sqlx::query_scalar("SELECT stop FROM ideas WHERE id = $1").bind(idea).fetch_optional(&st.pool).await?;
    let from = q.place(&headers);
    if !matches!(for_trip, Some(None)) {
        if let Some(from) = from {
            let s = stub(format!("Kept: {}", idea_title(&st, id, idea).await?), None);
            return super::trip::decided(&st, &headers, user.account.id, id, idea, from, s, None).await;
        }
        return super::trip::after_desk(
            &st,
            &headers,
            user.account.id,
            id,
            "Kept on the board.".into(),
            None,
            format!("idea-{idea}"),
        )
        .await;
    }
    // Wanted one of a group with others still undecided: offer to put the
    // others on Maybe in one click. Nothing moves without it.
    let (label, others) = siblings(&st, id, idea, "new").await?;
    let offer = (!others.is_empty()).then(|| {
        let n = others.len();
        (
            format!("/trips/{id}/ideas/{idea}/others-maybe"),
            format!("Put the other {n} in \u{201c}{label}\u{201d} on Maybe"),
        )
    });
    if let Some(from) = from {
        let undo = format!("/trips/{id}/ideas/{idea}/maybe?from=shelf");
        let s = stub(format!("Wanted: {}", idea_title(&st, id, idea).await?), Some(undo));
        return super::trip::decided(&st, &headers, user.account.id, id, idea, from, s, offer).await;
    }
    super::trip::after_desk_offer(
        &st,
        &headers,
        user.account.id,
        id,
        "Wanted: a draft will use it.".into(),
        offer,
        format!("idea-{idea}"),
    )
    .await
}

/// The other trip ideas in an idea's group with this status, and the
/// group's label.
async fn siblings(st: &AppState, trip: Uuid, idea: Uuid, status: &str) -> Result<(String, Vec<Uuid>), Error> {
    let board = crate::desk::ideas::board(&st.pool, trip).await?;
    let Some(me) = board.iter().find(|c| c.id == idea && c.stop.is_none()) else {
        return Ok((String::new(), Vec::new()));
    };
    let label = super::wishlist::group_label(me);
    let others = board
        .iter()
        .filter(|c| c.id != idea && c.stop.is_none() && c.status == status)
        .filter(|c| super::wishlist::same_group(&super::wishlist::group_label(c), &label))
        .map(|c| c.id)
        .collect();
    Ok((label, others))
}

/// Liked, but not now: the Maybe shelf (milestone 7 additions).
pub async fn maybe(
    State(st): State<AppState>,
    user: WebUser,
    headers: HeaderMap,
    Path((id, idea)): Path<(Uuid, Uuid)>,
    Query(q): Query<Decide>,
) -> Page {
    if !crate::desk::ideas::set_status(&st.pool, user.account.id, id, idea, "maybe").await? {
        return Err(Error::NotFound);
    }
    if let Some(from) = q.place(&headers) {
        let undo = format!("/trips/{id}/ideas/{idea}/restore?from={from}");
        let s = stub(format!("On the Maybe shelf: {}", idea_title(&st, id, idea).await?), Some(undo));
        return super::trip::decided(&st, &headers, user.account.id, id, idea, from, s, None).await;
    }
    let undo = format!("/trips/{id}/ideas/{idea}/restore");
    super::trip::after_desk(&st, &headers, user.account.id, id, "On the Maybe shelf.".into(), Some(undo), String::new())
        .await
}

/// After a Want: the group's other undecided ideas go on Maybe together,
/// in one statement, so Undo can take back exactly these.
pub async fn others_maybe(
    State(st): State<AppState>,
    user: WebUser,
    headers: HeaderMap,
    Path((id, idea)): Path<(Uuid, Uuid)>,
) -> Page {
    let owner = user.account.id;
    crate::trips::owned(&st.pool, owner, id).await?.ok_or(Error::NotFound)?;
    let (label, others) = siblings(&st, id, idea, "new").await?;
    let n = sqlx::query(
        "UPDATE ideas SET status = 'maybe', decided_at = now() WHERE trip = $1 AND id = ANY($2) AND status = 'new'",
    )
    .bind(id)
    .bind(&others)
    .execute(&st.pool)
    .await?
    .rows_affected();
    let undo = format!("/trips/{id}/ideas/{idea}/others-back");
    let note = format!("{n} from \u{201c}{label}\u{201d} on the Maybe shelf.");
    super::trip::after_desk(&st, &headers, owner, id, note, Some(undo), String::new()).await
}

/// Undo of `others_maybe`: the group's ideas put on Maybe last, together.
pub async fn others_back(
    State(st): State<AppState>,
    user: WebUser,
    headers: HeaderMap,
    Path((id, idea)): Path<(Uuid, Uuid)>,
) -> Page {
    let owner = user.account.id;
    crate::trips::owned(&st.pool, owner, id).await?.ok_or(Error::NotFound)?;
    let (_, shelved) = siblings(&st, id, idea, "maybe").await?;
    sqlx::query(
        "UPDATE ideas SET status = 'new', decided_at = now() WHERE trip = $1 AND id = ANY($2) AND status = 'maybe' \
         AND decided_at = (SELECT max(decided_at) FROM ideas WHERE trip = $1 AND id = ANY($2) AND status = 'maybe')",
    )
    .bind(id)
    .bind(&shelved)
    .execute(&st.pool)
    .await?;
    super::trip::after_desk(&st, &headers, owner, id, "Back on the list.".into(), None, String::new()).await
}

pub async fn dismiss(
    State(st): State<AppState>,
    user: WebUser,
    headers: HeaderMap,
    Path((id, idea)): Path<(Uuid, Uuid)>,
    Query(q): Query<Decide>,
) -> Page {
    // What Undo puts back: the shelf's ideas go back on the shelf.
    let was: Option<String> = sqlx::query_scalar("SELECT status FROM ideas WHERE trip = $1 AND id = $2")
        .bind(id)
        .bind(idea)
        .fetch_optional(&st.pool)
        .await?;
    if !crate::desk::ideas::set_status(&st.pool, user.account.id, id, idea, "dismissed").await? {
        return Err(Error::NotFound);
    }
    if let Some(from) = q.place(&headers) {
        let back = match was.as_deref() {
            Some("maybe") => "maybe",
            Some("kept") => "keep",
            _ => "restore",
        };
        let undo = format!("/trips/{id}/ideas/{idea}/{back}?from={from}");
        let title = idea_title(&st, id, idea).await?;
        let text = if from == "desk" { format!("Dismissed: {title}") } else { format!("Not for us: {title}") };
        return super::trip::decided(&st, &headers, user.account.id, id, idea, from, stub(text, Some(undo)), None)
            .await;
    }
    let undo = format!("/trips/{id}/ideas/{idea}/restore");
    super::trip::after_desk(&st, &headers, user.account.id, id, "Dismissed.".into(), Some(undo), String::new()).await
}

pub async fn restore(
    State(st): State<AppState>,
    user: WebUser,
    headers: HeaderMap,
    Path((id, idea)): Path<(Uuid, Uuid)>,
    Query(q): Query<Decide>,
) -> Page {
    if !crate::desk::ideas::set_status(&st.pool, user.account.id, id, idea, "new").await? {
        return Err(Error::NotFound);
    }
    if let Some(from) = q.place(&headers) {
        let undo = format!("/trips/{id}/ideas/{idea}/maybe?from={from}");
        let s = stub(format!("Back on the list: {}", idea_title(&st, id, idea).await?), Some(undo));
        return super::trip::decided(&st, &headers, user.account.id, id, idea, from, s, None).await;
    }
    super::trip::after_desk(
        &st,
        &headers,
        user.account.id,
        id,
        "Back on the board.".into(),
        None,
        format!("idea-{idea}"),
    )
    .await
}

fn change_error(e: crate::trips::ChangeError) -> Error {
    use crate::trips::ChangeError;
    match e {
        ChangeError::Refused(m) => Error::BadRequest(m),
        ChangeError::Stale => Error::bad("This changed in another tab or window; reload."),
        ChangeError::NotFound => Error::NotFound,
        ChangeError::Db(e) => Error::Db(e),
    }
}

/// Accept one change (`n`) or all that are left (no `n`).
pub async fn accept(
    State(st): State<AppState>,
    user: WebUser,
    headers: HeaderMap,
    Path((id, pid)): Path<(Uuid, Uuid)>,
    Form(f): Form<HashMap<String, String>>,
) -> Page {
    let p = crate::desk::ideas::proposal(&st.pool, user.account.id, id, pid).await?.ok_or(Error::NotFound)?;
    if p.status != "pending" {
        return Err(Error::bad("That proposal was already decided."));
    }
    let open: Vec<usize> = (0..p.changes.len()).filter(|n| !p.accepted.contains(&(*n as i32))).collect();
    let chosen: Vec<usize> = match f.get("n").and_then(|n| n.parse::<usize>().ok()) {
        Some(n) if open.contains(&n) => vec![n],
        Some(_) => return Err(Error::NotFound),
        None => open.clone(),
    };
    let (ok, no) = crate::desk::run::accept(&st, user.account.id, id, &p.agent, &p.changes, &p.accepted, &chosen)
        .await
        .map_err(change_error)?;
    crate::desk::ideas::record(&st.pool, pid, &ok, open.len(), false).await?;
    let mut msg = match ok.len() {
        0 => "Nothing was changed.".to_string(),
        1 => "Accepted one change.".to_string(),
        n => format!("Accepted {n} changes."),
    };
    if !no.is_empty() {
        let why: Vec<String> = no.iter().map(|(n, r)| format!("{} ({r})", p.changes[*n].text)).collect();
        msg.push_str(&format!(" No longer possible: {}.", why.join("; ")));
    }
    super::trip::after_desk(&st, &headers, user.account.id, id, msg, None, String::new()).await
}

/// "Turn v1 options into ideas" (`turn`) or "No thanks".
pub async fn v1_options(
    State(st): State<AppState>,
    user: WebUser,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
    Form(f): Form<HashMap<String, String>>,
) -> Page {
    let trip = trips::owned(&st.pool, user.account.id, id).await?.ok_or(Error::NotFound)?;
    let turn = f.contains_key("turn");
    let n = crate::desk::ideas::decide_v1_options(&st, &trip, turn).await?;
    let msg = match (turn, n) {
        (false, _) => "The options stay in the days' notes.".to_string(),
        (true, 1) => "One option is with its stop's ideas; its notes stay until you remove them.".to_string(),
        (true, n) => format!("{n} options are with their stops' ideas; their notes stay until you remove them."),
    };
    super::trip::after_desk(&st, &headers, user.account.id, id, msg, None, String::new()).await
}

#[derive(Deserialize)]
pub struct PickForm {
    /// "use" or "keep".
    choice: String,
}

/// An agent's photo for something that has one: use it, or keep yours.
pub async fn decide_pick(
    State(st): State<AppState>,
    user: WebUser,
    headers: HeaderMap,
    Path((id, pid)): Path<(Uuid, Uuid)>,
    Form(f): Form<PickForm>,
) -> Page {
    let use_it = f.choice == "use";
    let found = crate::photos::decide(&st.pool, &st.data_dir, user.account.id, id, pid, use_it).await?;
    if !found {
        return Err(Error::NotFound);
    }
    let flash = if use_it { "Using the new photo." } else { "Kept your photo." };
    super::trip::after_desk(&st, &headers, user.account.id, id, flash.into(), None, String::new()).await
}

pub async fn dismiss_proposal(
    State(st): State<AppState>,
    user: WebUser,
    headers: HeaderMap,
    Path((id, pid)): Path<(Uuid, Uuid)>,
) -> Page {
    let p = crate::desk::ideas::proposal(&st.pool, user.account.id, id, pid).await?.ok_or(Error::NotFound)?;
    crate::desk::ideas::record(&st.pool, pid, &[], p.changes.len(), true).await?;
    super::trip::after_desk(
        &st,
        &headers,
        user.account.id,
        id,
        "Dismissed the proposed changes.".into(),
        None,
        String::new(),
    )
    .await
}
