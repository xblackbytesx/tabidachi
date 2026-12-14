//! What an agent may give back: ideas for a stop's board, a small batch of
//! changes to plans and day notes (AGENTS.md, milestone 4, choice 4), and
//! at most one question. Everything is parsed strictly
//! (`deny_unknown_fields`) and checked here; changes are turned into the
//! ordinary `Op`s and tried one by one against the trip, so a batch applies
//! partly and the refusals go back to the agent once for a repair.

use std::collections::HashMap;

use jiff::civil::Time;
use serde::{Deserialize, Deserializer, Serialize};

use super::IdeaKind;
use super::context::Context;
use super::handles::Node;
use crate::ops::{self, Env, ItemPatch, Op};
use crate::trip::{BookingStatus, Id, Kind, Trip};

pub const MAX_IDEAS: usize = 12;
pub const MAX_CHANGES: usize = 20;
/// Nights a proposal may give one stop.
pub const MAX_STOP_NIGHTS: u16 = 60;
pub const MAX_IDEA_TITLE: usize = 120;
pub const MAX_WHY: usize = 400;
pub const MAX_IDEA_NOTES: usize = 600;
pub const MAX_PLACE: usize = 200;
pub const MAX_SUMMARY: usize = 600;
pub const MAX_QUESTION: usize = 200;
pub const MAX_ANSWER: usize = 60;

fn some<'de, T: Deserialize<'de>, D: Deserializer<'de>>(d: D) -> Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}

/// "10:00", "9:30" or "10:00:00".
fn time<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Time>, D::Error> {
    let s: Option<String> = Option::deserialize(d)?;
    match s {
        None => Ok(None),
        Some(s) => parse_time(&s).map(Some).ok_or_else(|| serde::de::Error::custom(format!("not a time: {s}"))),
    }
}

fn opt_time<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Option<Time>>, D::Error> {
    time(d).map(Some)
}

pub fn parse_time(s: &str) -> Option<Time> {
    let s = s.trim();
    let mut parts = s.split(':');
    let h: i8 = parts.next()?.parse().ok()?;
    let m: i8 = parts.next()?.parse().ok()?;
    let sec: i8 = match parts.next() {
        Some(x) => x.parse().ok()?,
        None => 0,
    };
    if parts.next().is_some() {
        return None;
    }
    Time::new(h, m, sec, 0).ok()
}

/// Where an idea or plan is: an OpenStreetMap object the agent got from
/// `places_near` (`osm:node/123`), or a name the server looks up near the
/// stop.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PlaceHint {
    Osm { osm_type: String, osm_id: i64 },
    Name { name: String },
}

impl PlaceHint {
    pub fn parse(s: &str) -> Option<PlaceHint> {
        let s = s.trim();
        if s.is_empty() {
            return None;
        }
        if let Some(rest) = s.strip_prefix("osm:") {
            let (t, id) = rest.split_once('/')?;
            let t = t.trim().to_ascii_lowercase();
            if !["node", "way", "relation"].contains(&t.as_str()) {
                return None;
            }
            return Some(PlaceHint::Osm { osm_type: t, osm_id: id.trim().parse().ok()? });
        }
        Some(PlaceHint::Name { name: s.chars().take(MAX_PLACE).collect() })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IdeaDraft {
    /// A stop handle; the ask's stop when absent.
    #[serde(default)]
    pub stop: Option<String>,
    pub title: String,
    pub kind: IdeaKind,
    pub why: String,
    #[serde(default)]
    pub minutes: Option<u16>,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub place: Option<String>,
}

/// A checked idea, ready for the board.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Idea {
    pub stop: Id,
    pub title: String,
    pub kind: IdeaKind,
    pub why: String,
    pub minutes: Option<u16>,
    pub notes: String,
    pub place: Option<PlaceHint>,
}

/// One change, in handles.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Change {
    AddPlan {
        day: String,
        kind: Kind,
        title: String,
        #[serde(default, deserialize_with = "time")]
        start: Option<Time>,
        #[serde(default, deserialize_with = "time")]
        end: Option<Time>,
        #[serde(default)]
        duration_min: Option<u16>,
        #[serde(default)]
        place: Option<String>,
        #[serde(default)]
        notes: String,
        #[serde(default)]
        optional: bool,
    },
    EditPlan {
        plan: String,
        #[serde(default)]
        kind: Option<Kind>,
        #[serde(default)]
        title: Option<String>,
        #[serde(default, deserialize_with = "opt_time")]
        start: Option<Option<Time>>,
        #[serde(default, deserialize_with = "opt_time")]
        end: Option<Option<Time>>,
        #[serde(default, deserialize_with = "some", skip_serializing_if = "Option::is_none")]
        duration_min: Option<Option<u16>>,
        #[serde(default)]
        place: Option<String>,
        #[serde(default)]
        notes: Option<String>,
        #[serde(default)]
        optional: Option<bool>,
    },
    MovePlan {
        plan: String,
        day: String,
        #[serde(default)]
        after: Option<String>,
    },
    RemovePlan {
        plan: String,
    },
    SetDay {
        day: String,
        #[serde(default)]
        label: Option<String>,
        #[serde(default)]
        notes: Option<String>,
    },
    /// A new stop (milestone 5): after a stop, "start" for the front, or
    /// last when absent. It is `n1`, `n2`, ... for later changes.
    AddStop {
        name: String,
        nights: u16,
        #[serde(default)]
        after: Option<String>,
        #[serde(default)]
        place: Option<String>,
    },
    SetNights {
        stop: String,
        nights: u16,
    },
    MoveStop {
        stop: String,
        /// A stop, or "start".
        after: String,
    },
    RemoveStop {
        stop: String,
    },
}

impl Change {
    pub fn place(&self) -> Option<PlaceHint> {
        match self {
            Change::AddPlan { place, .. } | Change::EditPlan { place, .. } => {
                place.as_deref().and_then(PlaceHint::parse)
            }
            // A new stop is always looked up: by its place, else its name.
            Change::AddStop { name, .. } if name.trim().is_empty() => None,
            Change::AddStop { name, place, .. } => place
                .as_deref()
                .and_then(PlaceHint::parse)
                .or_else(|| PlaceHint::parse(name))
                .or_else(|| Some(PlaceHint::Name { name: name.trim().to_string() })),
            _ => None,
        }
    }

    /// Whether it changes the route (shown on the Route view).
    pub fn is_route(&self) -> bool {
        matches!(
            self,
            Change::AddStop { .. } | Change::SetNights { .. } | Change::MoveStop { .. } | Change::RemoveStop { .. }
        )
    }
}

/// A change turned into ops, with a line saying what it does.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Planned {
    pub text: String,
    pub ops: Vec<Op>,
    /// Positions of earlier changes in the same proposal that add a stop
    /// this one uses: accepted first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub needs: Vec<usize>,
}

impl Planned {
    /// Whether it changes the route rather than a day.
    pub fn is_route(&self) -> bool {
        self.ops
            .iter()
            .any(|o| matches!(o, Op::AddStop { .. } | Op::SetStop { .. } | Op::MoveStop { .. } | Op::RemoveStop { .. }))
    }
}

/// New stops of one proposal: handle to (id, position in the planned list).
type NewStops = HashMap<String, (Id, usize)>;

/// Why a stop is the traveler's to change, if it is: a booked or held stay.
fn held_stay(trip: &Trip, id: Id) -> Option<String> {
    let s = trip.stop(id)?;
    let st = s.stay.as_ref()?;
    matches!(st.booking.status, BookingStatus::Booked | BookingStatus::Held)
        .then(|| format!("{}'s stay is booked; it stays as the traveler made it.", s.name.trim()))
}

/// Live plans on a stop's days.
fn plans_on(trip: &Trip, id: Id) -> usize {
    trip.days.iter().filter(|d| d.stop == Some(id)).map(|d| trip.day_items(d.id).len()).sum()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Choice {
    pub question: String,
    pub answers: Vec<String>,
}

impl Choice {
    pub fn checked(self) -> Result<Choice, String> {
        let q = one_line(&self.question);
        if q.is_empty() || q.chars().count() > MAX_QUESTION {
            return Err(format!("The question must be 1 to {MAX_QUESTION} characters."));
        }
        let answers: Vec<String> = self.answers.iter().map(|a| one_line(a)).filter(|a| !a.is_empty()).collect();
        if !(2..=4).contains(&answers.len()) {
            return Err("A question needs two to four answers.".into());
        }
        if answers.iter().any(|a| a.chars().count() > MAX_ANSWER) {
            return Err(format!("Each answer must be at most {MAX_ANSWER} characters."));
        }
        Ok(Choice { question: q, answers })
    }
}

/// The whole answer of an agent that cannot call Tabidachi's tools (a
/// Hermes agent): one fenced `tabidachi` JSON block.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Answer {
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub ideas: Vec<IdeaDraft>,
    #[serde(default)]
    pub changes: Vec<Change>,
    #[serde(default)]
    pub question: Option<Choice>,
}

pub const FENCE: &str = "```tabidachi";

/// The last fenced `tabidachi` block of a reply: None when there is none,
/// an error when there is one that does not read.
pub fn answer_in(text: &str) -> Option<Result<Answer, String>> {
    let start = text.rfind(FENCE)?;
    let body = &text[start + FENCE.len()..];
    let end = body.find("```").unwrap_or(body.len());
    Some(
        serde_json::from_str::<Answer>(body[..end].trim())
            .map_err(|e| format!("The tabidachi block does not read: {e}")),
    )
}

/// The reply without its fenced block, for the panel.
pub fn prose_of(text: &str) -> String {
    match text.rfind(FENCE) {
        Some(start) => {
            let rest = &text[start + FENCE.len()..];
            let after = rest.find("```").map(|e| &rest[e + 3..]).unwrap_or("");
            format!("{}{}", &text[..start], after).trim().to_string()
        }
        None => text.trim().to_string(),
    }
}

fn one_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn has_placeholder(ctx: &Context, s: &str) -> bool {
    ctx.placeholders.iter().any(|p| s.contains(p.as_str()))
}

fn bounded(field: &str, s: &str, max: usize, required: bool) -> Result<String, String> {
    let s = s.trim();
    if required && s.is_empty() {
        return Err(format!("The {field} can't be empty."));
    }
    if s.chars().count() > max {
        return Err(format!("The {field} is longer than {max} characters."));
    }
    Ok(s.to_string())
}

/// Ideas checked one by one: the good ones, and the reasons for the others
/// by their position in the call.
pub fn ideas(ctx: &Context, drafts: &[IdeaDraft]) -> (Vec<Idea>, Vec<(usize, String)>) {
    let mut good = Vec::new();
    let mut bad = Vec::new();
    if drafts.len() > MAX_IDEAS {
        bad.push((MAX_IDEAS, format!("At most {MAX_IDEAS} ideas at a time; the rest were left out.")));
    }
    for (n, d) in drafts.iter().take(MAX_IDEAS).enumerate() {
        match idea(ctx, d) {
            Ok(i) => good.push(i),
            Err(e) => bad.push((n, e)),
        }
    }
    (good, bad)
}

fn idea(ctx: &Context, d: &IdeaDraft) -> Result<Idea, String> {
    let stop = match d.stop.as_deref().filter(|s| !s.trim().is_empty()) {
        Some(h) => ctx.handles.get(h, Node::Stop).ok_or_else(|| format!("{h} is not a stop."))?,
        None => ctx.stop.ok_or("Name the stop the idea is for (s1, s2, ...).")?,
    };
    let title = bounded("title", &d.title, MAX_IDEA_TITLE, true)?;
    let why = bounded("why", &d.why, MAX_WHY, false)?;
    let notes = bounded("notes", &d.notes, MAX_IDEA_NOTES, false)?;
    if [&title, &why, &notes].iter().any(|s| has_placeholder(ctx, s)) {
        return Err("Ideas can't hold a hidden value's placeholder.".into());
    }
    if d.minutes.is_some_and(|m| m == 0 || m > 24 * 60) {
        return Err("Minutes must be between 1 and 1440.".into());
    }
    Ok(Idea {
        stop,
        title,
        kind: d.kind,
        why,
        minutes: d.minutes,
        notes,
        place: d.place.as_deref().and_then(PlaceHint::parse),
    })
}

/// Changes resolved and tried in order against a copy of the trip. Each
/// accepted change keeps its ops (with the new ids already made, so
/// accepting later adds the same plans); a refused one has its reason.
/// `place_of` gives the place found for a hint, if any; a name that was
/// not found leaves the plan without a place, an unknown OSM reference is
/// refused.
pub fn changes(
    trip: &Trip,
    ctx: &Context,
    list: &[Change],
    place_of: &dyn Fn(&PlaceHint) -> Option<Id>,
    env: &mut Env,
) -> (Vec<Planned>, Vec<(usize, String)>) {
    let mut work = trip.clone();
    let mut good: Vec<Planned> = Vec::new();
    let mut bad = Vec::new();
    let mut new: NewStops = HashMap::new();
    let mut adds = 0;
    if list.len() > MAX_CHANGES {
        bad.push((MAX_CHANGES, format!("At most {MAX_CHANGES} changes at a time; the rest were left out.")));
    }
    for (n, c) in list.iter().take(MAX_CHANGES).enumerate() {
        // Handles count every add_stop in order, refused or not, so the
        // agent's n2 is always its second add_stop.
        let handle = matches!(c, Change::AddStop { .. }).then(|| {
            adds += 1;
            format!("n{adds}")
        });
        let planned = match plan(&work, ctx, c, place_of, &new, env) {
            Ok(p) => p,
            Err(e) => {
                bad.push((n, e));
                continue;
            }
        };
        match ops::apply_all(&mut work, &planned.ops, env) {
            Ok(()) => {
                if let (Some(h), Some(Op::AddStop { id, .. })) = (handle, planned.ops.first()) {
                    new.insert(h, (*id, good.len()));
                }
                good.push(planned);
            }
            Err(e) => bad.push((n, e.0)),
        }
    }
    (good, bad)
}

fn plan(
    trip: &Trip,
    ctx: &Context,
    c: &Change,
    place_of: &dyn Fn(&PlaceHint) -> Option<Id>,
    new: &NewStops,
    env: &mut Env,
) -> Result<Planned, String> {
    // A stop: one of the context's, or one this proposal adds.
    let stop_id = |h: &str| -> Result<(Id, Option<usize>), String> {
        if let Some(id) = ctx.handles.get(h, Node::Stop) {
            return trip
                .stop(id)
                .filter(|s| !s.deleted)
                .map(|_| (id, None))
                .ok_or_else(|| format!("{h} is no longer there."));
        }
        let key = h.trim().trim_start_matches('#').to_ascii_lowercase();
        match new.get(&key) {
            Some((id, at)) => Ok((*id, Some(*at))),
            None if key.starts_with('n') => Err(format!("{h} was not added, so it can't be used.")),
            None => Err(format!("{h} is not a stop.")),
        }
    };
    let stop_name = |id: Id| trip.stop(id).map(|s| s.name.trim().to_string()).unwrap_or_default();
    let needs = |deps: &[Option<usize>]| -> Vec<usize> {
        let mut v: Vec<usize> = deps.iter().flatten().copied().collect();
        v.sort_unstable();
        v.dedup();
        v
    };
    let nights_text = |n: u16| format!("{n} night{}", if n == 1 { "" } else { "s" });
    let day = |h: &str| ctx.handles.get(h, Node::Day).ok_or_else(|| format!("{h} is not a day."));
    let plan_id = |h: &str| -> Result<Id, String> {
        let id = ctx.handles.get(h, Node::Item).ok_or_else(|| format!("{h} is not a plan."))?;
        let it = trip.item(id).filter(|i| !i.deleted).ok_or_else(|| format!("{h} is no longer there."))?;
        if it.kind == Kind::Transit
            || it.booking.as_ref().is_some_and(|b| matches!(b.status, BookingStatus::Booked | BookingStatus::Held))
        {
            return Err(format!("{h} is booked or a journey; it stays as the traveler made it."));
        }
        Ok(id)
    };
    let name = |h: &str| ctx.handles.get(h, Node::Day).and_then(|d| trip.day(d)).map(|d| d.index + 1);
    let title_of = |id: Id| trip.item(id).map(|i| i.title.clone()).unwrap_or_default();
    let check_text = |s: &str| -> Result<(), String> {
        if has_placeholder(ctx, s) {
            Err("Changes can't write a hidden value's placeholder into the trip.".into())
        } else {
            Ok(())
        }
    };
    let place = |hint: Option<PlaceHint>| -> Result<Option<Id>, String> {
        match hint {
            None => Ok(None),
            Some(h) => match (place_of(&h), h) {
                (Some(p), _) => Ok(Some(p)),
                (None, PlaceHint::Osm { osm_type, osm_id }) => {
                    Err(format!("osm:{osm_type}/{osm_id} is not a place places_near gave; name the place instead."))
                }
                // A name nobody could find: the plan goes in without a place.
                (None, PlaceHint::Name { .. }) => Ok(None),
            },
        }
    };
    match c {
        Change::AddPlan { day: dh, kind, title, start, end, duration_min, notes, optional, .. } => {
            if *kind == Kind::Transit {
                return Err("Journeys are added by the traveler; propose an activity, meal or note.".into());
            }
            check_text(title)?;
            check_text(notes)?;
            let d = day(dh)?;
            let id = (env.new_id)();
            let mut ops = vec![Op::AddItem {
                id,
                day: d,
                kind: *kind,
                title: title.clone(),
                start: *start,
                end: *end,
                place: place(c.place())?,
                notes: notes.clone(),
                optional: *optional,
                legs: Vec::new(),
            }];
            if duration_min.is_some() {
                ops.push(Op::SetItem(ItemPatch { id, duration_min: Some(*duration_min), ..ItemPatch::default() }));
            }
            let at = start.map(|t| format!(" at {}", t.strftime("%H:%M"))).unwrap_or_default();
            let text = format!("Add \"{}\" to day {}{at}", title.trim(), name(dh).unwrap_or(0));
            Ok(Planned { text, ops, needs: Vec::new() })
        }
        Change::EditPlan { plan: ph, kind, title, start, end, duration_min, notes, optional, .. } => {
            let id = plan_id(ph)?;
            if *kind == Some(Kind::Transit) {
                return Err("A plan can't be turned into a journey.".into());
            }
            for s in [title.as_deref(), notes.as_deref()].into_iter().flatten() {
                check_text(s)?;
            }
            let patch = ItemPatch {
                id,
                kind: *kind,
                title: title.clone(),
                start: *start,
                end: *end,
                duration_min: *duration_min,
                place: place(c.place())?.map(Some),
                notes: notes.clone(),
                optional: *optional,
                ..ItemPatch::default()
            };
            if patch == (ItemPatch { id, ..ItemPatch::default() }) {
                return Err(format!("The edit of {ph} changes nothing."));
            }
            Ok(Planned {
                text: format!("Change \"{}\"", title_of(id)),
                ops: vec![Op::SetItem(patch)],
                needs: Vec::new(),
            })
        }
        Change::MovePlan { plan: ph, day: dh, after } => {
            let id = plan_id(ph)?;
            let d = day(dh)?;
            let after = match after.as_deref().filter(|a| !a.trim().is_empty()) {
                Some(a) => Some(ctx.handles.get(a, Node::Item).ok_or_else(|| format!("{a} is not a plan."))?),
                None => None,
            };
            Ok(Planned {
                text: format!("Move \"{}\" to day {}", title_of(id), name(dh).unwrap_or(0)),
                ops: vec![Op::MoveItem { id, day: d, after }],
                needs: Vec::new(),
            })
        }
        Change::RemovePlan { plan: ph } => {
            let id = plan_id(ph)?;
            Ok(Planned {
                text: format!("Remove \"{}\"", title_of(id)),
                ops: vec![Op::RemoveItem { id }],
                needs: Vec::new(),
            })
        }
        Change::SetDay { day: dh, label, notes } => {
            let d = day(dh)?;
            if label.is_none() && notes.is_none() {
                return Err(format!("The change of {dh} changes nothing."));
            }
            for s in [label.as_deref(), notes.as_deref()].into_iter().flatten() {
                check_text(s)?;
            }
            let what = match (label, notes) {
                (Some(_), Some(_)) => "name and notes",
                (Some(_), None) => "name",
                _ => "notes",
            };
            Ok(Planned {
                text: format!("Change the {what} of day {}", name(dh).unwrap_or(0)),
                ops: vec![Op::SetDay { id: d, label: label.clone(), notes: notes.clone() }],
                needs: Vec::new(),
            })
        }
        Change::AddStop { name, nights, after, .. } => {
            if name.trim().is_empty() {
                return Err("A new stop needs a name.".into());
            }
            check_text(name)?;
            if *nights > MAX_STOP_NIGHTS {
                return Err(format!("A proposed stop has at most {MAX_STOP_NIGHTS} nights."));
            }
            let id = (env.new_id)();
            let place = place(c.place())?;
            let after = after.as_deref().map(str::trim).filter(|a| !a.is_empty());
            let (ops, dep, at) = match after {
                Some(a) if a.eq_ignore_ascii_case("start") => (
                    vec![
                        Op::AddStop { id, name: name.clone(), place, nights: *nights, tz: None, after: None },
                        Op::MoveStop { id, after: None },
                    ],
                    None,
                    " at the start".to_string(),
                ),
                Some(a) => {
                    let (prev, dep) = stop_id(a)?;
                    (
                        vec![Op::AddStop {
                            id,
                            name: name.clone(),
                            place,
                            nights: *nights,
                            tz: None,
                            after: Some(prev),
                        }],
                        dep,
                        format!(" after {}", stop_name(prev)),
                    )
                }
                None => (
                    vec![Op::AddStop { id, name: name.clone(), place, nights: *nights, tz: None, after: None }],
                    None,
                    " at the end".to_string(),
                ),
            };
            Ok(Planned {
                text: format!("Add {}, {}{at}", name.trim(), nights_text(*nights)),
                ops,
                needs: needs(&[dep]),
            })
        }
        Change::SetNights { stop, nights } => {
            let (id, dep) = stop_id(stop)?;
            if let Some(why) = held_stay(trip, id) {
                return Err(why);
            }
            let now = trip.stop(id).map(|s| s.nights).unwrap_or(0);
            if now == *nights {
                return Err(format!("{stop} already has {}.", nights_text(now)));
            }
            if *nights > MAX_STOP_NIGHTS {
                return Err(format!("A stop gets at most {MAX_STOP_NIGHTS} nights from a proposal."));
            }
            Ok(Planned {
                text: format!("{}: {now} to {}", stop_name(id), nights_text(*nights)),
                ops: vec![Op::SetStop { id, name: None, place: None, nights: Some(*nights), tz: None }],
                needs: needs(&[dep]),
            })
        }
        Change::MoveStop { stop, after } => {
            let (id, dep) = stop_id(stop)?;
            if let Some(why) = held_stay(trip, id) {
                return Err(why);
            }
            let (to, dep2, at) = if after.trim().eq_ignore_ascii_case("start") {
                (None, None, "to the start".to_string())
            } else {
                let (a, d) = stop_id(after)?;
                if a == id {
                    return Err(format!("{stop} can't move after itself."));
                }
                (Some(a), d, format!("after {}", stop_name(a)))
            };
            Ok(Planned {
                text: format!("Move {} {at}", stop_name(id)),
                ops: vec![Op::MoveStop { id, after: to }],
                needs: needs(&[dep, dep2]),
            })
        }
        Change::RemoveStop { stop } => {
            let (id, dep) = stop_id(stop)?;
            if let Some(why) = held_stay(trip, id) {
                return Err(why);
            }
            let n = plans_on(trip, id);
            if n > 0 {
                return Err(format!(
                    "{} has {n} plan{} on its days; the traveler removes stops with plans.",
                    stop_name(id),
                    if n == 1 { "" } else { "s" }
                ));
            }
            Ok(Planned {
                text: format!("Remove {}", stop_name(id)),
                ops: vec![Op::RemoveStop { id }],
                needs: needs(&[dep]),
            })
        }
    }
}
