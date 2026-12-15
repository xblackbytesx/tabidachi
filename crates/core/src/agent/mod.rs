//! What an agent is shown and what it may give back (AGENTS.md, milestone
//! 4). The agent never writes the trip: it sees a context built from typed
//! fields, with nodes named by short handles and private values it may not
//! see replaced by placeholders, and it answers with proposals that are
//! validated here before anyone sees them. The tripwire checks every
//! argument of Tabidachi's own tools for private values.

pub mod context;
pub mod draft;
pub mod handles;
pub mod prompt;
pub mod proposal;
pub mod tripwire;

#[cfg(test)]
mod tests;

use serde::{Deserialize, Serialize};

use crate::private::{Class, Owner};
use crate::trip::Id;

/// What an ask is about: the thing the panel was opened from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "id", rename_all = "snake_case")]
pub enum Focus {
    Trip,
    /// The route: stops and nights (the Route view, milestone 5).
    Route,
    /// Ideas for the whole trip, within its bounds (milestone 7).
    Wishlist,
    /// A first route with days, built from the wanted ideas (milestone 7).
    Draft,
    Stop(Id),
    Day(Id),
    Item(Id),
}

impl Focus {
    pub fn as_str(self) -> &'static str {
        match self {
            Focus::Trip => "trip",
            Focus::Route => "route",
            Focus::Wishlist => "wishlist",
            Focus::Draft => "draft",
            Focus::Stop(_) => "stop",
            Focus::Day(_) => "day",
            Focus::Item(_) => "item",
        }
    }

    pub fn id(self) -> Option<Id> {
        match self {
            Focus::Trip | Focus::Route | Focus::Wishlist | Focus::Draft => None,
            Focus::Stop(i) | Focus::Day(i) | Focus::Item(i) => Some(i),
        }
    }

    pub fn parse(kind: &str, id: Option<Id>) -> Option<Focus> {
        Some(match (kind, id) {
            ("trip", _) => Focus::Trip,
            ("route", _) => Focus::Route,
            ("wishlist", _) => Focus::Wishlist,
            ("draft", _) => Focus::Draft,
            ("stop", Some(i)) => Focus::Stop(i),
            ("day", Some(i)) => Focus::Day(i),
            ("item", Some(i)) => Focus::Item(i),
            _ => return None,
        })
    }
}

/// Straight-line kilometers between two points (choice 3: no routing).
pub fn km((alat, alon): (f64, f64), (blat, blon): (f64, f64)) -> f64 {
    let r = 6371.0_f64;
    let (p1, p2) = (alat.to_radians(), blat.to_radians());
    let dp = (blat - alat).to_radians();
    let dl = (blon - alon).to_radians();
    let a = (dp / 2.0).sin().powi(2) + p1.cos() * p2.cos() * (dl / 2.0).sin().powi(2);
    2.0 * r * a.sqrt().asin()
}

/// "about 370 km", rounded the way people say it.
pub fn km_text(km: f64) -> String {
    let k = if km < 20.0 {
        km.round()
    } else if km < 200.0 {
        (km / 5.0).round() * 5.0
    } else {
        (km / 10.0).round() * 10.0
    };
    format!("about {k:.0} km")
}

/// A private value in the clear, as the server opened it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Private {
    pub owner: Owner,
    pub class: Class,
    pub label: String,
    pub value: String,
}

/// What the context says about a place.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PlaceBrief {
    pub name: String,
    pub area: String,
    pub lat: Option<f64>,
    pub lon: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IdeaKind {
    Sight,
    Activity,
    Food,
    DayTrip,
    Shop,
    Other,
}

impl IdeaKind {
    pub const ALL: [IdeaKind; 6] =
        [IdeaKind::Sight, IdeaKind::Activity, IdeaKind::Food, IdeaKind::DayTrip, IdeaKind::Shop, IdeaKind::Other];

    pub fn as_str(self) -> &'static str {
        match self {
            IdeaKind::Sight => "sight",
            IdeaKind::Activity => "activity",
            IdeaKind::Food => "food",
            IdeaKind::DayTrip => "day_trip",
            IdeaKind::Shop => "shop",
            IdeaKind::Other => "other",
        }
    }

    pub fn parse(s: &str) -> Option<IdeaKind> {
        IdeaKind::ALL.into_iter().find(|k| k.as_str() == s)
    }

    pub fn label(self) -> &'static str {
        match self {
            IdeaKind::Sight => "Sight",
            IdeaKind::Activity => "Activity",
            IdeaKind::Food => "Food",
            IdeaKind::DayTrip => "Day trip",
            IdeaKind::Shop => "Shop",
            IdeaKind::Other => "Other",
        }
    }

    /// The kind of plan an idea becomes.
    pub fn plan_kind(self) -> crate::trip::Kind {
        match self {
            IdeaKind::Food => crate::trip::Kind::Meal,
            _ => crate::trip::Kind::Activity,
        }
    }
}

/// An idea already on a board, so the agent does not offer it again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IdeaBrief {
    pub id: Id,
    /// None: an idea for the whole trip (the wishlist, milestone 7).
    pub stop: Option<Id>,
    pub title: String,
    pub kind: IdeaKind,
    /// new, kept (wanted), placed or dismissed
    pub status: String,
    pub minutes: Option<u16>,
    pub place: Option<Id>,
}

/// Tickets or a reservation for an idea (milestone 7).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Tickets {
    Required,
    Advised,
    No,
    #[default]
    Unknown,
}

impl Tickets {
    pub const ALL: [Tickets; 4] = [Tickets::Required, Tickets::Advised, Tickets::No, Tickets::Unknown];

    pub fn as_str(self) -> &'static str {
        match self {
            Tickets::Required => "required",
            Tickets::Advised => "advised",
            Tickets::No => "no",
            Tickets::Unknown => "unknown",
        }
    }

    pub fn parse(s: &str) -> Option<Tickets> {
        Tickets::ALL.into_iter().find(|k| k.as_str() == s)
    }

    /// For a card's chip; empty when not known.
    pub fn label(self) -> &'static str {
        match self {
            Tickets::Required => "Tickets needed",
            Tickets::Advised => "Book ahead",
            Tickets::No => "No tickets needed",
            Tickets::Unknown => "",
        }
    }
}
