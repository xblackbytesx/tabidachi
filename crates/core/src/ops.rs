//! Every change to a trip, by hand now and by an agent later, is an `Op`.
//! `apply` validates one against the trip and changes the trip in memory;
//! the server then writes `diff(before, after)` in one transaction. Core
//! has no clock and no randomness: new ids come from the caller's `Env`,
//! and zone names are checked by the caller's zone database.

use jiff::civil::{Date, Time};
use serde::{Deserialize, Deserializer, Serialize};

use crate::trip::{Booking, Day, Id, Item, Kind, Leg, Stay, Stop, Trip};

pub const MAX_TITLE: usize = 200;
pub const MAX_NOTES: usize = 4000;
pub const MAX_URL: usize = 2000;
pub const MAX_NIGHTS: u16 = 365;
pub const MAX_DAYS: usize = 400;
pub const MAX_STOPS: usize = 60;
pub const MAX_ITEMS_PER_DAY: usize = 100;
pub const MAX_LEGS: usize = 8;
/// Room between neighbors' sort keys, so most inserts need no renumbering.
pub const SORT_GAP: i64 = 1024;

/// Present-and-null means "clear"; absent means "leave as is".
fn some<'de, T: Deserialize<'de>, D: Deserializer<'de>>(d: D) -> Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}

/// Where a moved or added stop goes: after this stop, or first when None.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Op {
    SetTrip {
        #[serde(default)]
        title: Option<String>,
        #[serde(default, deserialize_with = "some", skip_serializing_if = "Option::is_none")]
        start_date: Option<Option<Date>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        brief: Option<crate::brief::Brief>,
        #[serde(default, deserialize_with = "some", skip_serializing_if = "Option::is_none")]
        home: Option<Option<Id>>,
        #[serde(default, deserialize_with = "some", skip_serializing_if = "Option::is_none")]
        end_place: Option<Option<Id>>,
    },
    AddStop {
        id: Id,
        name: String,
        #[serde(default)]
        place: Option<Id>,
        nights: u16,
        #[serde(default)]
        tz: Option<String>,
        /// After this stop; None puts it last.
        #[serde(default)]
        after: Option<Id>,
    },
    SetStop {
        id: Id,
        #[serde(default)]
        name: Option<String>,
        #[serde(default, deserialize_with = "some", skip_serializing_if = "Option::is_none")]
        place: Option<Option<Id>>,
        #[serde(default)]
        nights: Option<u16>,
        #[serde(default, deserialize_with = "some", skip_serializing_if = "Option::is_none")]
        tz: Option<Option<String>>,
    },
    /// Move a stop after another one; None moves it to the front.
    MoveStop {
        id: Id,
        #[serde(default)]
        after: Option<Id>,
    },
    RemoveStop {
        id: Id,
    },
    RestoreStop {
        id: Id,
    },
    SetStay {
        stop: Id,
        #[serde(default)]
        stay: Option<Stay>,
    },
    SetDay {
        id: Id,
        #[serde(default)]
        label: Option<String>,
        #[serde(default)]
        notes: Option<String>,
    },
    AddItem {
        id: Id,
        day: Id,
        kind: Kind,
        title: String,
        #[serde(default)]
        start: Option<Time>,
        #[serde(default)]
        end: Option<Time>,
        #[serde(default)]
        place: Option<Id>,
        #[serde(default)]
        notes: String,
        #[serde(default)]
        optional: bool,
        #[serde(default)]
        legs: Vec<Leg>,
    },
    SetItem(ItemPatch),
    /// Move an item to a day. An untimed item goes after `after` (None:
    /// first); a timed item always takes its place by time.
    MoveItem {
        id: Id,
        day: Id,
        #[serde(default)]
        after: Option<Id>,
    },
    RemoveItem {
        id: Id,
    },
    RestoreItem {
        id: Id,
    },
}

/// The fields of a plan to change; absent fields stay as they are.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ItemPatch {
    pub id: Id,
    #[serde(default)]
    pub kind: Option<Kind>,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default, deserialize_with = "some", skip_serializing_if = "Option::is_none")]
    pub start: Option<Option<Time>>,
    #[serde(default, deserialize_with = "some", skip_serializing_if = "Option::is_none")]
    pub end: Option<Option<Time>>,
    #[serde(default, deserialize_with = "some", skip_serializing_if = "Option::is_none")]
    pub duration_min: Option<Option<u16>>,
    #[serde(default, deserialize_with = "some", skip_serializing_if = "Option::is_none")]
    pub place: Option<Option<Id>>,
    #[serde(default)]
    pub notes: Option<String>,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub optional: Option<bool>,
    #[serde(default, deserialize_with = "some", skip_serializing_if = "Option::is_none")]
    pub booking: Option<Option<Booking>>,
    #[serde(default)]
    pub legs: Option<Vec<Leg>>,
}

/// Why an operation was refused, in words for the person who asked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refused(pub String);

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Refused {}

fn no(msg: impl Into<String>) -> Refused {
    Refused(msg.into())
}

/// What `apply` needs from outside core.
pub struct Env<'a> {
    pub new_id: &'a mut dyn FnMut() -> Id,
    pub zone_ok: &'a dyn Fn(&str) -> bool,
}

fn text(field: &str, s: &str, max: usize, required: bool) -> Result<String, Refused> {
    let t = s.trim();
    if required && t.is_empty() {
        return Err(no(format!("The {field} can't be empty.")));
    }
    if t.chars().count() > max {
        return Err(no(format!("The {field} is too long (at most {max} characters).")));
    }
    Ok(t.to_string())
}

fn url(s: &str) -> Result<String, Refused> {
    let t = text("link", s, MAX_URL, false)?;
    if !t.is_empty() && !(t.starts_with("https://") || t.starts_with("http://")) {
        return Err(no("A link must start with https:// or http://."));
    }
    Ok(t)
}

fn legs(legs: &[Leg], env: &Env) -> Result<Vec<Leg>, Refused> {
    if legs.len() > MAX_LEGS {
        return Err(no(format!("A journey has at most {MAX_LEGS} legs.")));
    }
    let mut out = Vec::with_capacity(legs.len());
    for l in legs {
        let mut l = l.clone();
        l.carrier = text("carrier", &l.carrier, 80, false)?;
        for e in [&mut l.from, &mut l.to] {
            e.name = text("place name", &e.name, MAX_TITLE, false)?;
            e.code = text("code", &e.code, 8, false)?.to_uppercase();
            if !(-1..=3).contains(&e.day_offset) {
                return Err(no("A leg can arrive at most three days later."));
            }
            if let Some(z) = &e.tz
                && !(env.zone_ok)(z)
            {
                return Err(no(format!("{z} is not a time zone.")));
            }
        }
        out.push(l);
    }
    Ok(out)
}

fn stay(s: &Stay) -> Result<Stay, Refused> {
    let mut s = s.clone();
    s.name = text("stay's name", &s.name, MAX_TITLE, true)?;
    s.booking.provider = text("provider", &s.booking.provider, 120, false)?;
    Ok(s)
}

fn booking(b: &Booking) -> Result<Booking, Refused> {
    let mut b = b.clone();
    b.provider = text("provider", &b.provider, 120, false)?;
    Ok(b)
}

fn live_stop(trip: &Trip, id: Id) -> Result<&Stop, Refused> {
    trip.stops.iter().find(|s| s.id == id && !s.deleted).ok_or_else(|| no("That stop is not on this trip."))
}

fn visible_day(trip: &Trip, id: Id) -> Result<&Day, Refused> {
    trip.ordered_days().into_iter().find(|d| d.id == id).ok_or_else(|| no("That day is not on this trip."))
}

fn live_item(trip: &Trip, id: Id) -> Result<usize, Refused> {
    trip.items.iter().position(|i| i.id == id && !i.deleted).ok_or_else(|| no("That plan is not on this trip."))
}

/// Validate `op` against `trip` and apply it. On refusal the trip is
/// unchanged.
pub fn apply(trip: &mut Trip, op: &Op, env: &mut Env) -> Result<(), Refused> {
    let mut next = trip.clone();
    apply_inner(&mut next, op, env)?;
    *trip = next;
    Ok(())
}

/// Apply several operations as one change: all or nothing.
pub fn apply_all(trip: &mut Trip, ops: &[Op], env: &mut Env) -> Result<(), Refused> {
    let mut next = trip.clone();
    for op in ops {
        apply_inner(&mut next, op, env)?;
    }
    *trip = next;
    Ok(())
}

fn apply_inner(trip: &mut Trip, op: &Op, env: &mut Env) -> Result<(), Refused> {
    match op {
        Op::SetTrip { title, start_date, brief, home, end_place } => {
            if let Some(t) = title {
                trip.title = text("trip's title", t, MAX_TITLE, true)?;
            }
            if let Some(d) = start_date {
                trip.start_date = *d;
            }
            if let Some(b) = brief {
                trip.brief = b.cleaned();
            }
            if let Some(h) = home {
                trip.home = *h;
            }
            if let Some(e) = end_place {
                trip.end_place = *e;
            }
        }
        Op::AddStop { id, name, place, nights, tz, after } => {
            if trip.stops.iter().any(|s| s.id == *id) {
                return Err(no("That stop already exists."));
            }
            if trip.route().len() >= MAX_STOPS {
                return Err(no(format!("A trip has at most {MAX_STOPS} stops.")));
            }
            check_nights(*nights)?;
            if let Some(z) = tz
                && !(env.zone_ok)(z)
            {
                return Err(no(format!("{z} is not a time zone.")));
            }
            let sort = stop_sort_after(trip, *after, None)?;
            trip.stops.push(Stop {
                id: *id,
                sort,
                name: text("stop's name", name, MAX_TITLE, true)?,
                place: *place,
                nights: *nights,
                tz: tz.clone(),
                stay: None,
                deleted: false,
            });
            reflow(trip, env)?;
        }
        Op::SetStop { id, name, place, nights, tz } => {
            live_stop(trip, *id)?;
            let name = name.as_deref().map(|n| text("stop's name", n, MAX_TITLE, true)).transpose()?;
            if let Some(n) = nights {
                check_nights(*n)?;
            }
            if let Some(Some(z)) = tz
                && !(env.zone_ok)(z)
            {
                return Err(no(format!("{z} is not a time zone.")));
            }
            let s = trip.stops.iter_mut().find(|s| s.id == *id).expect("checked");
            if let Some(n) = name {
                s.name = n;
            }
            if let Some(p) = place {
                s.place = *p;
            }
            if let Some(z) = tz {
                s.tz = z.clone();
            }
            if let Some(n) = nights {
                s.nights = *n;
                reflow(trip, env)?;
            }
        }
        Op::MoveStop { id, after } => {
            live_stop(trip, *id)?;
            if *after == Some(*id) {
                return Ok(());
            }
            let sort = stop_sort_after(trip, *after, Some(*id))?;
            trip.stops.iter_mut().find(|s| s.id == *id).expect("checked").sort = sort;
            reflow(trip, env)?;
        }
        Op::RemoveStop { id } => {
            live_stop(trip, *id)?;
            if trip.route().len() == 1 {
                let home = trip.days.iter().find(|d| d.stop.is_none()).map(|d| d.id);
                if let Some(h) = home
                    && !trip.day_items(h).is_empty()
                {
                    return Err(no("Move the plans on the way home first: they need a stop to belong to."));
                }
            }
            trip.stops.iter_mut().find(|s| s.id == *id).expect("checked").deleted = true;
            reflow(trip, env)?;
        }
        Op::RestoreStop { id } => {
            let Some(s) = trip.stops.iter_mut().find(|s| s.id == *id && s.deleted) else {
                return Err(no("There is nothing to restore."));
            };
            s.deleted = false;
            reflow(trip, env)?;
        }
        Op::SetStay { stop, stay: st } => {
            live_stop(trip, *stop)?;
            let st = st.as_ref().map(stay).transpose()?;
            trip.stops.iter_mut().find(|s| s.id == *stop).expect("checked").stay = st;
        }
        Op::SetDay { id, label, notes } => {
            visible_day(trip, *id)?;
            let label = label.as_deref().map(|l| text("day's label", l, 80, false)).transpose()?;
            let notes = notes.as_deref().map(|n| text("notes", n, MAX_NOTES, false)).transpose()?;
            let d = trip.days.iter_mut().find(|d| d.id == *id).expect("checked");
            if let Some(l) = label {
                d.label = l;
            }
            if let Some(n) = notes {
                d.notes = n;
            }
        }
        Op::AddItem { id, day, kind, title, start, end, place, notes, optional, legs: l } => {
            if trip.items.iter().any(|i| i.id == *id) {
                return Err(no("That plan already exists."));
            }
            visible_day(trip, *day)?;
            if trip.day_items(*day).len() >= MAX_ITEMS_PER_DAY {
                return Err(no(format!("A day holds at most {MAX_ITEMS_PER_DAY} plans.")));
            }
            let legs = legs(l, env)?;
            let mut item = Item {
                id: *id,
                day: *day,
                kind: *kind,
                title: text("title", title, MAX_TITLE, true)?,
                start: *start,
                end: *end,
                duration_min: None,
                place: *place,
                notes: text("notes", notes, MAX_NOTES, false)?,
                url: String::new(),
                optional: *optional,
                sort: 0,
                booking: None,
                legs,
                deleted: false,
            };
            sync_transit_start(&mut item);
            trip.items.push(item);
            place_item(trip, *id, *day, Placement::End);
        }
        Op::SetItem(ItemPatch {
            id,
            kind,
            title,
            start,
            end,
            duration_min,
            place,
            notes,
            url: u,
            optional,
            booking: b,
            legs: l,
        }) => {
            let at = live_item(trip, *id)?;
            let title = title.as_deref().map(|t| text("title", t, MAX_TITLE, true)).transpose()?;
            let notes = notes.as_deref().map(|n| text("notes", n, MAX_NOTES, false)).transpose()?;
            let u = u.as_deref().map(url).transpose()?;
            let l = l.as_deref().map(|l| legs(l, env)).transpose()?;
            let b = b.as_ref().map(|b| b.as_ref().map(booking).transpose()).transpose()?;
            if let Some(Some(d)) = duration_min
                && *d > 24 * 60 * 3
            {
                return Err(no("A plan can last at most three days."));
            }
            let item = &mut trip.items[at];
            let before = item.start;
            if let Some(k) = kind {
                item.kind = *k;
            }
            if let Some(t) = title {
                item.title = t;
            }
            if let Some(s) = start {
                item.start = *s;
            }
            if let Some(e) = end {
                item.end = *e;
            }
            if let Some(d) = duration_min {
                item.duration_min = *d;
            }
            if let Some(p) = place {
                item.place = *p;
            }
            if let Some(n) = notes {
                item.notes = n;
            }
            if let Some(u) = u {
                item.url = u;
            }
            if let Some(o) = optional {
                item.optional = *o;
            }
            if let Some(b) = b {
                item.booking = b;
            }
            if let Some(l) = l {
                item.legs = l;
            }
            sync_transit_start(item);
            let (start, day) = (item.start, item.day);
            if start != before && start.is_some() {
                place_item(trip, *id, day, Placement::ByTime);
            }
        }
        Op::MoveItem { id, day, after } => {
            live_item(trip, *id)?;
            visible_day(trip, *day)?;
            if let Some(a) = after {
                let anchor = trip.item(*a).filter(|i| !i.deleted && i.day == *day);
                if anchor.is_none() || *a == *id {
                    return Err(no("That place in the day is gone; try again."));
                }
            }
            let at = live_item(trip, *id)?;
            if trip.items[at].day != *day && trip.day_items(*day).len() >= MAX_ITEMS_PER_DAY {
                return Err(no(format!("A day holds at most {MAX_ITEMS_PER_DAY} plans.")));
            }
            trip.items[at].day = *day;
            let placement = if trip.items[at].start.is_some() { Placement::ByTime } else { Placement::After(*after) };
            place_item(trip, *id, *day, placement);
        }
        Op::RemoveItem { id } => {
            let at = live_item(trip, *id)?;
            trip.items[at].deleted = true;
        }
        Op::RestoreItem { id } => {
            let Some(at) = trip.items.iter().position(|i| i.id == *id && i.deleted) else {
                return Err(no("There is nothing to restore."));
            };
            let day = trip.items[at].day;
            if visible_day(trip, day).is_err() {
                return Err(no("The day it was on is gone."));
            }
            trip.items[at].deleted = false;
        }
    }
    Ok(())
}

fn check_nights(n: u16) -> Result<(), Refused> {
    if n > MAX_NIGHTS {
        return Err(no(format!("A stop has at most {MAX_NIGHTS} nights.")));
    }
    Ok(())
}

/// A transit item starts when its first leg leaves.
fn sync_transit_start(item: &mut Item) {
    if item.kind == Kind::Transit
        && let Some(t) = item.legs.first().and_then(|l| l.from.time)
    {
        item.start = Some(t);
    }
}

/// The sort key for a stop placed after `after` (None: first when moving,
/// last when adding). `moving` is excluded from the neighbors.
fn stop_sort_after(trip: &mut Trip, after: Option<Id>, moving: Option<Id>) -> Result<i64, Refused> {
    let route: Vec<(Id, i64)> = trip.route().iter().filter(|s| Some(s.id) != moving).map(|s| (s.id, s.sort)).collect();
    let (prev, next) = match after {
        None if moving.is_none() => (route.last().map(|r| r.1), None),
        None => (None, route.first().map(|r| r.1)),
        Some(a) => {
            let Some(pos) = route.iter().position(|r| r.0 == a) else {
                return Err(no("That stop is not on this trip."));
            };
            (Some(route[pos].1), route.get(pos + 1).map(|r| r.1))
        }
    };
    if let Some(k) = between(prev, next) {
        return Ok(k);
    }
    // No room: renumber the route, then try again.
    for (n, (id, _)) in route.iter().enumerate() {
        if let Some(s) = trip.stops.iter_mut().find(|s| s.id == *id) {
            s.sort = (n as i64 + 1) * SORT_GAP;
        }
    }
    stop_sort_after(trip, after, moving)
}

/// A key strictly between two neighbors, or None when they touch.
pub fn between(prev: Option<i64>, next: Option<i64>) -> Option<i64> {
    match (prev, next) {
        (None, None) => Some(SORT_GAP),
        (Some(p), None) => p.checked_add(SORT_GAP),
        (None, Some(n)) => n.checked_sub(SORT_GAP),
        (Some(p), Some(n)) if n - p >= 2 => Some(p + (n - p) / 2),
        _ => None,
    }
}

enum Placement {
    End,
    ByTime,
    After(Option<Id>),
}

/// Give `id` a sort key in `day`. A timed item goes just before the first
/// later timed item, or last; untimed ones go where asked, so they keep
/// their place among timed ones.
fn place_item(trip: &mut Trip, id: Id, day: Id, how: Placement) {
    let others: Vec<(Id, i64, Option<Time>)> =
        trip.day_items(day).iter().filter(|i| i.id != id).map(|i| (i.id, i.sort, i.start)).collect();
    let start = trip.item(id).and_then(|i| i.start);
    let how = match (how, start) {
        (Placement::End, Some(_)) => Placement::ByTime,
        (h, _) => h,
    };
    // The index in `others` the item goes before.
    let at = match how {
        Placement::End => others.len(),
        Placement::After(None) => 0,
        Placement::After(Some(a)) => others.iter().position(|o| o.0 == a).map_or(others.len(), |p| p + 1),
        Placement::ByTime => {
            let t = start.expect("timed");
            others.iter().position(|o| o.2.is_some_and(|s| s > t)).unwrap_or(others.len())
        }
    };
    let prev = at.checked_sub(1).map(|p| others[p].1);
    let next = others.get(at).map(|o| o.1);
    let key = match between(prev, next) {
        Some(k) => k,
        None => {
            // Renumber the day with the item in its place.
            let mut order: Vec<Id> = others.iter().map(|o| o.0).collect();
            order.insert(at, id);
            for (n, oid) in order.iter().enumerate() {
                if let Some(i) = trip.items.iter_mut().find(|i| i.id == *oid) {
                    i.sort = (n as i64 + 1) * SORT_GAP;
                }
            }
            return;
        }
    };
    if let Some(i) = trip.items.iter_mut().find(|i| i.id == id) {
        i.sort = key;
    }
}

/// Make the days match the route: `nights` days per live stop in route
/// order, then the way home. Days keep their stop, so plans move with
/// their stop; a day that would disappear while it holds plans is refused.
fn reflow(trip: &mut Trip, env: &mut Env) -> Result<(), Refused> {
    let route: Vec<(Id, u16, String)> = trip.route().iter().map(|s| (s.id, s.nights, s.name.clone())).collect();
    let total: usize = route.iter().map(|r| usize::from(r.1)).sum::<usize>() + usize::from(!route.is_empty());
    if total > MAX_DAYS {
        return Err(no(format!("A trip has at most {MAX_DAYS} days.")));
    }
    let mut keep: Vec<Day> = Vec::with_capacity(total);
    let mut drop: Vec<Id> = Vec::new();
    let mut index: u16 = 0;
    let mut place =
        |stop: Option<Id>, want: usize, name: &str, trip: &Trip, keep: &mut Vec<Day>, drop: &mut Vec<Id>| {
            let mut have: Vec<Day> = trip.days.iter().filter(|d| d.stop == stop).cloned().collect();
            have.sort_by_key(|d| (d.index, d.id));
            if have.len() > want {
                for d in have.drain(want..) {
                    let plans = trip.items.iter().filter(|i| i.day == d.id && !i.deleted).count();
                    if plans > 0 {
                        let which = if stop.is_some() { format!("in {name}") } else { "on the way home".into() };
                        return Err(no(format!(
                            "A day {which} still has {plans} plan{}; move {} to another day first.",
                            if plans == 1 { "" } else { "s" },
                            if plans == 1 { "it" } else { "them" }
                        )));
                    }
                    drop.push(d.id);
                }
            }
            while have.len() < want {
                have.push(Day { id: (env.new_id)(), stop, index: 0, label: String::new(), notes: String::new() });
            }
            for mut d in have {
                d.index = index;
                index += 1;
                keep.push(d);
            }
            Ok(())
        };
    for (id, nights, name) in &route {
        place(Some(*id), usize::from(*nights), name, trip, &mut keep, &mut drop)?;
    }
    place(None, usize::from(!route.is_empty()), "", trip, &mut keep, &mut drop)?;
    // Days of removed stops stay as they are, for Undo; days of stops
    // that no longer exist at all are dropped.
    for d in &trip.days {
        if let Some(s) = d.stop
            && trip.stops.iter().any(|st| st.id == s && st.deleted)
        {
            keep.push(d.clone());
        }
    }
    trip.days = keep;
    trip.items.retain(|i| !drop.contains(&i.day));
    Ok(())
}

/// The rows to write after operations: what to insert or update, and what
/// to delete for good. Compares by id.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Changes {
    pub trip: bool,
    pub stops: Vec<Id>,
    pub gone_stops: Vec<Id>,
    pub days: Vec<Id>,
    pub gone_days: Vec<Id>,
    pub items: Vec<Id>,
    pub gone_items: Vec<Id>,
}

impl Changes {
    pub fn is_empty(&self) -> bool {
        *self == Changes::default()
    }
}

fn changed<T: PartialEq, K: PartialEq + Copy>(before: &[T], after: &[T], key: impl Fn(&T) -> K) -> (Vec<K>, Vec<K>) {
    let upsert = after.iter().filter(|a| before.iter().find(|b| key(b) == key(a)) != Some(*a)).map(&key).collect();
    let gone = before.iter().filter(|b| !after.iter().any(|a| key(a) == key(b))).map(&key).collect();
    (upsert, gone)
}

pub fn diff(before: &Trip, after: &Trip) -> Changes {
    let (stops, gone_stops) = changed(&before.stops, &after.stops, |s| s.id);
    let (days, gone_days) = changed(&before.days, &after.days, |d| d.id);
    let (items, gone_items) = changed(&before.items, &after.items, |i| i.id);
    Changes {
        trip: before.title != after.title
            || before.start_date != after.start_date
            || before.brief != after.brief
            || before.home != after.home
            || before.end_place != after.end_place,
        stops,
        gone_stops,
        days,
        gone_days,
        items,
        gone_items,
    }
}

#[cfg(test)]
#[path = "ops_tests.rs"]
mod tests;
