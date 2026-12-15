//! The Wishlist tab (AGENTS.md, milestone 7): the trip's bounds (where it
//! starts and ends, its dates, the fixed days), the ideas for the whole
//! trip marked Want or Not for us, a map of them, and "Build a draft".

use uuid::Uuid;

use super::tripview::{Inputs, MapView, PlaceField, plural};
use crate::maps;

pub struct FixedView {
    /// Its position in the brief, for Remove.
    pub n: usize,
    pub text: String,
    /// Already kept by the route.
    pub on_trip: bool,
}

#[derive(Default)]
pub struct BoundsView {
    /// The start's place, or empty.
    pub start: String,
    pub start_date: String,
    pub start_value: String,
    /// The end's place; empty when the trip ends where it starts.
    pub end: String,
    pub end_date: String,
    pub end_value: String,
    /// "17 nights", from the two dates.
    pub length: String,
    pub fixed: Vec<FixedView>,
    /// "2 adults and 2 children (7 and 11)", or empty; and its fields.
    pub who: String,
    pub adults_value: String,
    pub children_value: String,
    pub ages_value: String,
    /// The brief's lists, joined: "Whale watching; Butchart Gardens".
    pub must_see: String,
    pub nice_to_see: String,
    pub start_field: Option<PlaceField>,
    pub end_field: Option<PlaceField>,
    /// The start, the end and the fixed days on the map.
    pub pins: Vec<maps::Pin>,
}

impl BoundsView {
    pub fn is_empty(&self) -> bool {
        self.start.is_empty()
            && self.start_date.is_empty()
            && self.end.is_empty()
            && self.fixed.is_empty()
            && self.who.is_empty()
            && self.must_see.is_empty()
            && self.nice_to_see.is_empty()
    }
}

/// An idea for the whole trip, as the Wishlist shows it.
pub struct WishCard {
    pub id: Uuid,
    /// Its marker's number on the map, when it has a place.
    pub number: Option<usize>,
    pub title: String,
    pub kind: &'static str,
    pub why: String,
    pub minutes: String,
    pub notes: String,
    pub place: String,
    pub image: Option<Uuid>,
    pub source: String,
    pub link: Option<Link>,
    pub tickets: &'static str,
    /// Tickets needed: the chip stands out.
    pub tickets_needed: bool,
    pub tickets_note: String,
    pub wanted: bool,
}

/// Similar ideas together, under the agent's label or their kind.
pub struct WishGroup {
    pub label: String,
    pub cards: Vec<WishCard>,
}

/// The label a trip idea is grouped under: the agent's, or one from its
/// kind when it gave none.
pub fn group_label(c: &crate::desk::ideas::Card) -> String {
    let own = c.group.trim();
    if !own.is_empty() {
        return own.to_string();
    }
    use tabidachi_core::agent::IdeaKind as K;
    match c.kind {
        K::Sight => "Sights",
        K::Activity => "Activities",
        K::Food => "Food",
        K::DayTrip => "Day trips",
        K::Shop => "Shops",
        K::Other => "Other ideas",
    }
    .to_string()
}

/// Two labels name the same group when they match without case.
pub fn same_group(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

/// An official page: the address and the host it shows as.
pub struct Link {
    pub url: String,
    pub host: String,
}

impl Link {
    pub fn of(url: &str) -> Option<Link> {
        let url = tabidachi_core::agent::proposal::clean_url(url);
        let host = url.strip_prefix("https://")?.split(['/', '?', '#']).next()?.trim_start_matches("www.").to_string();
        (!host.is_empty()).then_some(Link { url, host })
    }
}

#[derive(Default)]
pub struct WishlistView {
    /// Undecided and wanted ideas, by group, in the order they came.
    pub groups: Vec<WishGroup>,
    /// Liked, kept for later (milestone 7 additions).
    pub maybe: Vec<WishCard>,
    pub wanted: usize,
    pub undecided: usize,
    /// Trip ideas already on a day: the empty board says where they went.
    pub placed: usize,
    pub map: Option<MapView>,
}

impl WishlistView {
    pub fn can_draft(&self) -> bool {
        self.wanted > 0
    }

    pub fn is_empty(&self) -> bool {
        self.groups.is_empty() && self.maybe.is_empty()
    }

    /// Headings only help when there is more than one group.
    pub fn grouped(&self) -> bool {
        self.groups.len() > 1
    }
}

fn day_text(d: jiff::civil::Date) -> String {
    d.strftime("%a %-d %b %Y").to_string()
}

/// The bounds from the trip, for the Wishlist's panel.
pub fn bounds(x: &Inputs) -> BoundsView {
    let t = x.trip;
    let place = |p: Option<Uuid>| p.and_then(|p| x.places.get(&p));
    let start = place(t.home);
    let end = place(t.end_place);
    let mut pins = Vec::new();
    if let Some(p) = start {
        pins.push(maps::Pin { lat: p.lat, lon: p.lon, mark: maps::Mark::Home });
    }
    if let Some(p) = end {
        pins.push(maps::Pin { lat: p.lat, lon: p.lon, mark: maps::Mark::Home });
    }
    let places = std::collections::HashMap::new();
    let fixed = t
        .brief
        .fixed
        .iter()
        .enumerate()
        .map(|(n, f)| {
            if let Some(p) = place(f.place) {
                pins.push(maps::Pin { lat: p.lat, lon: p.lon, mark: maps::Mark::Stay });
            }
            FixedView { n, text: f.text(), on_trip: tabidachi_core::agent::draft::fixed_on_trip(t, &places, f) }
        })
        .collect();
    let field = |owner: &str, p: Option<&super::tripview::PlaceRow>| {
        x.surface.editable.then(|| PlaceField {
            trip: t.id,
            owner: owner.into(),
            current: p.map(|p| p.label()).unwrap_or_default(),
            target: "#itinerary",
            swap: "outerHTML",
        })
    };
    let length = t.brief.nights_from(t.start_date).map(|n| plural(n, "night", "nights")).unwrap_or_default();
    BoundsView {
        start: start.map(|p| p.label()).unwrap_or_default(),
        start_date: t.start_date.map(day_text).unwrap_or_default(),
        start_value: t.start_date.map(|d| d.to_string()).unwrap_or_default(),
        end: end.map(|p| p.label()).unwrap_or_default(),
        end_date: t.brief.ends.map(day_text).unwrap_or_default(),
        end_value: t.brief.ends.map(|d| d.to_string()).unwrap_or_default(),
        length,
        fixed,
        who: t.brief.party(),
        adults_value: t.brief.adults.map(|n| n.to_string()).unwrap_or_default(),
        children_value: match t.brief.children_count_total() {
            0 => String::new(),
            n => n.to_string(),
        },
        ages_value: t.brief.children.iter().map(u8::to_string).collect::<Vec<_>>().join(", "),
        must_see: t.brief.must_see.join("; "),
        nice_to_see: t.brief.nice_to_see.join("; "),
        start_field: field("trip", start),
        end_field: field("end", end),
        pins,
    }
}

/// The Wishlist from the trip's ideas without a stop (dismissed and placed
/// ones are not on it), numbered in order for the map.
pub fn build(
    cards: &[crate::desk::ideas::Card],
    places: &std::collections::HashMap<Uuid, (String, f64, f64)>,
    bounds: &BoundsView,
    maps_on: bool,
    accent: [u8; 3],
) -> WishlistView {
    let mut out = WishlistView::default();
    let mut pins = bounds.pins.clone();
    let mut number = 0;
    let card = |c: &crate::desk::ideas::Card, n: Option<usize>| WishCard {
        id: c.id,
        number: n,
        title: c.title.clone(),
        kind: c.kind.label(),
        why: c.why.clone(),
        minutes: super::desk::minutes_label(c.minutes),
        notes: c.notes.clone(),
        place: c.place.and_then(|p| places.get(&p)).map(|p| p.0.clone()).unwrap_or_default(),
        image: c.image,
        source: c.source.clone(),
        link: Link::of(&c.url),
        tickets: c.tickets.label(),
        tickets_needed: c.tickets == tabidachi_core::agent::Tickets::Required,
        tickets_note: c.tickets_note.clone(),
        wanted: c.status == "kept",
    };
    let trip_ideas: Vec<&crate::desk::ideas::Card> = cards.iter().filter(|c| c.stop.is_none()).collect();
    // Groups in the order their first idea came; wanted first in each, so
    // the ones the draft is built from lead.
    let mut groups: Vec<(String, Vec<&crate::desk::ideas::Card>)> = Vec::new();
    for c in trip_ideas.iter().filter(|c| matches!(c.status.as_str(), "new" | "kept")) {
        let label = group_label(c);
        match groups.iter_mut().find(|g| same_group(&g.0, &label)) {
            Some(g) => g.1.push(c),
            None => groups.push((label, vec![c])),
        }
        if c.status == "kept" {
            out.wanted += 1;
        } else {
            out.undecided += 1;
        }
    }
    for (label, mut members) in groups {
        members.sort_by_key(|c| c.status != "kept");
        let mut g = WishGroup { label, cards: Vec::new() };
        for c in members {
            let n = c.place.and_then(|p| places.get(&p)).map(|(_, lat, lon)| {
                number += 1;
                pins.push(maps::Pin { lat: *lat, lon: *lon, mark: maps::Mark::Number(number as u16) });
                number
            });
            g.cards.push(card(c, n));
        }
        out.groups.push(g);
    }
    out.maybe = trip_ideas.iter().filter(|c| c.status == "maybe").map(|c| card(c, None)).collect();
    out.map = (maps_on && number > 0).then(|| {
        let spec = maps::Spec { width: maps::ROUTE.0, height: maps::ROUTE.1, pins, accent, path: false };
        MapView { key: spec.key(), spec }
    });
    out
}
