//! One ask of an agent, from start to proposals (AGENTS.md, milestone 4,
//! "The loop"). A run is a row and a task: the task builds the context,
//! talks to the agent (a model endpoint with Tabidachi's tools, or a Hermes
//! agent with its own), checks every tool call against the tripwire, and
//! stores what comes back as ideas and change proposals. No trip lock is
//! held while the agent thinks; proposals are written in their own short
//! statements. The transcript is sealed and saved as the run goes.

use std::collections::HashMap;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::PgPool;
use tabidachi_core::agent::context::{self, Context, Input};
use tabidachi_core::agent::prompt::{self, Facts, Tools};
use tabidachi_core::agent::proposal::{self, Answer, Change, Choice, IdeaDraft, LeftOut, PhotoAsk, PlaceHint};
use tabidachi_core::agent::tripwire::Tripwire;
use tabidachi_core::agent::{Focus, IdeaBrief, IdeaKind, PlaceBrief, Private};
use tabidachi_core::ops::Env;
use tabidachi_core::private::{self, Class};
use tabidachi_core::trip::Trip;
use tokio::sync::watch;
use uuid::Uuid;

use super::agents::{self, Agent, Kind};
use super::tools::{self, Found};
use super::{hermes, openai};
use crate::AppState;
use crate::clock;
use crate::trips::ChangeError;

pub const MAX_ROUNDS: usize = 12;
pub const MAX_ASK: usize = 1000;
const TOOL_TEXT_MAX: usize = 12_000;

/// A line in the run, besides the agent's own text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "text", rename_all = "snake_case")]
pub enum Line {
    /// A lookup: "Looked for food near s1".
    Tool(String),
    /// A tool call the tripwire refused.
    Refused(String),
    /// Something Hermes wanted to run, declined.
    Declined(String),
    /// What came of the proposals: "4 ideas on the board".
    Result(String),
}

/// What the panel shows while a run is going.
#[derive(Debug, Clone)]
pub struct Live {
    pub note: String,
    pub lines: Vec<Line>,
    pub done: bool,
    /// When this leg of the ask began (an answered question starts a new
    /// one; a run followed again after a restart keeps its start).
    pub since: jiff::Timestamp,
    /// The last sign the agent moves: text, a tool, an event. Hermes's
    /// keepalives are not progress.
    pub progress_at: Option<jiff::Timestamp>,
    pub progress: String,
    /// Hermes's word for the run when last asked (`hermes::State::word`).
    pub remote: String,
}

impl Default for Live {
    fn default() -> Self {
        Live {
            note: String::new(),
            lines: Vec::new(),
            done: false,
            since: jiff::Timestamp::now(),
            progress_at: None,
            progress: String::new(),
            remote: String::new(),
        }
    }
}

/// The Hermes run behind an ask, as far as this process knows it.
#[derive(Debug, Clone, Default)]
pub struct Remote {
    pub run: Option<String>,
    pub status: String,
}

pub type SharedRemote = Arc<std::sync::Mutex<Remote>>;

pub struct Running {
    pub abort: tokio::task::AbortHandle,
    pub live: Arc<watch::Sender<Live>>,
    /// Hermes's run, so Stop can stop it there too.
    pub remote: SharedRemote,
    pub agent: Uuid,
}

/// The sealed record of a run.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Transcript {
    pub messages: Vec<Value>,
    #[serde(default)]
    pub lines: Vec<Line>,
    #[serde(default)]
    pub hermes_session: Option<String>,
    /// The ask_choice call waiting for an answer.
    #[serde(default)]
    pub pending_call: Option<String>,
}

/// A question the agent asked, as stored on the run.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Question {
    pub question: String,
    pub answers: Vec<String>,
    #[serde(default)]
    pub chosen: Option<usize>,
}

fn aad(run: Uuid) -> Vec<u8> {
    let mut v = run.as_bytes().to_vec();
    v.extend_from_slice(b"/run");
    v
}

#[derive(Debug, thiserror::Error)]
pub enum StartError {
    #[error("not found")]
    NotFound,
    #[error("{0}")]
    Refused(String),
    /// Another ask is going on the trip: this one.
    #[error("an agent is already working on this trip")]
    Busy(Uuid),
    #[error(transparent)]
    Db(#[from] sqlx::Error),
}

/// Runs left `running` by a restart: a Hermes run goes on in Hermes, so
/// the ask follows it again; any other is failed, so the trip is free.
pub async fn settle(st: &AppState, trip: Uuid) -> Result<(), sqlx::Error> {
    orphans(st, Some(trip)).await
}

/// At start, every trip: Hermes runs are followed again at once, so their
/// answers land even when nobody opens the trip.
pub async fn settle_all(st: &AppState) -> Result<(), sqlx::Error> {
    orphans(st, None).await
}

async fn orphans(st: &AppState, trip: Option<Uuid>) -> Result<(), sqlx::Error> {
    let live: Vec<Uuid> = st.desk.running.lock().map(|m| m.keys().copied().collect()).unwrap_or_default();
    type Row = (Uuid, Uuid, Uuid, Option<Uuid>, Option<String>, String, Option<Uuid>, String, jiff_sqlx::Timestamp);
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT id, trip, user_id, agent, remote_run, focus_kind, focus_id, ask, started_at FROM agent_runs \
         WHERE ($1::uuid IS NULL OR trip = $1) AND status = 'running' AND NOT (id = ANY($2))",
    )
    .bind(trip)
    .bind(&live)
    .fetch_all(&st.pool)
    .await?;
    for (id, trip, user, agent, remote, kind, on, ask, started) in rows {
        let agent = match agent {
            Some(a) => agents::get(&st.pool, user, a).await?,
            None => None,
        };
        let focus = Focus::parse(&kind, on);
        if let (Some(agent), Some(remote), Some(focus)) = (agent, remote, focus)
            && agent.kind == Kind::Hermes
        {
            let key = agents::key(&st.pool, &st.secrets, user, agent.id).await?;
            let job = Job { st: st.clone(), run: id, trip, user, agent, key, focus, words: ask };
            spawn(job, Resume::Follow(remote, started.to_jiff()));
            continue;
        }
        sqlx::query(
            "UPDATE agent_runs SET status = 'failed', error = 'The server restarted during this ask.', finished_at = now() \
             WHERE id = $1 AND status = 'running'",
        )
        .bind(id)
        .execute(&st.pool)
        .await?;
    }
    Ok(())
}

/// The ask going on a trip, if any.
pub async fn busy(pool: &PgPool, trip: Uuid) -> Result<Option<Uuid>, sqlx::Error> {
    sqlx::query_scalar("SELECT id FROM agent_runs WHERE trip = $1 AND status = 'running' LIMIT 1")
        .bind(trip)
        .fetch_optional(pool)
        .await
}

/// Stores what Hermes last said about an ask's run.
pub async fn set_remote(pool: &PgPool, run: Uuid, word: &str) {
    let _ =
        sqlx::query("UPDATE agent_runs SET remote_status = $2 WHERE id = $1").bind(run).bind(word).execute(pool).await;
}

/// Tells Hermes to stop a run, then asks how it is; returns Hermes's word
/// (empty when Hermes could not be reached) and stores it on the ask.
pub async fn release(st: &AppState, run: Uuid, agent: &Agent, key: Option<&str>, remote: &str) -> String {
    let ep = hermes::Endpoint { base: &agent.base_url, key };
    hermes::stop(&st.desk.client, &ep, remote).await;
    match hermes::status(&st.desk.client, &ep, remote).await {
        Ok(s) => {
            let w = s.word().to_string();
            set_remote(&st.pool, run, &w).await;
            w
        }
        Err(e) => {
            tracing::info!(error = %e, "hermes status after stop");
            String::new()
        }
    }
}

/// Asks Hermes how an ask's run is, and stores the answer.
pub async fn check(st: &AppState, user: Uuid, trip: Uuid, run: Uuid) -> Result<bool, sqlx::Error> {
    let row: Option<(Option<Uuid>, Option<String>)> = sqlx::query_as(
        "SELECT r.agent, r.remote_run FROM agent_runs r JOIN trips t ON t.id = r.trip \
         WHERE r.id = $1 AND r.trip = $2 AND t.owner = $3",
    )
    .bind(run)
    .bind(trip)
    .bind(user)
    .fetch_optional(&st.pool)
    .await?;
    let Some((agent, remote)) = row else { return Ok(false) };
    if let (Some(a), Some(remote)) = (agent, remote)
        && let Some(a) = agents::get(&st.pool, user, a).await?
    {
        let key = agents::key(&st.pool, &st.secrets, user, a.id).await?;
        let ep = hermes::Endpoint { base: &a.base_url, key: key.as_deref() };
        if let Ok(s) = hermes::status(&st.desk.client, &ep, &remote).await {
            set_remote(&st.pool, run, s.word()).await;
        }
    }
    Ok(true)
}

/// Starts an ask; returns the run's id.
pub async fn start(
    st: &AppState,
    user: Uuid,
    trip_id: Uuid,
    agent: Option<Uuid>,
    focus: Focus,
    words: &str,
) -> Result<Uuid, StartError> {
    let words = words.trim();
    if words.is_empty() || words.chars().count() > MAX_ASK {
        return Err(StartError::Refused(format!("Ask in 1 to {MAX_ASK} characters.")));
    }
    let trip = crate::trips::owned(&st.pool, user, trip_id).await?.ok_or(StartError::NotFound)?;
    if !focus_exists(&trip, focus) {
        return Err(StartError::NotFound);
    }
    let agent = agents::pick(&st.pool, user, agent)
        .await?
        .ok_or_else(|| StartError::Refused("Add an agent in Settings first.".into()))?;
    settle(st, trip_id).await?;
    let id = Uuid::new_v4();
    let r = sqlx::query(
        "INSERT INTO agent_runs (id, trip, user_id, agent, agent_name, focus_kind, focus_id, ask, status) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, 'running')",
    )
    .bind(id)
    .bind(trip_id)
    .bind(user)
    .bind(agent.id)
    .bind(&agent.name)
    .bind(focus.as_str())
    .bind(focus.id())
    .bind(words)
    .execute(&st.pool)
    .await;
    if let Err(sqlx::Error::Database(e)) = &r
        && e.is_unique_violation()
    {
        return match busy(&st.pool, trip_id).await? {
            Some(other) => Err(StartError::Busy(other)),
            None => Err(StartError::Refused("An agent was just working on this trip; ask again.".into())),
        };
    }
    r?;
    let key = agents::key(&st.pool, &st.secrets, user, agent.id).await?;
    let job = Job { st: st.clone(), run: id, trip: trip_id, user, agent, key, focus, words: words.to_string() };
    spawn(job, Resume::Fresh);
    Ok(id)
}

fn focus_exists(trip: &Trip, focus: Focus) -> bool {
    match focus {
        Focus::Trip | Focus::Route | Focus::Wishlist | Focus::Draft => true,
        Focus::Stop(s) => trip.stop(s).is_some_and(|s| !s.deleted),
        Focus::Day(d) => trip.ordered_days().iter().any(|x| x.id == d),
        Focus::Item(i) => trip.item(i).is_some_and(|i| !i.deleted),
    }
}

/// Answers the question a run asked, and lets it go on.
pub async fn answer(st: &AppState, user: Uuid, trip: Uuid, run: Uuid, chosen: usize) -> Result<(), StartError> {
    type Row = (Uuid, String, String, Option<Uuid>, Option<Value>, String);
    let row: Option<Row> = sqlx::query_as(
        "SELECT r.id, r.status, r.ask, r.agent, r.question, r.focus_kind FROM agent_runs r \
         JOIN trips t ON t.id = r.trip WHERE r.id = $1 AND r.trip = $2 AND t.owner = $3",
    )
    .bind(run)
    .bind(trip)
    .bind(user)
    .fetch_optional(&st.pool)
    .await?;
    let Some((_, status, ask, agent_id, question, focus_kind)) = row else { return Err(StartError::NotFound) };
    let focus_id: Option<Uuid> =
        sqlx::query_scalar("SELECT focus_id FROM agent_runs WHERE id = $1").bind(run).fetch_one(&st.pool).await?;
    let mut q: Question = question.and_then(|q| serde_json::from_value(q).ok()).ok_or(StartError::NotFound)?;
    if status != "asking" || q.chosen.is_some() {
        return Err(StartError::Refused("That question was already answered.".into()));
    }
    let answer = q.answers.get(chosen).cloned().ok_or(StartError::NotFound)?;
    let agent = match agent_id {
        Some(a) => agents::get(&st.pool, user, a).await?,
        None => None,
    }
    .ok_or_else(|| StartError::Refused("The agent that asked was removed.".into()))?;
    let focus = Focus::parse(&focus_kind, focus_id).ok_or(StartError::NotFound)?;
    settle(st, trip).await?;
    q.chosen = Some(chosen);
    let r = sqlx::query(
        "UPDATE agent_runs SET status = 'running', question = $2, finished_at = NULL WHERE id = $1 AND status = 'asking'",
    )
    .bind(run)
    .bind(serde_json::to_value(&q).unwrap_or_default())
    .execute(&st.pool)
    .await;
    if let Err(sqlx::Error::Database(e)) = &r
        && e.is_unique_violation()
    {
        return Err(StartError::Refused("An agent is already working on this trip; wait for it or stop it.".into()));
    }
    r?;
    let key = agents::key(&st.pool, &st.secrets, user, agent.id).await?;
    let job = Job { st: st.clone(), run, trip, user, agent, key, focus, words: ask };
    spawn(job, Resume::Answer(answer));
    Ok(())
}

/// Stops a run: the request is dropped (the connection closes), Hermes is
/// told, and the run keeps what it had.
pub async fn stop(st: &AppState, user: Uuid, trip: Uuid, run: Uuid) -> Result<bool, sqlx::Error> {
    let mine: Option<Uuid> = sqlx::query_scalar(
        "SELECT r.id FROM agent_runs r JOIN trips t ON t.id = r.trip WHERE r.id = $1 AND r.trip = $2 AND t.owner = $3",
    )
    .bind(run)
    .bind(trip)
    .bind(user)
    .fetch_optional(&st.pool)
    .await?;
    if mine.is_none() {
        return Ok(false);
    }
    let running = st.desk.running.lock().ok().and_then(|mut m| m.remove(&run));
    let mut note = String::new();
    let mut remote: Option<String> = None;
    if let Some(r) = &running {
        r.abort.abort();
        note = r.live.borrow().note.clone();
        r.live.send_modify(|l| l.done = true);
        remote = r.remote.lock().ok().and_then(|g| g.run.clone());
    }
    // The stored run too: an ask a restart left behind, or one whose task
    // ended before it was told.
    let (agent, stored, word): (Option<Uuid>, Option<String>, String) =
        sqlx::query_as("SELECT agent, remote_run, remote_status FROM agent_runs WHERE id = $1")
            .bind(run)
            .fetch_one(&st.pool)
            .await?;
    let remote = remote.or(stored).filter(|_| !hermes::ended(&word));
    if let (Some(remote), Some(a)) = (remote, agent)
        && let Some(a) = agents::get(&st.pool, user, a).await?
        && a.kind == Kind::Hermes
    {
        let key = agents::key(&st.pool, &st.secrets, user, a.id).await?;
        release(st, run, &a, key.as_deref(), &remote).await;
    }
    sqlx::query(
        "UPDATE agent_runs SET status = 'stopped', note = CASE WHEN note = '' THEN $2 ELSE note END, finished_at = now() \
         WHERE id = $1 AND status IN ('running', 'asking')",
    )
    .bind(run)
    .bind(proposal::prose_of(&note))
    .execute(&st.pool)
    .await?;
    Ok(true)
}

struct Job {
    st: AppState,
    run: Uuid,
    trip: Uuid,
    user: Uuid,
    agent: Agent,
    key: Option<String>,
    focus: Focus,
    words: String,
}

enum Resume {
    Fresh,
    Answer(String),
    /// Follow a Hermes run that is already going (after a restart), from
    /// when the ask began.
    Follow(String, jiff::Timestamp),
}

/// Starts the task of a run, unless one runs for it already.
fn spawn(job: Job, resume: Resume) {
    let since = match &resume {
        Resume::Follow(_, t) => *t,
        _ => jiff::Timestamp::now(),
    };
    let (tx, _) = watch::channel(Live { since, ..Live::default() });
    let live = Arc::new(tx);
    let remote: SharedRemote = Arc::default();
    let st = job.st.clone();
    let run = job.run;
    let agent = job.agent.id;
    let (live2, remote2) = (live.clone(), remote.clone());
    // Registered before the task runs, so a fast run can't finish first.
    let mut map = st.desk.running.lock().unwrap_or_else(|p| p.into_inner());
    if map.contains_key(&run) {
        return;
    }
    let task = tokio::spawn(async move {
        let st = job.st.clone();
        let outcome = go(&job, &live2, &remote2, resume).await;
        // Hermes always hears the end: a run it still holds is stopped.
        let held = remote2.lock().ok().and_then(|r| r.run.clone().filter(|_| !hermes::ended(&r.status)));
        if let Some(held) = held {
            let w = release(&st, job.run, &job.agent, job.key.as_deref(), &held).await;
            live2.send_modify(|l| l.remote = w);
        }
        if let Err(e) = outcome {
            tracing::warn!(run = %job.run, error = %e, "agent run");
            let note = proposal::prose_of(&live2.borrow().note);
            let _ = sqlx::query(
                "UPDATE agent_runs SET status = 'failed', error = $2, note = $3, finished_at = now() \
                 WHERE id = $1 AND status = 'running'",
            )
            .bind(job.run)
            .bind(e.chars().take(500).collect::<String>())
            .bind(note)
            .execute(&st.pool)
            .await;
        }
        if let Ok(mut m) = st.desk.running.lock() {
            m.remove(&job.run);
        }
        live2.send_modify(|l| l.done = true);
    });
    map.insert(run, Running { abort: task.abort_handle(), live, remote, agent });
}

/// Everything a run knows about the trip.
struct Scene {
    trip: Trip,
    places: HashMap<Uuid, PlaceBrief>,
    ctx: Context,
    tripwire: Tripwire,
    /// Places `places_near` returned, by `type/id`.
    found: HashMap<String, Found>,
}

async fn scene(job: &Job) -> Result<Scene, String> {
    let db = |e: sqlx::Error| {
        tracing::error!(error = %e, "agent run database");
        "Something went wrong on the server.".to_string()
    };
    let st = &job.st;
    let trip = crate::trips::owned(&st.pool, job.user, job.trip).await.map_err(db)?.ok_or("The trip is gone.")?;
    let places = places_of(&st.pool, &trip).await.map_err(db)?;
    let private: Vec<Private> = crate::trips::opened(&st.pool, &st.secrets, job.trip)
        .await
        .map_err(db)?
        .into_iter()
        .map(|o| Private {
            owner: if o.owner_id == trip.id {
                private::Owner::Trip
            } else if trip.stop(o.owner_id).is_some() {
                private::Owner::Stop(o.owner_id)
            } else {
                private::Owner::Item(o.owner_id)
            },
            class: o.class,
            label: o.label,
            value: o.value,
        })
        .collect();
    let ideas = idea_briefs(&st.pool, job.trip).await.map_err(db)?;
    let mut places = places;
    let idea_places: Vec<Uuid> = ideas.iter().filter_map(|i| i.place).filter(|p| !places.contains_key(p)).collect();
    places.extend(places_by_id(&st.pool, &idea_places).await.map_err(db)?);
    let traveler = agents::traveler::load(&st.pool, job.user).await.map_err(db)?;
    let photos: Option<std::collections::HashSet<Uuid>> = match st.photos {
        Some(_) => Some(crate::trips::covers(&st.pool, job.trip).await.map_err(db)?.into_keys().collect()),
        None => None,
    };
    let ctx = context::build(&Input {
        trip: &trip,
        places: &places,
        private: &private,
        ideas: &ideas,
        traveler: &traveler,
        focus: job.focus,
        classes: &job.agent.classes,
        photos: photos.as_ref(),
    });
    let tripwire = Tripwire::new(&private);
    Ok(Scene { trip, places, ctx, tripwire, found: HashMap::new() })
}

pub async fn places_of(pool: &PgPool, trip: &Trip) -> Result<HashMap<Uuid, PlaceBrief>, sqlx::Error> {
    // The start, the end and the fixed days are places too (milestone 7).
    let mut ids: Vec<Uuid> = trip.home.into_iter().chain(trip.end_place).collect();
    ids.extend(trip.brief.fixed.iter().filter_map(|f| f.place));
    for s in &trip.stops {
        ids.extend(s.place);
        ids.extend(s.stay.as_ref().and_then(|x| x.place));
    }
    for i in &trip.items {
        ids.extend(i.place);
    }
    places_by_id(pool, &ids).await
}

pub async fn places_by_id(pool: &PgPool, ids: &[Uuid]) -> Result<HashMap<Uuid, PlaceBrief>, sqlx::Error> {
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    let rows: Vec<(Uuid, String, String, f64, f64)> =
        sqlx::query_as("SELECT id, name, area, lat, lon FROM places WHERE id = ANY($1)")
            .bind(ids)
            .fetch_all(pool)
            .await?;
    Ok(rows
        .into_iter()
        .map(|(id, name, area, lat, lon)| (id, PlaceBrief { name, area, lat: Some(lat), lon: Some(lon) }))
        .collect())
}

pub async fn idea_briefs(pool: &PgPool, trip: Uuid) -> Result<Vec<IdeaBrief>, sqlx::Error> {
    type Row = (Uuid, Option<Uuid>, String, String, String, Option<i16>, Option<Uuid>);
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT id, stop, title, kind, status, minutes, place FROM ideas WHERE trip = $1 ORDER BY created_at, id",
    )
    .bind(trip)
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .filter_map(|(id, stop, title, kind, status, minutes, place)| {
            Some(IdeaBrief {
                id,
                stop,
                title,
                kind: IdeaKind::parse(&kind)?,
                status,
                minutes: minutes.filter(|m| *m > 0).map(|m| m as u16),
                place,
            })
        })
        .collect())
}

/// Where "near the stop" is: its stay's place, else its own place.
pub fn anchor(trip: &Trip, places: &HashMap<Uuid, PlaceBrief>, stop: Uuid) -> Option<(f64, f64)> {
    tabidachi_core::agent::context::anchor(trip, places, stop)
}

async fn save_transcript(st: &AppState, run: Uuid, t: &Transcript) {
    let text = serde_json::to_string(t).unwrap_or_default();
    let sealed = st.secrets.seal(&text, &aad(run));
    let _ = sqlx::query("UPDATE agent_runs SET transcript = $2 WHERE id = $1")
        .bind(run)
        .bind(sealed)
        .execute(&st.pool)
        .await;
}

/// The transcript, opened, for "What it was sent". Owner-checked.
pub async fn transcript(st: &AppState, user: Uuid, trip: Uuid, run: Uuid) -> Result<Option<Transcript>, sqlx::Error> {
    let sealed: Option<Option<Vec<u8>>> = sqlx::query_scalar(
        "SELECT r.transcript FROM agent_runs r JOIN trips t ON t.id = r.trip WHERE r.id = $1 AND r.trip = $2 AND t.owner = $3",
    )
    .bind(run)
    .bind(trip)
    .bind(user)
    .fetch_optional(&st.pool)
    .await?;
    Ok(sealed.flatten().and_then(|s| st.secrets.open(&s, &aad(run)).ok()).and_then(|t| serde_json::from_str(&t).ok()))
}

async fn load_transcript(st: &AppState, run: Uuid) -> Transcript {
    let sealed: Option<Option<Vec<u8>>> = sqlx::query_scalar("SELECT transcript FROM agent_runs WHERE id = $1")
        .bind(run)
        .fetch_optional(&st.pool)
        .await
        .ok()
        .flatten();
    sealed
        .flatten()
        .and_then(|s| st.secrets.open(&s, &aad(run)).ok())
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

/// The run itself; Err is a sentence for the panel.
async fn go(job: &Job, live: &Arc<watch::Sender<Live>>, remote: &SharedRemote, resume: Resume) -> Result<(), String> {
    let mut scene = scene(job).await?;
    let mut t = match &resume {
        Resume::Fresh => Transcript::default(),
        Resume::Answer(_) | Resume::Follow(..) => load_transcript(&job.st, job.run).await,
    };
    if !t.lines.is_empty() {
        let lines = t.lines.clone();
        live.send_modify(|l| l.lines = lines);
    }
    let mut tally = Tally::default();
    let outcome = match job.agent.kind {
        Kind::OpenAi => openai_loop(job, live, &mut scene, &mut t, &mut tally, &resume).await,
        Kind::Hermes => hermes_loop(job, live, remote, &mut scene, &mut t, &mut tally, &resume).await,
    };
    t.lines = live.borrow().lines.clone();
    save_transcript(&job.st, job.run, &t).await;
    let note = proposal::prose_of(&live.borrow().note);
    outcome?;
    let status = if tally.question.is_some() { "asking" } else { "done" };
    sqlx::query(
        "UPDATE agent_runs SET status = $2, note = $3, question = COALESCE($4, question), \
         tokens_in = COALESCE(tokens_in, 0) + $5, tokens_out = COALESCE(tokens_out, 0) + $6, \
         finished_at = CASE WHEN $2 = 'done' THEN now() ELSE NULL END WHERE id = $1 AND status = 'running'",
    )
    .bind(job.run)
    .bind(status)
    .bind(note.chars().take(4000).collect::<String>())
    .bind(tally.question.as_ref().and_then(|q| serde_json::to_value(q).ok()))
    .bind(tally.tokens_in as i32)
    .bind(tally.tokens_out as i32)
    .execute(&job.st.pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(())
}

#[derive(Default)]
struct Tally {
    ideas: usize,
    photos: usize,
    changes: usize,
    change_calls: usize,
    question: Option<Question>,
    tokens_in: i64,
    tokens_out: i64,
}

fn line(live: &watch::Sender<Live>, l: Line) {
    live.send_modify(|x| {
        x.progress = match &l {
            Line::Tool(t) | Line::Refused(t) | Line::Declined(t) | Line::Result(t) => tools::cut(t, 80),
        };
        x.progress_at = Some(jiff::Timestamp::now());
        x.lines.push(l);
    });
}

/// The agent moved: its text, a tool, an event.
fn moved(l: &mut Live, what: &str) {
    l.progress_at = Some(jiff::Timestamp::now());
    if l.progress != what {
        l.progress = what.to_string();
    }
}

fn tools_for(job: &Job) -> Tools {
    let s = &job.st.desk.sources;
    Tools {
        places_near: s.overpass.is_some(),
        guide: s.wikivoyage.is_some(),
        search: job.agent.web && s.searxng.is_some(),
        read_page: job.agent.web,
        photos: job.st.photos.is_some(),
    }
}

async fn openai_loop(
    job: &Job,
    live: &Arc<watch::Sender<Live>>,
    scene: &mut Scene,
    t: &mut Transcript,
    tally: &mut Tally,
    resume: &Resume,
) -> Result<(), String> {
    let tools = tools_for(job);
    let tool_list = prompt::tools(&tools);
    match resume {
        Resume::Fresh => {
            let facts = Facts { hermes: false, classes: &job.agent.classes, tools: &tools };
            t.messages.push(json!({"role": "system", "content": prompt::system(&facts)}));
            t.messages.push(json!({"role": "user", "content": prompt::ask(&scene.ctx, &job.words)}));
        }
        Resume::Follow(..) => return Err("This agent cannot be followed again.".into()),
        Resume::Answer(a) => {
            let call = t.pending_call.take().unwrap_or_default();
            t.messages
                .push(json!({"role": "tool", "tool_call_id": call, "content": format!("The traveler chose: {a}")}));
            tally.question = None;
        }
    }
    save_transcript(&job.st, job.run, t).await;
    let ep = openai::Endpoint { base: &job.agent.base_url, key: job.key.as_deref(), model: &job.agent.model };
    for round in 0..MAX_ROUNDS {
        let live_text = live.clone();
        let mut on_text = move |s: &str| {
            live_text.send_modify(|l| {
                l.note.push_str(s);
                moved(l, "writing its answer");
            })
        };
        // Tools are offered until the last round, which must answer.
        let offer = if round + 1 < MAX_ROUNDS { tool_list.clone() } else { json!([]) };
        let turn = openai::chat(&job.st.desk.client, &ep, &t.messages, &offer, job.st.desk.waits, &mut on_text).await?;
        tally.tokens_in += turn.tokens_in.unwrap_or(0);
        tally.tokens_out += turn.tokens_out.unwrap_or(0);
        let mut msg = json!({"role": "assistant", "content": turn.content});
        if !turn.tool_calls.is_empty() {
            msg["tool_calls"] = Value::Array(
                turn.tool_calls
                    .iter()
                    .map(|c| json!({"id": c.id, "type": "function", "function": {"name": c.name, "arguments": c.arguments}}))
                    .collect(),
            );
        }
        t.messages.push(msg);
        if turn.tool_calls.is_empty() {
            return Ok(());
        }
        if !turn.content.trim().is_empty() {
            live.send_modify(|l| l.note.push_str("\n\n"));
        }
        let mut asked = false;
        for c in &turn.tool_calls {
            let result =
                match serde_json::from_str::<Value>(if c.arguments.trim().is_empty() { "{}" } else { &c.arguments }) {
                    Err(_) => "Error: the arguments are not JSON.".to_string(),
                    Ok(args) => {
                        if asked {
                            "Error: you already asked a question; wait for the answer.".to_string()
                        } else {
                            call_tool(job, live, scene, tally, &c.name, &args, &tools).await
                        }
                    }
                };
            if c.name == "ask_choice" && tally.question.is_some() && !asked {
                asked = true;
                t.pending_call = Some(c.id.clone());
            }
            t.messages
                .push(json!({"role": "tool", "tool_call_id": c.id, "content": tools::cut(&result, TOOL_TEXT_MAX)}));
        }
        save_transcript(&job.st, job.run, t).await;
        if asked {
            return Ok(());
        }
    }
    Ok(())
}

async fn call_tool(
    job: &Job,
    live: &watch::Sender<Live>,
    scene: &mut Scene,
    tally: &mut Tally,
    name: &str,
    args: &Value,
    tools: &Tools,
) -> String {
    if let Some(class) = scene.tripwire.check(args) {
        let what = class.label().to_lowercase();
        line(live, Line::Refused(format!("Refused a {} call holding a private value ({what}).", tool_name(name))));
        return format!(
            "Refused: the arguments contain a value the traveler marked private ({what}). \
             Never put private details in tool arguments; try again without it."
        );
    }
    let s = |k: &str| args.get(k).and_then(Value::as_str).unwrap_or("").trim().to_string();
    let st = &job.st;
    let cached = |key: String| st.desk.cache.get(&key).map(|v| (key, Some(v))).unwrap_or_else(|| (String::new(), None));
    match name {
        "places_near" if tools.places_near => {
            let kind = s("kind");
            let radius = args.get("radius_m").and_then(Value::as_u64).unwrap_or(1500).clamp(100, 5000) as u32;
            let near = s("near");
            let (at, area) = match where_is(scene, &near) {
                Some(x) => x,
                None => return format!("Error: {near} is not a stop or a plan with a place."),
            };
            line(live, Line::Tool(format!("Looked for {} near {near}", kind.replace('_', " "))));
            let key = format!("overpass|{kind}|{:.4}|{:.4}|{radius}", at.0, at.1);
            let body = match cached(key.clone()) {
                (_, Some(b)) => b,
                _ => match tools::places_near(
                    &st.desk.client,
                    st.desk.sources.overpass.as_deref().unwrap_or(""),
                    &kind,
                    at,
                    radius,
                )
                .await
                {
                    Ok(b) => {
                        st.desk.cache.put(key, b.clone());
                        b
                    }
                    Err(e) => return format!("Error: {e}"),
                },
            };
            match tools::overpass_answer(&body, at, &area) {
                Ok((v, found)) => {
                    for f in found {
                        scene.found.insert(format!("{}/{}", f.osm_type, f.osm_id), f);
                    }
                    v.to_string()
                }
                Err(e) => format!("Error: {e}"),
            }
        }
        "guide" if tools.guide => {
            let d = s("destination");
            line(live, Line::Tool(format!("Read the Wikivoyage guide to {d}")));
            let key = format!("guide|{}", d.to_lowercase());
            match cached(key.clone()) {
                (_, Some(b)) => b,
                _ => match tools::guide(&st.desk.client, st.desk.sources.wikivoyage.as_deref().unwrap_or(""), &d).await
                {
                    Ok(b) => {
                        st.desk.cache.put(key, b.clone());
                        b
                    }
                    Err(e) => format!("Error: {e}"),
                },
            }
        }
        "search" if tools.search => {
            let q = s("query");
            line(live, Line::Tool(format!("Searched the web for \"{}\"", tools::cut(&q, 80))));
            let key = format!("search|{}", q.to_lowercase());
            match cached(key.clone()) {
                (_, Some(b)) => b,
                _ => match tools::search(&st.desk.client, st.desk.sources.searxng.as_deref().unwrap_or(""), &q).await {
                    Ok(b) => {
                        st.desk.cache.put(key, b.clone());
                        b
                    }
                    Err(e) => format!("Error: {e}"),
                },
            }
        }
        "read_page" if tools.read_page => {
            let u = s("url");
            let host = reqwest::Url::parse(&u).ok().and_then(|x| x.host_str().map(str::to_string)).unwrap_or_default();
            line(live, Line::Tool(format!("Read a page on {}", if host.is_empty() { "the web" } else { &host })));
            let key = format!("page|{u}");
            match cached(key.clone()) {
                (_, Some(b)) => b,
                _ => match tools::read_page(&u).await {
                    Ok(b) => {
                        st.desk.cache.put(key, b.clone());
                        b
                    }
                    Err(e) => format!("Error: {e}"),
                },
            }
        }
        "propose_ideas" => {
            let drafts: Vec<IdeaDraft> = match args.get("ideas").and_then(Value::as_array) {
                Some(list) => {
                    let mut out = Vec::new();
                    let mut bad = Vec::new();
                    for (n, x) in list.iter().enumerate() {
                        match serde_json::from_value::<IdeaDraft>(x.clone()) {
                            Ok(d) => out.push(d),
                            Err(e) => bad.push(format!("idea {}: {e}", n + 1)),
                        }
                    }
                    if !bad.is_empty() && out.is_empty() {
                        return format!("Error: no idea could be read: {}", bad.join("; "));
                    }
                    out
                }
                None => return "Error: send {\"ideas\": [...]}.".into(),
            };
            take_ideas(job, live, scene, tally, &drafts).await
        }
        "propose_changes" => {
            tally.change_calls += 1;
            if tally.change_calls > 2 {
                return "Error: one batch and one repair per ask; tell the traveler what else you would change.".into();
            }
            let summary = s("summary");
            let mut list = Vec::new();
            let mut unread = Vec::new();
            for (n, x) in args.get("changes").and_then(Value::as_array).into_iter().flatten().enumerate() {
                match serde_json::from_value::<Change>(strip_nulls(x)) {
                    Ok(c) => list.push((n, c)),
                    Err(e) => unread.push((n, format!("does not read: {e}"))),
                }
            }
            let left_out: Vec<LeftOut> = args
                .get("left_out")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|x| serde_json::from_value(strip_nulls(x)).ok())
                .collect();
            take_changes(job, live, scene, tally, &summary, list, unread, &left_out).await
        }
        "propose_photos" => {
            let asks: Vec<PhotoAsk> = args
                .get("photos")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|x| serde_json::from_value(x.clone()).ok())
                .collect();
            if asks.is_empty() {
                return "Error: send {\"photos\": [{\"for\": \"s1\", \"query\": \"...\"}]}.".into();
            }
            take_photos(job, scene, tally, &asks).await
        }
        "ask_choice" => {
            if tally.question.is_some() {
                return "Error: one question per ask.".into();
            }
            let c: Choice = match serde_json::from_value(args.clone()) {
                Ok(c) => c,
                Err(e) => return format!("Error: {e}"),
            };
            match c.checked() {
                Ok(c) => {
                    tally.question = Some(Question { question: c.question, answers: c.answers, chosen: None });
                    "Asked. The traveler's answer comes back as this call's result.".into()
                }
                Err(e) => format!("Error: {e}"),
            }
        }
        _ => format!("Error: there is no tool called {name}."),
    }
}

/// Optional fields sent as null mean "not given", except the ones where
/// null clears (times and duration on an edit).
fn strip_nulls(v: &Value) -> Value {
    let Some(o) = v.as_object() else { return v.clone() };
    let edit = o.get("op").and_then(Value::as_str) == Some("edit_plan");
    let keep = |k: &str| edit && ["start", "end", "duration_min"].contains(&k);
    Value::Object(o.iter().filter(|(k, x)| !x.is_null() || keep(k)).map(|(k, x)| (k.clone(), x.clone())).collect())
}

fn tool_name(n: &str) -> &str {
    match n {
        "places_near" => "place lookup",
        "guide" => "guide",
        "search" => "web search",
        "read_page" => "page read",
        _ => "proposal",
    }
}

fn where_is(scene: &Scene, handle: &str) -> Option<((f64, f64), String)> {
    use tabidachi_core::agent::handles::Node;
    if let Some(s) = scene.ctx.handles.get(handle, Node::Stop) {
        let area = scene.trip.stop(s).map(|s| s.name.clone()).unwrap_or_default();
        return anchor(&scene.trip, &scene.places, s).map(|a| (a, area));
    }
    let i = scene.ctx.handles.get(handle, Node::Item)?;
    let p = scene.trip.item(i)?.place.and_then(|p| scene.places.get(&p))?;
    Some(((p.lat?, p.lon?), p.area.clone()))
}

/// A place for a hint: an OSM object `places_near` returned, or a name
/// looked up near `near` (the first match). Stored once per person.
async fn place_for(
    st: &AppState,
    user: Uuid,
    scene: &Scene,
    hint: &PlaceHint,
    near: Option<(f64, f64)>,
) -> Option<Uuid> {
    let (name, area, country, lat, lon, osm_type, osm_id, wikidata) = match hint {
        PlaceHint::Osm { osm_type, osm_id } => {
            let f = scene.found.get(&format!("{osm_type}/{osm_id}"))?;
            (f.name.clone(), f.area.clone(), String::new(), f.lat, f.lon, f.osm_type.clone(), f.osm_id, String::new())
        }
        PlaceHint::Name { name } => {
            let geo = st.geo.as_ref()?;
            let hit = geo.search(name, near).await.ok()?.into_iter().next()?;
            // A match far from the stop is someone else's place of that name.
            if let Some(n) = near
                && tools::distance(n, (hit.lat, hit.lon)) > 60_000.0
            {
                return None;
            }
            (hit.name, hit.area, hit.country, hit.lat, hit.lon, hit.osm_type, hit.osm_id, hit.wikidata)
        }
    };
    remember_place(&st.pool, user, &name, &area, &country, lat, lon, &osm_type, osm_id, &wikidata).await.ok()
}

/// Every point the trip is known to touch: the start, the end, the fixed
/// days and the stops.
fn bounds_at(scene: &Scene) -> Vec<(f64, f64)> {
    let t = &scene.trip;
    let at = |p: Option<Uuid>| p.and_then(|p| scene.places.get(&p)).and_then(|p| Some((p.lat?, p.lon?)));
    let mut v: Vec<(f64, f64)> = [t.home, t.end_place].into_iter().filter_map(at).collect();
    v.extend(t.brief.fixed.iter().filter_map(|f| at(f.place)));
    v.extend(t.route().iter().filter_map(|s| anchor(t, &scene.places, s.id)));
    v
}

/// Farthest an idea for the whole trip may be from the trip's points.
const TRIP_IDEA_KM: f64 = 400.0;

/// A place for an idea for the whole trip: the match nearest the trip's
/// bounds, within `TRIP_IDEA_KM` of one when there are any; the name with
/// the brief's "where" when the name alone finds nothing near.
async fn trip_place_for(st: &AppState, user: Uuid, scene: &Scene, hint: &PlaceHint) -> Option<Uuid> {
    let PlaceHint::Name { name } = hint else {
        return place_for(st, user, scene, hint, None).await;
    };
    let geo = st.geo.as_ref()?;
    let bounds = bounds_at(scene);
    let gap =
        |h: &crate::geo::Hit| bounds.iter().map(|p| tools::distance(*p, (h.lat, h.lon))).fold(f64::INFINITY, f64::min);
    let mut queries = vec![name.clone()];
    let region = scene.trip.brief.place.trim();
    if !region.is_empty() && !name.to_lowercase().contains(&region.to_lowercase()) {
        queries.push(format!("{name}, {region}"));
    }
    for q in queries {
        let Ok(hits) = geo.search(&q, None).await else { continue };
        let best = if bounds.is_empty() {
            hits.into_iter().next()
        } else {
            hits.into_iter().filter(|h| gap(h) <= TRIP_IDEA_KM * 1000.0).min_by(|a, b| gap(a).total_cmp(&gap(b)))
        };
        if let Some(hit) = best {
            return remember_place(
                &st.pool,
                user,
                &hit.name,
                &hit.area,
                &hit.country,
                hit.lat,
                hit.lon,
                &hit.osm_type,
                hit.osm_id,
                &hit.wikidata,
            )
            .await
            .ok();
        }
    }
    None
}

/// A new stop's place: a town looked up by name, the match nearest the
/// route when there is one (a stop can be far from the others, so there is
/// no fence, only a choice among namesakes).
async fn stop_place_for(
    st: &AppState,
    user: Uuid,
    scene: &Scene,
    hint: &PlaceHint,
    route_at: &[(f64, f64)],
) -> Option<Uuid> {
    let PlaceHint::Name { name } = hint else {
        return place_for(st, user, scene, hint, None).await;
    };
    let geo = st.geo.as_ref()?;
    let hits = geo.search(name, None).await.ok()?;
    let gap = |h: &crate::geo::Hit| {
        route_at.iter().map(|p| tools::distance(*p, (h.lat, h.lon))).fold(f64::INFINITY, f64::min)
    };
    let hit = hits.into_iter().min_by(|a, b| gap(a).total_cmp(&gap(b)))?;
    remember_place(
        &st.pool,
        user,
        &hit.name,
        &hit.area,
        &hit.country,
        hit.lat,
        hit.lon,
        &hit.osm_type,
        hit.osm_id,
        &hit.wikidata,
    )
    .await
    .ok()
}

/// New stops take their place's time zone.
async fn stop_zones(pool: &PgPool, planned: &mut [proposal::Planned]) {
    use tabidachi_core::ops::Op;
    let ids: Vec<Uuid> = planned
        .iter()
        .flat_map(|p| p.ops.iter())
        .filter_map(|o| match o {
            Op::AddStop { place: Some(p), tz: None, .. } => Some(*p),
            _ => None,
        })
        .collect();
    if ids.is_empty() {
        return;
    }
    let zones: HashMap<Uuid, String> =
        sqlx::query_as::<_, (Uuid, String)>("SELECT id, tz FROM places WHERE id = ANY($1) AND tz IS NOT NULL")
            .bind(&ids)
            .fetch_all(pool)
            .await
            .unwrap_or_default()
            .into_iter()
            .collect();
    for o in planned.iter_mut().flat_map(|p| p.ops.iter_mut()) {
        if let Op::AddStop { place: Some(p), tz, .. } = o
            && tz.is_none()
        {
            *tz = zones.get(p).cloned();
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub async fn remember_place(
    pool: &PgPool,
    owner: Uuid,
    name: &str,
    area: &str,
    country: &str,
    lat: f64,
    lon: f64,
    osm_type: &str,
    osm_id: i64,
    wikidata: &str,
) -> Result<Uuid, sqlx::Error> {
    let wikidata = if crate::covers::is_qid(wikidata) { wikidata } else { "" };
    if osm_id != 0
        && let Some(p) =
            sqlx::query_scalar::<_, Uuid>("SELECT id FROM places WHERE owner = $1 AND osm_type = $2 AND osm_id = $3")
                .bind(owner)
                .bind(osm_type)
                .bind(osm_id)
                .fetch_optional(pool)
                .await?
    {
        // A place kept before Wikidata ids were asked for learns its own.
        if !wikidata.is_empty() {
            sqlx::query("UPDATE places SET wikidata = $2 WHERE id = $1 AND wikidata = ''")
                .bind(p)
                .bind(wikidata)
                .execute(pool)
                .await?;
        }
        return Ok(p);
    }
    let clip = |s: &str, n: usize| s.trim().chars().take(n).collect::<String>();
    let id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO places (id, owner, name, area, country, lat, lon, osm_type, osm_id, tz, wikidata) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11) ON CONFLICT DO NOTHING",
    )
    .bind(id)
    .bind(owner)
    .bind(clip(name, 200))
    .bind(clip(area, 120))
    .bind(clip(country, 80))
    .bind(lat)
    .bind(lon)
    .bind(clip(osm_type, 16))
    .bind(osm_id)
    .bind(crate::geo::zone_at(lat, lon))
    .bind(wikidata)
    .execute(pool)
    .await?;
    Ok(id)
}

fn texts_of_idea(d: &IdeaDraft) -> Value {
    json!([d.title, d.why, d.notes, d.place])
}

/// An agent's photo asks: the server searches (the queue), for stops and
/// for activities and meals. One without a photo gets the find; one with a
/// photo has it offered (Photos plan, choice 1). The words pass the
/// tripwire like everything else an agent writes.
async fn take_photos(job: &Job, scene: &Scene, tally: &mut Tally, asks: &[PhotoAsk]) -> String {
    use crate::photos::{Slot, Then, Want};
    use tabidachi_core::agent::handles::Node;
    use tabidachi_core::trip::Kind as ItemKind;
    let Some(photos) = &job.st.photos else {
        return "Not looked for: this server does not look photos up.".into();
    };
    let have: std::collections::HashSet<Uuid> =
        crate::trips::covers(&job.st.pool, job.trip).await.map(|c| c.into_keys().collect()).unwrap_or_default();
    let mut bad = Vec::new();
    let mut queued = 0;
    for (n, a) in asks.iter().take(proposal::PHOTO_ASKS).enumerate() {
        let Some(words) = a.words() else {
            bad.push(format!("photo {}: no words to search for", n + 1));
            continue;
        };
        if let Some(c) = scene.tripwire.check(&json!([words])) {
            bad.push(format!("photo {}: holds a private value ({})", n + 1, c.label().to_lowercase()));
            continue;
        }
        let handle = a.target.trim();
        let (slot, need) = if let Some(s) = scene.ctx.handles.get(handle, Node::Stop) {
            (Slot::Stop(s), crate::covers::Need::Banner)
        } else if let Some(i) = scene.ctx.handles.get(handle, Node::Item)
            && scene.trip.item(i).is_some_and(|i| matches!(i.kind, ItemKind::Activity | ItemKind::Meal))
        {
            (Slot::Item(i), crate::covers::Need::Plan)
        } else {
            bad.push(format!("photo {}: {handle} is not a stop or an activity or meal plan", n + 1));
            continue;
        };
        let then = if have.contains(&match slot {
            Slot::Stop(id) | Slot::Item(id) | Slot::Idea(id) => id,
        }) {
            Then::Offer { run: Some(job.run) }
        } else {
            Then::Fill
        };
        photos.queue(crate::photos::Job {
            owner: job.user,
            trip: job.trip,
            slot,
            want: Want::Search(words),
            need,
            then,
        });
        queued += 1;
    }
    tally.photos += queued;
    let mut out = format!("{queued} photo lookup{} queued.", if queued == 1 { "" } else { "s" });
    if !bad.is_empty() {
        out.push_str(&format!(" Not looked for: {}.", bad.join("; ")));
    }
    out
}

async fn take_ideas(
    job: &Job,
    live: &watch::Sender<Live>,
    scene: &Scene,
    tally: &mut Tally,
    drafts: &[IdeaDraft],
) -> String {
    // The tripwire on what would be written to the board, too.
    let mut bad = Vec::new();
    let mut keep = Vec::new();
    let mut index = Vec::new();
    for (n, d) in drafts.iter().enumerate() {
        match scene.tripwire.check(&texts_of_idea(d)) {
            Some(c) => bad.push((n, format!("holds a private value ({})", c.label().to_lowercase()))),
            None => {
                keep.push(d.clone());
                index.push(n);
            }
        }
    }
    let (good, refused) = proposal::ideas(&scene.ctx, &keep);
    bad.extend(refused.into_iter().map(|(k, r)| (index.get(k).copied().unwrap_or(k), r)));
    bad.sort_by_key(|(n, _)| *n);
    let mut added = 0;
    for (n, idea) in good.iter().enumerate() {
        let place = match (&idea.place, idea.stop) {
            (Some(h), Some(stop)) => {
                place_for(&job.st, job.user, scene, h, anchor(&scene.trip, &scene.places, stop)).await
            }
            // An idea for the whole trip: near the trip's bounds, by its
            // place's name, else its title (milestone 7).
            (h, None) => {
                let hint = h.clone().unwrap_or(PlaceHint::Name { name: idea.title.clone() });
                trip_place_for(&job.st, job.user, scene, &hint).await
            }
            (None, Some(_)) => None,
        };
        let r = super::ideas::insert(&job.st, job.trip, job.run, idea, place).await;
        match r {
            Ok(_) => added += 1,
            Err(e) => {
                tracing::error!(error = %e, "idea insert");
                bad.push((n, "could not be saved".into()));
            }
        }
    }
    tally.ideas += added;
    if added > 0 {
        line(live, Line::Result(format!("{added} idea{} on the board", if added == 1 { "" } else { "s" })));
    }
    let mut out = format!("{added} idea{} added to the board.", if added == 1 { "" } else { "s" });
    if !bad.is_empty() {
        let reasons: Vec<String> = bad.iter().map(|(n, r)| format!("idea {}: {r}", n + 1)).collect();
        out.push_str(&format!(" Not added: {}.", reasons.join("; ")));
    }
    out
}

#[allow(clippy::too_many_arguments)]
async fn take_changes(
    job: &Job,
    live: &watch::Sender<Live>,
    scene: &Scene,
    tally: &mut Tally,
    summary: &str,
    list: Vec<(usize, Change)>,
    mut bad: Vec<(usize, String)>,
    left_out: &[LeftOut],
) -> String {
    // The tripwire on what would be written to the trip. A new stop it
    // stops keeps its place in the list as a nameless stand-in (refused
    // below, its reason dropped), so the agent's n2 is still its second.
    let mut checked: Vec<(usize, Change)> = Vec::new();
    let mut stood_in = Vec::new();
    for (n, c) in list {
        match scene.tripwire.check(&serde_json::to_value(&c).unwrap_or_default()) {
            Some(cl) => {
                bad.push((n, format!("holds a private value ({})", cl.label().to_lowercase())));
                if let Change::AddStop { nights, .. } = c {
                    stood_in.push(n);
                    checked.push((
                        n,
                        Change::AddStop { name: String::new(), nights, after: None, place: None, fixed: None },
                    ));
                }
            }
            None => checked.push((n, c)),
        }
    }
    let near = scene.ctx.stop.and_then(|s| anchor(&scene.trip, &scene.places, s));
    // Every point the route already has, for telling a new stop's name
    // apart from its namesakes elsewhere in the world.
    let route_at: Vec<(f64, f64)> = bounds_at(scene);
    let mut places: HashMap<PlaceHint, Option<Uuid>> = HashMap::new();
    for (_, c) in &checked {
        if let Some(h) = c.place()
            && !places.contains_key(&h)
        {
            let p = if matches!(c, Change::AddStop { .. }) {
                stop_place_for(&job.st, job.user, scene, &h, &route_at).await
            } else {
                place_for(&job.st, job.user, scene, &h, near).await
            };
            places.insert(h, p);
        }
    }
    let changes: Vec<Change> = checked.iter().map(|(_, c)| c.clone()).collect();
    let place_of = |h: &PlaceHint| places.get(h).copied().flatten();
    let mut new_id = Uuid::new_v4;
    let zone_ok = |z: &str| clock::zone(z).is_some();
    let (planned, refused) = {
        let mut env = Env { new_id: &mut new_id, zone_ok: &zone_ok };
        proposal::changes(&scene.trip, &scene.ctx, &changes, &place_of, &mut env)
    };
    bad.extend(
        refused
            .into_iter()
            .map(|(k, r)| (checked.get(k).map(|c| c.0).unwrap_or(k), r))
            .filter(|(n, _)| !stood_in.contains(n)),
    );
    bad.sort_by_key(|(n, _)| *n);
    let mut planned = planned;
    stop_zones(&job.st.pool, &mut planned).await;
    // A draft (milestone 7) keeps the fixed days and the trip's length, and
    // says what happened to every wanted idea; otherwise it is not saved.
    let mut skipped: Vec<(String, String)> = Vec::new();
    if scene.ctx.draft && !planned.is_empty() {
        let handles = &scene.ctx.handles;
        let idea_of = |h: &str| handles.get(h, tabidachi_core::agent::handles::Node::Idea);
        let wanted: Vec<Uuid> = tabidachi_core::agent::draft::wanted(&scene.ctx.ideas).iter().map(|i| i.id).collect();
        let out_ids: Vec<Uuid> =
            left_out.iter().filter(|l| !l.reason.trim().is_empty()).filter_map(|l| idea_of(&l.idea)).collect();
        let placed: Vec<Uuid> = planned.iter().filter_map(|p| p.idea).collect();
        let mut work = scene.trip.clone();
        let mut new_id = Uuid::new_v4;
        let zone_ok = |z: &str| clock::zone(z).is_some();
        let mut env = Env { new_id: &mut new_id, zone_ok: &zone_ok };
        for p in &planned {
            if let Ok(ops) = p.bound(&work) {
                let _ = tabidachi_core::ops::apply_all(&mut work, &ops, &mut env);
            }
        }
        let problems = tabidachi_core::agent::draft::problems(&work, &scene.places, &wanted, &placed, &out_ids);
        let title_of =
            |id: Uuid| scene.ctx.ideas.iter().find(|i| i.id == id).map(|i| i.title.clone()).unwrap_or_default();
        let name_of = |id: Uuid| handles.of(id).unwrap_or("?").to_string();
        let repair = tally.change_calls < 2;
        if !problems.hard.is_empty() || (repair && !problems.missing.is_empty()) {
            let mut why = problems.hard.clone();
            if !problems.missing.is_empty() {
                let names: Vec<String> = problems.missing.iter().map(|i| name_of(*i)).collect();
                why.push(format!("Wanted ideas neither placed nor left out with a reason: {}.", names.join(", ")));
            }
            let mut out = format!("The draft was not saved: {}", why.join(" "));
            if repair {
                out.push_str(" Send the whole draft again in one propose_changes call, corrected.");
            } else {
                line(live, Line::Result("the draft did not keep the trip's fixed days or dates".into()));
            }
            return out;
        }
        for l in left_out {
            if let Some(id) = idea_of(&l.idea).filter(|id| wanted.contains(id) && !placed.contains(id)) {
                let reason: String = l.reason.split_whitespace().collect::<Vec<_>>().join(" ");
                skipped.push((title_of(id), reason.chars().take(proposal::MAX_REASON).collect()));
            }
        }
        for id in &problems.missing {
            skipped.push((title_of(*id), "Not placed; the agent gave no reason.".into()));
        }
    }
    let n = planned.len();
    // Models sometimes send the same changes twice (again after the
    // result, or on a second ask): one bar per set of changes. New stops
    // get new ids each time, so the changes are compared as the traveler
    // reads them.
    if n > 0 {
        let texts: Vec<&str> = planned.iter().map(|p| p.text.as_str()).collect();
        let pending = super::ideas::pending(&job.st.pool, job.trip).await.unwrap_or_default();
        if pending.iter().any(|p| p.changes.iter().map(|c| c.text.as_str()).eq(texts.iter().copied())) {
            line(live, Line::Result("Already proposed".into()));
            return "These changes are already proposed to the traveler; do not send them again.".into();
        }
    }
    if n > 0 {
        let summary = if summary.is_empty() { job.words.clone() } else { summary.to_string() };
        if let Err(e) =
            super::ideas::insert_proposal(&job.st, job.trip, job.run, &summary, &planned, &bad, &skipped).await
        {
            tracing::error!(error = %e, "proposal insert");
            return "Error: the changes could not be saved.".into();
        }
        tally.changes += n;
        line(live, Line::Result(format!("{n} change{} to look over", if n == 1 { "" } else { "s" })));
    }
    let mut out = format!("{n} change{} proposed to the traveler.", if n == 1 { "" } else { "s" });
    if !bad.is_empty() {
        let reasons: Vec<String> = bad.iter().map(|(k, r)| format!("change {}: {r}", k + 1)).collect();
        out.push_str(&format!(" Refused: {}.", reasons.join("; ")));
        if tally.change_calls < 2 {
            out.push_str(" You may send one more propose_changes with only the corrected changes.");
        }
    }
    out
}

async fn hermes_loop(
    job: &Job,
    live: &Arc<watch::Sender<Live>>,
    remote: &SharedRemote,
    scene: &mut Scene,
    t: &mut Transcript,
    tally: &mut Tally,
    resume: &Resume,
) -> Result<(), String> {
    let ep = hermes::Endpoint { base: &job.agent.base_url, key: job.key.as_deref() };
    let client = &job.st.desk.client;
    let mut input = match resume {
        Resume::Fresh => {
            let facts = Facts { hermes: true, classes: &job.agent.classes, tools: &Tools::default() };
            let text = format!("{}\n\n{}", prompt::system(&facts), prompt::ask(&scene.ctx, &job.words));
            let session = hermes::session(client, &ep, &tools::cut(&job.words, 60)).await?;
            t.hermes_session = Some(session);
            text
        }
        Resume::Answer(a) => {
            tally.question = None;
            format!("The traveler chose: {a}. Now give your proposals in the tabidachi block.")
        }
        // Already sent, before a restart: follow the run Hermes has.
        Resume::Follow(..) => String::new(),
    };
    let session = t.hermes_session.clone().ok_or("The Hermes session is gone.")?;
    let mut repaired = false;
    let mut going = match resume {
        Resume::Follow(run, _) => Some(run.clone()),
        _ => None,
    };
    loop {
        let run = match going.take() {
            Some(run) => run,
            None => {
                t.messages.push(json!({"role": "user", "content": input}));
                save_transcript(&job.st, job.run, t).await;
                hermes::start(client, &ep, &session, &input).await?
            }
        };
        if let Ok(mut r) = remote.lock() {
            *r = Remote { run: Some(run.clone()), status: "queued".into() };
        }
        let _ = sqlx::query("UPDATE agent_runs SET remote_run = $2, remote_status = 'queued' WHERE id = $1")
            .bind(job.run)
            .bind(&run)
            .execute(&job.st.pool)
            .await;
        let start_len = live.borrow().note.len();
        let (live2, remote2, pool, ask) = (live.clone(), remote.clone(), job.st.pool.clone(), job.run);
        let mut on = move |s: hermes::Step| match s {
            hermes::Step::Text(x) => live2.send_modify(|l| {
                l.note.push_str(x);
                moved(l, "writing its answer");
            }),
            hermes::Step::Tool(x) => line(&live2, Line::Tool(format!("Hermes used {x}"))),
            hermes::Step::Declined(x) => {
                line(&live2, Line::Declined(format!("Declined a command Hermes wanted to run: {}", tools::cut(x, 120))))
            }
            hermes::Step::Event(e) => live2.send_modify(|l| moved(l, event_words(e))),
            hermes::Step::Status(state) => {
                let w = state.word().to_string();
                if let Ok(mut r) = remote2.lock() {
                    r.status = w.clone();
                }
                let (pool, w2) = (pool.clone(), w.clone());
                tokio::spawn(async move { set_remote(&pool, ask, &w2).await });
                live2.send_modify(|l| l.remote = w);
            }
        };
        let text = hermes::follow(client, &ep, &run, job.st.desk.waits, &mut on).await?;
        // The note shows what Hermes said, block hidden.
        live.send_modify(|l| {
            l.note.truncate(start_len);
            if !l.note.is_empty() && !text.is_empty() {
                l.note.push_str("\n\n");
            }
            l.note.push_str(&text);
        });
        t.messages.push(json!({"role": "assistant", "content": text}));
        let answer: Answer = match proposal::answer_in(&text) {
            None => return Ok(()),
            Some(Ok(a)) => a,
            Some(Err(e)) if !repaired => {
                repaired = true;
                input = format!("{e}. Send the whole tabidachi block again, corrected, with nothing else changed.");
                continue;
            }
            Some(Err(e)) => return Err(e),
        };
        let mut reasons = Vec::new();
        if !answer.ideas.is_empty() {
            let r = take_ideas(job, live, scene, tally, &answer.ideas).await;
            if r.contains("Not added") {
                reasons.push(r);
            }
        }
        if !answer.photos.is_empty() {
            let r = take_photos(job, scene, tally, &answer.photos).await;
            if r.contains("Not looked for") {
                reasons.push(r);
            }
        }
        if !answer.changes.is_empty() {
            tally.change_calls += 1;
            let list = answer.changes.iter().cloned().enumerate().collect();
            let r = take_changes(job, live, scene, tally, &answer.summary, list, Vec::new(), &answer.left_out).await;
            if r.contains("Refused") || r.contains("not saved") {
                reasons.push(r);
            }
        }
        if let Some(q) = answer.question.filter(|_| tally.question.is_none()) {
            match q.checked() {
                Ok(c) => {
                    tally.question = Some(Question { question: c.question, answers: c.answers, chosen: None });
                    return Ok(());
                }
                Err(e) => reasons.push(e),
            }
        }
        if reasons.is_empty() || repaired {
            return Ok(());
        }
        repaired = true;
        input = if scene.ctx.draft {
            format!(
                "Some of that could not be used: {} Send the whole draft again in one tabidachi block, corrected.",
                reasons.join(" ")
            )
        } else {
            format!(
                "Some of that could not be used: {} Send a tabidachi block with only the corrected items.",
                reasons.join(" ")
            )
        };
    }
}

/// A Hermes event as progress words.
fn event_words(e: &str) -> &'static str {
    match e {
        "tool.completed" => "a tool finished",
        "reasoning.available" | "message.interim" => "thinking",
        "subagent.start" | "subagent.complete" => "a helper agent worked",
        "approval.responded" => "an approval was answered",
        "run.queued" | "run.steered" | "run.stopping" => "Hermes changed the run",
        _ => "working",
    }
}

/// The classes a context showed, for the panel.
pub fn seen(classes: &[Class]) -> String {
    agents::sees(classes)
}

/// Changes from a proposal applied to the trip, one by one; returns the
/// positions applied and the reasons for the others.
pub async fn accept(
    st: &AppState,
    user: Uuid,
    trip: Uuid,
    agent_name: &str,
    planned: &[proposal::Planned],
    done: &[i32],
    chosen: &[usize],
) -> Result<(Vec<usize>, Vec<(usize, String)>), ChangeError> {
    let mut ok = Vec::new();
    let mut no = Vec::new();
    let actor = format!("agent:{}", agent_name.chars().take(60).collect::<String>());
    for &n in chosen {
        let Some(p) = planned.get(n) else { continue };
        // A change that uses an added stop waits for that stop.
        if let Some(&d) = p.needs.iter().find(|d| !done.contains(&(**d as i32)) && !ok.contains(*d)) {
            let what = planned.get(d).map(|x| x.text.as_str()).unwrap_or("the stop it uses");
            no.push((n, format!("accept \"{what}\" first")));
            continue;
        }
        // Days of a stop this proposal added are bound to the trip as it is.
        let ops = if p.day_refs.is_empty() {
            p.ops.clone()
        } else {
            let now = crate::trips::owned(&st.pool, user, trip).await?.ok_or(ChangeError::NotFound)?;
            match p.bound(&now) {
                Ok(ops) => ops,
                Err(r) => {
                    no.push((n, r));
                    continue;
                }
            }
        };
        let batch = crate::trips::Batch { ops: ops.clone(), ..Default::default() };
        match crate::trips::change(&st.pool, &st.secrets, user, trip, &actor, batch).await {
            Ok(_) => {
                ok.push(n);
                if let Some(tabidachi_core::ops::Op::AddStop { id, name, .. }) = p.ops.first() {
                    crate::web::trip::auto_cover(st, user, trip, *id, name.trim());
                }
                if let (Some(idea), Some(tabidachi_core::ops::Op::AddItem { id: item, .. })) = (p.idea, ops.first()) {
                    super::ideas::mark_placed(&st.pool, trip, idea, *item).await?;
                }
            }
            Err(ChangeError::Refused(r)) => no.push((n, r)),
            Err(e) => return Err(e),
        }
    }
    if !ok.is_empty() {
        crate::photos::fill_gaps_later(st, user, trip);
    }
    Ok((ok, no))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nulls_mean_not_given_except_where_they_clear() {
        let add = strip_nulls(
            &json!({"op": "add_plan", "day": "d1", "kind": "meal", "title": "x", "place": null, "start": null}),
        );
        assert!(add.get("place").is_none() && add.get("start").is_none());
        let edit = strip_nulls(&json!({"op": "edit_plan", "plan": "d1i1", "start": null, "title": null}));
        assert!(edit.get("start").is_some() && edit.get("title").is_none());
    }
}
