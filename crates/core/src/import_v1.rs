//! Tabidachi v1 exports into v2 (AGENTS.md, "v1 import" and the
//! milestone 3 plan). v1 kept a trip as one loosely typed JSON document,
//! often written by an LLM from v1's prompt page, so it is read value by
//! value: strings where numbers belong, "late March" where a date belongs.
//! Partial, never silent: what does not fit a field stays as text in the
//! nearest notes and gets a report line; only a file that is not a v1 trip
//! at all is refused.

use std::collections::{BTreeMap, HashMap};

use jiff::civil::{Date, Time};
use serde_json::Value;

use crate::build::{Builder, Built, LineKind, NewPlace, NewPrivate, Report, locate};
use crate::extras::{Phrase, Phrasebook};
use crate::ops::{self, Env, ItemPatch, Op, Refused};
use crate::private::{Class, Owner};
use crate::quickadd;
use crate::trip::{Booking, BookingStatus, Endpoint, Id, Kind, Leg, Mode, Stay};

/// The largest file the import reads.
pub const MAX_BYTES: usize = 5 * 1024 * 1024;

const TOP: &[&str] =
    &["schemaVersion", "title", "startDate", "endDate", "homeLocation", "timezone", "legs", "phrasebooks"];
const LEG: &[&str] = &[
    "sequence",
    "destination",
    "region",
    "startDate",
    "endDate",
    "accommodation",
    "notes",
    "days",
    "coverImageURL",
    "coverImageCredit",
];
const ACC: &[&str] = &["name", "neighborhood", "address", "checkIn", "checkOut", "bookingReference"];
const DAY: &[&str] = &["date", "label", "type", "notes", "events", "options"];
const OPTION: &[&str] = &["sequence", "title", "description", "location", "events", "selected"];
const EVENT: &[&str] = &[
    "sequence",
    "type",
    "title",
    "startTime",
    "endTime",
    "duration",
    "notes",
    "optional",
    "location",
    "address",
    "latitude",
    "longitude",
    "url",
    "ticketRequired",
    "bookingReference",
    "transportMode",
    "departure",
    "arrival",
    "carrier",
    "flightNumber",
    "trackFlight",
    "checkIn",
    "checkOut",
    "imageURL",
    "imageThumbURL",
    "imageCredit",
];
const POINT: &[&str] = &["location", "code", "latitude", "longitude"];
const BOOK: &[&str] = &["language", "phrases"];
const PHRASE: &[&str] = &["category", "english", "local", "pronunciation", "notes"];

/// Text of a field: strings trimmed, numbers written out, anything else empty.
fn s(v: &Value, k: &str) -> String {
    match v.get(k) {
        Some(Value::String(x)) => x.trim().to_string(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

fn flag(v: &Value, k: &str) -> bool {
    match v.get(k) {
        Some(Value::Bool(b)) => *b,
        Some(Value::String(x)) => matches!(x.trim().to_lowercase().as_str(), "true" | "yes"),
        _ => false,
    }
}

fn list<'a>(v: &'a Value, k: &str) -> Vec<&'a Value> {
    v.get(k).and_then(Value::as_array).map(|a| a.iter().filter(|x| x.is_object()).collect()).unwrap_or_default()
}

/// Objects in v1's `sequence` order; without one, in file order.
fn by_sequence(mut v: Vec<&Value>) -> Vec<&Value> {
    v.sort_by_key(|x| x.get("sequence").and_then(Value::as_i64).unwrap_or(i64::MAX));
    v
}

/// An unselected day option of a v1 file (milestone 4 turns these into
/// idea cards; the import put them in the day's notes).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DayOption {
    pub date: Date,
    pub title: String,
    pub location: String,
    pub description: String,
    /// "10:00 Title" per event.
    pub events: Vec<String>,
}

/// Every unselected day option in a v1 file, in order. Unreadable files and
/// days without a date give nothing.
pub fn day_options(raw: &str) -> Vec<DayOption> {
    let Ok(root) = serde_json::from_str::<Value>(raw) else { return Vec::new() };
    let mut out = Vec::new();
    for l in by_sequence(list(&root, "legs")) {
        for d in list(l, "days") {
            let Some(date) = date(&s(d, "date")) else { continue };
            for o in by_sequence(list(d, "options")) {
                if flag(o, "selected") || s(o, "title").is_empty() {
                    continue;
                }
                out.push(DayOption {
                    date,
                    title: clip(&s(o, "title"), 200),
                    location: clip(&s(o, "location"), 200),
                    description: clip(&s(o, "description"), 2000),
                    events: by_sequence(list(o, "events"))
                        .into_iter()
                        .map(|ev| {
                            let t = s(ev, "startTime");
                            clip(
                                &format!(
                                    "{}{}",
                                    if t.is_empty() { String::new() } else { format!("{t} ") },
                                    s(ev, "title")
                                ),
                                300,
                            )
                        })
                        .collect(),
                });
            }
        }
    }
    out
}

fn clip(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

pub fn date(s: &str) -> Option<Date> {
    let head: String = s.trim().chars().take(10).collect();
    head.parse().ok()
}

/// `10:00`, `9.30`, `7pm`, `10:00 AM`, `19h30`.
pub fn time(s: &str) -> Option<Time> {
    let t = s.trim().to_lowercase().replace(' ', "");
    if t.is_empty() {
        return None;
    }
    let (body, half) = if let Some(b) = t.strip_suffix("am") {
        (b, Some(false))
    } else if let Some(b) = t.strip_suffix("pm") {
        (b, Some(true))
    } else {
        (t.as_str(), None)
    };
    match half {
        None => quickadd::time(body).or_else(|| body.parse::<Time>().ok()),
        Some(pm) => {
            let (h, m) = match body.split_once([':', '.']) {
                Some((h, m)) => (h.parse::<i8>().ok()?, m.parse::<i8>().ok()?),
                None => (body.parse::<i8>().ok()?, 0),
            };
            if !(1..=12).contains(&h) {
                return None;
            }
            let h = match (h, pm) {
                (12, false) => 0,
                (12, true) => 12,
                (h, true) => h + 12,
                (h, false) => h,
            };
            Time::new(h, m, 0, 0).ok()
        }
    }
}

/// Minutes from `2h`, `90 min`, `1h30`, `1.5 hours`, `1:30`.
pub fn duration(s: &str) -> Option<u16> {
    let t = s.trim().to_lowercase();
    if let Some((h, m)) = t.split_once(':')
        && let (Ok(h), Ok(m)) = (h.trim().parse::<u16>(), m.trim().parse::<u16>())
    {
        return (h * 60 + m > 0).then_some(h * 60 + m);
    }
    let mut total = 0.0;
    let mut rest = t.as_str();
    let mut last_hours = false;
    while !rest.trim().is_empty() {
        rest = rest.trim_start();
        let n_end = rest.find(|c: char| !(c.is_ascii_digit() || c == '.')).unwrap_or(rest.len());
        let n: f64 = rest[..n_end].parse().ok()?;
        rest = rest[n_end..].trim_start();
        let u_end = rest.find(|c: char| !c.is_alphabetic()).unwrap_or(rest.len());
        let unit = &rest[..u_end];
        rest = &rest[u_end..];
        match unit {
            "h" | "hr" | "hrs" | "hour" | "hours" => {
                total += n * 60.0;
                last_hours = true;
            }
            "m" | "min" | "mins" | "minute" | "minutes" => total += n,
            "" if last_hours => total += n,
            _ => return None,
        }
    }
    let m = total.round();
    (m > 0.0 && m < f64::from(u16::MAX)).then_some(m as u16)
}

/// A coordinate: a number, or a string like `34.9671`, `34.9671°`, `135.77 E`.
fn coord(v: &Value, k: &str) -> Result<Option<f64>, String> {
    match v.get(k) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(n)) => Ok(n.as_f64()),
        Some(Value::String(x)) if x.trim().is_empty() => Ok(None),
        Some(Value::String(x)) => {
            let t = x.trim().trim_end_matches(['°', ' ']);
            let (t, sign) = match t.chars().last() {
                Some('N' | 'E' | 'n' | 'e') => (&t[..t.len() - 1], 1.0),
                Some('S' | 'W' | 's' | 'w') => (&t[..t.len() - 1], -1.0),
                _ => (t, 1.0),
            };
            t.trim().trim_end_matches('°').parse::<f64>().map(|f| Some(f * sign)).map_err(|_| x.trim().to_string())
        }
        Some(other) => Err(other.to_string()),
    }
}

fn mode(raw: &str) -> Option<Mode> {
    Some(match raw.trim().to_lowercase().as_str() {
        "flight" | "plane" | "air" | "fly" => Mode::Flight,
        "train" | "shinkansen" | "rail" | "subway" | "metro" | "tram" | "underground" => Mode::Train,
        "bus" | "coach" => Mode::Bus,
        "ferry" | "boat" | "ship" => Mode::Ferry,
        "car" | "taxi" | "drive" | "rental car" | "uber" => Mode::Car,
        "walk" | "walking" | "foot" => Mode::Walk,
        _ => return None,
    })
}

/// What one import is building: the trip and everything beside it.
struct Run<'a> {
    b: Builder<'a>,
    report: Report,
    places: Vec<NewPlace>,
    private: Vec<NewPrivate>,
    unknown: BTreeMap<String, usize>,
    images: usize,
    tracked: usize,
    no_coords: usize,
}

impl Run<'_> {
    fn known(&mut self, v: &Value, keys: &[&str], what: &str) {
        if let Some(o) = v.as_object() {
            for k in o.keys().filter(|k| !keys.contains(&k.as_str())) {
                *self.unknown.entry(format!("{what}.{k}")).or_default() += 1;
            }
        }
    }

    /// A place from coordinates, or None with the reason in `notes`.
    fn place(&mut self, v: &Value, name: &str, address: &str, notes: &mut Vec<String>, at: &str) -> Option<Id> {
        let lat = coord(v, "latitude");
        let lon = coord(v, "longitude");
        match (lat, lon) {
            (Ok(Some(lat)), Ok(Some(lon))) if (-90.0..=90.0).contains(&lat) && (-180.0..=180.0).contains(&lon) => {
                let id = self.b.id();
                self.places.push(NewPlace {
                    id,
                    name: clip(if name.is_empty() { "Place" } else { name }, 200),
                    area: String::new(),
                    country: String::new(),
                    address: clip(address, 300),
                    lat,
                    lon,
                    osm_type: String::new(),
                    osm_id: 0,
                    tz: None,
                });
                Some(id)
            }
            (Ok(None), Ok(None)) => {
                if !name.is_empty() || !address.is_empty() {
                    let where_ =
                        [name, address].iter().filter(|x| !x.is_empty()).copied().collect::<Vec<_>>().join(", ");
                    notes.push(format!("Where: {where_}"));
                    self.no_coords += 1;
                }
                None
            }
            (a, o) => {
                let raw = |r: Result<Option<f64>, String>| match r {
                    Ok(Some(f)) => f.to_string(),
                    Ok(None) => "none".into(),
                    Err(e) => e,
                };
                let text = format!("Coordinates: {}, {}", raw(a), raw(o));
                self.report.line(LineKind::KeptAsText, at, "The coordinates could not be read; they are in the notes.");
                notes.push(text);
                if !name.is_empty() || !address.is_empty() {
                    notes.push(format!(
                        "Where: {}",
                        [name, address].iter().filter(|x| !x.is_empty()).copied().collect::<Vec<_>>().join(", ")
                    ));
                }
                None
            }
        }
    }

    /// A time field, or None with the raw text in `notes`.
    fn time(&mut self, v: &Value, k: &str, label: &str, notes: &mut Vec<String>, at: &str) -> Option<Time> {
        let raw = s(v, k);
        if raw.is_empty() {
            return None;
        }
        let t = time(&raw);
        if t.is_none() {
            self.report.line(LineKind::KeptAsText, at, format!("{label} \"{raw}\" is not a time; kept in the notes."));
            notes.push(format!("{label}: {raw}"));
        }
        t
    }

    fn notes(&mut self, parts: Vec<String>, at: &str) -> String {
        let joined = parts.into_iter().filter(|p| !p.trim().is_empty()).collect::<Vec<_>>().join("\n");
        if joined.chars().count() > ops::MAX_NOTES {
            self.report.line(LineKind::Dropped, at, format!("Notes were cut to {} characters.", ops::MAX_NOTES));
            return clip(&joined, ops::MAX_NOTES);
        }
        joined
    }

    fn title(&mut self, raw: &str, fallback: &str, at: &str) -> String {
        let t = if raw.is_empty() { fallback.to_string() } else { raw.to_string() };
        if t.chars().count() > ops::MAX_TITLE {
            self.report.line(LineKind::Adjusted, at, "A long title was shortened; the whole text is in the notes.");
            return clip(&t, ops::MAX_TITLE);
        }
        t
    }

    /// One v1 event onto `day`. Returns false for an accommodation event
    /// that was folded into the stop's stay.
    fn event(&mut self, ev: &Value, day: Id, stop: Option<Id>, at_day: &str) -> Result<(), Refused> {
        self.known(ev, EVENT, "event");
        let kind_raw = s(ev, "type").to_lowercase();
        let title_raw = s(ev, "title");
        let at = format!("{at_day} · {}", if title_raw.is_empty() { "an untitled event" } else { &title_raw });
        if kind_raw == "accommodation" && (flag(ev, "checkIn") || flag(ev, "checkOut")) {
            // The stay shows its own check-in and check-out rows.
            if let Some(sid) = stop
                && self.b.trip.stop(sid).is_some_and(|s| s.stay.is_none())
            {
                let stay = Stay {
                    booking: Booking { id: self.b.id(), status: BookingStatus::Idea, provider: String::new() },
                    name: self.title(&title_raw, "Where you sleep", &at),
                    place: None,
                    check_in: if flag(ev, "checkIn") { time(&s(ev, "startTime")) } else { None },
                    check_out: if flag(ev, "checkOut") { time(&s(ev, "startTime")) } else { None },
                };
                self.b.op(Op::SetStay { stop: sid, stay: Some(stay) })?;
                self.report.line(LineKind::Adjusted, &at, "A check-in or check-out event became the stop's stay.");
            }
            return Ok(());
        }
        let mut notes: Vec<String> = vec![s(ev, "notes")];
        if title_raw.chars().count() > ops::MAX_TITLE {
            notes.push(title_raw.clone());
        }
        let mut start = self.time(ev, "startTime", "Start", &mut notes, &at);
        let end = self.time(ev, "endTime", "End", &mut notes, &at);
        let dur_raw = s(ev, "duration");
        let duration_min = if dur_raw.is_empty() {
            None
        } else {
            let d = duration(&dur_raw);
            if d.is_none() {
                self.report.line(LineKind::KeptAsText, &at, format!("Duration \"{dur_raw}\" kept in the notes."));
                notes.push(format!("Duration: {dur_raw}"));
            }
            d
        };
        let url_raw = s(ev, "url");
        let url = if url_raw.is_empty() {
            String::new()
        } else if (url_raw.starts_with("https://") || url_raw.starts_with("http://")) && url_raw.len() <= ops::MAX_URL {
            url_raw
        } else {
            self.report.line(LineKind::KeptAsText, &at, "A link that is not a web address is in the notes.");
            notes.push(format!("Link: {url_raw}"));
            String::new()
        };
        if !s(ev, "imageURL").is_empty() || !s(ev, "imageThumbURL").is_empty() {
            self.images += 1;
        }
        let reference = s(ev, "bookingReference");
        let id = self.b.id();
        let (kind, title, place, legs) = match kind_raw.as_str() {
            "transit" => {
                if flag(ev, "trackFlight") {
                    self.tracked += 1;
                }
                let mode_raw = s(ev, "transportMode");
                let flight_no = s(ev, "flightNumber");
                let m = mode(&mode_raw).unwrap_or_else(|| {
                    if !mode_raw.is_empty() {
                        notes.push(format!("Mode: {mode_raw}"));
                        self.report.line(
                            LineKind::KeptAsText,
                            &at,
                            format!("The mode \"{mode_raw}\" is in the notes."),
                        );
                    }
                    if flight_no.is_empty() { Mode::Other } else { Mode::Flight }
                });
                let point = |key: &str, t: Option<Time>, notes: &mut Vec<String>, run: &mut Self| -> Endpoint {
                    let p = ev.get(key).filter(|p| p.is_object()).cloned().unwrap_or(Value::Null);
                    run.known(&p, POINT, "point");
                    let name = s(&p, "location");
                    // An endpoint without coordinates is named by the leg itself.
                    let bare = matches!((coord(&p, "latitude"), coord(&p, "longitude")), (Ok(None), Ok(None)));
                    let place = if bare { None } else { run.place(&p, &name, "", notes, &at) };
                    Endpoint {
                        name: clip(&name, ops::MAX_TITLE),
                        code: clip(&s(&p, "code"), 8),
                        place,
                        time: t,
                        day_offset: 0,
                        tz: None,
                    }
                };
                let from = point("departure", start, &mut notes, self);
                let mut to = point("arrival", end, &mut notes, self);
                if let (Some(a), Some(b)) = (start, end)
                    && b < a
                {
                    to.day_offset = 1;
                    self.report.line(
                        LineKind::Adjusted,
                        &at,
                        "Arrives before it leaves, so it now arrives the next day (+1).",
                    );
                }
                if !flight_no.is_empty() {
                    let label = if m == Mode::Flight { "Flight number" } else { "Train number" };
                    self.private.push(NewPrivate {
                        owner: Owner::Item(id),
                        class: Class::FlightNumbers,
                        label: label.into(),
                        value: clip(&flight_no, 60),
                    });
                }
                let ends = |e: &Endpoint| if e.code.is_empty() { e.name.clone() } else { e.code.clone() };
                let fallback = match (ends(&from), ends(&to)) {
                    (a, b) if !a.is_empty() && !b.is_empty() => format!("{} {a} → {b}", m.label()),
                    _ => m.label().to_string(),
                };
                let title = self.title(&title_raw, &fallback, &at);
                let carrier = clip(&s(ev, "carrier"), 80);
                start = None;
                (Kind::Transit, title, None, vec![Leg { mode: m, carrier, from, to }])
            }
            "activity" | "accommodation" | "" => {
                let location = s(ev, "location");
                // A place without its own name is named after the plan.
                let has_coords = matches!(coord(ev, "latitude"), Ok(Some(_)));
                let place_name = if location.is_empty() && has_coords { title_raw.clone() } else { location.clone() };
                let place = self.place(ev, &place_name, &s(ev, "address"), &mut notes, &at);
                let title = self.title(&title_raw, if location.is_empty() { "Untitled plan" } else { &location }, &at);
                let kind = if quickadd::is_meal(&title) { Kind::Meal } else { Kind::Activity };
                (kind, title, place, vec![])
            }
            other => {
                self.report.line(LineKind::KeptAsText, &at, format!("The event type \"{other}\" became a note."));
                let location = s(ev, "location");
                if !location.is_empty() {
                    notes.push(format!("Where: {location}"));
                }
                (Kind::Note, self.title(&title_raw, other, &at), None, vec![])
            }
        };
        let booking = if !reference.is_empty() {
            self.private.push(NewPrivate {
                owner: Owner::Item(id),
                class: Class::BookingRefs,
                label: "Booking reference".into(),
                value: clip(&reference, 200),
            });
            Some(Booking { id: self.b.id(), status: BookingStatus::Booked, provider: String::new() })
        } else if flag(ev, "ticketRequired") {
            Some(Booking { id: self.b.id(), status: BookingStatus::Idea, provider: String::new() })
        } else {
            None
        };
        let notes = self.notes(notes, &at);
        self.b.op(Op::AddItem {
            id,
            day,
            kind,
            title,
            start,
            end: if kind == Kind::Transit { None } else { end },
            place,
            notes,
            optional: flag(ev, "optional"),
            legs,
        })?;
        if duration_min.is_some() || !url.is_empty() || booking.is_some() {
            self.b.op(Op::SetItem(ItemPatch {
                id,
                duration_min: Some(duration_min),
                url: Some(url),
                booking: Some(booking),
                ..ItemPatch::default()
            }))?;
        }
        Ok(())
    }
}

/// "1 place", "3 places".
fn plural(n: usize, one: &str) -> String {
    if n == 1 { format!("1 {one}") } else { format!("{n} {one}s") }
}

/// Days between two dates (positive when `b` is later).
fn days_between(a: Date, b: Date) -> i64 {
    a.until(b).map(|s| i64::from(s.get_days())).unwrap_or(0)
}

/// Convert a v1 export into a v2 trip under `trip_id`.
pub fn convert(json: &str, trip_id: Id, env: Env) -> Result<Built, Refused> {
    if json.len() > MAX_BYTES {
        return Err(Refused("That file is larger than 5 MB.".into()));
    }
    let root: Value = serde_json::from_str(json).map_err(|e| Refused(format!("This is not JSON ({e}).")))?;
    if root.get("legs").and_then(Value::as_array).is_none() {
        return Err(Refused("This does not look like a Tabidachi v1 export: it has no legs.".into()));
    }
    let mut run = Run {
        b: Builder::new(trip_id, env),
        report: Report::default(),
        places: vec![],
        private: vec![],
        unknown: BTreeMap::new(),
        images: 0,
        tracked: 0,
        no_coords: 0,
    };
    run.known(&root, TOP, "trip");
    let title = run.title(&s(&root, "title"), "Imported trip", "The trip");
    let legs = by_sequence(list(&root, "legs"));
    if legs.len() > ops::MAX_STOPS {
        return Err(Refused(format!("This trip has {} legs; a trip holds at most {}.", legs.len(), ops::MAX_STOPS)));
    }
    let starts: Vec<Option<Date>> = legs.iter().map(|l| date(&s(l, "startDate"))).collect();
    let trip_start = starts.first().copied().flatten().or_else(|| date(&s(&root, "startDate")));
    if trip_start.is_none() {
        run.report.line(
            LineKind::Adjusted,
            "The trip",
            "No readable start date: the dates are open, days are numbered.",
        );
    }
    run.b.op(Op::SetTrip {
        title: Some(title),
        start_date: Some(trip_start),
        brief: None,
        home: None,
        end_place: None,
    })?;

    let tz_raw = s(&root, "timezone");
    let tz = if tz_raw.is_empty() {
        None
    } else if run.b.zone_ok(&tz_raw) {
        Some(tz_raw)
    } else {
        run.report.line(
            LineKind::Dropped,
            "The trip",
            format!("The time zone \"{tz_raw}\" is unknown; set each stop's zone."),
        );
        None
    };
    let home = s(&root, "homeLocation");
    if !home.is_empty() {
        run.report.line(LineKind::Dropped, "The trip", format!("Home ({home}) has no place in v2 yet."));
    }

    // Stops, nights from the dates: each leg lasts until the next one starts.
    let mut stop_ids = Vec::with_capacity(legs.len());
    let mut first_notes: HashMap<usize, Vec<String>> = HashMap::new();
    let mut covers = 0;
    for (i, leg) in legs.iter().enumerate() {
        run.known(leg, LEG, "leg");
        let name = run.title(&s(leg, "destination"), &format!("Stop {}", i + 1), &format!("Leg {}", i + 1));
        let at = name.clone();
        let own_end = date(&s(leg, "endDate"));
        let next_start =
            if i + 1 < legs.len() { starts[i + 1] } else { own_end.or_else(|| date(&s(&root, "endDate"))) };
        let day_count = list(leg, "days").len() as i64;
        let nights = match (starts[i], next_start) {
            (Some(a), Some(b)) => {
                let n = days_between(a, b);
                if n < 0 {
                    run.report.line(LineKind::Adjusted, &at, "Its dates run backwards; it has no nights.");
                    0
                } else {
                    if i + 1 < legs.len()
                        && let Some(e) = own_end
                        && e != b
                    {
                        run.report.line(
                            LineKind::Adjusted,
                            &at,
                            format!(
                                "It ended on {e} but the next stop starts on {b}; the nights follow the next stop."
                            ),
                        );
                    }
                    n
                }
            }
            _ => {
                let n = (day_count - 1).max(0);
                run.report.line(LineKind::Adjusted, &at, format!("Its dates are unclear; {n} nights, from its days."));
                n
            }
        };
        let nights = u16::try_from(nights).unwrap_or(ops::MAX_NIGHTS).min(ops::MAX_NIGHTS);
        let id = run.b.id();
        run.b.op(Op::AddStop { id, name, place: None, nights, tz: tz.clone(), after: None })?;
        stop_ids.push(id);
        let mut extra = Vec::new();
        let region = s(leg, "region");
        if !region.is_empty() {
            extra.push(format!("Region: {region}"));
        }
        extra.push(s(leg, "notes"));
        if !s(leg, "coverImageURL").is_empty() {
            covers += 1;
        }
        if let Some(acc) = leg.get("accommodation").filter(|a| a.is_object()) {
            run.known(acc, ACC, "accommodation");
            let mut acc_notes = Vec::new();
            let check_in = run.time(acc, "checkIn", "Check-in", &mut acc_notes, &at);
            let check_out = run.time(acc, "checkOut", "Check-out", &mut acc_notes, &at);
            let reference = s(acc, "bookingReference");
            let stay = Stay {
                booking: Booking {
                    id: run.b.id(),
                    status: if reference.is_empty() { BookingStatus::Idea } else { BookingStatus::Booked },
                    provider: String::new(),
                },
                name: run.title(&s(acc, "name"), "Where you sleep", &at),
                place: None,
                check_in,
                check_out,
            };
            run.b.op(Op::SetStay { stop: id, stay: Some(stay) })?;
            if !reference.is_empty() {
                run.private.push(NewPrivate {
                    owner: Owner::Stop(id),
                    class: Class::BookingRefs,
                    label: "Booking reference".into(),
                    value: clip(&reference, 200),
                });
            }
            let address = s(acc, "address");
            if !address.is_empty() {
                run.private.push(NewPrivate {
                    owner: Owner::Stop(id),
                    class: Class::StayAddresses,
                    label: "Address".into(),
                    value: clip(&address, 1000),
                });
            }
            let hood = s(acc, "neighborhood");
            if !hood.is_empty() {
                extra.push(format!("Staying in {hood}."));
            }
            extra.extend(acc_notes);
        }
        if extra.iter().any(|e| !e.trim().is_empty()) {
            first_notes.insert(i, extra);
        }
    }

    // Days: v2 day n is the start date plus n; v1 days land by date, or by
    // their place in the leg while the dates are unreadable.
    let all: Vec<Id> = run.b.days();
    let total = all.len();
    let mut first_index = Vec::with_capacity(legs.len());
    let mut acc = 0usize;
    for sid in &stop_ids {
        first_index.push(acc.min(total.saturating_sub(1)));
        acc += usize::from(run.b.trip.stop(*sid).map_or(0, |s| s.nights));
    }
    struct Landing<'v> {
        labels: Vec<String>,
        notes: Vec<String>,
        sources: usize,
        events: Vec<&'v Value>,
    }
    let mut land: BTreeMap<usize, Landing> = BTreeMap::new();
    for (i, leg) in legs.iter().enumerate() {
        if let Some(n) = first_notes.remove(&i) {
            let e = land.entry(first_index[i]).or_insert(Landing {
                labels: vec![],
                notes: vec![],
                sources: 0,
                events: vec![],
            });
            e.notes.extend(n);
        }
        for (k, d) in list(leg, "days").into_iter().enumerate() {
            run.known(d, DAY, "day");
            let raw_date = s(d, "date");
            let by_date = match (date(&raw_date), trip_start) {
                (Some(dd), Some(st)) => Some(days_between(st, dd)),
                _ => None,
            };
            let want = by_date.unwrap_or((first_index[i] + k) as i64);
            let idx = want.clamp(0, total as i64 - 1) as usize;
            let stop_name = run.b.trip.stop(stop_ids[i]).map(|s| s.name.clone()).unwrap_or_default();
            if want != idx as i64 {
                run.report.line(
                    LineKind::Adjusted,
                    format!("{stop_name} · {}", if raw_date.is_empty() { "a day" } else { &raw_date }),
                    "This day falls outside the trip; its plans are on the nearest day.",
                );
            }
            if by_date.is_none() && !raw_date.is_empty() && trip_start.is_some() {
                run.report.line(
                    LineKind::Adjusted,
                    &stop_name,
                    format!("The date \"{raw_date}\" is unclear; the day keeps its place."),
                );
            }
            let e = land.entry(idx).or_insert(Landing { labels: vec![], notes: vec![], sources: 0, events: vec![] });
            e.sources += 1;
            let label = s(d, "label");
            let kind = s(d, "type");
            let label = if !label.is_empty() {
                label
            } else if !kind.is_empty() && kind != "normal" {
                let mut c = kind.chars();
                c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
            } else {
                String::new()
            };
            if !label.is_empty() && !e.labels.contains(&label) {
                e.labels.push(label);
            }
            e.notes.push(s(d, "notes"));
            e.events.extend(by_sequence(list(d, "events")));
            for o in by_sequence(list(d, "options")) {
                run.known(o, OPTION, "option");
                if flag(o, "selected") {
                    e.events.extend(by_sequence(list(o, "events")));
                    continue;
                }
                let mut block = vec![match s(o, "location").as_str() {
                    "" => format!("Option: {}", s(o, "title")),
                    loc => format!("Option: {} ({loc})", s(o, "title")),
                }];
                block.push(s(o, "description"));
                for ev in by_sequence(list(o, "events")) {
                    let t = s(ev, "startTime");
                    block.push(format!(
                        "- {}{}",
                        if t.is_empty() { String::new() } else { format!("{t} ") },
                        s(ev, "title")
                    ));
                }
                e.notes.push(block.into_iter().filter(|b| !b.trim().is_empty()).collect::<Vec<_>>().join("\n"));
                run.report.line(
                    LineKind::Adjusted,
                    &stop_name,
                    format!("The option \"{}\" is in the day's notes.", s(o, "title")),
                );
            }
        }
    }
    for (idx, l) in land {
        let day = all[idx];
        let (stop, at_day) = {
            let t = &run.b.trip;
            let d = t.day(day);
            let stop = d.and_then(|d| d.stop);
            let name = stop.and_then(|s| t.stop(s)).map_or("The way home".to_string(), |s| s.name.clone());
            (stop, format!("{name} · day {}", idx + 1))
        };
        if l.sources > 1 {
            run.report.line(LineKind::Adjusted, &at_day, "Two v1 days fell on this date; their plans are together.");
        }
        for ev in l.events {
            run.event(ev, day, stop, &at_day)?;
        }
        let notes = run.notes(l.notes, &at_day);
        let label = clip(&l.labels.join(" · "), 80);
        if !label.is_empty() || !notes.is_empty() {
            run.b.op(Op::SetDay { id: day, label: Some(label), notes: Some(notes) })?;
        }
    }

    let mut phrasebooks = Vec::new();
    for pb in list(&root, "phrasebooks") {
        run.known(pb, BOOK, "phrasebook");
        let phrases = list(pb, "phrases")
            .into_iter()
            .map(|p| {
                run.known(p, PHRASE, "phrase");
                Phrase {
                    category: s(p, "category"),
                    english: s(p, "english"),
                    local: s(p, "local"),
                    pronunciation: s(p, "pronunciation"),
                    notes: s(p, "notes"),
                }
            })
            .collect();
        let book = Phrasebook { language: s(pb, "language"), phrases };
        let (clean, left_out) = book.cleaned();
        if left_out > 0 {
            run.report.line(
                LineKind::Dropped,
                format!("Phrasebook {}", book.language),
                format!("{left_out} empty phrases were left out."),
            );
        }
        phrasebooks.extend(clean);
    }

    if covers > 0 {
        run.report.line(
            LineKind::Dropped,
            "Covers",
            format!(
                "Covers left behind: {} (v1 serves them only behind its sign-in); look up new ones per stop.",
                plural(covers, "picture")
            ),
        );
    }
    if run.images > 0 {
        run.report.line(
            LineKind::Dropped,
            "Pictures",
            format!("Plan pictures left behind: {}; v2 has none yet.", run.images),
        );
    }
    if run.tracked > 0 {
        run.report.line(
            LineKind::Dropped,
            "Flights",
            format!("Flight tracking was on for {}; v2 has no tracking yet.", plural(run.tracked, "flight")),
        );
    }
    if run.no_coords > 0 {
        run.report.line(
            LineKind::KeptAsText,
            "Places",
            format!(
                "Without coordinates: {}; the names are in the notes. Search them on the plan to map them.",
                plural(run.no_coords, "place")
            ),
        );
    }
    if !run.unknown.is_empty() {
        let names: Vec<String> =
            run.unknown.iter().map(|(k, n)| if *n > 1 { format!("{k} ({n}×)") } else { k.clone() }).collect();
        run.report.line(
            LineKind::Dropped,
            "The file",
            format!("Fields v1 never wrote were ignored: {}.", names.join(", ")),
        );
    }
    let mut built = Built {
        trip: run.b.trip,
        ops: run.b.ops,
        places: run.places,
        private: run.private,
        phrasebooks,
        report: run.report,
    };
    built.finish(locate);
    Ok(built)
}

#[cfg(test)]
#[path = "import_v1_tests.rs"]
mod tests;
