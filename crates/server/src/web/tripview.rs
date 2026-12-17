//! What the trip page shows, built from core's `Trip`: stops with their
//! days, each day's rows (plans plus the derived check-in and check-out),
//! labels and dates. Templates only read these; no rules live there.

use std::collections::HashMap;

use jiff::civil::{Date, Time};
use tabidachi_core::private::Class;
use tabidachi_core::trip::{BookingStatus, Day, Item, Kind, Leg, Mode, Stop, Trip};
use uuid::Uuid;

use crate::maps;
use crate::trips::{Cover, Masked};

/// Stop colors until a cover gives one, picked by position so neighbors
/// differ. Each meets AA as `--accent-ink` on both themes' surfaces.
pub const ACCENTS: [&str; 7] = ["#c2462e", "#2f7fb8", "#3f8f6b", "#8a5cc2", "#c27a1f", "#1f9aa0", "#b8456f"];

pub fn accent_at(n: usize) -> &'static str {
    ACCENTS[n % ACCENTS.len()]
}

pub fn hhmm(t: Time) -> String {
    format!("{:02}:{:02}", t.hour(), t.minute())
}

fn opt_hhmm(t: Option<Time>) -> String {
    t.map(hhmm).unwrap_or_default()
}

pub fn long_date(d: Date) -> String {
    d.strftime("%A %-d %B").to_string()
}

pub fn short_date(d: Date) -> String {
    d.strftime("%-d %b").to_string()
}

/// "1 – 11 Apr 2027", "28 Mar – 4 Apr 2027", "28 Dec 2026 – 4 Jan 2027".
pub fn date_range(a: Date, b: Date) -> String {
    if a.year() != b.year() {
        format!("{} – {}", a.strftime("%-d %b %Y"), b.strftime("%-d %b %Y"))
    } else if a.month() != b.month() {
        format!("{} – {}", a.strftime("%-d %b"), b.strftime("%-d %b %Y"))
    } else if a == b {
        a.strftime("%-d %b %Y").to_string()
    } else {
        format!("{} – {}", a.day(), b.strftime("%-d %b %Y"))
    }
}

pub fn plural(n: impl Into<i64>, one: &str, many: &str) -> String {
    let n = n.into();
    format!("{n} {}", if n == 1 { one } else { many })
}

/// A stored place, as views need it.
#[derive(Debug, Clone)]
pub struct PlaceRow {
    pub name: String,
    pub area: String,
    pub lat: f64,
    pub lon: f64,
    pub tz: Option<String>,
}

impl PlaceRow {
    pub fn label(&self) -> String {
        if self.area.is_empty() { self.name.clone() } else { format!("{}, {}", self.name, self.area) }
    }
}

/// A place field (`_place.html`): what it is for and where its answer goes.
pub struct PlaceField {
    pub trip: Uuid,
    /// `item:<id>` or `stop:<id>`.
    pub owner: String,
    pub current: String,
    /// Where choosing a result swaps: the sheet (a plan) or the itinerary (a stop).
    pub target: &'static str,
    pub swap: &'static str,
}

/// A cover on a banner: the picture and its credit line.
pub struct CoverView {
    pub image: Uuid,
    pub credit: String,
    pub source_url: String,
    /// Where its sizes are served: `/images`, or a share link's.
    pub base: String,
}

impl CoverView {
    pub fn from(c: &Cover) -> Self {
        Self::at(c, "/images")
    }

    pub fn at(c: &Cover, base: &str) -> Self {
        let mut parts = vec![];
        if !c.author.is_empty() {
            parts.push(c.author.clone());
        }
        if !c.license.is_empty() && c.source != "pexels" {
            parts.push(c.license.clone());
        }
        match c.source.as_str() {
            "wikimedia" => parts.push("Wikimedia Commons".into()),
            "pexels" => parts.push("Pexels".into()),
            _ => {}
        }
        let credit = if parts.is_empty() { String::new() } else { format!("Photo: {}", parts.join(" · ")) };
        CoverView { image: c.image, credit, source_url: c.source_url.clone(), base: base.to_string() }
    }
}

pub struct Chip {
    pub icon: &'static str,
    pub text: String,
    /// Dashed outline and a lock: a private value's label (never its value).
    pub private: bool,
}

pub struct Row {
    /// None for derived rows (check-in, check-out): they are not plans.
    pub item: Option<Uuid>,
    /// `data-kind` on the row: activity, meal, transit, note, stay.
    pub kind: &'static str,
    pub icon: &'static str,
    pub time: String,
    pub end: String,
    pub title: String,
    pub meta: String,
    pub notes: String,
    pub chips: Vec<Chip>,
    pub optional: bool,
    /// Its marker's number on the day's map.
    pub pin: Option<u16>,
    /// Where it is, for the map.
    pub at: Option<(f64, f64)>,
    /// The plan's photo (Photos plan).
    pub photo: Option<CoverView>,
}

/// A static map on the page: its picture's address carries `key`, so the
/// browser may keep it for good.
pub struct MapView {
    pub key: String,
    pub spec: maps::Spec,
}

pub struct DayView {
    pub id: Uuid,
    pub number: u16,
    /// "Thursday 3 April", or empty while the dates are open.
    pub date: String,
    pub label: String,
    pub notes: String,
    pub version: i64,
    pub rows: Vec<Row>,
    /// The quick-add line takes focus after a plan was added here.
    pub focus: bool,
    /// The way home (no stop).
    pub home: bool,
    pub map: Option<MapView>,
    /// Changes an agent proposed for this day (milestone 4); editor only.
    pub ghosts: Vec<super::desk::Ghost>,
    /// Maybe ideas close by, on a day with room (milestone 7 additions).
    pub maybe_nearby: Vec<super::desk::Nearby>,
}

impl DayView {
    pub fn heading(&self) -> String {
        match (self.date.is_empty(), self.label.is_empty()) {
            (false, _) => self.date.clone(),
            (true, false) => self.label.clone(),
            (true, true) if self.home => "The way home".into(),
            (true, true) => format!("Day {}", self.number),
        }
    }

    /// The label as a subtitle, when the heading is the date.
    pub fn subtitle(&self) -> &str {
        if self.date.is_empty() { "" } else { &self.label }
    }
}

pub struct StayView {
    pub name: String,
    pub status: &'static str,
    pub status_value: &'static str,
    pub provider: String,
    pub check_in: String,
    pub check_out: String,
    pub private: Vec<Masked>,
}

pub struct StopView {
    pub id: Uuid,
    pub number: usize,
    pub name: String,
    pub nights: u16,
    pub nights_label: String,
    pub dates: String,
    pub tz: String,
    /// The place's zone, offered while the stop has none.
    pub tz_suggestion: Option<String>,
    pub place: String,
    pub place_field: PlaceField,
    pub accent: String,
    pub map: Option<MapView>,
    pub cover: Option<CoverView>,
    pub version: i64,
    pub stay: Option<StayView>,
    pub days: Vec<DayView>,
    /// For "Move earlier": the stop to go after (None: to the front).
    pub earlier_after: Option<Option<Uuid>>,
    /// For "Move later": the next stop's id.
    pub later_after: Option<Uuid>,
    /// The stop's ideas board (milestone 4); editor only.
    pub ideas: Vec<super::desk::IdeaCard>,
}

pub struct TripView {
    pub id: Uuid,
    pub title: String,
    pub version: i64,
    pub dates: String,
    pub start_value: String,
    pub summary: String,
    pub accent: String,
    /// The first stop's cover.
    pub cover: Option<CoverView>,
    pub stops: Vec<StopView>,
    pub home: Option<DayView>,
    /// Every day in order, for the Move menu: (id, label).
    pub day_choices: Vec<(Uuid, String)>,
    /// False on read-only surfaces: no forms, no sheets.
    pub editable: bool,
    pub maps_base: String,
    /// Change proposals waiting for a decision (milestone 4); editor only.
    pub proposals: Vec<super::desk::ProposalBar>,
    /// Unselected options of the kept v1 file, offered once as ideas.
    pub v1_options: usize,
    /// "wishlist", "route" or "days": the tab shown (milestones 5, 7).
    pub tab: &'static str,
    pub route: super::route::RouteView,
    /// Where the trip starts and ends, its dates and fixed days (milestone 7).
    pub bounds: super::wishlist::BoundsView,
    /// The ideas for the whole trip; filled by the desk.
    pub wishlist: super::wishlist::WishlistView,
}

impl TripView {
    pub fn has_stops(&self) -> bool {
        !self.stops.is_empty()
    }

    pub fn on_route(&self) -> bool {
        self.tab == "route"
    }

    pub fn on_wishlist(&self) -> bool {
        self.tab == "wishlist"
    }

    pub fn on_days(&self) -> bool {
        self.tab == "days"
    }

    /// Open proposals that change the route.
    pub fn route_proposals(&self) -> usize {
        self.proposals.iter().filter(|p| p.route > 0).count()
    }

    /// The plan a row opens in the sheet, in the editor only.
    pub fn link(&self, r: &Row) -> Option<Uuid> {
        if self.editable { r.item } else { None }
    }
}

pub fn kind_icon(kind: Kind, legs: &[Leg]) -> &'static str {
    match kind {
        Kind::Activity => "pin",
        Kind::Meal => "food",
        Kind::Note => "note",
        Kind::Transit => mode_icon(legs.first().map_or(Mode::Other, |l| l.mode)),
    }
}

pub fn mode_icon(m: Mode) -> &'static str {
    match m {
        Mode::Flight => "plane",
        Mode::Train => "train",
        Mode::Bus => "bus",
        Mode::Ferry => "ferry",
        Mode::Car => "car",
        Mode::Walk => "walk",
        Mode::Other => "route",
    }
}

fn status_label(s: BookingStatus) -> &'static str {
    s.label()
}

/// "AMS 11:55 → KIX 08:35 +1 · KL" for each leg.
pub fn legs_line(legs: &[Leg]) -> String {
    legs.iter()
        .map(|l| {
            let end = |name: &str, code: &str, t: Option<Time>, off: i8| {
                let place = if code.is_empty() { name.to_string() } else { code.to_string() };
                let mut s = place;
                if let Some(t) = t {
                    s = format!("{s} {}", hhmm(t)).trim().to_string();
                }
                if off > 0 {
                    s.push_str(&format!(" +{off}"));
                }
                s
            };
            let mut s = format!(
                "{} → {}",
                end(&l.from.name, &l.from.code, l.from.time, l.from.day_offset),
                end(&l.to.name, &l.to.code, l.to.time, l.to.day_offset)
            );
            if !l.carrier.is_empty() {
                s.push_str(" · ");
                s.push_str(&l.carrier);
            }
            s
        })
        .collect::<Vec<_>>()
        .join(", then ")
}

fn first_line(s: &str, max: usize) -> String {
    let line = s.lines().next().unwrap_or("").trim();
    if line.chars().count() > max {
        let cut: String = line.chars().take(max).collect();
        format!("{}…", cut.trim_end())
    } else {
        line.to_string()
    }
}

fn item_row(i: &Item, private: &[&Masked], places: &HashMap<Uuid, PlaceRow>, values_in_chips: bool) -> Row {
    let mut chips = Vec::new();
    if let Some(b) = &i.booking {
        let icon = if b.status == BookingStatus::Booked { "check" } else { "calendar" };
        let text = if b.provider.is_empty() {
            status_label(b.status).to_lowercase()
        } else {
            format!("{} · {}", status_label(b.status).to_lowercase(), b.provider)
        };
        chips.push(Chip { icon, text, private: false });
    }
    for p in private {
        let text =
            if values_in_chips { format!("{} {}", p.label.to_lowercase(), p.masked) } else { p.label.to_lowercase() };
        chips.push(Chip { icon: "lock", text, private: true });
    }
    let mut meta = Vec::new();
    if i.kind == Kind::Transit && !i.legs.is_empty() {
        meta.push(legs_line(&i.legs));
    }
    // A place named after its plan says nothing new.
    if let Some(p) = i.place.and_then(|p| places.get(&p))
        && p.label() != i.title
    {
        meta.push(p.label());
    }
    if let Some(d) = i.duration_min {
        meta.push(if d >= 60 { format!("{}h{:02}", d / 60, d % 60) } else { format!("{d} min") });
    }
    Row {
        item: Some(i.id),
        kind: i.kind.as_str(),
        icon: kind_icon(i.kind, &i.legs),
        time: opt_hhmm(i.start),
        end: if i.kind == Kind::Transit { String::new() } else { opt_hhmm(i.end) },
        title: i.title.clone(),
        meta: meta.join(" · "),
        notes: first_line(&i.notes, 160),
        chips,
        optional: i.optional,
        pin: None,
        at: i.place.and_then(|p| places.get(&p)).map(|p| (p.lat, p.lon)),
        photo: None,
    }
}

fn derived(title: String, time: Option<Time>, meta: String) -> Row {
    Row {
        item: None,
        kind: "stay",
        icon: "bed",
        time: opt_hhmm(time),
        end: String::new(),
        title,
        meta,
        notes: String::new(),
        chips: vec![],
        optional: false,
        pin: None,
        at: None,
        photo: None,
    }
}

/// Put a derived row among the plans by its time: right after the last
/// plan timed at or before it (untimed plans stay with the plan before
/// them), else first. Untimed check-outs go first, untimed check-ins last.
fn insert_by_time(rows: &mut Vec<(Option<Time>, Row)>, at: Option<Time>, row: Row, untimed_first: bool) {
    let pos = match at {
        Some(t) => rows.iter().rposition(|(s, _)| s.is_some_and(|s| s <= t)).map_or(0, |p| p + 1),
        None if untimed_first => 0,
        None => rows.len(),
    };
    rows.insert(pos, (at, row));
}

/// Where the itinerary is shown: the owner's editor, or read-only (the
/// import preview, a share link).
#[derive(Debug, Clone)]
pub struct Surface {
    pub editable: bool,
    /// Prefix of the map URLs: `/trips/{id}`, `/s/{token}`; empty for none.
    pub maps: String,
    /// Prefix of the cover URLs.
    pub images: String,
    /// Read-only views show values in the chips (masked, or in the clear
    /// for a share link's classes); the editor reveals them in the sheet.
    pub values_in_chips: bool,
}

impl Surface {
    pub fn editor(trip: Uuid) -> Self {
        Surface { editable: true, maps: format!("/trips/{trip}"), images: "/images".into(), values_in_chips: false }
    }

    pub fn preview() -> Self {
        Surface { editable: false, maps: String::new(), images: "/images".into(), values_in_chips: true }
    }

    /// The owner's Preview: read-only, the owner's own maps and covers.
    pub fn owner_preview(trip: Uuid) -> Self {
        Surface { editable: false, maps: format!("/trips/{trip}"), images: "/images".into(), values_in_chips: true }
    }

    pub fn share(token: &str) -> Self {
        Surface {
            editable: false,
            maps: format!("/s/{token}"),
            images: format!("/s/{token}/images"),
            values_in_chips: true,
        }
    }
}

pub struct Inputs<'a> {
    pub trip: &'a Trip,
    pub versions: &'a HashMap<Uuid, i64>,
    pub private: &'a [Masked],
    pub places: &'a HashMap<Uuid, PlaceRow>,
    pub covers: &'a HashMap<Uuid, Cover>,
    pub focus_day: Option<Uuid>,
    /// Whether this server draws maps.
    pub maps: bool,
    pub surface: Surface,
}

pub(super) fn rgb(accent: &str) -> [u8; 3] {
    tabidachi_core::color::parse_hex(accent).unwrap_or([0x5a, 0x63, 0xb8])
}

fn map_view(spec: maps::Spec) -> Option<MapView> {
    (!spec.pins.is_empty()).then(|| MapView { key: spec.key(), spec })
}

fn day_view(x: &Inputs, d: &Day, check_in: Option<&Stop>, check_out: Option<&Stop>, accent: &str) -> DayView {
    let t = x.trip;
    let mut rows: Vec<(Option<Time>, Row)> = t
        .day_items(d.id)
        .into_iter()
        .map(|i| {
            let mine: Vec<&Masked> = x.private.iter().filter(|p| p.owner_id == i.id).collect();
            let mut r = item_row(i, &mine, x.places, x.surface.values_in_chips);
            r.photo = x.covers.get(&i.id).map(|c| CoverView::at(c, &x.surface.images));
            (i.start, r)
        })
        .collect();
    if let Some(s) = check_out
        && let Some(st) = &s.stay
    {
        insert_by_time(
            &mut rows,
            st.check_out,
            derived(format!("Check out of {}", st.name), st.check_out, s.name.clone()),
            true,
        );
    }
    if let Some(s) = check_in
        && let Some(st) = &s.stay
    {
        let meta = match st.booking.status {
            BookingStatus::Booked => format!(
                "Booked{}",
                if st.booking.provider.is_empty() { String::new() } else { format!(" · {}", st.booking.provider) }
            ),
            other => other.label().to_string(),
        };
        insert_by_time(&mut rows, st.check_in, derived(format!("Check in at {}", st.name), st.check_in, meta), false);
    }
    let mut rows: Vec<Row> = rows.into_iter().map(|r| r.1).collect();
    let mut pins = Vec::new();
    for r in rows.iter_mut().filter(|r| r.at.is_some()) {
        let (lat, lon) = r.at.unwrap_or_default();
        let n = pins.len() as u16 + 1;
        r.pin = Some(n);
        pins.push(maps::Pin { lat, lon, mark: maps::Mark::Number(n) });
    }
    let map = if x.maps && !x.surface.maps.is_empty() {
        map_view(maps::Spec { width: maps::DAY.0, height: maps::DAY.1, pins, accent: rgb(accent), path: true })
    } else {
        None
    };
    DayView {
        id: d.id,
        number: d.index + 1,
        date: t.date_of(d).map(long_date).unwrap_or_default(),
        label: d.label.clone(),
        notes: d.notes.clone(),
        version: x.versions.get(&d.id).copied().unwrap_or(0),
        rows,
        focus: x.focus_day == Some(d.id),
        home: d.stop.is_none(),
        map,
        ghosts: Vec::new(),
        maybe_nearby: Vec::new(),
    }
}

pub fn build(x: &Inputs) -> TripView {
    let t = x.trip;
    let route = t.route();
    let days = t.ordered_days();
    let mut stops = Vec::with_capacity(route.len());
    let mut prev: Option<&Stop> = None;
    for (n, s) in route.iter().enumerate() {
        let mine: Vec<&Day> = days.iter().copied().filter(|d| d.stop == Some(s.id)).collect();
        let dates = match (mine.first(), mine.last()) {
            (Some(a), Some(b)) => match (t.date_of(a), t.date_of(b)) {
                (Some(a), Some(b)) => date_range(a, b.tomorrow().unwrap_or(b)),
                _ => format!("Days {}–{}", a.index + 1, b.index + 2),
            },
            _ => "Passing through".into(),
        };
        let accent = x.covers.get(&s.id).map_or_else(|| accent_at(n).to_string(), |c| c.accent.clone());
        let views: Vec<DayView> = mine
            .iter()
            .enumerate()
            .map(|(k, d)| day_view(x, d, (k == 0).then_some(*s), if k == 0 { prev } else { None }, &accent))
            .collect();
        let place = s.place.and_then(|p| x.places.get(&p));
        let map = if x.maps && !x.surface.maps.is_empty() {
            let mut pins: Vec<maps::Pin> = views
                .iter()
                .flat_map(|v| v.rows.iter())
                .filter_map(|r| r.at)
                .map(|(lat, lon)| maps::Pin { lat, lon, mark: maps::Mark::Dot })
                .collect();
            if let Some(p) = s.stay.as_ref().and_then(|st| st.place).and_then(|p| x.places.get(&p)) {
                pins.push(maps::Pin { lat: p.lat, lon: p.lon, mark: maps::Mark::Stay });
            }
            if let Some(p) = place {
                pins.push(maps::Pin { lat: p.lat, lon: p.lon, mark: maps::Mark::Center });
            }
            map_view(maps::Spec { width: maps::STOP.0, height: maps::STOP.1, pins, accent: rgb(&accent), path: false })
        } else {
            None
        };
        let stay = s.stay.as_ref().map(|st| StayView {
            name: st.name.clone(),
            status: st.booking.status.label(),
            status_value: st.booking.status.as_str(),
            provider: st.booking.provider.clone(),
            check_in: opt_hhmm(st.check_in),
            check_out: opt_hhmm(st.check_out),
            private: x.private.iter().filter(|p| p.owner_id == s.id).cloned().collect(),
        });
        stops.push(StopView {
            id: s.id,
            number: n + 1,
            name: s.name.clone(),
            nights: s.nights,
            nights_label: plural(s.nights, "night", "nights"),
            dates,
            tz: s.tz.clone().unwrap_or_default(),
            tz_suggestion: if s.tz.is_none() { place.and_then(|p| p.tz.clone()) } else { None },
            place: place.map(|p| p.label()).unwrap_or_default(),
            place_field: PlaceField {
                trip: t.id,
                owner: format!("stop:{}", s.id),
                current: place.map(|p| p.label()).unwrap_or_default(),
                target: "#itinerary",
                swap: "outerHTML",
            },
            accent,
            map,
            cover: x.covers.get(&s.id).map(|c| CoverView::at(c, &x.surface.images)),
            version: x.versions.get(&s.id).copied().unwrap_or(0),
            stay,
            days: views,
            earlier_after: (n > 0).then(|| if n >= 2 { Some(route[n - 2].id) } else { None }),
            later_after: route.get(n + 1).map(|r| r.id),
            ideas: Vec::new(),
        });
        // A stop with no nights hands its check-out to nobody.
        if s.nights > 0 {
            prev = Some(s);
        }
    }
    let last_accent = stops.last().map_or_else(|| accent_at(0).to_string(), |s| s.accent.clone());
    let home = days.iter().find(|d| d.stop.is_none()).map(|d| day_view(x, d, None, prev, &last_accent));
    let nights = t.nights();
    let dates = match (t.start_date, days.last()) {
        (Some(a), Some(last)) => date_range(a, t.date_of(last).unwrap_or(a)),
        (Some(a), None) => a.strftime("From %-d %b %Y").to_string(),
        (None, _) if nights > 0 => format!("{}, dates open", plural(nights, "night", "nights")),
        (None, _) => "Dates open".into(),
    };
    let summary = match route.len() {
        0 => "No stops yet".to_string(),
        1 => format!("{} · {}", route[0].name, plural(nights, "night", "nights")),
        n => format!("{} stops · {}", n, plural(nights, "night", "nights")),
    };
    let mut day_choices = Vec::new();
    for d in &days {
        let stop = d.stop.and_then(|s| t.stop(s)).map_or("the way home".to_string(), |s| s.name.clone());
        let when = t.date_of(d).map(short_date).unwrap_or_else(|| format!("Day {}", d.index + 1));
        let label = if t.start_date.is_some() {
            format!("Day {} · {when} · {stop}", d.index + 1)
        } else {
            format!("{when} · {stop}")
        };
        day_choices.push((d.id, label));
    }
    let route_view = super::route::build(
        x,
        &stops,
        rgb(&stops.first().map_or_else(|| accent_at(0).to_string(), |s| s.accent.clone())),
    );
    TripView {
        tab: if route.is_empty() { "wishlist" } else { "days" },
        route: route_view,
        bounds: super::wishlist::bounds(x),
        wishlist: Default::default(),
        id: t.id,
        title: t.title.clone(),
        version: x.versions.get(&t.id).copied().unwrap_or(0),
        dates,
        start_value: t.start_date.map(|d| d.to_string()).unwrap_or_default(),
        summary,
        accent: stops.first().map_or_else(|| accent_at(0).to_string(), |s| s.accent.clone()),
        cover: route.first().and_then(|s| x.covers.get(&s.id)).map(|c| CoverView::at(c, &x.surface.images)),
        editable: x.surface.editable,
        maps_base: x.surface.maps.clone(),
        stops,
        home,
        day_choices,
        proposals: Vec::new(),
        v1_options: 0,
    }
}

/// A private value's choices for the add form.
pub fn classes() -> Vec<(&'static str, &'static str)> {
    Class::ALL.iter().map(|c| (c.as_str(), c.label())).collect()
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;

    use super::*;

    #[test]
    fn ranges_read_naturally() {
        assert_eq!(date_range(date(2027, 4, 1), date(2027, 4, 11)), "1 – 11 Apr 2027");
        assert_eq!(date_range(date(2027, 3, 28), date(2027, 4, 4)), "28 Mar – 4 Apr 2027");
        assert_eq!(date_range(date(2026, 12, 28), date(2027, 1, 4)), "28 Dec 2026 – 4 Jan 2027");
        assert_eq!(long_date(date(2027, 4, 1)), "Thursday 1 April");
    }

    #[test]
    fn legs_read_as_a_line() {
        let l = Leg {
            mode: Mode::Flight,
            carrier: "KL".into(),
            from: tabidachi_core::trip::Endpoint {
                code: "AMS".into(),
                time: Time::new(11, 55, 0, 0).ok(),
                ..Default::default()
            },
            to: tabidachi_core::trip::Endpoint {
                code: "KIX".into(),
                time: Time::new(8, 35, 0, 0).ok(),
                day_offset: 1,
                ..Default::default()
            },
        };
        assert_eq!(legs_line(&[l]), "AMS 11:55 → KIX 08:35 +1 · KL");
    }
}
