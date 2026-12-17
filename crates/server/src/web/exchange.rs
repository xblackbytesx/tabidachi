//! Bringing trips in: upload or paste, a read-only preview beside the
//! report, then Import or Cancel. And taking them out: the export file.

use std::collections::HashMap;

use askama::Template;
use axum::Form;
use axum::extract::{Path, Query, State};
use axum::http::header::{CACHE_CONTROL, CONTENT_DISPOSITION, CONTENT_TYPE};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use tabidachi_core::build::{Built, LineKind, Report};
use tabidachi_core::private::{self, Class};
use uuid::Uuid;

use super::session::WebUser;
use super::tripview::{self, TripView};
use super::{Nav, go, html};
use crate::AppState;
use crate::error::Error;
use crate::exchange::{self, Kind, Target};
use crate::trips::{self, Masked};

type Page = Result<Response, Error>;

/// Upload size: the file plus the form around it.
pub const BODY_LIMIT: usize = tabidachi_core::import_v1::MAX_BYTES + 64 * 1024;

pub struct LineGroup {
    pub label: &'static str,
    pub kind: &'static str,
    pub lines: Vec<(String, String)>,
}

pub struct SuggestionRow {
    pub index: usize,
    pub at: String,
    pub class: &'static str,
    pub value: String,
}

pub struct ReportView {
    pub summary: String,
    pub groups: Vec<LineGroup>,
    pub suggestions: Vec<SuggestionRow>,
}

impl ReportView {
    fn from(r: &Report) -> Self {
        let c = &r.counts;
        let mut parts = vec![
            tripview::plural(c.stops as i64, "stop", "stops"),
            tripview::plural(c.days as i64, "day", "days"),
            tripview::plural(c.plans as i64, "plan", "plans"),
        ];
        if c.places > 0 {
            parts.push(tripview::plural(c.places as i64, "place", "places"));
        }
        if c.private > 0 {
            parts.push(format!("{} sealed", tripview::plural(c.private as i64, "private value", "private values")));
        }
        if c.phrasebooks > 0 {
            parts.push(tripview::plural(c.phrasebooks as i64, "phrasebook", "phrasebooks"));
        }
        let groups = LineKind::ALL
            .iter()
            .map(|k| LineGroup {
                label: k.label(),
                kind: k.as_str(),
                lines: r.lines.iter().filter(|l| l.kind == *k).map(|l| (l.at.clone(), l.text.clone())).collect(),
            })
            .filter(|g| !g.lines.is_empty())
            .collect();
        let suggestions = r
            .suggestions
            .iter()
            .enumerate()
            .map(|(index, s)| SuggestionRow { index, at: s.at.clone(), class: s.class.label(), value: s.value.clone() })
            .collect();
        ReportView { summary: parts.join(" · "), groups, suggestions }
    }
}

/// A v2 file whose trip you already have: import beside it, or replace it.
pub struct Existing {
    pub title: String,
}

#[derive(Template)]
#[template(path = "import.html")]
struct ImportPage {
    nav: Option<Nav>,
    state: State_,
    earlier: Vec<Earlier>,
}

enum State_ {
    Start,
    Preview { id: Uuid, kind: &'static str, report: ReportView, t: Box<TripView>, existing: Option<Existing> },
    Done { trip: Uuid, title: String, report: ReportView },
}

pub struct Earlier {
    pub id: Uuid,
    pub title: String,
    pub when: String,
}

async fn earlier(st: &AppState, owner: Uuid) -> Result<Vec<Earlier>, Error> {
    let rows: Vec<(Uuid, String, jiff_sqlx::Timestamp)> = sqlx::query_as(
        "SELECT i.id, t.title, i.created_at FROM imports i JOIN trips t ON t.id = i.trip \
         WHERE i.owner = $1 AND i.status = 'done' ORDER BY i.created_at DESC LIMIT 20",
    )
    .bind(owner)
    .fetch_all(&st.pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(id, title, at)| Earlier { id, title, when: at.to_jiff().strftime("%-d %b %Y").to_string() })
        .collect())
}

pub async fn start(State(st): State<AppState>, user: WebUser) -> Page {
    let a = &user.account;
    html(ImportPage { nav: Some(Nav::new(a, "trips")), state: State_::Start, earlier: earlier(&st, a.id).await? })
}

/// Upload a file or paste its text; staged, then the preview.
pub async fn upload(
    State(st): State<AppState>,
    user: WebUser,
    headers: axum::http::HeaderMap,
    mut form: axum::extract::Multipart,
) -> Page {
    let mut raw = String::new();
    while let Some(field) =
        form.next_field().await.map_err(|_| Error::bad("The file did not arrive whole (5 MB at most); try again."))?
    {
        let name = field.name().unwrap_or("").to_string();
        let data = field.bytes().await.map_err(|_| Error::bad("That file is larger than 5 MB."))?;
        if (name == "file" || name == "text") && raw.trim().is_empty() && !data.is_empty() {
            raw = String::from_utf8(data.to_vec()).map_err(|_| Error::bad("That file is not text."))?;
        }
    }
    if raw.trim().is_empty() {
        return Err(Error::bad("Choose a file or paste the trip first."));
    }
    let kind = exchange::sniff(&raw).map_err(|e| Error::BadRequest(e.0))?;
    // Refuse what does not convert before keeping anything.
    exchange::convert(kind, &raw, Uuid::new_v4()).map_err(|e| Error::BadRequest(e.0))?;
    let id = exchange::stage(&st.pool, &st.secrets, user.account.id, kind, &raw).await?;
    Ok(go(&headers, &format!("/trips/import/{id}")))
}

fn preview_view(b: &Built) -> TripView {
    let private: Vec<Masked> = b
        .private
        .iter()
        .map(|p| Masked {
            id: Uuid::new_v4(),
            owner_id: match p.owner {
                private::Owner::Trip => b.trip.id,
                private::Owner::Stop(id) | private::Owner::Item(id) => id,
            },
            class: p.class,
            label: p.label.clone(),
            masked: private::mask(&p.value),
        })
        .collect();
    let places = b
        .places
        .iter()
        .map(|p| {
            (p.id, tripview::PlaceRow { name: p.name.clone(), area: p.area.clone(), lat: p.lat, lon: p.lon, tz: None })
        })
        .collect();
    tripview::build(&tripview::Inputs {
        trip: &b.trip,
        versions: &HashMap::new(),
        private: &private,
        places: &places,
        covers: &HashMap::new(),
        focus_day: None,
        maps: false,
        surface: tripview::Surface::preview(),
    })
}

/// The id the trip will get, and whether a trip of yours already has it.
async fn target_of(st: &AppState, owner: Uuid, kind: Kind, raw: &str) -> Result<(Uuid, Option<Existing>), Error> {
    if kind == Kind::V2
        && let Some(doc_id) = exchange::document_id(raw)
    {
        match exchange::trip_owner(&st.pool, doc_id).await? {
            None => return Ok((doc_id, None)),
            Some(o) if o == owner => {
                let title: String = sqlx::query_scalar("SELECT title FROM trips WHERE id = $1")
                    .bind(doc_id)
                    .fetch_one(&st.pool)
                    .await?;
                return Ok((doc_id, Some(Existing { title })));
            }
            Some(_) => {}
        }
    }
    Ok((Uuid::new_v4(), None))
}

pub async fn preview(State(st): State<AppState>, user: WebUser, Path(id): Path<Uuid>) -> Page {
    let a = &user.account;
    let nav = Some(Nav::new(a, "trips"));
    if let Some((kind, raw)) = exchange::pending(&st.pool, &st.secrets, a.id, id).await? {
        let (trip_id, existing) = target_of(&st, a.id, kind, &raw).await?;
        let built = exchange::convert(kind, &raw, trip_id).map_err(|e| Error::BadRequest(e.0))?;
        let state = State_::Preview {
            id,
            kind: if kind == Kind::V1 { "Tabidachi v1 export" } else { "Tabidachi trip file" },
            report: ReportView::from(&built.report),
            t: Box::new(preview_view(&built)),
            existing,
        };
        return html(ImportPage { nav, state, earlier: vec![] });
    }
    // A finished import: its report, kept with the trip.
    let done: Option<(Uuid, String, sqlx::types::Json<Report>)> = sqlx::query_as(
        "SELECT t.id, t.title, i.report FROM imports i JOIN trips t ON t.id = i.trip \
         WHERE i.id = $1 AND i.owner = $2 AND i.status = 'done'",
    )
    .bind(id)
    .bind(a.id)
    .fetch_optional(&st.pool)
    .await?;
    let (trip, title, report) = done.ok_or_else(|| {
        Error::bad("That import is no longer open (a pending import is kept for a day). Start it again.")
    })?;
    html(ImportPage { nav, state: State_::Done { trip, title, report: ReportView::from(&report.0) }, earlier: vec![] })
}

/// Import: the suggestions ticked (`move_<n>`) move to private values; a
/// v2 file of a trip you have is a copy or (`as=replace`) replaces it.
pub async fn confirm(
    State(st): State<AppState>,
    user: WebUser,
    headers: axum::http::HeaderMap,
    Path(id): Path<Uuid>,
    Form(f): Form<HashMap<String, String>>,
) -> Page {
    let owner = user.account.id;
    let (kind, raw) = exchange::pending(&st.pool, &st.secrets, owner, id).await?.ok_or_else(|| {
        Error::bad("That import is no longer open (a pending import is kept for a day). Start it again.")
    })?;
    let (trip_id, existing) = target_of(&st, owner, kind, &raw).await?;
    let replace = existing.is_some() && f.get("as").map(String::as_str) == Some("replace");
    let trip_id = if existing.is_some() && !replace { Uuid::new_v4() } else { trip_id };
    let mut built = exchange::convert(kind, &raw, trip_id).map_err(|e| Error::BadRequest(e.0))?;
    let chosen: Vec<usize> = f.keys().filter_map(|k| k.strip_prefix("move_")).filter_map(|n| n.parse().ok()).collect();
    built.move_to_private(&chosen);
    let target = if replace { Target::Replace } else { Target::New };
    let trip = exchange::insert(&st.pool, &st.secrets, owner, built, target, "import", Some(id)).await?;
    crate::photos::fill_gaps_later(&st, owner, trip);
    Ok(go(&headers, &format!("/trips/{trip}")))
}

pub async fn cancel(
    State(st): State<AppState>,
    user: WebUser,
    headers: axum::http::HeaderMap,
    Path(id): Path<Uuid>,
) -> Page {
    exchange::cancel(&st.pool, user.account.id, id).await?;
    Ok(go(&headers, "/trips/import"))
}

#[derive(Deserialize)]
pub struct ExportQuery {
    /// "1" includes private values; the form's checkbox is ticked by default.
    private: Option<String>,
}

/// The trip document as a download.
pub async fn export(
    State(st): State<AppState>,
    user: WebUser,
    Path(id): Path<Uuid>,
    Query(q): Query<ExportQuery>,
) -> Page {
    let owner = user.account.id;
    let trip = trips::owned(&st.pool, owner, id).await?.ok_or(Error::NotFound)?;
    let include = q.private.as_deref() == Some("1");
    let all = Class::ALL;
    let doc = exchange::document(&st.pool, &st.secrets, &trip, owner, include.then_some(&all[..])).await?;
    let body = serde_json::to_string_pretty(&doc).map_err(|e| Error::Internal(e.into()))?;
    let name = exchange::file_name(&trip);
    Ok((
        [
            (CONTENT_TYPE, "application/json".to_string()),
            (CONTENT_DISPOSITION, format!("attachment; filename=\"{name}\"")),
            (CACHE_CONTROL, "no-store".to_string()),
        ],
        body,
    )
        .into_response())
}
