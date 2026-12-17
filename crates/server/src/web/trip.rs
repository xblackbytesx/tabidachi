//! The trip page: the itinerary and its editor in one. Every edit is a
//! form that goes through `trips::change`; HTMX gets the re-rendered
//! itinerary back (plus a notice or the sheet out of band), a browser
//! without script a redirect to the same place.

use std::collections::HashMap;

use askama::Template;
use axum::Form;
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::http::header::CACHE_CONTROL;
use axum::response::{Html, IntoResponse, Redirect, Response};
use jiff::civil::{Date, Time};
use serde::Deserialize;
use tabidachi_core::ops::{ItemPatch, Op};
use tabidachi_core::private::Class;
use tabidachi_core::quickadd;
use tabidachi_core::trip::{Booking, BookingStatus, Endpoint, Kind, Leg, Mode, Stay, Trip};
use uuid::Uuid;

use super::session::WebUser;
use super::tripview::{self, TripView};
use super::{Nav, html, is_htmx};
use crate::AppState;
use crate::clock;
use crate::error::{Error, escape};
use crate::trips::{self, Batch, ChangeError, Masked, Owner, PrivateWrite};

type Page = Result<Response, Error>;

impl From<ChangeError> for Error {
    fn from(e: ChangeError) -> Self {
        match e {
            ChangeError::NotFound => Error::NotFound,
            ChangeError::Stale => {
                Error::bad("This changed in another tab or window. Reload the page to see the current version.")
            }
            ChangeError::Refused(m) => Error::BadRequest(m),
            ChangeError::Db(e) => Error::Db(e),
        }
    }
}

#[derive(Template)]
#[template(path = "trip.html")]
struct TripPage {
    nav: Option<Nav>,
    t: TripView,
    oob: bool,
    zones: Vec<String>,
    sheet: Option<Sheet>,
    phrasebooks: Vec<super::extras::BookView>,
    /// The agent column; None leaves it out.
    desk: Option<super::desk::DeskView>,
    /// `centered` or `full`.
    width: &'static str,
}

/// The itinerary alone, for HTMX swaps.
#[derive(Template)]
#[template(path = "_itinerary.html")]
struct ItineraryPart {
    t: TripView,
    oob: bool,
}

/// What waits in the agent column (proposals), swapped out of band with
/// every itinerary answer: the rail's count, the phone's button and the
/// column's "Waiting for you" (AGENTS.md, "Calm trip view plan").
#[derive(Template)]
#[template(path = "_waiting_oob.html")]
struct WaitingPart<'a> {
    trip: Uuid,
    w: &'a [super::desk::ProposalBar],
}

/// A decided idea alone (AGENTS.md, "Calm trip view plan"): its card where
/// it was, or a one-line stub with Undo when it left that list.
#[derive(Template)]
#[template(path = "_decided.html")]
struct DecidedPart {
    t: TripView,
    oob: bool,
    idea: Uuid,
    from: &'static str,
    stub: Option<Stub>,
    flash: String,
}

impl WaitingPart<'_> {
    fn changes(&self) -> usize {
        self.w.iter().map(|p| p.open).sum()
    }
}

pub struct Stub {
    pub text: String,
    pub undo: Option<String>,
}

/// The trip's head (title, dates), swapped out of band when it changes.
#[derive(Template)]
#[template(path = "_head.html")]
struct HeadPart {
    t: TripView,
    oob: bool,
}

/// One `<option>`.
pub struct Opt {
    pub value: String,
    pub label: String,
    pub selected: bool,
}

fn opts(list: &[(&str, &str)], current: &str) -> Vec<Opt> {
    list.iter().map(|(v, l)| Opt { value: (*v).into(), label: (*l).into(), selected: *v == current }).collect()
}

pub struct ItemSheet {
    pub trip: Uuid,
    pub id: Uuid,
    /// For the private values form: `item:<id>`.
    pub owner: String,
    pub version: i64,
    pub is_transit: bool,
    pub kinds: Vec<Opt>,
    pub title: String,
    pub start: String,
    pub end: String,
    pub notes: String,
    pub url: String,
    pub optional: bool,
    pub statuses: Vec<Opt>,
    pub provider: String,
    pub legs: Vec<LegForm>,
    pub days: Vec<Opt>,
    pub private: Vec<Masked>,
    pub classes: Vec<Opt>,
    pub place_field: tripview::PlaceField,
    /// Activities and meals can have a photo (Photos plan).
    pub photo_ok: bool,
    pub photo: Option<tripview::CoverView>,
}

pub struct LegForm {
    pub n: usize,
    pub modes: Vec<Opt>,
    pub carrier: String,
    pub from_name: String,
    pub from_code: String,
    pub from_time: String,
    pub from_tz: String,
    pub to_name: String,
    pub to_code: String,
    pub to_time: String,
    pub offsets: Vec<Opt>,
    pub to_tz: String,
}

impl LegForm {
    fn blank(n: usize, mode: &str) -> Self {
        LegForm {
            n,
            modes: opts(&modes(), mode),
            carrier: String::new(),
            from_name: String::new(),
            from_code: String::new(),
            from_time: String::new(),
            from_tz: String::new(),
            to_name: String::new(),
            to_code: String::new(),
            to_time: String::new(),
            offsets: offsets(0),
            to_tz: String::new(),
        }
    }
}

fn offsets(current: i8) -> Vec<Opt> {
    [(0, "Same day"), (1, "+1 day"), (2, "+2 days"), (3, "+3 days")]
        .iter()
        .map(|(n, l)| Opt { value: n.to_string(), label: (*l).into(), selected: *n == current })
        .collect()
}

pub struct StaySheet {
    pub trip: Uuid,
    pub stop: Uuid,
    pub owner: String,
    pub stop_name: String,
    pub version: i64,
    pub exists: bool,
    pub name: String,
    pub statuses: Vec<Opt>,
    pub provider: String,
    pub check_in: String,
    pub check_out: String,
    pub private: Vec<Masked>,
    pub classes: Vec<Opt>,
}

pub struct PhotoSheet {
    pub trip: Uuid,
    /// The picker's address: `/trips/{id}/stops/{sid}/cover` or
    /// `/trips/{id}/items/{iid}/photo`.
    pub base: String,
    /// A plan's photo (else a stop's banner).
    pub item: bool,
    pub id: Uuid,
    pub name: String,
    pub photo: Option<tripview::CoverView>,
    /// What the search box holds, and which six of the results show.
    pub query: String,
    pub page: usize,
    pub picks: Vec<PickView>,
    /// More results after these.
    pub more: bool,
    /// A search ran (so no picks means none fitted).
    pub searched: bool,
    /// The photo sites asked us to slow down.
    pub busy: bool,
    /// Whether this server looks photos up at all.
    pub search: bool,
}

/// A candidate in the picker.
pub struct PickView {
    pub token: String,
    pub credit: String,
}

/// Share links: who each is for, what it shows, and a form for another.
pub struct ShareSheet {
    pub trip: Uuid,
    pub links: Vec<LinkRow>,
    /// A link just made: its full URL, shown this once.
    pub created: Option<String>,
    pub classes: Vec<(&'static str, &'static str)>,
}

pub struct LinkRow {
    pub id: Uuid,
    pub name: String,
    pub shows: String,
    pub state: String,
}

pub enum Sheet {
    Head(HeadSheet),
    Item(Box<ItemSheet>),
    Stay(StaySheet),
    Photo(PhotoSheet),
    Share(ShareSheet),
    Brief(BriefSheet),
}

/// The trip's title and first day, as a form.
pub struct HeadSheet {
    trip: Uuid,
    version: i64,
    title: String,
    start_value: String,
}

fn head_sheet(l: &Loaded) -> HeadSheet {
    HeadSheet {
        trip: l.trip.id,
        version: l.versions.get(&l.trip.id).copied().unwrap_or(0),
        title: l.trip.title.clone(),
        start_value: l.trip.start_date.map(|d| d.to_string()).unwrap_or_default(),
    }
}

/// The brief (milestone 5) as a form.
pub struct BriefSheet {
    trip: Uuid,
    version: i64,
    place: String,
    nights: String,
    nights_max: String,
    when: String,
    adults: String,
    children: String,
    ages: String,
    must_see: String,
    nice_to_see: String,
    avoid: String,
    notes: String,
}

fn brief_sheet(l: &Loaded) -> BriefSheet {
    let b = &l.trip.brief;
    let num = |n: Option<u16>| n.map(|n| n.to_string()).unwrap_or_default();
    BriefSheet {
        trip: l.trip.id,
        version: l.versions.get(&l.trip.id).copied().unwrap_or(0),
        place: b.place.clone(),
        nights: num(b.nights),
        nights_max: num(b.nights_max),
        when: b.when.clone(),
        adults: b.adults.map(|n| n.to_string()).unwrap_or_default(),
        children: match b.children_count_total() {
            0 => String::new(),
            n => n.to_string(),
        },
        ages: b.children.iter().map(|a| a.to_string()).collect::<Vec<_>>().join(", "),
        must_see: b.must_see.join("\n"),
        nice_to_see: b.nice_to_see.join("\n"),
        avoid: b.avoid.join("\n"),
        notes: b.notes.clone(),
    }
}

#[derive(Template)]
#[template(path = "_sheet.html")]
pub(super) struct SheetPart {
    pub(super) sheet: Option<Sheet>,
}

fn kinds() -> Vec<(&'static str, &'static str)> {
    Kind::ALL.iter().map(|k| (k.as_str(), k.label())).collect()
}

fn modes() -> Vec<(&'static str, &'static str)> {
    Mode::ALL.iter().map(|m| (m.as_str(), m.label())).collect()
}

fn statuses() -> Vec<(&'static str, &'static str)> {
    BookingStatus::ALL.iter().map(|s| (s.as_str(), s.label())).collect()
}

/// Everything a view of a trip needs, loaded fresh.
pub(super) struct Loaded {
    pub(super) trip: Trip,
    pub(super) versions: HashMap<Uuid, i64>,
    pub(super) private: Vec<Masked>,
    pub(super) places: HashMap<Uuid, tripview::PlaceRow>,
    pub(super) covers: HashMap<Uuid, trips::Cover>,
    pub(super) maps: bool,
    /// Ideas and proposals (milestone 4), for the editor.
    pub(super) desk: super::desk::Overlay,
}

/// The trip as its owner edits it: with the agent desk's ideas and proposals.
pub(super) async fn load(st: &AppState, owner: Uuid, id: Uuid) -> Result<Loaded, Error> {
    let mut l = load_plain(st, owner, id).await?;
    l.desk = super::desk::overlay(st, &l.trip).await?;
    Ok(l)
}

/// The trip without the desk (share links and print read this).
pub(super) async fn load_plain(st: &AppState, owner: Uuid, id: Uuid) -> Result<Loaded, Error> {
    let trip = trips::owned(&st.pool, owner, id).await?.ok_or(Error::NotFound)?;
    let mut conn = st.pool.acquire().await?;
    let versions = trips::versions(&mut conn, id).await?;
    let private = trips::masked(&st.pool, &st.secrets, id).await?;
    let ids = tabidachi_core::document::places_used(&trip);
    let rows: Vec<(Uuid, String, String, f64, f64, Option<String>)> =
        sqlx::query_as("SELECT id, name, area, lat, lon, tz FROM places WHERE owner = $1 AND id = ANY($2)")
            .bind(owner)
            .bind(&ids)
            .fetch_all(&mut *conn)
            .await?;
    let places = rows
        .into_iter()
        .map(|(id, name, area, lat, lon, tz)| (id, tripview::PlaceRow { name, area, lat, lon, tz }))
        .collect();
    let covers = trips::covers(&st.pool, id).await?;
    Ok(Loaded {
        trip,
        versions,
        private,
        places,
        covers,
        maps: st.maps.is_some(),
        desk: super::desk::Overlay::default(),
    })
}

fn view(l: &Loaded, focus_day: Option<Uuid>) -> TripView {
    let mut t = editor_view(l, focus_day);
    super::desk::apply(&mut t, &l.trip, &l.desk);
    t
}

fn editor_view(l: &Loaded, focus_day: Option<Uuid>) -> TripView {
    tripview::build(&tripview::Inputs {
        trip: &l.trip,
        versions: &l.versions,
        private: &l.private,
        places: &l.places,
        covers: &l.covers,
        focus_day,
        maps: l.maps,
        surface: tripview::Surface::editor(l.trip.id),
    })
}

fn hhmm(t: Option<Time>) -> String {
    t.map(tripview::hhmm).unwrap_or_default()
}

fn item_sheet(l: &Loaded, item: Uuid) -> Option<ItemSheet> {
    let i = l.trip.item(item).filter(|i| !i.deleted)?;
    let legs = i
        .legs
        .iter()
        .enumerate()
        .map(|(n, g)| LegForm {
            n,
            modes: opts(&modes(), g.mode.as_str()),
            carrier: g.carrier.clone(),
            from_name: g.from.name.clone(),
            from_code: g.from.code.clone(),
            from_time: hhmm(g.from.time),
            from_tz: g.from.tz.clone().unwrap_or_default(),
            to_name: g.to.name.clone(),
            to_code: g.to.code.clone(),
            to_time: hhmm(g.to.time),
            offsets: offsets(g.to.day_offset),
            to_tz: g.to.tz.clone().unwrap_or_default(),
        })
        .collect();
    let day = i.day.to_string();
    let days = view(l, None)
        .day_choices
        .into_iter()
        .map(|(id, label)| {
            let value = id.to_string();
            Opt { selected: value == day, value, label }
        })
        .collect();
    Some(ItemSheet {
        trip: l.trip.id,
        id: i.id,
        owner: format!("item:{}", i.id),
        version: l.versions.get(&i.id).copied().unwrap_or(0),
        is_transit: i.kind == Kind::Transit,
        kinds: opts(&kinds(), i.kind.as_str()),
        title: i.title.clone(),
        start: hhmm(i.start),
        end: hhmm(i.end),
        notes: i.notes.clone(),
        url: i.url.clone(),
        optional: i.optional,
        statuses: opts(&statuses(), i.booking.as_ref().map_or("", |b| b.status.as_str())),
        provider: i.booking.as_ref().map(|b| b.provider.clone()).unwrap_or_default(),
        legs,
        days,
        private: l.private.iter().filter(|p| p.owner_id == i.id).cloned().collect(),
        classes: opts(&tripview::classes(), if i.kind == Kind::Transit { "flight_numbers" } else { "booking_refs" }),
        place_field: tripview::PlaceField {
            trip: l.trip.id,
            owner: format!("item:{}", i.id),
            current: i.place.and_then(|p| l.places.get(&p)).map(|p| p.label()).unwrap_or_default(),
            target: "#sheet",
            swap: "innerHTML",
        },
        photo_ok: matches!(i.kind, Kind::Activity | Kind::Meal),
        photo: l.covers.get(&i.id).map(tripview::CoverView::from),
    })
}

fn stay_sheet(l: &Loaded, stop: Uuid) -> Option<StaySheet> {
    let s = l.trip.stop(stop).filter(|s| !s.deleted)?;
    let st = s.stay.as_ref();
    Some(StaySheet {
        trip: l.trip.id,
        stop: s.id,
        owner: format!("stop:{}", s.id),
        stop_name: s.name.clone(),
        version: l.versions.get(&s.id).copied().unwrap_or(0),
        exists: st.is_some(),
        name: st.map(|x| x.name.clone()).unwrap_or_default(),
        statuses: opts(&statuses(), st.map_or("booked", |x| x.booking.status.as_str())),
        provider: st.map(|x| x.booking.provider.clone()).unwrap_or_default(),
        check_in: hhmm(st.and_then(|x| x.check_in)),
        check_out: hhmm(st.and_then(|x| x.check_out)),
        private: l.private.iter().filter(|p| p.owner_id == s.id).cloned().collect(),
        classes: opts(&tripview::classes(), "booking_refs"),
    })
}

fn render(t: impl Template) -> Result<String, Error> {
    t.render().map_err(|e| Error::Internal(anyhow::anyhow!("template: {e}")))
}

/// What an edit answers with, besides the itinerary.
#[derive(Default)]
struct After {
    focus_day: Option<Uuid>,
    /// A notice for #flash; `undo` adds an Undo button posting there.
    notice: Option<String>,
    undo: Option<String>,
    /// The button's words when it is not an Undo ("Put the other 7 ...").
    undo_label: Option<String>,
    /// Re-render the head too (title, dates).
    head: bool,
    /// The sheet: Some(None) closes it, Some(Some) shows this one.
    sheet: Option<Option<Sheet>>,
    /// Where a browser without script lands.
    anchor: String,
    /// Saved notes that hold a likely private value: "Move to private?".
    offer: Option<Offer>,
}

/// A likely private value found in saved notes.
struct Offer {
    /// "item:<id>" or "day:<id>"
    notes: String,
    class: Class,
    value: String,
}

fn offer_in(notes_of: String, text: &str) -> Option<Offer> {
    tabidachi_core::private::scan(text).into_iter().next().map(|(class, value)| Offer { notes: notes_of, class, value })
}

async fn answer(st: &AppState, headers: &HeaderMap, owner: Uuid, id: Uuid, a: After) -> Page {
    if !is_htmx(headers) {
        let back = headers.get("referer").and_then(|v| v.to_str().ok()).unwrap_or("");
        let tab = if back.contains("view=route") {
            "?view=route"
        } else if back.contains("view=wishlist") {
            "?view=wishlist"
        } else {
            ""
        };
        let to =
            format!("/trips/{id}{tab}{}", if a.anchor.is_empty() { String::new() } else { format!("#{}", a.anchor) });
        return Ok(Redirect::to(&to).into_response());
    }
    let l = load(st, owner, id).await?;
    let mut t = view(&l, a.focus_day);
    t.tab = tab_of(headers, &l.trip);
    let waiting = render(WaitingPart { trip: id, w: &t.proposals })?;
    let mut out = render(ItineraryPart { t, oob: false })?;
    out.push_str(&waiting);
    if a.head {
        out.push_str(&render(HeadPart { t: view(&l, None), oob: true })?);
    }
    if let Some(sheet) = a.sheet {
        let inner = render(SheetPart { sheet })?;
        out.push_str(&format!("<div id=\"sheet\" hx-swap-oob=\"innerHTML\">{inner}</div>"));
    }
    if let Some(msg) = a.notice {
        out.push_str(&flash(&msg, a.undo.as_deref(), a.undo_label.as_deref()));
    }
    if let Some(o) = a.offer {
        let what = o.class.label().to_lowercase();
        out.push_str(&format!(
            "<div id=\"flash\" hx-swap-oob=\"innerHTML\"><form class=\"notice notice-ok\" role=\"status\" method=\"post\" \
             action=\"/trips/{id}/notes/private\" hx-post=\"/trips/{id}/notes/private\" hx-target=\"#itinerary\" hx-swap=\"outerHTML\">\
             Saved. The notes hold what looks like a {what}, {value}; agents and shared links can read notes. \
             <input type=\"hidden\" name=\"notes\" value=\"{notes}\"><input type=\"hidden\" name=\"class\" value=\"{class}\">\
             <input type=\"hidden\" name=\"value\" value=\"{value}\">\
             <button type=\"submit\" class=\"quiet-button\">Move to private</button></form></div>",
            what = escape(&what),
            value = escape(&o.value),
            notes = escape(&o.notes),
            class = o.class.as_str(),
        ));
    }
    Ok(Html(out).into_response())
}

/// A notice for #flash, out of band; `undo` adds a button posting there
/// (`label` when it is not an Undo) that answers with the itinerary.
fn flash(msg: &str, undo: Option<&str>, label: Option<&str>) -> String {
    let undo = undo
        .map(|u| {
            format!(
                " <button type=\"button\" class=\"quiet-button\" hx-post=\"{}\" hx-target=\"#itinerary\" hx-swap=\"outerHTML\">{}</button>",
                escape(u),
                escape(label.unwrap_or("Undo"))
            )
        })
        .unwrap_or_default();
    format!(
        "<div id=\"flash\" hx-swap-oob=\"innerHTML\"><p class=\"notice notice-ok\" role=\"status\">{}{undo}</p></div>",
        escape(msg)
    )
}

/// The answer to a decision on one idea, made where `from` says: the card
/// again, or `stub` when it left that list; for the column, the itinerary
/// out of band too (a plan put on a day, the stop's count). `offer` is a
/// next step for #flash.
#[allow(clippy::too_many_arguments)]
pub(super) async fn decided(
    st: &AppState,
    headers: &HeaderMap,
    owner: Uuid,
    id: Uuid,
    idea: Uuid,
    from: &'static str,
    stub: Stub,
    offer: Option<(String, String)>,
) -> Page {
    let l = load(st, owner, id).await?;
    let mut t = view(&l, None);
    t.tab = tab_of(headers, &l.trip);
    let present = match from {
        "desk" => t.stops.iter().any(|s| s.ideas.iter().any(|c| c.id == idea)),
        "wish" => t.wishlist.groups.iter().any(|g| g.cards.iter().any(|c| c.id == idea)),
        _ => t.wishlist.maybe.iter().any(|c| c.id == idea),
    };
    let flash =
        offer.map(|(url, label)| flash("Wanted: a draft will use it.", Some(&url), Some(&label))).unwrap_or_default();
    html(DecidedPart { t, oob: true, idea, from, stub: (!present).then_some(stub), flash })
}

/// A stop's ideas as the agent column shows them.
pub(super) async fn stop_ideas(
    st: &AppState,
    owner: Uuid,
    id: Uuid,
    stop: Uuid,
) -> Result<Vec<super::desk::IdeaCard>, Error> {
    let l = load(st, owner, id).await?;
    let t = view(&l, None);
    Ok(t.stops.into_iter().find(|s| s.id == stop).map(|s| s.ideas).unwrap_or_default())
}

/// The answer to an idea or proposal decision: the itinerary and a notice.
pub(super) async fn after_desk(
    st: &AppState,
    headers: &HeaderMap,
    owner: Uuid,
    id: Uuid,
    notice: String,
    undo: Option<String>,
    anchor: String,
) -> Page {
    answer(st, headers, owner, id, After { notice: Some(notice), undo, anchor, ..After::default() }).await
}

/// Like `after_desk`, with a button that offers a next step instead of Undo.
pub(super) async fn after_desk_offer(
    st: &AppState,
    headers: &HeaderMap,
    owner: Uuid,
    id: Uuid,
    notice: String,
    action: Option<(String, String)>,
    anchor: String,
) -> Page {
    let (undo, undo_label) = match action {
        Some((url, label)) => (Some(url), Some(label)),
        None => (None, None),
    };
    answer(st, headers, owner, id, After { notice: Some(notice), undo, undo_label, anchor, ..After::default() }).await
}

async fn apply(st: &AppState, owner: Uuid, id: Uuid, batch: Batch) -> Result<Trip, Error> {
    let photos = batch
        .ops
        .iter()
        .any(|o| matches!(o, Op::AddItem { .. } | Op::SetItem(_) | Op::AddStop { .. } | Op::SetStop { .. }));
    let trip = trips::change(&st.pool, &st.secrets, owner, id, "you", batch).await?;
    if photos {
        // A new or changed plan may now have a place with its own photo.
        crate::photos::fill_gaps_later(st, owner, id);
    }
    Ok(trip)
}

fn version(v: &Option<String>) -> Option<i64> {
    v.as_deref().and_then(|v| v.trim().parse().ok())
}

fn with_version(b: Batch, row: Uuid, v: &Option<String>) -> Batch {
    match version(v) {
        Some(v) => b.expecting(row, v),
        None => b,
    }
}

fn time_field(s: &str) -> Result<Option<Time>, Error> {
    let s = s.trim();
    if s.is_empty() {
        return Ok(None);
    }
    quickadd::time(s).map(Some).ok_or_else(|| Error::bad(format!("{s} is not a time; use 14:30.")))
}

fn date_field(s: &str) -> Result<Option<Date>, Error> {
    let s = s.trim();
    if s.is_empty() {
        return Ok(None);
    }
    s.parse::<Date>().map(Some).map_err(|_| Error::bad("That is not a date."))
}

fn zone_field(s: &str) -> Option<String> {
    let s = s.trim();
    (!s.is_empty()).then(|| s.to_string())
}

// ---------------------------------------------------------------- the page

#[derive(Deserialize)]
pub struct PageQuery {
    item: Option<Uuid>,
    stay: Option<Uuid>,
    cover: Option<Uuid>,
    /// A plan's photo picker.
    photo: Option<Uuid>,
    share: Option<u8>,
    /// The title and dates sheet.
    head: Option<u8>,
    /// The agent panel: `ask` is the focus kind, `on` its id.
    ask: Option<String>,
    on: Option<Uuid>,
    run: Option<Uuid>,
    /// The tab: route or days.
    view: Option<String>,
    brief: Option<u8>,
}

/// The tab an answer re-renders: the one the request came from (the
/// itinerary sends it; else the page's address), and Route while the trip
/// has no stops.
fn tab_of(headers: &HeaderMap, trip: &Trip) -> &'static str {
    let header = |k: &str| headers.get(k).and_then(|v| v.to_str().ok()).unwrap_or("");
    let url = format!("{} {}", header("hx-current-url"), header("referer"));
    match header("tabidachi-tab") {
        "route" => return "route",
        "days" => return "days",
        "wishlist" => return "wishlist",
        _ => {}
    }
    if url.contains("view=route") {
        "route"
    } else if url.contains("view=wishlist") {
        "wishlist"
    } else if url.contains("view=days") || !trip.route().is_empty() {
        "days"
    } else {
        "wishlist"
    }
}

pub async fn page(State(st): State<AppState>, user: WebUser, Path(id): Path<Uuid>, Query(q): Query<PageQuery>) -> Page {
    let owner = user.account.id;
    let l = load(&st, owner, id).await?;
    let sheet = match (q.item, q.stay, q.cover) {
        (Some(i), _, _) => item_sheet(&l, i).map(|s| Sheet::Item(Box::new(s))),
        (None, Some(s), _) => stay_sheet(&l, s).map(Sheet::Stay),
        (None, None, Some(s)) => {
            photo_sheet(&st, &l, Slot { item: false, id: s }, Offered::default()).map(Sheet::Photo)
        }
        _ if q.photo.is_some() => {
            photo_sheet(&st, &l, Slot { item: true, id: q.photo.unwrap_or_default() }, Offered::default())
                .map(Sheet::Photo)
        }
        _ if q.share.is_some() => Some(Sheet::Share(share_sheet(&st, owner, id, None, &user.account.tz).await?)),
        _ if q.brief.is_some() => Some(Sheet::Brief(brief_sheet(&l))),
        _ if q.head.is_some() => Some(Sheet::Head(head_sheet(&l))),
        _ => None,
    };
    let mut t = view(&l, None);
    match q.view.as_deref() {
        Some("route") => t.tab = "route",
        Some("days") => t.tab = "days",
        Some("wishlist") => t.tab = "wishlist",
        _ => {}
    }
    // The agent column: the panel asked for in the address, else at rest.
    let asked = q.ask.as_deref().and_then(|k| tabidachi_core::agent::Focus::parse(k, q.on));
    let mut desk = super::desk::resting(&st, &user, &l.trip, t.tab, user.account.desk_open).await?;
    if let Some(focus) = asked
        && let Some(s) = super::desk::ask_sheet(&st, &user, &l.trip, focus, None, q.run).await?
    {
        desk.s = Some(s);
        desk.resting = false;
        desk.open = true;
    }
    html(TripPage {
        nav: Some(Nav::new(&user.account, "trips")),
        t,
        oob: false,
        zones: clock::zone_names(),
        sheet,
        phrasebooks: super::extras::books(&st, id).await?,
        desk: Some(desk),
        width: width_of(&user.account),
    })
}

/// `centered` or `full`, as the account says.
pub(super) fn width_of(a: &crate::users::Account) -> &'static str {
    if a.trip_width == "full" { "full" } else { "centered" }
}

/// The tab an answer is for, by name.
pub(super) fn tab_name(headers: &HeaderMap, trip: &Trip) -> &'static str {
    tab_of(headers, trip)
}

#[derive(Deserialize)]
pub struct LayoutForm {
    width: String,
    #[serde(default)]
    view: String,
}

/// Centered or full; remembered on the account, then the trip again.
pub async fn save_layout(
    State(st): State<AppState>,
    user: WebUser,
    Path(id): Path<Uuid>,
    Form(f): Form<LayoutForm>,
) -> Page {
    trips::owned(&st.pool, user.account.id, id).await?.ok_or(Error::NotFound)?;
    let width = if f.width == "full" { "full" } else { "centered" };
    sqlx::query("UPDATE users SET trip_width = $2 WHERE id = $1")
        .bind(user.account.id)
        .bind(width)
        .execute(&st.pool)
        .await?;
    let view = match f.view.as_str() {
        "wishlist" | "route" | "days" => format!("?view={}", f.view),
        _ => String::new(),
    };
    Ok(Redirect::to(&format!("/trips/{id}{view}")).into_response())
}

#[derive(Template)]
#[template(path = "preview.html")]
struct PreviewPage {
    nav: Option<Nav>,
    theme: Option<&'static str>,
    t: TripView,
    oob: bool,
    width: &'static str,
    phrasebooks: Vec<super::extras::BookView>,
}

/// The trip as it stands, for its owner: no tools, ideas or proposals.
pub async fn preview(State(st): State<AppState>, user: WebUser, Path(id): Path<Uuid>) -> Page {
    let l = load_plain(&st, user.account.id, id).await?;
    let t = tripview::build(&tripview::Inputs {
        trip: &l.trip,
        versions: &l.versions,
        private: &l.private,
        places: &l.places,
        covers: &l.covers,
        focus_day: None,
        maps: l.maps,
        surface: tripview::Surface::owner_preview(id),
    });
    html(PreviewPage {
        nav: None,
        theme: Nav::new(&user.account, "trips").theme,
        t,
        oob: false,
        width: width_of(&user.account),
        phrasebooks: super::extras::books(&st, id).await?,
    })
}

#[derive(Deserialize)]
pub struct NewTrip {
    place: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    nights: String,
    #[serde(default)]
    start: String,
}

pub async fn create(State(st): State<AppState>, user: WebUser, headers: HeaderMap, Form(f): Form<NewTrip>) -> Page {
    let place = f.place.trim();
    if place.is_empty() {
        return Err(Error::bad("Where are you going? Name a city or region."));
    }
    let nights: u16 = match f.nights.trim() {
        "" => 3,
        n => n.parse().map_err(|_| Error::bad("Nights is a whole number."))?,
    };
    let title = if f.title.trim().is_empty() { place } else { f.title.trim() };
    let first = Op::AddStop { id: Uuid::new_v4(), name: place.into(), place: None, nights, tz: None, after: None };
    let sid = match &first {
        Op::AddStop { id, .. } => *id,
        _ => unreachable!(),
    };
    let id = trips::create(&st.pool, &st.secrets, user.account.id, title, date_field(&f.start)?, first).await?;
    auto_cover(&st, user.account.id, id, sid, place);
    let to = format!("/trips/{id}");
    if is_htmx(&headers) {
        // A full navigation, so the address bar and history are right.
        return Ok(([("hx-location", to.as_str())], "").into_response());
    }
    Ok(Redirect::to(&to).into_response())
}

pub async fn delete(State(st): State<AppState>, user: WebUser, headers: HeaderMap, Path(id): Path<Uuid>) -> Page {
    if !trips::delete(&st.pool, user.account.id, id).await? {
        return Err(Error::NotFound);
    }
    if is_htmx(&headers) {
        return Ok(([("hx-location", "/")], "").into_response());
    }
    Ok(Redirect::to("/").into_response())
}

// ---------------------------------------------------------------- the head

#[derive(Deserialize)]
pub struct HeadForm {
    title: String,
    #[serde(default)]
    start: String,
    v: Option<String>,
}

pub async fn save_head(
    State(st): State<AppState>,
    user: WebUser,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
    Form(f): Form<HeadForm>,
) -> Page {
    let op = Op::SetTrip {
        title: Some(f.title.clone()),
        start_date: Some(date_field(&f.start)?),
        brief: None,
        home: None,
        end_place: None,
    };
    apply(&st, user.account.id, id, with_version(Batch::op(op), id, &f.v)).await?;
    answer(&st, &headers, user.account.id, id, After { head: true, sheet: Some(None), ..After::default() }).await
}

/// Title and dates in the editor sheet (AGENTS.md, "Calm trip view plan").
pub async fn head_page(State(st): State<AppState>, user: WebUser, headers: HeaderMap, Path(id): Path<Uuid>) -> Page {
    if !is_htmx(&headers) {
        return Ok(Redirect::to(&format!("/trips/{id}?head=1")).into_response());
    }
    let l = load_plain(&st, user.account.id, id).await?;
    html(SheetPart { sheet: Some(Sheet::Head(head_sheet(&l))) })
}

// ---------------------------------------------------------------- the brief

pub async fn brief_page(State(st): State<AppState>, user: WebUser, headers: HeaderMap, Path(id): Path<Uuid>) -> Page {
    if !is_htmx(&headers) {
        return Ok(Redirect::to(&format!("/trips/{id}?view=route&brief=1")).into_response());
    }
    let l = load_plain(&st, user.account.id, id).await?;
    html(SheetPart { sheet: Some(Sheet::Brief(brief_sheet(&l))) })
}

#[derive(Deserialize)]
pub struct BriefForm {
    #[serde(default, rename = "where")]
    place: String,
    #[serde(default)]
    nights: String,
    #[serde(default)]
    nights_max: String,
    #[serde(default)]
    when: String,
    #[serde(default)]
    adults: String,
    /// How many children; `ages` lists those known.
    #[serde(default)]
    children: String,
    #[serde(default)]
    ages: String,
    #[serde(default)]
    must_see: String,
    #[serde(default)]
    nice_to_see: String,
    #[serde(default)]
    avoid: String,
    #[serde(default)]
    notes: String,
    /// The start form's bounds (milestone 7): places in words, dates.
    #[serde(default)]
    starts_in: String,
    #[serde(default)]
    start_date: String,
    #[serde(default)]
    ends_in: String,
    #[serde(default)]
    end_date: String,
    v: Option<String>,
}

/// Who is going, from three fields: adults, how many children, and the
/// ages known ("7, 11"; fewer ages than children is fine).
/// Adults, the children's ages, and how many children.
type Party = (Option<u8>, Vec<u8>, Option<u8>);

fn party(adults: &str, children: &str, ages: &str) -> Result<Party, Error> {
    let count = |s: &str, what: &str| -> Result<Option<u8>, Error> {
        match s.trim() {
            "" => Ok(None),
            n => n.parse().map(Some).map_err(|_| Error::bad(format!("{what} is a whole number."))),
        }
    };
    let ages = ages
        .split([',', ' ', ';'])
        .filter(|a| !a.trim().is_empty())
        .map(|a| a.trim().parse::<u8>().map_err(|_| Error::bad("Children's ages are whole numbers, like 7, 11.")))
        .collect::<Result<Vec<u8>, Error>>()?;
    Ok((count(adults, "Adults")?, ages, count(children, "Children")?))
}

impl BriefForm {
    fn brief(&self) -> Result<tabidachi_core::brief::Brief, Error> {
        fn num<T: std::str::FromStr>(s: &str, what: &str) -> Result<Option<T>, Error> {
            match s.trim() {
                "" => Ok(None),
                n => n.parse().map(Some).map_err(|_| Error::bad(format!("{what} is a whole number."))),
            }
        }
        let lines = |s: &str| s.lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect();
        let (adults, children, children_count) = party(&self.adults, &self.children, &self.ages)?;
        Ok(tabidachi_core::brief::Brief {
            place: self.place.clone(),
            nights: num(&self.nights, "Nights")?,
            nights_max: num(&self.nights_max, "Up to")?,
            when: self.when.clone(),
            adults,
            children,
            children_count,
            must_see: lines(&self.must_see),
            nice_to_see: lines(&self.nice_to_see),
            avoid: lines(&self.avoid),
            notes: self.notes.clone(),
            ends: date_field(&self.end_date)?,
            fixed: Vec::new(),
        }
        .cleaned())
    }
}

pub async fn save_brief(
    State(st): State<AppState>,
    user: WebUser,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
    Form(f): Form<BriefForm>,
) -> Page {
    // The brief sheet does not hold the end date or the fixed days: they
    // stay as the Wishlist's bounds set them.
    let trip = trips::owned(&st.pool, user.account.id, id).await?.ok_or(Error::NotFound)?;
    let mut brief = f.brief()?;
    brief.ends = trip.brief.ends;
    brief.fixed = trip.brief.fixed.clone();
    if let Some(n) = brief.nights_from(trip.start_date) {
        brief.nights = Some(n);
        brief.nights_max = None;
    }
    let op = Op::SetTrip { title: None, start_date: None, brief: Some(brief), home: None, end_place: None };
    apply(&st, user.account.id, id, with_version(Batch::op(op), id, &f.v)).await?;
    let a = After { notice: Some("Saved the brief.".into()), sheet: Some(None), ..After::default() };
    answer(&st, &headers, user.account.id, id, a).await
}

/// A trip with no stops, from a brief: "plan it with an agent".
pub async fn create_blank(
    State(st): State<AppState>,
    user: WebUser,
    headers: HeaderMap,
    Form(f): Form<BriefForm>,
) -> Page {
    let mut brief = f.brief()?;
    let start = date_field(&f.start_date)?;
    if let (Some(a), Some(b)) = (start, brief.ends)
        && b <= a
    {
        return Err(Error::bad("The trip ends before it starts; check the dates."));
    }
    if let Some(n) = brief.nights_from(start) {
        brief.nights = Some(n);
        brief.nights_max = None;
    }
    let title = if brief.place.trim().is_empty() { "A new trip".to_string() } else { brief.place.trim().to_string() };
    let me = user.account.id;
    let home: Option<Uuid> = match f.starts_in.trim() {
        "" => sqlx::query_scalar("SELECT home FROM users WHERE id = $1").bind(me).fetch_one(&st.pool).await?,
        words => look_up(&st, me, words).await,
    };
    let end = match f.ends_in.trim() {
        "" => None,
        words => look_up(&st, me, words).await.filter(|e| Some(*e) != home),
    };
    // A town the search did not find (or no search on this instance) is
    // kept in the brief's notes, so neither the traveler nor the agent
    // loses it; "Where it starts" can still set the place later.
    let mut lost = Vec::new();
    if home.is_none() && !f.starts_in.trim().is_empty() {
        lost.push(format!("Starts in {}.", f.starts_in.trim()));
    }
    if end.is_none() && !f.ends_in.trim().is_empty() && f.ends_in.trim() != f.starts_in.trim() {
        lost.push(format!("Ends in {}.", f.ends_in.trim()));
    }
    if !lost.is_empty() {
        let words: String = lost.join(" ").chars().take(400).collect();
        brief.notes = if brief.notes.trim().is_empty() { words } else { format!("{words} {}", brief.notes.trim()) };
    }
    let op = Op::SetTrip { title: None, start_date: None, brief: Some(brief), home: Some(home), end_place: Some(end) };
    let id = trips::create(&st.pool, &st.secrets, me, &title, start, op).await?;
    let to = format!("/trips/{id}?view=wishlist");
    if is_htmx(&headers) {
        return Ok(([("hx-location", to.as_str())], "").into_response());
    }
    Ok(Redirect::to(&to).into_response())
}

/// A place for words typed in a form: the first match, stored once per
/// person; None when place search is off or nothing matches.
async fn look_up(st: &AppState, owner: Uuid, words: &str) -> Option<Uuid> {
    let geo = st.geo.as_ref()?;
    let q: String = words.chars().take(200).collect();
    let hit = geo.search(&q, None).await.ok()?.into_iter().next()?;
    crate::desk::run::remember_place(
        &st.pool,
        owner,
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

// ---------------------------------------------------------------- bounds

#[derive(Deserialize)]
pub struct DatesForm {
    #[serde(default)]
    start: String,
    #[serde(default)]
    end: String,
}

/// The trip's first and last day, from the Wishlist's bounds: the start
/// date is the trip's own, the end goes in the brief, and "how long"
/// follows from the two (milestone 7).
pub async fn save_dates(
    State(st): State<AppState>,
    user: WebUser,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
    Form(f): Form<DatesForm>,
) -> Page {
    let owner = user.account.id;
    let trip = trips::owned(&st.pool, owner, id).await?.ok_or(Error::NotFound)?;
    let start = date_field(&f.start)?;
    let end = date_field(&f.end)?;
    if let (Some(a), Some(b)) = (start, end)
        && b <= a
    {
        return Err(Error::bad("The trip ends before it starts; check the dates."));
    }
    let mut brief = trip.brief.clone();
    brief.ends = end;
    if let Some(n) = brief.nights_from(start) {
        brief.nights = Some(n);
        brief.nights_max = None;
    }
    let op = Op::SetTrip { title: None, start_date: Some(start), brief: Some(brief), home: None, end_place: None };
    apply(&st, owner, id, Batch::op(op)).await?;
    let a = After { notice: Some("Saved the dates.".into()), head: true, ..After::default() };
    answer(&st, &headers, owner, id, a).await
}

#[derive(Deserialize)]
pub struct PartyForm {
    #[serde(default)]
    adults: String,
    #[serde(default)]
    children: String,
    #[serde(default)]
    ages: String,
}

/// Who is going, from the Wishlist's panel; the rest of the brief stays.
pub async fn save_party(
    State(st): State<AppState>,
    user: WebUser,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
    Form(f): Form<PartyForm>,
) -> Page {
    let owner = user.account.id;
    let trip = trips::owned(&st.pool, owner, id).await?.ok_or(Error::NotFound)?;
    let (adults, children, children_count) = party(&f.adults, &f.children, &f.ages)?;
    let brief = tabidachi_core::brief::Brief { adults, children, children_count, ..trip.brief.clone() }.cleaned();
    let notice = match brief.party() {
        w if w.is_empty() => "Cleared who is going.".to_string(),
        w => format!("Saved: {w}."),
    };
    let op = Op::SetTrip { title: None, start_date: None, brief: Some(brief), home: None, end_place: None };
    apply(&st, owner, id, Batch::op(op)).await?;
    let a = After { notice: Some(notice), ..After::default() };
    answer(&st, &headers, owner, id, a).await
}

#[derive(Deserialize)]
pub struct FixedForm {
    date: String,
    #[serde(default)]
    nights: String,
    #[serde(default, rename = "where")]
    place: String,
    #[serde(default)]
    what: String,
}

/// A fixed day: a family visit, park tickets (milestone 7). Its place is
/// looked up from the words when place search is on.
pub async fn add_fixed(
    State(st): State<AppState>,
    user: WebUser,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
    Form(f): Form<FixedForm>,
) -> Page {
    use tabidachi_core::brief::{Fixed, MAX_FIXED, MAX_FIXED_NIGHTS};
    let owner = user.account.id;
    let trip = trips::owned(&st.pool, owner, id).await?.ok_or(Error::NotFound)?;
    let date = date_field(&f.date)?.ok_or_else(|| Error::bad("Which day? Pick a date."))?;
    let nights: u16 = match f.nights.trim() {
        "" => 0,
        n => n.parse().map_err(|_| Error::bad("Nights is a whole number."))?,
    };
    if nights > MAX_FIXED_NIGHTS {
        return Err(Error::bad(format!("A fixed stay has at most {MAX_FIXED_NIGHTS} nights.")));
    }
    if f.place.trim().is_empty() {
        return Err(Error::bad("Where is it? Name the town or place."));
    }
    if trip.brief.fixed.len() >= MAX_FIXED {
        return Err(Error::bad(format!("A trip keeps at most {MAX_FIXED} fixed days.")));
    }
    if let Some(a) = trip.start_date
        && date < a
    {
        return Err(Error::bad("That day is before the trip starts."));
    }
    let mut brief = trip.brief.clone();
    brief.fixed.push(Fixed {
        date,
        nights,
        place_name: f.place.clone(),
        place: look_up(&st, owner, f.place.trim()).await,
        what: f.what.clone(),
    });
    let op = Op::SetTrip { title: None, start_date: None, brief: Some(brief), home: None, end_place: None };
    apply(&st, owner, id, Batch::op(op)).await?;
    answer(&st, &headers, owner, id, After { notice: Some("Added the fixed day.".into()), ..After::default() }).await
}

pub async fn remove_fixed(
    State(st): State<AppState>,
    user: WebUser,
    headers: HeaderMap,
    Path((id, n)): Path<(Uuid, usize)>,
) -> Page {
    let owner = user.account.id;
    let trip = trips::owned(&st.pool, owner, id).await?.ok_or(Error::NotFound)?;
    let mut brief = trip.brief.clone();
    if n >= brief.fixed.len() {
        return Err(Error::NotFound);
    }
    brief.fixed.remove(n);
    let op = Op::SetTrip { title: None, start_date: None, brief: Some(brief), home: None, end_place: None };
    apply(&st, owner, id, Batch::op(op)).await?;
    answer(&st, &headers, owner, id, After { notice: Some("Removed the fixed day.".into()), ..After::default() }).await
}

// ---------------------------------------------------------------- stops

#[derive(Deserialize)]
pub struct NightsForm {
    nights: String,
    v: Option<String>,
}

/// The Route tab's nights steps (minus and plus send the new count).
pub async fn set_nights(
    State(st): State<AppState>,
    user: WebUser,
    headers: HeaderMap,
    Path((id, sid)): Path<(Uuid, Uuid)>,
    Form(f): Form<NightsForm>,
) -> Page {
    let nights: u16 = f.nights.trim().parse().map_err(|_| Error::bad("Nights is a whole number."))?;
    let op = Op::SetStop { id: sid, name: None, place: None, nights: Some(nights), tz: None };
    apply(&st, user.account.id, id, with_version(Batch::op(op), sid, &f.v)).await?;
    answer(&st, &headers, user.account.id, id, After { head: true, anchor: format!("route-{sid}"), ..After::default() })
        .await
}

#[derive(Deserialize)]
pub struct AddStopForm {
    name: String,
    #[serde(default)]
    nights: String,
    #[serde(default)]
    after: String,
}

fn uuid_field(s: &str) -> Result<Option<Uuid>, Error> {
    match s.trim() {
        "" => Ok(None),
        v => v.parse().map(Some).map_err(|_| Error::bad("That choice is no longer on the page; reload it.")),
    }
}

pub async fn add_stop(
    State(st): State<AppState>,
    user: WebUser,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
    Form(f): Form<AddStopForm>,
) -> Page {
    let nights: u16 = match f.nights.trim() {
        "" => 2,
        n => n.parse().map_err(|_| Error::bad("Nights is a whole number."))?,
    };
    let sid = Uuid::new_v4();
    let after = match f.after.trim() {
        "first" => None,
        other => uuid_field(other)?,
    };
    let mut ops = vec![Op::AddStop { id: sid, name: f.name.clone(), place: None, nights, tz: None, after }];
    // "first" puts it at the front: add, then move.
    if f.after.trim() == "first" {
        ops.push(Op::MoveStop { id: sid, after: None });
    }
    apply(&st, user.account.id, id, Batch { ops, ..Batch::default() }).await?;
    auto_cover(&st, user.account.id, id, sid, f.name.trim());
    let anchor = format!("stop-{sid}");
    answer(&st, &headers, user.account.id, id, After { head: true, anchor, ..After::default() }).await
}

#[derive(Deserialize)]
pub struct StopForm {
    name: String,
    nights: String,
    #[serde(default)]
    tz: String,
    v: Option<String>,
}

pub async fn save_stop(
    State(st): State<AppState>,
    user: WebUser,
    headers: HeaderMap,
    Path((id, sid)): Path<(Uuid, Uuid)>,
    Form(f): Form<StopForm>,
) -> Page {
    let nights: u16 = f.nights.trim().parse().map_err(|_| Error::bad("Nights is a whole number."))?;
    let op = Op::SetStop {
        id: sid,
        name: Some(f.name.clone()),
        place: None,
        nights: Some(nights),
        tz: Some(zone_field(&f.tz)),
    };
    apply(&st, user.account.id, id, with_version(Batch::op(op), sid, &f.v)).await?;
    answer(&st, &headers, user.account.id, id, After { head: true, anchor: format!("stop-{sid}"), ..After::default() })
        .await
}

#[derive(Deserialize)]
pub struct MoveStopForm {
    #[serde(default)]
    after: String,
}

pub async fn move_stop(
    State(st): State<AppState>,
    user: WebUser,
    headers: HeaderMap,
    Path((id, sid)): Path<(Uuid, Uuid)>,
    Form(f): Form<MoveStopForm>,
) -> Page {
    let op = Op::MoveStop { id: sid, after: uuid_field(&f.after)? };
    apply(&st, user.account.id, id, Batch::op(op)).await?;
    answer(&st, &headers, user.account.id, id, After { anchor: format!("stop-{sid}"), ..After::default() }).await
}

pub async fn remove_stop(
    State(st): State<AppState>,
    user: WebUser,
    headers: HeaderMap,
    Path((id, sid)): Path<(Uuid, Uuid)>,
) -> Page {
    let trip = apply(&st, user.account.id, id, Batch::op(Op::RemoveStop { id: sid })).await?;
    let name = trip.stop(sid).map(|s| s.name.clone()).unwrap_or_default();
    let a = After {
        head: true,
        notice: Some(format!("Removed {name}.")),
        undo: Some(format!("/trips/{id}/stops/{sid}/restore")),
        ..After::default()
    };
    answer(&st, &headers, user.account.id, id, a).await
}

pub async fn restore_stop(
    State(st): State<AppState>,
    user: WebUser,
    headers: HeaderMap,
    Path((id, sid)): Path<(Uuid, Uuid)>,
) -> Page {
    apply(&st, user.account.id, id, Batch::op(Op::RestoreStop { id: sid })).await?;
    answer(
        &st,
        &headers,
        user.account.id,
        id,
        After { head: true, notice: Some("Restored.".into()), anchor: format!("stop-{sid}"), ..After::default() },
    )
    .await
}

pub async fn stay_page(
    State(st): State<AppState>,
    user: WebUser,
    headers: HeaderMap,
    Path((id, sid)): Path<(Uuid, Uuid)>,
) -> Page {
    if !is_htmx(&headers) {
        return Ok(Redirect::to(&format!("/trips/{id}?stay={sid}")).into_response());
    }
    let l = load(&st, user.account.id, id).await?;
    let sheet = stay_sheet(&l, sid).ok_or(Error::NotFound)?;
    super::html(SheetPart { sheet: Some(Sheet::Stay(sheet)) })
}

#[derive(Deserialize)]
pub struct StayForm {
    #[serde(default)]
    name: String,
    #[serde(default)]
    status: String,
    #[serde(default)]
    provider: String,
    #[serde(default)]
    check_in: String,
    #[serde(default)]
    check_out: String,
    #[serde(default)]
    remove: Option<String>,
    v: Option<String>,
}

pub async fn save_stay(
    State(st): State<AppState>,
    user: WebUser,
    headers: HeaderMap,
    Path((id, sid)): Path<(Uuid, Uuid)>,
    Form(f): Form<StayForm>,
) -> Page {
    let owner = user.account.id;
    let current = trips::owned(&st.pool, owner, id).await?.ok_or(Error::NotFound)?;
    let booking_id = current.stop(sid).and_then(|s| s.stay.as_ref()).map_or_else(Uuid::new_v4, |s| s.booking.id);
    let stay = if f.remove.is_some() {
        None
    } else {
        Some(Stay {
            booking: Booking {
                id: booking_id,
                status: BookingStatus::parse(&f.status).unwrap_or(BookingStatus::Booked),
                provider: f.provider.clone(),
            },
            name: f.name.clone(),
            place: None,
            check_in: time_field(&f.check_in)?,
            check_out: time_field(&f.check_out)?,
        })
    };
    let mut batch = with_version(Batch::op(Op::SetStay { stop: sid, stay }), sid, &f.v);
    if f.remove.is_some() {
        let l = load(&st, owner, id).await?;
        batch.private =
            l.private.iter().filter(|p| p.owner_id == sid).map(|p| PrivateWrite::Clear { id: p.id }).collect();
    }
    apply(&st, owner, id, batch).await?;
    let notice = Some(if f.remove.is_some() { "Removed the stay." } else { "Saved." }.to_string());
    answer(
        &st,
        &headers,
        owner,
        id,
        After { sheet: Some(None), notice, anchor: format!("stop-{sid}"), ..After::default() },
    )
    .await
}

// ---------------------------------------------------------------- days

#[derive(Deserialize)]
pub struct DayForm {
    #[serde(default)]
    label: String,
    #[serde(default)]
    notes: String,
    v: Option<String>,
}

pub async fn save_day(
    State(st): State<AppState>,
    user: WebUser,
    headers: HeaderMap,
    Path((id, did)): Path<(Uuid, Uuid)>,
    Form(f): Form<DayForm>,
) -> Page {
    let op = Op::SetDay { id: did, label: Some(f.label.clone()), notes: Some(f.notes.clone()) };
    apply(&st, user.account.id, id, with_version(Batch::op(op), did, &f.v)).await?;
    // A day's value goes on its stop (the way home has none to hold it).
    let has_stop =
        trips::owned(&st.pool, user.account.id, id).await?.and_then(|t| t.day(did).and_then(|d| d.stop)).is_some();
    let offer = if has_stop { offer_in(format!("day:{did}"), &f.notes) } else { None };
    answer(&st, &headers, user.account.id, id, After { anchor: format!("day-{did}"), offer, ..After::default() }).await
}

#[derive(Deserialize)]
pub struct QuickForm {
    line: String,
}

/// One typed line becomes one plan (core's `quickadd`). Never looks
/// anything up: the line stays on this server.
pub async fn quick_add(
    State(st): State<AppState>,
    user: WebUser,
    headers: HeaderMap,
    Path((id, did)): Path<(Uuid, Uuid)>,
    Form(f): Form<QuickForm>,
) -> Page {
    let Some(d) = quickadd::parse(&f.line) else {
        return Err(Error::bad("Type a plan first, such as 10:00 Fushimi Inari."));
    };
    let iid = Uuid::new_v4();
    let op = Op::AddItem {
        id: iid,
        day: did,
        kind: d.kind,
        title: d.title,
        start: d.start,
        end: d.end,
        place: None,
        notes: String::new(),
        optional: d.optional,
        legs: d.legs,
    };
    let private = d
        .private
        .into_iter()
        .map(|(class, label, value)| PrivateWrite::Set {
            id: Uuid::new_v4(),
            owner: Owner::Item(iid),
            class,
            label: label.into(),
            value,
        })
        .collect();
    apply(&st, user.account.id, id, Batch { ops: vec![op], private, ..Batch::default() }).await?;
    answer(
        &st,
        &headers,
        user.account.id,
        id,
        After { focus_day: Some(did), anchor: format!("day-{did}"), ..After::default() },
    )
    .await
}

// ---------------------------------------------------------------- items

pub async fn item_page(
    State(st): State<AppState>,
    user: WebUser,
    headers: HeaderMap,
    Path((id, iid)): Path<(Uuid, Uuid)>,
) -> Page {
    if !is_htmx(&headers) {
        return Ok(Redirect::to(&format!("/trips/{id}?item={iid}")).into_response());
    }
    let l = load(&st, user.account.id, id).await?;
    let sheet = item_sheet(&l, iid).ok_or(Error::NotFound)?;
    super::html(SheetPart { sheet: Some(Sheet::Item(Box::new(sheet))) })
}

fn field<'a>(form: &'a HashMap<String, String>, k: &str) -> &'a str {
    form.get(k).map_or("", |s| s.as_str())
}

/// The legs in an item form: `leg0_mode`, `leg0_from_code`, ... A leg
/// left completely empty is dropped.
fn legs_from(form: &HashMap<String, String>) -> Result<Vec<Leg>, Error> {
    let mut legs = Vec::new();
    for n in 0..tabidachi_core::ops::MAX_LEGS {
        let f = |k: &str| field(form, &format!("leg{n}_{k}"));
        if !form.contains_key(&format!("leg{n}_mode")) {
            break;
        }
        let texts = ["carrier", "from_name", "from_code", "from_time", "to_name", "to_code", "to_time"];
        if texts.iter().all(|k| f(k).trim().is_empty()) {
            continue;
        }
        let offset: i8 = f("to_offset").trim().parse().unwrap_or(0);
        legs.push(Leg {
            mode: Mode::parse(f("mode")).unwrap_or(Mode::Other),
            carrier: f("carrier").to_string(),
            from: Endpoint {
                name: f("from_name").to_string(),
                code: f("from_code").to_string(),
                place: None,
                time: time_field(f("from_time"))?,
                day_offset: 0,
                tz: zone_field(f("from_tz")),
            },
            to: Endpoint {
                name: f("to_name").to_string(),
                code: f("to_code").to_string(),
                place: None,
                time: time_field(f("to_time"))?,
                day_offset: offset,
                tz: zone_field(f("to_tz")),
            },
        });
    }
    Ok(legs)
}

pub async fn save_item(
    State(st): State<AppState>,
    user: WebUser,
    headers: HeaderMap,
    Path((id, iid)): Path<(Uuid, Uuid)>,
    Form(form): Form<HashMap<String, String>>,
) -> Page {
    let owner = user.account.id;
    let current = trips::owned(&st.pool, owner, id).await?.ok_or(Error::NotFound)?;
    let item = current.item(iid).filter(|i| !i.deleted).ok_or(Error::NotFound)?;
    let kind = Kind::parse(field(&form, "kind")).unwrap_or(item.kind);
    let mut legs = legs_from(&form)?;
    let add_leg = form.contains_key("add_leg");
    if add_leg || (kind == Kind::Transit && legs.is_empty()) {
        // A blank leg to fill in; the sheet stays open for it.
        let mode = legs.last().map_or(Mode::Train, |l| l.mode);
        legs.push(Leg { mode, carrier: String::new(), from: Endpoint::default(), to: Endpoint::default() });
    }
    let status = field(&form, "status");
    let booking = BookingStatus::parse(status).map(|s| Booking {
        id: item.booking.as_ref().map_or_else(Uuid::new_v4, |b| b.id),
        status: s,
        provider: field(&form, "provider").to_string(),
    });
    let patch = ItemPatch {
        id: iid,
        kind: Some(kind),
        title: Some(field(&form, "title").to_string()),
        // A journey's sheet has no start of its own (its first leg's
        // departure sets it), so a missing field leaves it as it is.
        start: form.get("start").map(|v| time_field(v)).transpose()?,
        end: Some(time_field(field(&form, "end"))?),
        notes: Some(field(&form, "notes").to_string()),
        url: Some(field(&form, "url").to_string()),
        optional: Some(form.contains_key("optional")),
        booking: Some(booking),
        // Only transit plans keep legs; a blank one is dropped again on the next save.
        legs: Some(if kind == Kind::Transit { legs.clone() } else { vec![] }),
        ..ItemPatch::default()
    };
    let changed_kind = kind != item.kind;
    let mut batch = Batch::op(Op::SetItem(patch));
    if let Some(v) = form.get("v").cloned() {
        batch = with_version(batch, iid, &Some(v));
    }
    apply(&st, owner, id, batch).await?;
    // Keep the sheet open when it gained fields to fill in.
    let keep_open = add_leg || (changed_kind && kind == Kind::Transit);
    let sheet = if keep_open {
        let l = load(&st, owner, id).await?;
        let mut s = item_sheet(&l, iid);
        if let Some(s) = s.as_mut()
            && kind == Kind::Transit
            && s.legs.len() < legs.len()
        {
            // The blank leg is not stored (an empty leg is dropped); show it anyway.
            let n = s.legs.len();
            let mode = legs.last().map_or("train", |l| l.mode.as_str());
            s.legs.push(LegForm::blank(n, mode));
        }
        Some(s.map(|s| Sheet::Item(Box::new(s))))
    } else {
        Some(None)
    };
    let offer = if keep_open { None } else { offer_in(format!("item:{iid}"), field(&form, "notes")) };
    let notice = (!keep_open && offer.is_none()).then(|| "Saved.".to_string());
    answer(&st, &headers, owner, id, After { sheet, notice, offer, anchor: format!("item-{iid}"), ..After::default() })
        .await
}

#[derive(Deserialize)]
pub struct MoveItemForm {
    day: Uuid,
    #[serde(default)]
    after: String,
}

/// `after`: "end" (the Move menu), "" (first), or a plan's id (a drop).
pub async fn move_item(
    State(st): State<AppState>,
    user: WebUser,
    headers: HeaderMap,
    Path((id, iid)): Path<(Uuid, Uuid)>,
    Form(f): Form<MoveItemForm>,
) -> Page {
    let owner = user.account.id;
    let after = match f.after.trim() {
        "end" => {
            let trip = trips::owned(&st.pool, owner, id).await?.ok_or(Error::NotFound)?;
            trip.day_items(f.day).iter().rev().find(|i| i.id != iid).map(|i| i.id)
        }
        other => uuid_field(other)?,
    };
    apply(&st, owner, id, Batch::op(Op::MoveItem { id: iid, day: f.day, after })).await?;
    let a = After {
        sheet: Some(None),
        anchor: format!("day-{}", f.day),
        notice: Some("Moved.".into()),
        ..After::default()
    };
    answer(&st, &headers, owner, id, a).await
}

pub async fn remove_item(
    State(st): State<AppState>,
    user: WebUser,
    headers: HeaderMap,
    Path((id, iid)): Path<(Uuid, Uuid)>,
) -> Page {
    let trip = apply(&st, user.account.id, id, Batch::op(Op::RemoveItem { id: iid })).await?;
    let title = trip.item(iid).map(|i| i.title.clone()).unwrap_or_default();
    let a = After {
        sheet: Some(None),
        notice: Some(format!("Removed {title}.")),
        undo: Some(format!("/trips/{id}/items/{iid}/restore")),
        ..After::default()
    };
    answer(&st, &headers, user.account.id, id, a).await
}

pub async fn restore_item(
    State(st): State<AppState>,
    user: WebUser,
    headers: HeaderMap,
    Path((id, iid)): Path<(Uuid, Uuid)>,
) -> Page {
    apply(&st, user.account.id, id, Batch::op(Op::RestoreItem { id: iid })).await?;
    answer(
        &st,
        &headers,
        user.account.id,
        id,
        After { notice: Some("Restored.".into()), anchor: format!("item-{iid}"), ..After::default() },
    )
    .await
}

// ---------------------------------------------------------------- private values

#[derive(Deserialize)]
pub struct PrivateForm {
    /// `item:<id>` or `stop:<id>`.
    owner: String,
    class: String,
    value: String,
}

fn parse_owner(s: &str) -> Result<Owner, Error> {
    let bad = || Error::bad("That plan is no longer on the page; reload it.");
    let (kind, id) = s.split_once(':').ok_or_else(bad)?;
    let id: Uuid = id.parse().map_err(|_| bad())?;
    match kind {
        "item" => Ok(Owner::Item(id)),
        "stop" => Ok(Owner::Stop(id)),
        _ => Err(bad()),
    }
}

/// A place field's owner: `item:<id>`, `stop:<id>`, or `trip` (its home).
fn field_owner(s: &str) -> Result<Owner, Error> {
    if s == "trip" { Ok(Owner::Trip) } else { parse_owner(s) }
}

async fn sheet_for(st: &AppState, owner: Uuid, id: Uuid, who: Owner) -> Result<Option<Sheet>, Error> {
    let l = load(st, owner, id).await?;
    Ok(match who {
        Owner::Item(i) => item_sheet(&l, i).map(|s| Sheet::Item(Box::new(s))),
        Owner::Stop(s) => stay_sheet(&l, s).map(Sheet::Stay),
        Owner::Trip => None,
    })
}

fn sheet_url(id: Uuid, who: Owner) -> String {
    match who {
        Owner::Item(i) => format!("/trips/{id}?item={i}"),
        Owner::Stop(s) => format!("/trips/{id}?stay={s}"),
        Owner::Trip => format!("/trips/{id}"),
    }
}

pub async fn add_private(
    State(st): State<AppState>,
    user: WebUser,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
    Form(f): Form<PrivateForm>,
) -> Page {
    let owner = user.account.id;
    let who = parse_owner(&f.owner)?;
    let class = Class::parse(&f.class).ok_or_else(|| Error::bad("Choose what kind of value it is."))?;
    let w = PrivateWrite::Set {
        id: Uuid::new_v4(),
        owner: who,
        class,
        label: class.label().into(),
        value: f.value.clone(),
    };
    apply(&st, owner, id, Batch { private: vec![w], ..Batch::default() }).await?;
    if !is_htmx(&headers) {
        return Ok(Redirect::to(&sheet_url(id, who)).into_response());
    }
    sheet_and_itinerary(&st, owner, id, who).await
}

#[derive(Deserialize)]
pub struct NotesPrivateForm {
    notes: String,
    class: String,
    value: String,
}

/// "Move to private": the value leaves the plan's or day's notes and
/// becomes a private field of the plan (a day's goes on its stop).
pub async fn notes_to_private(
    State(st): State<AppState>,
    user: WebUser,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
    Form(f): Form<NotesPrivateForm>,
) -> Page {
    let owner = user.account.id;
    let class = Class::parse(&f.class).ok_or_else(|| Error::bad("Choose what kind of value it is."))?;
    let trip = trips::owned(&st.pool, owner, id).await?.ok_or(Error::NotFound)?;
    let (kind, nid) = f.notes.split_once(':').ok_or(Error::NotFound)?;
    let nid: Uuid = nid.parse().map_err(|_| Error::NotFound)?;
    let gone = || Error::bad("The notes changed; that value is no longer in them.");
    let (op, who, anchor) = match kind {
        "item" => {
            let i = trip.item(nid).filter(|i| !i.deleted).ok_or(Error::NotFound)?;
            if f.value.is_empty() || !i.notes.contains(&f.value) {
                return Err(gone());
            }
            let notes = tabidachi_core::build::tidy(&i.notes.replacen(&f.value, "", 1));
            (
                Op::SetItem(ItemPatch { id: nid, notes: Some(notes), ..ItemPatch::default() }),
                Owner::Item(nid),
                format!("item-{nid}"),
            )
        }
        "day" => {
            let d = trip.day(nid).ok_or(Error::NotFound)?;
            let stop = d.stop.ok_or_else(gone)?;
            if f.value.is_empty() || !d.notes.contains(&f.value) {
                return Err(gone());
            }
            let notes = tabidachi_core::build::tidy(&d.notes.replacen(&f.value, "", 1));
            (Op::SetDay { id: nid, label: None, notes: Some(notes) }, Owner::Stop(stop), format!("day-{nid}"))
        }
        _ => return Err(Error::NotFound),
    };
    let w = PrivateWrite::Set { id: Uuid::new_v4(), owner: who, class, label: class.label().into(), value: f.value };
    apply(&st, owner, id, Batch { ops: vec![op], private: vec![w], ..Batch::default() }).await?;
    let notice = Some(format!(
        "Moved to private: only you see it, and agents only if you let them see {}.",
        class.label().to_lowercase()
    ));
    answer(&st, &headers, owner, id, After { notice, anchor, ..After::default() }).await
}

/// The sheet (the request's target) with the itinerary out of band.
async fn sheet_and_itinerary(st: &AppState, owner: Uuid, id: Uuid, who: Owner) -> Page {
    let sheet = sheet_for(st, owner, id, who).await?;
    let mut out = render(SheetPart { sheet })?;
    let l = load(st, owner, id).await?;
    out.push_str(&render(ItineraryPart { t: view(&l, None), oob: true })?);
    Ok(Html(out).into_response())
}

pub async fn remove_private(
    State(st): State<AppState>,
    user: WebUser,
    headers: HeaderMap,
    Path((id, pid)): Path<(Uuid, Uuid)>,
) -> Page {
    let owner = user.account.id;
    let l = load(&st, owner, id).await?;
    let p = l.private.iter().find(|p| p.id == pid).ok_or(Error::NotFound)?;
    let who = if l.trip.item(p.owner_id).is_some() { Owner::Item(p.owner_id) } else { Owner::Stop(p.owner_id) };
    apply(&st, owner, id, Batch { private: vec![PrivateWrite::Clear { id: pid }], ..Batch::default() }).await?;
    if !is_htmx(&headers) {
        return Ok(Redirect::to(&sheet_url(id, who)).into_response());
    }
    sheet_and_itinerary(&st, owner, id, who).await
}

/// One value in the clear, only when asked, never cached.
pub async fn reveal(State(st): State<AppState>, user: WebUser, Path((id, pid)): Path<(Uuid, Uuid)>) -> Page {
    let (_, _, value) = trips::reveal(&st.pool, &st.secrets, user.account.id, id, pid).await?.ok_or(Error::NotFound)?;
    let body = format!("<code class=\"revealed\">{}</code>", escape(&value));
    Ok(([(CACHE_CONTROL, "no-store")], Html(body)).into_response())
}

// ---------------------------------------------------------------- places

#[derive(Template)]
#[template(path = "_place_results.html")]
struct PlaceResults {
    trip: Uuid,
    owner: String,
    q: String,
    hits: Vec<HitView>,
    target: &'static str,
    swap: &'static str,
}

struct HitView {
    name: String,
    area: String,
    country: String,
    lat: String,
    lon: String,
    osm_type: String,
    osm_id: i64,
    wikidata: String,
}

#[derive(Deserialize)]
pub struct SearchQuery {
    #[serde(default)]
    q: String,
    #[serde(rename = "for")]
    owner: String,
}

/// Results for a place field. Only on request (the Search button); the
/// stop's own place, when known, biases the results toward it.
pub async fn search_places(
    State(st): State<AppState>,
    user: WebUser,
    Path(id): Path<Uuid>,
    Query(q): Query<SearchQuery>,
) -> Page {
    let geo = st.geo.clone().ok_or_else(|| Error::bad("Place search is turned off on this server."))?;
    let who = if q.owner == "end" { Owner::Trip } else { field_owner(&q.owner)? };
    let l = load(&st, user.account.id, id).await?;
    let stop = match who {
        Owner::Stop(s) => l.trip.stop(s),
        Owner::Item(i) => {
            l.trip.item(i).and_then(|i| l.trip.day(i.day)).and_then(|d| d.stop).and_then(|s| l.trip.stop(s))
        }
        Owner::Trip => None,
    };
    let near = stop.and_then(|s| s.place).and_then(|p| l.places.get(&p)).map(|p| (p.lat, p.lon));
    let query = q.q.trim().chars().take(200).collect::<String>();
    let hits = geo.search(&query, near).await.map_err(|e| Error::bad(format!("Sorry: {e}.")))?;
    let (target, swap) =
        if matches!(who, Owner::Item(_)) { ("#sheet", "innerHTML") } else { ("#itinerary", "outerHTML") };
    let hits = hits
        .into_iter()
        .map(|h| HitView {
            name: h.name,
            area: h.area,
            country: h.country,
            lat: h.lat.to_string(),
            lon: h.lon.to_string(),
            osm_type: h.osm_type,
            osm_id: h.osm_id,
            wikidata: h.wikidata,
        })
        .collect();
    super::html(PlaceResults { trip: id, owner: q.owner, q: query, hits, target, swap })
}

#[derive(Deserialize)]
pub struct ChooseForm {
    owner: String,
    name: String,
    #[serde(default)]
    area: String,
    #[serde(default)]
    country: String,
    lat: f64,
    lon: f64,
    #[serde(default)]
    osm_type: String,
    #[serde(default)]
    osm_id: i64,
    #[serde(default)]
    wikidata: String,
}

/// Store a chosen place (once per OSM object and person) and attach it.
pub async fn choose_place(
    State(st): State<AppState>,
    user: WebUser,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
    Form(f): Form<ChooseForm>,
) -> Page {
    let owner = user.account.id;
    let end = f.owner == "end";
    let who = if end { Owner::Trip } else { field_owner(&f.owner)? };
    let name = f.name.trim();
    if name.is_empty()
        || name.chars().count() > 200
        || !(-90.0..=90.0).contains(&f.lat)
        || !(-180.0..=180.0).contains(&f.lon)
    {
        return Err(Error::bad("That place is not usable; search again."));
    }
    let clip = |s: &str, n: usize| s.trim().chars().take(n).collect::<String>();
    let pid = crate::desk::run::remember_place(
        &st.pool,
        owner,
        name,
        &clip(&f.area, 120),
        &clip(&f.country, 80),
        f.lat,
        f.lon,
        &clip(&f.osm_type, 16),
        f.osm_id,
        f.wikidata.trim(),
    )
    .await?;
    if end {
        return set_end(&st, &headers, owner, id, Some(pid)).await;
    }
    set_place(&st, &headers, owner, id, who, Some(pid)).await
}

/// Where the trip ends, when not where it starts (milestone 7).
async fn set_end(st: &AppState, headers: &HeaderMap, owner: Uuid, id: Uuid, place: Option<Uuid>) -> Page {
    let op = Op::SetTrip { title: None, start_date: None, brief: None, home: None, end_place: Some(place) };
    apply(st, owner, id, Batch::op(op)).await?;
    answer(st, headers, owner, id, After::default()).await
}

#[derive(Deserialize)]
pub struct ClearForm {
    owner: String,
}

pub async fn clear_place(
    State(st): State<AppState>,
    user: WebUser,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
    Form(f): Form<ClearForm>,
) -> Page {
    if f.owner == "end" {
        return set_end(&st, &headers, user.account.id, id, None).await;
    }
    let who = field_owner(&f.owner)?;
    set_place(&st, &headers, user.account.id, id, who, None).await
}

async fn set_place(st: &AppState, headers: &HeaderMap, owner: Uuid, id: Uuid, who: Owner, place: Option<Uuid>) -> Page {
    let op = match who {
        Owner::Item(i) => Op::SetItem(ItemPatch { id: i, place: Some(place), ..ItemPatch::default() }),
        Owner::Stop(s) => Op::SetStop { id: s, name: None, place: Some(place), nights: None, tz: None },
        // The trip's home (milestone 5), from the Route tab.
        Owner::Trip => Op::SetTrip { title: None, start_date: None, brief: None, home: Some(place), end_place: None },
    };
    apply(st, owner, id, Batch::op(op)).await?;
    match who {
        Owner::Item(_) if is_htmx(headers) => sheet_and_itinerary(st, owner, id, who).await,
        Owner::Item(_) => Ok(Redirect::to(&sheet_url(id, who)).into_response()),
        _ => {
            let anchor = if let Owner::Stop(s) = who { format!("stop-{s}") } else { String::new() };
            answer(st, headers, owner, id, After { anchor, ..After::default() }).await
        }
    }
}

#[derive(Deserialize)]
pub struct ZoneForm {
    tz: String,
}

/// Confirm a suggested zone for a stop.
pub async fn set_zone(
    State(st): State<AppState>,
    user: WebUser,
    headers: HeaderMap,
    Path((id, sid)): Path<(Uuid, Uuid)>,
    Form(f): Form<ZoneForm>,
) -> Page {
    let op = Op::SetStop { id: sid, name: None, place: None, nights: None, tz: Some(zone_field(&f.tz)) };
    apply(&st, user.account.id, id, Batch::op(op)).await?;
    answer(&st, &headers, user.account.id, id, After { anchor: format!("stop-{sid}"), ..After::default() }).await
}

// ---------------------------------------------------------------- photos

/// Look a photo up for a new stop, in the background (the queue): the page
/// never waits on a photo site, and a failure leaves the stop's horizon in
/// its color.
pub(crate) fn auto_cover(st: &AppState, owner: Uuid, trip: Uuid, stop: Uuid, name: &str) {
    let Some(photos) = &st.photos else { return };
    if name.trim().is_empty() {
        return;
    }
    photos.queue(crate::photos::Job {
        owner,
        trip,
        slot: crate::photos::Slot::Stop(stop),
        want: crate::photos::Want::Search(name.trim().to_string()),
        need: crate::covers::Need::Banner,
        then: crate::photos::Then::Fill,
    });
}

/// Candidates shown at once in the picker.
const PICKS: usize = 6;

/// A stop's banner or a plan: the picker's routes say which.
#[derive(Clone, Copy)]
struct Slot {
    item: bool,
    id: Uuid,
}

impl Slot {
    fn of(&self) -> trips::PhotoOf {
        if self.item { trips::PhotoOf::Item(self.id) } else { trips::PhotoOf::Stop(self.id) }
    }
    fn base(&self, trip: Uuid) -> String {
        if self.item {
            format!("/trips/{trip}/items/{}/photo", self.id)
        } else {
            format!("/trips/{trip}/stops/{}/cover", self.id)
        }
    }
    fn need(&self) -> crate::covers::Need {
        if self.item { crate::covers::Need::Plan } else { crate::covers::Need::Banner }
    }
    /// Its name, and what a first search looks for; None when it cannot
    /// have a photo (gone, or a journey or note).
    fn about(&self, l: &Loaded) -> Option<(String, String)> {
        if self.item {
            let i = l.trip.item(self.id).filter(|i| !i.deleted && matches!(i.kind, Kind::Activity | Kind::Meal))?;
            let place = i.place.and_then(|p| l.places.get(&p)).map(|p| p.name.clone());
            Some((i.title.clone(), place.unwrap_or_else(|| i.title.clone())))
        } else {
            let s = l.trip.stop(self.id).filter(|s| !s.deleted)?;
            let place = s.place.and_then(|p| l.places.get(&p)).map(|p| p.name.clone());
            Some((s.name.clone(), place.unwrap_or_else(|| s.name.clone())))
        }
    }
}

/// What a search offered, for the sheet.
#[derive(Default)]
struct Offered {
    query: Option<String>,
    page: usize,
    picks: Vec<PickView>,
    more: bool,
    searched: bool,
    busy: bool,
}

fn photo_sheet(st: &AppState, l: &Loaded, slot: Slot, o: Offered) -> Option<PhotoSheet> {
    let (name, first) = slot.about(l)?;
    Some(PhotoSheet {
        trip: l.trip.id,
        base: slot.base(l.trip.id),
        item: slot.item,
        id: slot.id,
        name,
        photo: l.covers.get(&slot.id).map(tripview::CoverView::from),
        query: o.query.unwrap_or(first),
        page: o.page,
        picks: o.picks,
        more: o.more,
        searched: o.searched,
        busy: o.busy,
        search: st.photos.is_some(),
    })
}

async fn photo_page<const ITEM: bool>(st: AppState, user: WebUser, headers: HeaderMap, id: Uuid, oid: Uuid) -> Page {
    if !is_htmx(&headers) {
        let k = if ITEM { "photo" } else { "cover" };
        return Ok(Redirect::to(&format!("/trips/{id}?{k}={oid}")).into_response());
    }
    let l = load(&st, user.account.id, id).await?;
    let sheet = photo_sheet(&st, &l, Slot { item: ITEM, id: oid }, Offered::default()).ok_or(Error::NotFound)?;
    super::html(SheetPart { sheet: Some(Sheet::Photo(sheet)) })
}

pub async fn cover_page(
    State(st): State<AppState>,
    user: WebUser,
    headers: HeaderMap,
    Path((id, oid)): Path<(Uuid, Uuid)>,
) -> Page {
    photo_page::<false>(st, user, headers, id, oid).await
}

pub async fn item_photo_page(
    State(st): State<AppState>,
    user: WebUser,
    headers: HeaderMap,
    Path((id, oid)): Path<(Uuid, Uuid)>,
) -> Page {
    photo_page::<true>(st, user, headers, id, oid).await
}

/// After a change or a search: the sheet (still open, for another try)
/// with the itinerary and head out of band; a redirect without script.
async fn after_photo(st: &AppState, headers: &HeaderMap, owner: Uuid, id: Uuid, slot: Slot, o: Offered) -> Page {
    if !is_htmx(headers) {
        let anchor = if slot.item { format!("item-{}", slot.id) } else { format!("stop-{}", slot.id) };
        return Ok(Redirect::to(&format!("/trips/{id}#{anchor}")).into_response());
    }
    let l = load(st, owner, id).await?;
    let sheet = photo_sheet(st, &l, slot, o).map(Sheet::Photo);
    let mut out = render(SheetPart { sheet })?;
    let mut t = view(&l, None);
    t.tab = tab_of(headers, &l.trip);
    out.push_str(&render(ItineraryPart { t, oob: true })?);
    out.push_str(&render(HeadPart { t: view(&l, None), oob: true })?);
    Ok(Html(out).into_response())
}

async fn replace_photo(st: &AppState, owner: Uuid, id: Uuid, slot: Slot, image: Option<Uuid>) -> Result<(), Error> {
    match trips::set_photo(&st.pool, owner, id, slot.of(), image, false).await {
        Ok(trips::Photoed::Set(Some(old))) => {
            crate::images::collect(&st.pool, &st.data_dir, old).await?;
            Ok(())
        }
        Ok(_) => Ok(()),
        Err(e) => {
            if let Some(img) = image {
                crate::images::collect(&st.pool, &st.data_dir, img).await?;
            }
            Err(e.into())
        }
    }
}

/// The slot, if it is this person's and can have a photo.
async fn slot_of(st: &AppState, owner: Uuid, id: Uuid, item: bool, oid: Uuid) -> Result<(Loaded, Slot), Error> {
    let l = load_plain(st, owner, id).await?;
    let slot = Slot { item, id: oid };
    slot.about(&l).ok_or(Error::NotFound)?;
    Ok((l, slot))
}

#[derive(Deserialize)]
pub struct FindPhoto {
    q: String,
    #[serde(default)]
    page: usize,
}

async fn find_photo<const ITEM: bool>(
    st: AppState,
    user: WebUser,
    headers: HeaderMap,
    id: Uuid,
    oid: Uuid,
    f: FindPhoto,
) -> Page {
    let owner = user.account.id;
    let photos = st
        .photos
        .clone()
        .ok_or_else(|| Error::bad("Looking up photos is turned off on this server; upload one instead."))?;
    let (_, slot) = slot_of(&st, owner, id, ITEM, oid).await?;
    let q: String = f.q.trim().chars().take(120).collect();
    if q.is_empty() {
        return Err(Error::bad("What should the photo show? A city, a sight, a landscape."));
    }
    let found = photos.covers.search(&q, slot.need()).await;
    let total = found.found.len();
    let from = (f.page * PICKS).min(total);
    let picks = found
        .found
        .into_iter()
        .skip(from)
        .take(PICKS)
        .map(|c| PickView { credit: credit_of(&c.credit), token: photos.previews.put(owner, c) })
        .collect();
    let o = Offered {
        query: Some(q),
        page: f.page,
        picks,
        more: from + PICKS < total,
        searched: true,
        busy: found.busy && total == 0,
    };
    after_photo(&st, &headers, owner, id, slot, o).await
}

pub async fn find_cover(
    State(st): State<AppState>,
    user: WebUser,
    headers: HeaderMap,
    Path((id, oid)): Path<(Uuid, Uuid)>,
    Form(f): Form<FindPhoto>,
) -> Page {
    find_photo::<false>(st, user, headers, id, oid, f).await
}

pub async fn find_item_photo(
    State(st): State<AppState>,
    user: WebUser,
    headers: HeaderMap,
    Path((id, oid)): Path<(Uuid, Uuid)>,
    Form(f): Form<FindPhoto>,
) -> Page {
    find_photo::<true>(st, user, headers, id, oid, f).await
}

/// A candidate's credit line, as covers show theirs.
fn credit_of(c: &crate::images::Credit) -> String {
    let cover = trips::Cover {
        image: Uuid::nil(),
        accent: String::new(),
        source: c.source.to_string(),
        source_url: c.source_url.clone(),
        author: c.author.clone(),
        license: c.license.clone(),
    };
    tripview::CoverView::from(&cover).credit
}

#[derive(Deserialize)]
pub struct PickPhoto {
    pick: String,
}

async fn pick_photo<const ITEM: bool>(
    st: AppState,
    user: WebUser,
    headers: HeaderMap,
    id: Uuid,
    oid: Uuid,
    f: PickPhoto,
) -> Page {
    let owner = user.account.id;
    let photos = st.photos.clone().ok_or(Error::NotFound)?;
    let (_, slot) = slot_of(&st, owner, id, ITEM, oid).await?;
    let p = photos.previews.get(owner, &f.pick).ok_or_else(|| Error::bad("That choice has expired; search again."))?;
    let bytes = photos.covers.download(&p.found).await.map_err(|e| {
        tracing::warn!(error = %e, "photo download failed");
        Error::bad("The photo could not be fetched; pick another one.")
    })?;
    let img = crate::images::store(&st.pool, &st.data_dir, owner, bytes, &p.found.credit).await.map_err(image_error)?;
    replace_photo(&st, owner, id, slot, Some(img)).await?;
    after_photo(&st, &headers, owner, id, slot, Offered::default()).await
}

pub async fn pick_cover(
    State(st): State<AppState>,
    user: WebUser,
    headers: HeaderMap,
    Path((id, oid)): Path<(Uuid, Uuid)>,
    Form(f): Form<PickPhoto>,
) -> Page {
    pick_photo::<false>(st, user, headers, id, oid, f).await
}

pub async fn pick_item_photo(
    State(st): State<AppState>,
    user: WebUser,
    headers: HeaderMap,
    Path((id, oid)): Path<(Uuid, Uuid)>,
    Form(f): Form<PickPhoto>,
) -> Page {
    pick_photo::<true>(st, user, headers, id, oid, f).await
}

/// A candidate's small copy: fetched from its image host once, decoded and
/// encoded again here (never the host's bytes as they came), kept with the
/// candidate.
pub async fn photo_preview(
    State(st): State<AppState>,
    user: WebUser,
    Path((_id, token)): Path<(Uuid, String)>,
) -> Page {
    let photos = st.photos.clone().ok_or(Error::NotFound)?;
    let p = photos.previews.get(user.account.id, &token).ok_or(Error::NotFound)?;
    let bytes = match p.thumb {
        Some(b) => b,
        None => {
            let raw = photos.covers.download_thumb(&p.found).await.map_err(|e| {
                tracing::info!(error = %e, "preview not fetched");
                Error::NotFound
            })?;
            let small = tokio::task::spawn_blocking(move || crate::images::thumbnail(&raw, 400))
                .await
                .map_err(|e| Error::Internal(e.into()))?
                .map_err(|_| Error::NotFound)?;
            let small = std::sync::Arc::new(small);
            photos.previews.set_thumb(&token, small.clone());
            small
        }
    };
    Ok(([(axum::http::header::CONTENT_TYPE, "image/jpeg"), (CACHE_CONTROL, "private, max-age=600")], bytes.to_vec())
        .into_response())
}

fn image_error(e: crate::images::ImageError) -> Error {
    use crate::images::ImageError as E;
    match e {
        E::Db(e) => Error::Db(e),
        E::Io(e) => Error::Internal(e.into()),
        other => Error::BadRequest(other.to_string()),
    }
}

/// Your own photo: re-encoded on the server, so its metadata (location,
/// camera) is gone before it is stored.
async fn upload_photo<const ITEM: bool>(
    st: AppState,
    user: WebUser,
    headers: HeaderMap,
    id: Uuid,
    oid: Uuid,
    mut form: axum::extract::Multipart,
) -> Page {
    let owner = user.account.id;
    let (_, slot) = slot_of(&st, owner, id, ITEM, oid).await?;
    let mut bytes = None;
    while let Some(field) =
        form.next_field().await.map_err(|_| Error::bad("The upload did not arrive whole; try again."))?
    {
        if field.name() == Some("photo") {
            let data = field.bytes().await.map_err(|_| Error::bad("That picture is too large (15 MB at most)."))?;
            bytes = Some(data.to_vec());
        }
    }
    let bytes = bytes.filter(|b| !b.is_empty()).ok_or_else(|| Error::bad("Choose a photo first."))?;
    let credit = crate::images::Credit { source: "upload", ..Default::default() };
    let img = crate::images::store(&st.pool, &st.data_dir, owner, bytes, &credit).await.map_err(image_error)?;
    replace_photo(&st, owner, id, slot, Some(img)).await?;
    after_photo(&st, &headers, owner, id, slot, Offered::default()).await
}

pub async fn upload_cover(
    State(st): State<AppState>,
    user: WebUser,
    headers: HeaderMap,
    Path((id, oid)): Path<(Uuid, Uuid)>,
    form: axum::extract::Multipart,
) -> Page {
    upload_photo::<false>(st, user, headers, id, oid, form).await
}

pub async fn upload_item_photo(
    State(st): State<AppState>,
    user: WebUser,
    headers: HeaderMap,
    Path((id, oid)): Path<(Uuid, Uuid)>,
    form: axum::extract::Multipart,
) -> Page {
    upload_photo::<true>(st, user, headers, id, oid, form).await
}

async fn remove_photo<const ITEM: bool>(st: AppState, user: WebUser, headers: HeaderMap, id: Uuid, oid: Uuid) -> Page {
    let owner = user.account.id;
    let (_, slot) = slot_of(&st, owner, id, ITEM, oid).await?;
    replace_photo(&st, owner, id, slot, None).await?;
    after_photo(&st, &headers, owner, id, slot, Offered::default()).await
}

pub async fn remove_cover(
    State(st): State<AppState>,
    user: WebUser,
    headers: HeaderMap,
    Path((id, oid)): Path<(Uuid, Uuid)>,
) -> Page {
    remove_photo::<false>(st, user, headers, id, oid).await
}

pub async fn remove_item_photo(
    State(st): State<AppState>,
    user: WebUser,
    headers: HeaderMap,
    Path((id, oid)): Path<(Uuid, Uuid)>,
) -> Page {
    remove_photo::<true>(st, user, headers, id, oid).await
}

/// A stored picture, to its owner only; immutable, so cached for good.
pub async fn image(State(st): State<AppState>, user: WebUser, Path((img, width)): Path<(Uuid, u32)>) -> Page {
    if !crate::images::WIDTHS.contains(&width) || trips::image_owner(&st.pool, img).await? != Some(user.account.id) {
        return Err(Error::NotFound);
    }
    let bytes = tokio::fs::read(crate::images::path(&st.data_dir, img, width)).await.map_err(|_| Error::NotFound)?;
    Ok((
        [(axum::http::header::CONTENT_TYPE, "image/jpeg"), (CACHE_CONTROL, "private, max-age=31536000, immutable")],
        bytes,
    )
        .into_response())
}

// ---------------------------------------------------------------- maps

/// A day's or a stop's map. Drawn on request from cached tiles; the page
/// links it with its key, so each version is fetched once.
/// The map a day or stop of the view shows, if any.
pub(super) fn map_spec(t: &TripView, what: &str, oid: Uuid) -> Option<crate::maps::Spec> {
    let found = match what {
        "day" => t
            .stops
            .iter()
            .flat_map(|s| s.days.iter())
            .chain(t.home.iter())
            .find(|d| d.id == oid)
            .and_then(|d| d.map.as_ref()),
        "stop" => t.stops.iter().find(|s| s.id == oid).and_then(|s| s.map.as_ref()),
        "route" if oid == t.id => t.route.map.as_ref(),
        "wishlist" if oid == t.id => t.wishlist.map.as_ref(),
        _ => None,
    };
    found.map(|m| m.spec.clone())
}

pub async fn map(State(st): State<AppState>, user: WebUser, Path((id, what, oid)): Path<(Uuid, String, Uuid)>) -> Page {
    let maps = st.maps.clone().ok_or(Error::NotFound)?;
    let l = load(&st, user.account.id, id).await?;
    let t = view(&l, None);
    let spec = map_spec(&t, &what, oid).ok_or(Error::NotFound)?;
    let jpeg = maps.render(spec).await.map_err(|e| {
        tracing::warn!(error = %e, "map not drawn");
        Error::NotFound
    })?;
    Ok((
        [(axum::http::header::CONTENT_TYPE, "image/jpeg"), (CACHE_CONTROL, "private, max-age=31536000, immutable")],
        jpeg,
    )
        .into_response())
}

// ---------------------------------------------------------------- sharing

async fn share_sheet(
    st: &AppState,
    owner: Uuid,
    trip: Uuid,
    created: Option<String>,
    tz: &jiff::tz::TimeZone,
) -> Result<ShareSheet, Error> {
    let when = |t: jiff::Timestamp| t.to_zoned_datetime(tz.clone()).strftime("%-d %b %Y, %H:%M").to_string();
    let now = jiff::Timestamp::now();
    let links = crate::shares::list(&st.pool, owner, trip)
        .await?
        .into_iter()
        .map(|l| {
            let shows = if l.classes.is_empty() {
                "No private details".to_string()
            } else {
                l.classes.iter().map(|c| c.label().to_lowercase()).collect::<Vec<_>>().join(", ")
            };
            let mut state = match l.last_used {
                Some(t) => format!("Last opened {}", when(t)),
                None => "Not opened yet".into(),
            };
            match l.expires_at {
                Some(t) if t <= now => state = format!("Expired {}", when(t)),
                Some(t) => state.push_str(&format!(" · until {}", when(t))),
                None => {}
            }
            LinkRow { id: l.id, name: l.name, shows, state }
        })
        .collect();
    Ok(ShareSheet { trip, links, created, classes: tripview::classes() })
}

/// The share sheet, or the page with it open without script.
pub async fn share_page(State(st): State<AppState>, user: WebUser, headers: HeaderMap, Path(id): Path<Uuid>) -> Page {
    if !is_htmx(&headers) {
        return Ok(Redirect::to(&format!("/trips/{id}?share=1")).into_response());
    }
    trips::owned(&st.pool, user.account.id, id).await?.ok_or(Error::NotFound)?;
    let sheet = share_sheet(&st, user.account.id, id, None, &user.account.tz).await?;
    html(SheetPart { sheet: Some(Sheet::Share(sheet)) })
}

/// The sheet after a change: a fragment for HTMX, the whole page otherwise
/// (a new link's URL must be shown, so no redirect).
async fn answer_share(st: &AppState, user: &WebUser, headers: &HeaderMap, id: Uuid, created: Option<String>) -> Page {
    let sheet = share_sheet(st, user.account.id, id, created, &user.account.tz).await?;
    if is_htmx(headers) {
        return html(SheetPart { sheet: Some(Sheet::Share(sheet)) });
    }
    let l = load(st, user.account.id, id).await?;
    let t = view(&l, None);
    let desk = super::desk::resting(st, user, &l.trip, t.tab, user.account.desk_open).await?;
    html(TripPage {
        nav: Some(Nav::new(&user.account, "trips")),
        t,
        oob: false,
        zones: clock::zone_names(),
        sheet: Some(Sheet::Share(sheet)),
        phrasebooks: super::extras::books(st, id).await?,
        desk: Some(desk),
        width: width_of(&user.account),
    })
}

/// New link: `name`, `expires` (days, empty for never), and a `class_<name>`
/// field per private class it may show.
pub async fn create_share(
    State(st): State<AppState>,
    user: WebUser,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
    Form(f): Form<HashMap<String, String>>,
) -> Page {
    let raw: Vec<String> = f.keys().filter_map(|k| k.strip_prefix("class_")).map(str::to_string).collect();
    let classes = crate::shares::parse_classes(&raw);
    let expires = match f.get("expires").map(|s| s.trim()).unwrap_or("") {
        "" => None,
        d => {
            let days: i64 = d
                .parse()
                .ok()
                .filter(|d| (1..=366).contains(d))
                .ok_or_else(|| Error::bad("Pick how long the link works."))?;
            Some(jiff::Timestamp::now() + jiff::SignedDuration::from_hours(24 * days))
        }
    };
    let name = f.get("name").map(String::as_str).unwrap_or("");
    let token = crate::shares::create(&st.pool, user.account.id, id, name, &classes, expires).await?;
    let url = format!("{}/s/{token}", st.public_base(&headers).trim_end_matches('/'));
    answer_share(&st, &user, &headers, id, Some(url)).await
}

pub async fn revoke_share(
    State(st): State<AppState>,
    user: WebUser,
    headers: HeaderMap,
    Path((id, sid)): Path<(Uuid, Uuid)>,
) -> Page {
    if !crate::shares::revoke(&st.pool, user.account.id, id, sid).await? {
        return Err(Error::NotFound);
    }
    answer_share(&st, &user, &headers, id, None).await
}
