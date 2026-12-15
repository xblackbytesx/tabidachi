//! The Route tab (milestone 5): the stops in order with their nights, the
//! distances between them, the totals against the brief, and the route on
//! a map. Proposed route changes are laid over it by the desk.

use std::collections::HashMap;

use tabidachi_core::agent::{PlaceBrief, context::anchor, km, km_text};
use tabidachi_core::trip::BookingStatus;
use uuid::Uuid;

use super::tripview::{Inputs, MapView, PlaceField, StopView};
use crate::maps;

/// A proposed route change, shown where it lands.
pub struct RouteGhost {
    pub proposal: Uuid,
    pub n: usize,
    /// add, nights, move or remove
    pub kind: &'static str,
    pub text: String,
    pub agent: String,
    /// Why it no longer applies, when it does not.
    pub problem: Option<String>,
    /// The change to accept first, when it uses a stop not yet added.
    pub waits: Option<String>,
}

pub struct RouteRow {
    pub id: Uuid,
    /// Stop number; 0 on a proposed stop.
    pub number: usize,
    pub name: String,
    pub nights: u16,
    pub nights_label: String,
    pub dates: String,
    pub accent: String,
    /// "Hotel Gion · booked", or empty.
    pub stay: String,
    /// A booked or held stay: its nights and place stay as made.
    pub held: bool,
    /// "5 plans", or empty.
    pub plans: String,
    /// "about 370 km from Kyoto", or empty.
    pub leg: String,
    pub version: i64,
    pub earlier_after: Option<Option<Uuid>>,
    pub later_after: Option<Uuid>,
    /// On a proposed stop: the change that adds it.
    pub ghost: Option<RouteGhost>,
    /// On a stop: proposed changes to it.
    pub marks: Vec<RouteGhost>,
}

impl RouteRow {
    pub fn can_shrink(&self) -> bool {
        self.nights > 0 && !self.held
    }

    pub fn can_grow(&self) -> bool {
        self.nights < 365 && !self.held
    }

    pub fn fewer(&self) -> u16 {
        self.nights.saturating_sub(1)
    }

    pub fn more(&self) -> u16 {
        self.nights.saturating_add(1).min(365)
    }

    pub fn removing(&self) -> bool {
        self.marks.iter().any(|m| m.kind == "remove")
    }
}

pub struct Fit {
    pub ok: bool,
    pub text: String,
}

#[derive(Default)]
pub struct RouteView {
    pub rows: Vec<RouteRow>,
    /// "3 stops · 11 nights".
    pub totals: String,
    pub fit: Option<Fit>,
    pub brief: Vec<String>,
    /// Home's town, or empty.
    pub home: String,
    /// Where the trip ends when not at home (milestone 7), or empty.
    pub end: String,
    pub home_field: Option<PlaceField>,
    /// "about 9,300 km from home" to the first stop, and back.
    pub home_legs: (String, String),
    pub map: Option<MapView>,
}

impl RouteView {
    pub fn has_brief(&self) -> bool {
        !self.brief.is_empty()
    }

    pub fn has_ghosts(&self) -> bool {
        self.rows.iter().any(|r| r.ghost.is_some() || !r.marks.is_empty())
    }
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// The route as the Route tab shows it, from the stops the itinerary built.
pub fn build(x: &Inputs, stops: &[StopView], accent: [u8; 3]) -> RouteView {
    let t = x.trip;
    let places: HashMap<Uuid, PlaceBrief> = x
        .places
        .iter()
        .map(|(id, p)| {
            (*id, PlaceBrief { name: p.name.clone(), area: p.area.clone(), lat: Some(p.lat), lon: Some(p.lon) })
        })
        .collect();
    let home = t.home.and_then(|h| x.places.get(&h));
    let home_at = home.map(|p| (p.lat, p.lon));
    let mut prev: Option<((f64, f64), String)> = home_at.map(|a| (a, "home".to_string()));
    let mut rows = Vec::with_capacity(stops.len());
    let mut pins = Vec::new();
    if let Some((lat, lon)) = home_at {
        pins.push(maps::Pin { lat, lon, mark: maps::Mark::Home });
    }
    let mut last_at = None;
    for (n, sv) in stops.iter().enumerate() {
        let Some(s) = t.stop(sv.id) else { continue };
        let at = anchor(t, &places, s.id);
        let leg = match (&prev, at) {
            (Some((a, what)), Some(b)) => format!("{} from {what}", km_text(km(*a, b))),
            _ => String::new(),
        };
        if let Some(b) = at {
            prev = Some((b, s.name.trim().to_string()));
            last_at = Some(b);
            pins.push(maps::Pin { lat: b.0, lon: b.1, mark: maps::Mark::Number(n as u16 + 1) });
        }
        let plans: usize = t.days.iter().filter(|d| d.stop == Some(s.id)).map(|d| t.day_items(d.id).len()).sum();
        let stay = s.stay.as_ref().map(|st| {
            let name = if st.name.trim().is_empty() { "A stay" } else { st.name.trim() };
            format!("{name} · {}", st.booking.status.label().to_lowercase())
        });
        rows.push(RouteRow {
            id: s.id,
            number: sv.number,
            name: sv.name.clone(),
            nights: s.nights,
            nights_label: sv.nights_label.clone(),
            dates: sv.dates.clone(),
            accent: sv.accent.clone(),
            stay: stay.unwrap_or_default(),
            held: s
                .stay
                .as_ref()
                .is_some_and(|st| matches!(st.booking.status, BookingStatus::Booked | BookingStatus::Held)),
            plans: if plans == 0 { String::new() } else { plural(plans, "plan", "plans") },
            leg,
            version: sv.version,
            earlier_after: sv.earlier_after,
            later_after: sv.later_after,
            ghost: None,
            marks: Vec::new(),
        });
    }
    let end = t.end_place.and_then(|e| x.places.get(&e));
    let end_at = end.map(|p| (p.lat, p.lon)).or(home_at);
    if let Some((lat, lon)) = end_at
        && pins.len() > 1
    {
        pins.push(maps::Pin { lat, lon, mark: maps::Mark::Home });
    }
    let back = if end.is_some() { "to the end" } else { "back" };
    let home_legs = match (home_at, end_at, stops.is_empty()) {
        (h, e, false) => {
            let first = rows.iter().find_map(|r| anchor(t, &places, r.id));
            (
                h.zip(first).map(|(h, f)| format!("{} to {}", km_text(km(h, f)), rows[0].name)).unwrap_or_default(),
                e.zip(last_at).map(|(e, l)| format!("{} {back}", km_text(km(l, e)))).unwrap_or_default(),
            )
        }
        _ => Default::default(),
    };
    let nights: u32 = t.route().iter().map(|s| u32::from(s.nights)).sum();
    let totals = if rows.is_empty() {
        "No stops yet".to_string()
    } else {
        format!("{} · {}", plural(rows.len(), "stop", "stops"), plural(nights as usize, "night", "nights"))
    };
    let fit = t.brief.fits(nights).map(|ok| Fit {
        ok,
        text: if ok {
            format!("Fits the brief: {}.", t.brief.length())
        } else {
            format!("The brief asks for {}.", t.brief.length())
        },
    });
    let map = (x.maps && !pins.is_empty() && !stops.is_empty()).then(|| {
        let spec = maps::Spec { width: maps::ROUTE.0, height: maps::ROUTE.1, pins, accent, path: true };
        MapView { key: spec.key(), spec }
    });
    RouteView {
        rows,
        totals,
        fit,
        brief: t.brief.lines(),
        home: home.map(|p| if p.area.trim().is_empty() { p.name.clone() } else { p.area.clone() }).unwrap_or_default(),
        end: end.map(|p| if p.area.trim().is_empty() { p.name.clone() } else { p.area.clone() }).unwrap_or_default(),
        home_field: x.surface.editable.then(|| PlaceField {
            trip: t.id,
            owner: "trip".into(),
            current: home.map(|p| p.label()).unwrap_or_default(),
            target: "#itinerary",
            swap: "outerHTML",
        }),
        home_legs,
        map,
    }
}
