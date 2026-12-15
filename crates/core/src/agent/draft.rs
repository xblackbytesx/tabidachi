//! Drafts (AGENTS.md, milestone 7): a first route with days, built from
//! the ideas the traveler wants, inside the trip's bounds. The context
//! gives the agent the wanted ideas grouped into areas by distance, so a
//! small model starts from geography; the checks here say what a draft
//! must keep: the fixed days, the trip's length, and every wanted idea on
//! a day or named as left out.

use std::collections::HashMap;
use std::fmt::Write;

use super::context::{Input, day_date, place_text, quote};
use super::{IdeaBrief, PlaceBrief, km, km_text};
use crate::brief::Fixed;
use crate::trip::{BookingStatus, Id, Kind, Trip};

/// Planned time a day may hold, in minutes (about nine hours).
pub const DAY_MINUTES: u32 = 540;
/// Ideas closer than this to one of an area's ideas join that area.
pub const AREA_KM: f64 = 50.0;
/// Time counted for an idea or plan without a typical time.
pub const DEFAULT_MINUTES: u16 = 90;
/// Areas the context names; the rest are folded into the last.
pub const MAX_AREAS: usize = 10;

/// The ideas a draft is built from: wanted, for the whole trip.
pub fn wanted(ideas: &[IdeaBrief]) -> Vec<&IdeaBrief> {
    ideas.iter().filter(|i| i.stop.is_none() && i.status == "kept").collect()
}

fn at(places: &HashMap<Id, PlaceBrief>, p: Option<Id>) -> Option<(f64, f64)> {
    let p = places.get(&p?)?;
    Some((p.lat?, p.lon?))
}

/// Whether a fixed day is already kept by the trip: its nights all belong
/// to one stop that is that place (or has a held stay), or, for a plan,
/// that date holds it.
pub fn fixed_on_trip(trip: &Trip, _places: &HashMap<Id, PlaceBrief>, f: &Fixed) -> bool {
    let days = trip.ordered_days();
    let day_on = |date: jiff::civil::Date| days.iter().find(|d| trip.date_of(d) == Some(date)).copied();
    let same = |a: &str, b: &str| !a.trim().is_empty() && a.trim().eq_ignore_ascii_case(b.trim());
    if f.nights == 0 {
        let Some(d) = day_on(f.date) else { return false };
        return trip
            .day_items(d.id)
            .iter()
            .any(|i| same(&i.title, &f.what) || (f.place.is_some() && i.place == f.place));
    }
    let mut stop = None;
    let mut date = f.date;
    for _ in 0..f.nights {
        let Some(d) = day_on(date) else { return false };
        let Some(s) = d.stop else { return false };
        if stop.is_some_and(|x| x != s) {
            return false;
        }
        stop = Some(s);
        let Ok(next) = date.checked_add(jiff::Span::new().days(1)) else { return false };
        date = next;
    }
    let Some(s) = stop.and_then(|s| trip.stop(s)) else { return false };
    (f.place.is_some() && s.place == f.place)
        || same(&s.name, &f.place_name)
        || s.stay.as_ref().is_some_and(|st| {
            matches!(st.booking.status, BookingStatus::Held | BookingStatus::Booked) && same(&st.name, &f.what)
        })
}

/// Groups of points closer than `AREA_KM` to each other (single linkage),
/// in the order of their first member; points without a place are left
/// out by the caller.
pub fn areas(points: &[(f64, f64)]) -> Vec<Vec<usize>> {
    let n = points.len();
    let mut group: Vec<usize> = (0..n).collect();
    fn root(g: &mut [usize], mut x: usize) -> usize {
        while g[x] != x {
            g[x] = g[g[x]];
            x = g[x];
        }
        x
    }
    for a in 0..n {
        for b in a + 1..n {
            if km(points[a], points[b]) <= AREA_KM {
                let (ra, rb) = (root(&mut group, a), root(&mut group, b));
                if ra != rb {
                    group[ra.max(rb)] = ra.min(rb);
                }
            }
        }
    }
    let mut out: Vec<Vec<usize>> = Vec::new();
    let mut seen: HashMap<usize, usize> = HashMap::new();
    for x in 0..n {
        let r = root(&mut group, x);
        match seen.get(&r) {
            Some(&k) => out[k].push(x),
            None => {
                seen.insert(r, out.len());
                out.push(vec![x]);
            }
        }
    }
    if out.len() > MAX_AREAS {
        let rest: Vec<usize> = out.drain(MAX_AREAS - 1..).flatten().collect();
        out.push(rest);
    }
    out
}

fn center(points: &[(f64, f64)]) -> (f64, f64) {
    let n = points.len().max(1) as f64;
    let (a, b) = points.iter().fold((0.0, 0.0), |(x, y), p| (x + p.0, y + p.1));
    (a / n, b / n)
}

fn letter(k: usize) -> char {
    (b'A' + (k as u8 % 26)) as char
}

/// The wanted ideas, their areas and the distances between areas, for a
/// draft's context.
/// Maybe ideas for the whole trip: liked, kept for later; a draft may use
/// one as a backup on a day with room (milestone 7 additions).
pub fn maybe_section(t: &mut String, input: &Input, h: &dyn Fn(Id) -> String) {
    let maybe: Vec<&IdeaBrief> = input.ideas.iter().filter(|i| i.stop.is_none() && i.status == "maybe").collect();
    if maybe.is_empty() {
        return;
    }
    let _ = writeln!(t, "\nMaybe ideas, backups (only on a day with room, close by; never instead of a wanted one):");
    for i in maybe {
        let place = i
            .place
            .and_then(|p| input.places.get(&p))
            .map(|p| place_text(p, true, &i.title))
            .unwrap_or_else(|| " (no place known)".into());
        let mins = i.minutes.map(|m| format!(", about {m} min")).unwrap_or_default();
        let _ = writeln!(t, "- {} {} ({}{mins}){place}", h(i.id), quote(&i.title), i.kind.label().to_lowercase());
    }
}

pub fn wanted_section(t: &mut String, trip: &Trip, input: &Input, h: &dyn Fn(Id) -> String) {
    let wanted = wanted(input.ideas);
    if wanted.is_empty() {
        let _ = writeln!(t, "\nWanted ideas: none yet.");
        return;
    }
    let _ =
        writeln!(t, "\nWanted ideas, to build the draft from (each goes on a day with place_idea, or into left_out):");
    for i in &wanted {
        let place = i
            .place
            .and_then(|p| input.places.get(&p))
            .map(|p| place_text(p, true, &i.title))
            .unwrap_or_else(|| " (no place known)".into());
        let mins = i.minutes.map(|m| format!(", about {m} min")).unwrap_or_default();
        let _ = writeln!(t, "- {} {} ({}{mins}){place}", h(i.id), quote(&i.title), i.kind.label().to_lowercase());
    }
    let located: Vec<(&IdeaBrief, (f64, f64))> =
        wanted.iter().filter_map(|i| at(input.places, i.place).map(|p| (*i, p))).collect();
    if located.is_empty() {
        return;
    }
    let pts: Vec<(f64, f64)> = located.iter().map(|x| x.1).collect();
    let groups = areas(&pts);
    let start = at(input.places, trip.home);
    let finish = at(input.places, trip.end_place).or(start);
    let centers: Vec<(f64, f64)> =
        groups.iter().map(|g| center(&g.iter().map(|&k| pts[k]).collect::<Vec<_>>())).collect();
    let _ =
        writeln!(t, "\nAreas (wanted ideas within about {AREA_KM:.0} km of each other; one base can cover an area):");
    for (k, g) in groups.iter().enumerate() {
        let names: Vec<String> = g.iter().map(|&x| h(located[x].0.id)).collect();
        let minutes: u32 = g.iter().map(|&x| u32::from(located[x].0.minutes.unwrap_or(DEFAULT_MINUTES))).sum::<u32>();
        let c = centers[k];
        let mut line = format!(
            "- Area {}: {} (around {:.2}, {:.2}; about {} hours of visits)",
            letter(k),
            names.join(", "),
            c.0,
            c.1,
            minutes.div_ceil(60)
        );
        if let Some(s) = start {
            let _ = write!(line, "; {} from the start", km_text(km(s, c)));
        }
        if let Some(f) = finish
            && finish != start
        {
            let _ = write!(line, ", {} from the end", km_text(km(f, c)));
        }
        let _ = writeln!(t, "{line}");
    }
    if centers.len() > 1 {
        let mut pairs = Vec::new();
        for a in 0..centers.len() {
            for b in a + 1..centers.len() {
                pairs.push(format!("{}-{} {}", letter(a), letter(b), km_text(km(centers[a], centers[b]))));
            }
        }
        let _ = writeln!(t, "Between areas: {}.", pairs.join("; "));
    }
}

/// Planned minutes on a day: plans' durations (or their times), journeys
/// and notes left out.
pub fn day_minutes(trip: &Trip, day: Id) -> u32 {
    trip.day_items(day)
        .iter()
        .filter(|i| !matches!(i.kind, Kind::Transit | Kind::Note))
        .map(|i| {
            let span = match (i.start, i.end) {
                (Some(a), Some(b)) if b > a => {
                    let m = (b.hour() as i32 * 60 + b.minute() as i32) - (a.hour() as i32 * 60 + a.minute() as i32);
                    Some(m as u32)
                }
                _ => None,
            };
            i.duration_min.map(u32::from).or(span).unwrap_or(u32::from(DEFAULT_MINUTES))
        })
        .sum()
}

/// What a draft, applied to `trip`, does not keep. Fixed days and the
/// trip's length are hard (the draft is not saved); `missing` are wanted
/// ideas neither placed nor left out.
#[derive(Debug, Default, PartialEq)]
pub struct Problems {
    pub hard: Vec<String>,
    pub missing: Vec<Id>,
}

pub fn problems(
    trip: &Trip,
    places: &HashMap<Id, PlaceBrief>,
    wanted: &[Id],
    placed: &[Id],
    left_out: &[Id],
) -> Problems {
    let mut p = Problems::default();
    for (n, f) in trip.brief.fixed.iter().enumerate() {
        if trip.start_date.is_none() {
            p.hard.push("The trip has no start date, so fixed days can't be placed; ask the traveler for it.".into());
            break;
        }
        if !fixed_on_trip(trip, places, f) {
            let len = match f.nights {
                0 => format!("a plan on {}", day_date(f.date)),
                k => format!("{k} night{} from {}", if k == 1 { "" } else { "s" }, day_date(f.date)),
            };
            p.hard.push(format!(
                "f{} ({len} in {}) is not kept: give it a stop with fixed \"f{}\" (or an add_plan with fixed \"f{}\") on exactly those dates.",
                n + 1,
                f.place_name,
                n + 1,
                n + 1
            ));
        }
    }
    if let Some(want) = trip.brief.nights_from(trip.start_date) {
        let have = trip.nights();
        if have != u32::from(want) {
            p.hard.push(format!(
                "The draft has {have} nights; the trip has {want} (its start and end dates). Give the stops {want} nights in all."
            ));
        }
    }
    p.missing = wanted.iter().filter(|w| !placed.contains(w) && !left_out.contains(w)).copied().collect();
    p
}
