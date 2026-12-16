//! Ideas on a stop's board and change proposals: where agents' answers
//! are kept until the traveler decides.

use sqlx::PgPool;
use tabidachi_core::agent::IdeaKind;
use tabidachi_core::agent::proposal::{Idea, Planned};
use tabidachi_core::ops::Op;
use tabidachi_core::trip::{Id, Trip};
use uuid::Uuid;

use crate::AppState;
use crate::trips::{Batch, ChangeError};

/// A new idea from a run; its photo is looked up in the background.
pub async fn insert(
    st: &AppState,
    trip: Uuid,
    run: Uuid,
    idea: &Idea,
    place: Option<Uuid>,
) -> Result<Uuid, sqlx::Error> {
    let id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO ideas (id, trip, stop, run, title, kind, why, minutes, notes, place, url, tickets, tickets_note, group_name, status) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, 'new')",
    )
    .bind(id)
    .bind(trip)
    .bind(idea.stop)
    .bind(run)
    .bind(&idea.title)
    .bind(idea.kind.as_str())
    .bind(&idea.why)
    .bind(idea.minutes.map(|m| m as i16))
    .bind(&idea.notes)
    .bind(place)
    .bind(&idea.url)
    .bind(idea.tickets.as_str())
    .bind(&idea.tickets_note)
    .bind(&idea.group)
    .execute(&st.pool)
    .await?;
    photo(st, trip, id, idea.kind, &photo_query(&st.pool, trip, idea).await);
    Ok(id)
}

/// What a photo is searched for: the title with its stop's name, or for an
/// idea for the whole trip the brief's "where" (milestone 7): "Butchart
/// Gardens, British Columbia" finds the garden, the title alone a namesake.
async fn photo_query(pool: &PgPool, trip: Uuid, idea: &Idea) -> String {
    let area: Option<String> = match idea.stop {
        Some(s) => {
            sqlx::query_scalar("SELECT name FROM stops WHERE id = $1").bind(s).fetch_optional(pool).await.ok().flatten()
        }
        None => sqlx::query_scalar("SELECT brief->>'where' FROM trips WHERE id = $1")
            .bind(trip)
            .fetch_optional(pool)
            .await
            .ok()
            .flatten()
            .flatten(),
    };
    match area.map(|a| a.trim().to_string()).filter(|a| !a.is_empty()) {
        Some(a) if !idea.title.to_lowercase().contains(&a.to_lowercase()) => format!("{}, {a}", idea.title.trim()),
        _ => idea.title.trim().to_string(),
    }
}

/// A photo for an idea, the way stops get theirs: never hotlinked, stored
/// and served from here. Sights, activities and day trips only; a meal's
/// name rarely finds the right picture.
fn photo(st: &AppState, trip: Uuid, idea: Uuid, kind: IdeaKind, title: &str) {
    let Some(covers) = st.covers.clone() else { return };
    if !matches!(kind, IdeaKind::Sight | IdeaKind::Activity | IdeaKind::DayTrip) {
        return;
    }
    let (pool, dir, q) = (st.pool.clone(), st.data_dir.clone(), title.to_string());
    tokio::spawn(async move {
        let owner: Option<Uuid> = sqlx::query_scalar("SELECT owner FROM trips WHERE id = $1")
            .bind(trip)
            .fetch_optional(&pool)
            .await
            .ok()
            .flatten();
        let Some(owner) = owner else { return };
        let Some(found) = covers.find(&q, 0).await else { return };
        let bytes = match covers.download(&found).await {
            Ok(b) => b,
            Err(e) => {
                tracing::info!(error = %e, "idea photo download");
                return;
            }
        };
        match crate::images::store(&pool, &dir, owner, bytes, &found.credit).await {
            Ok(img) => {
                let r =
                    sqlx::query("UPDATE ideas SET image = $2 WHERE id = $1").bind(idea).bind(img).execute(&pool).await;
                if r.map(|r| r.rows_affected()).unwrap_or(0) == 0 {
                    let _ = crate::images::collect(&pool, &dir, img).await;
                }
            }
            Err(e) => tracing::info!(error = %e, "idea photo not stored"),
        }
    });
}

pub async fn insert_proposal(
    st: &AppState,
    trip: Uuid,
    run: Uuid,
    summary: &str,
    planned: &[Planned],
    refused: &[(usize, String)],
    left_out: &[(String, String)],
) -> Result<Uuid, sqlx::Error> {
    let id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO proposals (id, trip, run, summary, changes, refused, left_out, status) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, 'pending')",
    )
    .bind(id)
    .bind(trip)
    .bind(run)
    .bind(summary.chars().take(300).collect::<String>())
    .bind(sqlx::types::Json(planned))
    .bind(sqlx::types::Json(refused))
    .bind(sqlx::types::Json(left_out))
    .execute(&st.pool)
    .await?;
    Ok(id)
}

/// An idea as the board shows it.
#[derive(Debug, Clone)]
pub struct Card {
    pub id: Uuid,
    /// None: for the whole trip (the wishlist).
    pub stop: Option<Uuid>,
    pub title: String,
    pub kind: IdeaKind,
    pub why: String,
    pub minutes: Option<i16>,
    pub notes: String,
    pub place: Option<Uuid>,
    pub image: Option<Uuid>,
    pub status: String,
    pub item: Option<Uuid>,
    /// Who proposed it: an agent's name, or "Your v1 plan".
    pub source: String,
    pub url: String,
    pub tickets: tabidachi_core::agent::Tickets,
    pub tickets_note: String,
    /// The agent's label for similar ideas, or empty.
    pub group: String,
}

type CardRow = (
    Uuid,
    Option<Uuid>,
    String,
    String,
    String,
    Option<i16>,
    String,
    Option<Uuid>,
    Option<Uuid>,
    String,
    Option<Uuid>,
    String,
    String,
    String,
    String,
    String,
);

/// Every idea of a trip that is not dismissed, oldest first.
pub async fn board(pool: &PgPool, trip: Uuid) -> Result<Vec<Card>, sqlx::Error> {
    let rows: Vec<CardRow> = sqlx::query_as(
        "SELECT d.id, d.stop, d.title, d.kind, d.why, d.minutes, d.notes, d.place, d.image, d.status, d.item, \
         CASE WHEN d.source <> '' THEN d.source ELSE COALESCE(r.agent_name, '') END, d.url, d.tickets, d.tickets_note, d.group_name \
         FROM ideas d LEFT JOIN agent_runs r ON r.id = d.run \
         WHERE d.trip = $1 AND d.status <> 'dismissed' ORDER BY d.created_at, d.id",
    )
    .bind(trip)
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .filter_map(
            |(
                id,
                stop,
                title,
                kind,
                why,
                minutes,
                notes,
                place,
                image,
                status,
                item,
                source,
                url,
                tickets,
                tickets_note,
                group,
            )| {
                Some(Card {
                    group,
                    url,
                    tickets: tabidachi_core::agent::Tickets::parse(&tickets).unwrap_or_default(),
                    tickets_note,
                    id,
                    stop,
                    title,
                    kind: IdeaKind::parse(&kind)?,
                    why,
                    minutes,
                    notes,
                    place,
                    image,
                    status,
                    item,
                    source,
                })
            },
        )
        .collect())
}

/// Keep, dismiss or bring back an idea. Owner-checked.
pub async fn set_status(pool: &PgPool, owner: Uuid, trip: Uuid, idea: Uuid, status: &str) -> Result<bool, sqlx::Error> {
    let from: &[&str] = match status {
        // From dismissed: Undo of a Not for us, back to where it was.
        "kept" => &["new", "maybe", "dismissed"],
        "maybe" => &["new", "kept", "dismissed"],
        "dismissed" => &["new", "kept", "maybe"],
        // Undo of a dismissal, no longer wanted, or back from Maybe.
        "new" => &["dismissed", "kept", "maybe"],
        _ => return Ok(false),
    };
    let r = sqlx::query(
        "UPDATE ideas d SET status = $4, decided_at = now() FROM trips t \
         WHERE d.id = $1 AND d.trip = $2 AND t.id = d.trip AND t.owner = $3 AND d.status = ANY($5)",
    )
    .bind(idea)
    .bind(trip)
    .bind(owner)
    .bind(status)
    .bind(from.iter().map(|s| s.to_string()).collect::<Vec<_>>())
    .execute(pool)
    .await?;
    Ok(r.rows_affected() == 1)
}

/// Puts an idea on a day: an ordinary plan with its place, journaled as
/// the traveler, the idea linked to it.
/// An idea's row as `place` reads it: title, kind, minutes, notes, place, status.
type IdeaRow = (String, String, Option<i16>, String, Option<Uuid>, String);

pub async fn place(
    st: &AppState,
    owner: Uuid,
    trip: Uuid,
    idea: Uuid,
    day: Id,
    after: Option<Id>,
) -> Result<Uuid, ChangeError> {
    let row: Option<IdeaRow> = sqlx::query_as(
        "SELECT d.title, d.kind, d.minutes, d.notes, d.place, d.status FROM ideas d JOIN trips t ON t.id = d.trip \
         WHERE d.id = $1 AND d.trip = $2 AND t.owner = $3",
    )
    .bind(idea)
    .bind(trip)
    .bind(owner)
    .fetch_optional(&st.pool)
    .await?;
    let Some((title, kind, minutes, notes, place, status)) = row else { return Err(ChangeError::NotFound) };
    if status == "placed" {
        return Err(ChangeError::Refused("That idea is already on a day.".into()));
    }
    let kind = IdeaKind::parse(&kind).unwrap_or(IdeaKind::Other).plan_kind();
    let item = Uuid::new_v4();
    let mut ops = vec![Op::AddItem {
        id: item,
        day,
        kind,
        title: title.chars().take(tabidachi_core::ops::MAX_TITLE).collect(),
        start: None,
        end: None,
        place,
        notes: notes.chars().take(tabidachi_core::ops::MAX_NOTES).collect(),
        optional: false,
        legs: Vec::new(),
    }];
    if let Some(m) = minutes.filter(|m| *m > 0) {
        ops.push(Op::SetItem(tabidachi_core::ops::ItemPatch {
            id: item,
            duration_min: Some(Some(m as u16)),
            ..Default::default()
        }));
    }
    if after.is_some() {
        ops.push(Op::MoveItem { id: item, day, after });
    }
    crate::trips::change(&st.pool, &st.secrets, owner, trip, "you", Batch { ops, ..Batch::default() }).await?;
    sqlx::query("UPDATE ideas SET status = 'placed', item = $2, decided_at = now() WHERE id = $1")
        .bind(idea)
        .bind(item)
        .execute(&st.pool)
        .await?;
    Ok(item)
}

/// An idea a draft put on a day, once that plan is accepted.
pub async fn mark_placed(pool: &PgPool, trip: Uuid, idea: Uuid, item: Uuid) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE ideas SET status = 'placed', item = $3, decided_at = now() WHERE id = $1 AND trip = $2 AND status <> 'placed'",
    )
    .bind(idea)
    .bind(trip)
    .bind(item)
    .execute(pool)
    .await?;
    Ok(())
}

/// A proposal as the trip page shows it.
#[derive(Debug, Clone)]
pub struct Proposal {
    pub id: Uuid,
    pub run: Uuid,
    pub summary: String,
    pub changes: Vec<Planned>,
    pub refused: Vec<(usize, String)>,
    pub status: String,
    pub accepted: Vec<i32>,
    pub agent: String,
    /// A draft's wanted ideas it did not place: (title, why).
    pub left_out: Vec<(String, String)>,
}

pub async fn pending(pool: &PgPool, trip: Uuid) -> Result<Vec<Proposal>, sqlx::Error> {
    proposals(pool, trip, "p.status = 'pending'").await
}

async fn proposals(pool: &PgPool, trip: Uuid, which: &'static str) -> Result<Vec<Proposal>, sqlx::Error> {
    type Row = (
        Uuid,
        Uuid,
        String,
        sqlx::types::Json<Vec<Planned>>,
        sqlx::types::Json<Vec<(usize, String)>>,
        String,
        Vec<i32>,
        String,
        sqlx::types::Json<Vec<(String, String)>>,
    );
    let sql = format!(
        "SELECT p.id, p.run, p.summary, p.changes, p.refused, p.status, p.accepted, r.agent_name, p.left_out \
         FROM proposals p JOIN agent_runs r ON r.id = p.run WHERE p.trip = $1 AND {which} ORDER BY p.created_at, p.id"
    );
    let rows: Vec<Row> = sqlx::query_as(sqlx::AssertSqlSafe(sql)).bind(trip).fetch_all(pool).await?;
    Ok(rows
        .into_iter()
        .map(|(id, run, summary, changes, refused, status, accepted, agent, left_out)| Proposal {
            left_out: left_out.0,
            id,
            run,
            summary,
            changes: changes.0,
            refused: refused.0,
            status,
            accepted,
            agent,
        })
        .collect())
}

pub async fn proposal(pool: &PgPool, owner: Uuid, trip: Uuid, id: Uuid) -> Result<Option<Proposal>, sqlx::Error> {
    let mine: Option<Uuid> = sqlx::query_scalar(
        "SELECT p.id FROM proposals p JOIN trips t ON t.id = p.trip WHERE p.id = $1 AND p.trip = $2 AND t.owner = $3",
    )
    .bind(id)
    .bind(trip)
    .bind(owner)
    .fetch_optional(pool)
    .await?;
    if mine.is_none() {
        return Ok(None);
    }
    Ok(proposals(pool, trip, "true").await?.into_iter().find(|p| p.id == id))
}

/// Records accepted changes (`ok`, positions). The proposal stays pending
/// while changes are left, unless `close` (Dismiss): then it is partly
/// accepted or dismissed.
pub async fn record(pool: &PgPool, id: Uuid, ok: &[usize], total: usize, close: bool) -> Result<(), sqlx::Error> {
    let mut tx = pool.begin().await?;
    let now: Option<Vec<i32>> =
        sqlx::query_scalar("SELECT accepted FROM proposals WHERE id = $1 AND status = 'pending' FOR UPDATE")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?;
    let Some(mut acc) = now else { return Ok(()) };
    for n in ok {
        if !acc.contains(&(*n as i32)) {
            acc.push(*n as i32);
        }
    }
    acc.sort_unstable();
    let status = if acc.len() >= total && total > 0 {
        "accepted"
    } else if close {
        if acc.is_empty() { "dismissed" } else { "partly" }
    } else {
        "pending"
    };
    sqlx::query(
        "UPDATE proposals SET status = $2, accepted = $3, decided_at = CASE WHEN $2 = 'pending' THEN NULL ELSE now() END          WHERE id = $1",
    )
    .bind(id)
    .bind(status)
    .bind(acc)
    .execute(&mut *tx)
    .await?;
    tx.commit().await
}

/// Which changes of a proposal still apply to the trip as it is, tried in
/// order on a copy (for the page; accepting checks again under the lock).
pub fn still_applies(trip: &Trip, changes: &[Planned]) -> Vec<Option<String>> {
    let mut work = trip.clone();
    let mut new_id = Uuid::new_v4;
    let zone_ok = |_: &str| true;
    let mut env = tabidachi_core::ops::Env { new_id: &mut new_id, zone_ok: &zone_ok };
    changes
        .iter()
        .map(|p| match p.bound(&work) {
            Ok(ops) => tabidachi_core::ops::apply_all(&mut work, &ops, &mut env).err().map(|e| e.0),
            Err(e) => Some(e),
        })
        .collect()
}

// ---------------------------------------------------------------- v1 day options

/// The kept v1 file of a trip with options not yet offered: its id and
/// the unselected options that land on a day with a stop.
pub async fn v1_options(
    st: &AppState,
    trip: &Trip,
) -> Result<Option<(Uuid, Vec<(Uuid, tabidachi_core::import_v1::DayOption)>)>, sqlx::Error> {
    let row: Option<(Uuid, Vec<u8>)> = sqlx::query_as(
        "SELECT id, sealed FROM imports WHERE trip = $1 AND kind = 'v1' AND status = 'done' AND NOT options_done \
         ORDER BY created_at DESC LIMIT 1",
    )
    .bind(trip.id)
    .fetch_optional(&st.pool)
    .await?;
    let Some((id, sealed)) = row else { return Ok(None) };
    let Ok(raw) = st.secrets.open(&sealed, &crate::exchange::aad(id)) else { return Ok(None) };
    let on: Vec<_> = tabidachi_core::import_v1::day_options(&raw)
        .into_iter()
        .filter_map(|o| {
            let stop = trip.days.iter().find(|d| trip.date_of(d) == Some(o.date)).and_then(|d| d.stop)?;
            Some((stop, o))
        })
        .collect();
    Ok((!on.is_empty()).then_some((id, on)))
}

/// Cards for a v1 file's options (or none, with `turn` false); never offered
/// again either way. The options' notes blocks stay in the days.
pub async fn decide_v1_options(st: &AppState, trip: &Trip, turn: bool) -> Result<usize, sqlx::Error> {
    let Some((import, options)) = v1_options(st, trip).await? else { return Ok(0) };
    let mut tx = st.pool.begin().await?;
    let done = sqlx::query("UPDATE imports SET options_done = true WHERE id = $1 AND NOT options_done")
        .bind(import)
        .execute(&mut *tx)
        .await?
        .rows_affected();
    if done == 0 || !turn {
        tx.commit().await?;
        return Ok(0);
    }
    for (stop, o) in &options {
        let lower = o.title.to_lowercase();
        let kind = if lower.contains("day trip") || lower.contains("daytrip") {
            IdeaKind::DayTrip
        } else {
            IdeaKind::Activity
        };
        let mut notes = Vec::new();
        if !o.location.is_empty() {
            notes.push(o.location.clone());
        }
        notes.extend(o.events.iter().cloned());
        sqlx::query(
            "INSERT INTO ideas (id, trip, stop, source, title, kind, why, notes, status) \
             VALUES ($1, $2, $3, 'your v1 options', $4, $5, $6, $7, 'new')",
        )
        .bind(Uuid::new_v4())
        .bind(trip.id)
        .bind(stop)
        .bind(&o.title)
        .bind(kind.as_str())
        .bind(&o.description)
        .bind(notes.join("\n"))
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(options.len())
}
