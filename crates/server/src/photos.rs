//! Photos found in the background (AGENTS.md, "Photos plan"): one queue for
//! the whole server, one lookup a second, a pause and a retry when a
//! provider answers 429, so a twenty-stop import does not trip Wikimedia's
//! limits. A restart loses what is still queued; nothing is half-written
//! (a picture is stored, then set; one that could not be set is deleted).
//!
//! Also the picker's candidates: what a search offered, kept in memory for
//! ten minutes under random tokens, so the browser never sends a picture
//! address of its own.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use sqlx::PgPool;
use tokio::sync::mpsc;
use uuid::Uuid;

use crate::covers::{Covers, Found, Need, Searched};
use crate::trips::{self, PhotoOf, Photoed};

/// What a found photo is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Slot {
    Stop(Uuid),
    Item(Uuid),
    /// An agent's idea card.
    Idea(Uuid),
}

/// How to look.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Want {
    /// Every source, libraries included: a stop's name, an agent's phrase.
    Search(String),
    /// This place's own photo only (Wikidata, else the article titled so).
    Precise { wikidata: String, title: String },
}

/// What to do with what was found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Then {
    /// Set it if the slot is still empty.
    Fill,
    /// It has a photo: offer this one to the traveler (an agent's find).
    Offer { run: Option<Uuid> },
}

#[derive(Debug, Clone)]
pub struct Job {
    pub owner: Uuid,
    pub trip: Uuid,
    pub slot: Slot,
    pub want: Want,
    pub need: Need,
    pub then: Then,
}

/// Jobs waiting at most; more are dropped (and logged) rather than queued
/// without end.
const BACKLOG: usize = 2000;
/// How long to wait after a 429 before trying again, times the try.
const BUSY_WAIT: Duration = Duration::from_secs(30);
const TRIES: u32 = 3;

pub struct Photos {
    tx: mpsc::Sender<Job>,
    pub covers: Arc<Covers>,
    pub previews: Previews,
    /// Lookups to fill a slot tried lately, so a trip's gaps can be queued
    /// after every change without asking the photo sites again.
    tried: Mutex<HashMap<(Uuid, String), Instant>>,
}

/// How long a lookup that found nothing is not repeated.
const TRIED_FOR: Duration = Duration::from_secs(24 * 3600);
const TRIED_MAX: usize = 20_000;

impl Photos {
    /// Start the worker. `pause` between lookups: a second in production.
    pub fn start(pool: PgPool, dir: PathBuf, covers: Arc<Covers>, pause: Duration) -> Arc<Photos> {
        let (tx, rx) = mpsc::channel(BACKLOG);
        tokio::spawn(work(pool, dir, covers.clone(), rx, pause));
        Arc::new(Photos { tx, covers, previews: Previews::default(), tried: Mutex::default() })
    }

    pub fn queue(&self, job: Job) {
        if job.then == Then::Fill {
            let key = (slot_id(job.slot), format!("{:?}", job.want));
            let mut t = self.tried.lock().unwrap_or_else(|e| e.into_inner());
            if t.get(&key).is_some_and(|at| at.elapsed() < TRIED_FOR) {
                return;
            }
            if t.len() >= TRIED_MAX {
                t.retain(|_, at| at.elapsed() < TRIED_FOR);
                if t.len() >= TRIED_MAX {
                    t.clear();
                }
            }
            t.insert(key, Instant::now());
        }
        if self.tx.try_send(job).is_err() {
            tracing::warn!("photo queue full; a lookup was dropped");
        }
    }
}

/// Queue what a trip is missing: a banner for every stop without one
/// (searched by the stop's place or name), and for activities and meals
/// without a photo their own photo from precise sources only (Photos plan,
/// choice 3): the place's Wikidata photo, else the article named exactly
/// like the place, else (an activity) like the plan. Never a library search
/// on a plan's title. Lookups tried in the last day are skipped.
pub async fn fill_gaps(st: &crate::AppState, owner: Uuid, trip: Uuid) {
    let Some(photos) = &st.photos else { return };
    let stops: Vec<(Uuid, String, Option<String>)> = sqlx::query_as(
        "SELECT s.id, s.name, p.name FROM stops s LEFT JOIN places p ON p.id = s.place \
         WHERE s.trip = $1 AND s.cover IS NULL AND s.deleted_at IS NULL ORDER BY s.sort",
    )
    .bind(trip)
    .fetch_all(&st.pool)
    .await
    .unwrap_or_default();
    for (id, name, place) in stops {
        let q = place.filter(|p| !p.trim().is_empty()).unwrap_or(name);
        if q.trim().is_empty() {
            continue;
        }
        photos.queue(Job {
            owner,
            trip,
            slot: Slot::Stop(id),
            want: Want::Search(q.trim().to_string()),
            need: Need::Banner,
            then: Then::Fill,
        });
    }
    type Plan = (Uuid, String, String, Option<String>, Option<String>);
    let plans: Vec<Plan> = sqlx::query_as(
        "SELECT i.id, i.kind, i.title, p.name, p.wikidata FROM items i LEFT JOIN places p ON p.id = i.place \
         WHERE i.trip = $1 AND i.image IS NULL AND i.deleted_at IS NULL AND i.kind IN ('activity', 'meal') \
         ORDER BY i.sort",
    )
    .bind(trip)
    .fetch_all(&st.pool)
    .await
    .unwrap_or_default();
    for (id, kind, title, place, wikidata) in plans {
        if let Some(want) = precise_want(&kind, &title, place.as_deref(), wikidata.as_deref()) {
            photos.queue(Job { owner, trip, slot: Slot::Item(id), want, need: Need::Plan, then: Then::Fill });
        }
    }
}

/// `fill_gaps` off the request: a page never waits on it.
pub fn fill_gaps_later(st: &crate::AppState, owner: Uuid, trip: Uuid) {
    if st.photos.is_none() {
        return;
    }
    let st = st.clone();
    tokio::spawn(async move { fill_gaps(&st, owner, trip).await });
}

/// How a plan's own photo is looked for, if at all: a meal only through
/// its place (a meal's title names the meal, and "Lunch" has an article).
fn precise_want(kind: &str, title: &str, place: Option<&str>, wikidata: Option<&str>) -> Option<Want> {
    let wikidata = wikidata.filter(|q| crate::covers::is_qid(q)).unwrap_or("").to_string();
    let place = place.map(str::trim).filter(|p| !p.is_empty());
    let title = match (place, kind) {
        (Some(p), _) => p.to_string(),
        (None, "activity") => title.trim().to_string(),
        _ => String::new(),
    };
    (!wikidata.is_empty() || !title.is_empty()).then_some(Want::Precise { wikidata, title })
}

async fn work(pool: PgPool, dir: PathBuf, covers: Arc<Covers>, mut rx: mpsc::Receiver<Job>, pause: Duration) {
    while let Some(job) = rx.recv().await {
        if let Err(e) = run(&pool, &dir, &covers, &job, pause).await {
            tracing::warn!(error = %e, "photo lookup failed");
        }
        tokio::time::sleep(pause).await;
    }
}

async fn run(pool: &PgPool, dir: &std::path::Path, covers: &Covers, job: &Job, pause: Duration) -> anyhow::Result<()> {
    if job.then == Then::Fill && has_photo(pool, job.slot).await? {
        return Ok(());
    }
    let mut tries = 0;
    let found = loop {
        let Searched { found, busy } = match &job.want {
            Want::Search(q) => covers.search(q, job.need).await,
            Want::Precise { wikidata, title } => covers.precise(wikidata, title, job.need).await,
        };
        if let Some(f) = found.into_iter().next() {
            break f;
        }
        tries += 1;
        if !busy || tries >= TRIES {
            return Ok(());
        }
        tokio::time::sleep(if pause.is_zero() { pause } else { BUSY_WAIT * tries }).await;
    };
    let bytes = covers.download(&found).await?;
    let img = crate::images::store(pool, dir, job.owner, bytes, &found.credit).await?;
    let kept = match (job.slot, job.then) {
        (Slot::Idea(id), _) => {
            sqlx::query("UPDATE ideas SET image = $2 WHERE id = $1 AND image IS NULL")
                .bind(id)
                .bind(img)
                .execute(pool)
                .await?
                .rows_affected()
                == 1
        }
        (slot, Then::Fill) => {
            let of = if let Slot::Stop(id) = slot { PhotoOf::Stop(id) } else { PhotoOf::Item(slot_id(slot)) };
            matches!(trips::set_photo(pool, job.owner, job.trip, of, Some(img), true).await, Ok(Photoed::Set(_)))
        }
        (slot, Then::Offer { run }) => offer(pool, job.trip, run, slot, img).await?,
    };
    if !kept {
        crate::images::collect(pool, dir, img).await?;
    }
    Ok(())
}

fn slot_id(s: Slot) -> Uuid {
    match s {
        Slot::Stop(id) | Slot::Item(id) | Slot::Idea(id) => id,
    }
}

async fn has_photo(pool: &PgPool, slot: Slot) -> Result<bool, sqlx::Error> {
    let q = match slot {
        Slot::Stop(_) => "SELECT cover IS NOT NULL FROM stops WHERE id = $1",
        Slot::Item(_) => "SELECT image IS NOT NULL FROM items WHERE id = $1",
        Slot::Idea(_) => "SELECT image IS NOT NULL FROM ideas WHERE id = $1",
    };
    // Gone: as good as having one (nothing to fill).
    Ok(sqlx::query_scalar::<_, bool>(q).bind(slot_id(slot)).fetch_optional(pool).await?.unwrap_or(true))
}

/// An agent's photo for something that has one already: it waits beside
/// the trip (`photo_picks`) until the traveler uses it or keeps theirs.
async fn offer(pool: &PgPool, trip: Uuid, run: Option<Uuid>, slot: Slot, img: Uuid) -> Result<bool, sqlx::Error> {
    let (stop, item) = match slot {
        Slot::Stop(id) => (Some(id), None),
        Slot::Item(id) => (None, Some(id)),
        Slot::Idea(_) => return Ok(false),
    };
    let done = sqlx::query(
        "INSERT INTO photo_picks (id, trip, run, stop, item, image) \
         SELECT $1, $2, $3, $4, $5, $6 WHERE EXISTS \
         (SELECT 1 FROM stops WHERE id = $4 AND trip = $2 AND deleted_at IS NULL \
          UNION ALL SELECT 1 FROM items WHERE id = $5 AND trip = $2 AND deleted_at IS NULL)",
    )
    .bind(Uuid::new_v4())
    .bind(trip)
    .bind(run)
    .bind(stop)
    .bind(item)
    .bind(img)
    .execute(pool)
    .await?;
    Ok(done.rows_affected() == 1)
}

/// An agent's photo waiting beside the trip.
#[derive(Debug, Clone)]
pub struct Pick {
    pub id: Uuid,
    pub agent: String,
    pub image: Uuid,
    /// The stop's or plan's name.
    pub name: String,
    pub item: bool,
}

/// The photos agents offered for this trip, oldest first; those whose stop
/// or plan was removed are left out.
pub async fn picks(pool: &PgPool, trip: Uuid) -> Result<Vec<Pick>, sqlx::Error> {
    type Row = (Uuid, Option<String>, Uuid, Option<String>, Option<String>);
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT p.id, r.agent_name, p.image, s.name, i.title FROM photo_picks p \
         LEFT JOIN agent_runs r ON r.id = p.run \
         LEFT JOIN stops s ON s.id = p.stop AND s.deleted_at IS NULL \
         LEFT JOIN items i ON i.id = p.item AND i.deleted_at IS NULL \
         WHERE p.trip = $1 AND (s.id IS NOT NULL OR i.id IS NOT NULL) ORDER BY p.created_at, p.id",
    )
    .bind(trip)
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(id, agent, image, stop, item)| Pick {
            id,
            agent: agent.unwrap_or_else(|| "Your agent".into()),
            image,
            item: item.is_some(),
            name: stop.or(item).unwrap_or_default(),
        })
        .collect())
}

/// Use an offered photo (it replaces the current one) or keep yours (it is
/// deleted). Returns the trip's previous photo when one was replaced.
pub async fn decide(
    pool: &PgPool,
    dir: &std::path::Path,
    owner: Uuid,
    trip: Uuid,
    pick: Uuid,
    use_it: bool,
) -> Result<bool, crate::trips::ChangeError> {
    let row: Option<(Option<Uuid>, Option<Uuid>, Uuid)> = sqlx::query_as(
        "DELETE FROM photo_picks p USING trips t WHERE p.id = $1 AND p.trip = $2 AND t.id = p.trip AND t.owner = $3 \
         RETURNING p.stop, p.item, p.image",
    )
    .bind(pick)
    .bind(trip)
    .bind(owner)
    .fetch_optional(pool)
    .await?;
    let Some((stop, item, image)) = row else { return Ok(false) };
    if use_it {
        let of = match (stop, item) {
            (Some(s), _) => PhotoOf::Stop(s),
            (_, Some(i)) => PhotoOf::Item(i),
            _ => return Ok(false),
        };
        match trips::set_photo(pool, owner, trip, of, Some(image), false).await {
            Ok(Photoed::Set(old)) => {
                if let Some(old) = old {
                    crate::images::collect(pool, dir, old).await?;
                }
                return Ok(true);
            }
            Ok(Photoed::Kept) => {}
            Err(crate::trips::ChangeError::NotFound) => {}
            Err(e) => return Err(e),
        }
    }
    crate::images::collect(pool, dir, image).await?;
    Ok(true)
}

/// How long a search's candidates can be picked.
const PREVIEW_LIFE: Duration = Duration::from_secs(600);
const PREVIEWS_MAX: usize = 600;

/// A search's candidates, by token, for the person who searched.
#[derive(Default)]
pub struct Previews {
    map: Mutex<HashMap<String, Preview>>,
}

#[derive(Clone)]
pub struct Preview {
    pub owner: Uuid,
    pub found: Found,
    /// The small copy, re-encoded here, once fetched.
    pub thumb: Option<Arc<Vec<u8>>>,
    at: Instant,
}

impl Previews {
    /// Keep a candidate; its token.
    pub fn put(&self, owner: Uuid, found: Found) -> String {
        let token = Uuid::new_v4().simple().to_string();
        let mut m = self.map.lock().unwrap_or_else(|e| e.into_inner());
        m.retain(|_, p| p.at.elapsed() < PREVIEW_LIFE);
        if m.len() >= PREVIEWS_MAX
            && let Some(oldest) = m.iter().min_by_key(|(_, p)| p.at).map(|(k, _)| k.clone())
        {
            m.remove(&oldest);
        }
        m.insert(token.clone(), Preview { owner, found, thumb: None, at: Instant::now() });
        token
    }

    /// The candidate behind a token, to the person it was found for.
    pub fn get(&self, owner: Uuid, token: &str) -> Option<Preview> {
        let m = self.map.lock().unwrap_or_else(|e| e.into_inner());
        m.get(token).filter(|p| p.owner == owner && p.at.elapsed() < PREVIEW_LIFE).cloned()
    }

    pub fn set_thumb(&self, token: &str, bytes: Arc<Vec<u8>>) {
        let mut m = self.map.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(p) = m.get_mut(token) {
            p.thumb = Some(bytes);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::images::Credit;

    fn found() -> Found {
        let u = reqwest::Url::parse("https://upload.wikimedia.org/a.jpg").unwrap();
        Found { url: u.clone(), thumb: u, width: 2000, height: 1200, credit: Credit::default() }
    }

    #[test]
    fn plans_look_only_where_they_are_precise() {
        let w = |k, t, p, q| precise_want(k, t, p, q);
        assert_eq!(
            w("activity", "Morning at the temple", Some("Todai-ji"), Some("Q123")),
            Some(Want::Precise { wikidata: "Q123".into(), title: "Todai-ji".into() })
        );
        assert_eq!(
            w("activity", "Todai-ji", None, None),
            Some(Want::Precise { wikidata: String::new(), title: "Todai-ji".into() })
        );
        assert_eq!(w("meal", "Lunch", None, None), None, "a meal without a place");
        assert_eq!(
            w("meal", "Lunch", Some("Kikusui"), Some("bogus")),
            Some(Want::Precise { wikidata: String::new(), title: "Kikusui".into() })
        );
        assert_eq!(w("transit", "", None, None), None);
    }

    #[test]
    fn previews_belong_to_who_searched() {
        let p = Previews::default();
        let (ada, bob) = (Uuid::new_v4(), Uuid::new_v4());
        let t = p.put(ada, found());
        assert!(p.get(ada, &t).is_some());
        assert!(p.get(bob, &t).is_none(), "someone else's token");
        assert!(p.get(ada, "nope").is_none());
        p.set_thumb(&t, Arc::new(vec![1, 2, 3]));
        assert_eq!(p.get(ada, &t).unwrap().thumb.as_deref().map(Vec::len), Some(3));
    }

    #[test]
    fn previews_stay_bounded() {
        let p = Previews::default();
        let ada = Uuid::new_v4();
        let first = p.put(ada, found());
        for _ in 0..PREVIEWS_MAX {
            p.put(ada, found());
        }
        assert!(p.get(ada, &first).is_none(), "the oldest went");
        assert!(p.map.lock().unwrap().len() <= PREVIEWS_MAX);
    }
}
