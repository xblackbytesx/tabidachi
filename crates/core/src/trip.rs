//! The trip as one value: what the operations validate against and change.
//! The server loads it from its tables, core applies operations to it, and
//! `diff` says which rows to write. Nothing here is addressed by position:
//! every node has an id, and order is a sort key or a maintained index.

use jiff::civil::{Date, Time};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub type Id = Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Activity,
    Meal,
    Transit,
    Note,
}

impl Kind {
    pub const ALL: [Kind; 4] = [Kind::Activity, Kind::Meal, Kind::Transit, Kind::Note];

    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Activity => "activity",
            Kind::Meal => "meal",
            Kind::Transit => "transit",
            Kind::Note => "note",
        }
    }

    pub fn parse(s: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|k| k.as_str() == s)
    }

    pub fn label(self) -> &'static str {
        match self {
            Kind::Activity => "Activity",
            Kind::Meal => "Food and drink",
            Kind::Transit => "Getting there",
            Kind::Note => "Note",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    Flight,
    Train,
    Bus,
    Ferry,
    Car,
    Walk,
    Other,
}

impl Mode {
    pub const ALL: [Mode; 7] = [Mode::Flight, Mode::Train, Mode::Bus, Mode::Ferry, Mode::Car, Mode::Walk, Mode::Other];

    pub fn as_str(self) -> &'static str {
        match self {
            Mode::Flight => "flight",
            Mode::Train => "train",
            Mode::Bus => "bus",
            Mode::Ferry => "ferry",
            Mode::Car => "car",
            Mode::Walk => "walk",
            Mode::Other => "other",
        }
    }

    pub fn parse(s: &str) -> Option<Mode> {
        Mode::ALL.into_iter().find(|m| m.as_str() == s)
    }

    pub fn label(self) -> &'static str {
        match self {
            Mode::Flight => "Flight",
            Mode::Train => "Train",
            Mode::Bus => "Bus",
            Mode::Ferry => "Ferry",
            Mode::Car => "Car",
            Mode::Walk => "Walk",
            Mode::Other => "Other",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BookingStatus {
    Idea,
    Held,
    Booked,
    Cancelled,
}

impl BookingStatus {
    pub const ALL: [BookingStatus; 4] =
        [BookingStatus::Idea, BookingStatus::Held, BookingStatus::Booked, BookingStatus::Cancelled];

    pub fn as_str(self) -> &'static str {
        match self {
            BookingStatus::Idea => "idea",
            BookingStatus::Held => "held",
            BookingStatus::Booked => "booked",
            BookingStatus::Cancelled => "cancelled",
        }
    }

    pub fn parse(s: &str) -> Option<BookingStatus> {
        BookingStatus::ALL.into_iter().find(|b| b.as_str() == s)
    }

    pub fn label(self) -> &'static str {
        match self {
            BookingStatus::Idea => "Not booked",
            BookingStatus::Held => "On hold",
            BookingStatus::Booked => "Booked",
            BookingStatus::Cancelled => "Canceled",
        }
    }
}

/// A reservation: for a stop's stay or for one item (milestone 2: one
/// booking per item; bookings covering several items come later).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Booking {
    pub id: Id,
    pub status: BookingStatus,
    /// Who it is booked with: "Booking.com", "KLM". Not private.
    pub provider: String,
}

/// Where you sleep at a stop. Check-in and check-out show on their days as
/// derived rows; they are never items.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stay {
    pub booking: Booking,
    pub name: String,
    pub place: Option<Id>,
    pub check_in: Option<Time>,
    pub check_out: Option<Time>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stop {
    pub id: Id,
    pub sort: i64,
    pub name: String,
    pub place: Option<Id>,
    pub nights: u16,
    /// IANA zone, checked by the server; None until confirmed.
    pub tz: Option<String>,
    pub stay: Option<Stay>,
    /// Soft deleted: kept for Undo, purged after a day.
    pub deleted: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Day {
    pub id: Id,
    /// The stop where you sleep that night; None for the way home.
    pub stop: Option<Id>,
    /// Position in the trip, maintained by `flow::reflow`.
    pub index: u16,
    pub label: String,
    pub notes: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Endpoint {
    pub name: String,
    /// An airport or station code (`AMS`), not private.
    pub code: String,
    pub place: Option<Id>,
    pub time: Option<Time>,
    /// Days after the item's day (`08:35+1`).
    pub day_offset: i8,
    /// IANA zone; None means the stop's own.
    pub tz: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Leg {
    pub mode: Mode,
    /// The carrier (`KL`, `JR West`). Not private; the flight or train
    /// number is a private value of the item.
    pub carrier: String,
    pub from: Endpoint,
    pub to: Endpoint,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Item {
    pub id: Id,
    pub day: Id,
    pub kind: Kind,
    pub title: String,
    /// For transit, the first leg's departure (kept in step by `ops`).
    pub start: Option<Time>,
    pub end: Option<Time>,
    pub duration_min: Option<u16>,
    pub place: Option<Id>,
    pub notes: String,
    pub url: String,
    pub optional: bool,
    pub sort: i64,
    pub booking: Option<Booking>,
    pub legs: Vec<Leg>,
    pub deleted: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Trip {
    pub id: Id,
    pub title: String,
    pub start_date: Option<Date>,
    /// The rough idea it started from (milestone 5).
    pub brief: crate::brief::Brief,
    /// Where the route starts (and ends, without `end_place`): a place.
    pub home: Option<Id>,
    /// Where the route ends, when not where it starts (milestone 7).
    #[serde(default)]
    pub end_place: Option<Id>,
    pub stops: Vec<Stop>,
    pub days: Vec<Day>,
    pub items: Vec<Item>,
}

impl Trip {
    /// Live stops in route order.
    pub fn route(&self) -> Vec<&Stop> {
        let mut v: Vec<&Stop> = self.stops.iter().filter(|s| !s.deleted).collect();
        v.sort_by_key(|s| (s.sort, s.id));
        v
    }

    /// Days in trip order; days of a removed stop (kept for Undo) are left out.
    pub fn ordered_days(&self) -> Vec<&Day> {
        let live = |d: &&Day| d.stop.is_none_or(|s| self.stops.iter().any(|st| st.id == s && !st.deleted));
        let mut v: Vec<&Day> = self.days.iter().filter(live).collect();
        v.sort_by_key(|d| d.index);
        v
    }

    /// Live items of a day in display order.
    pub fn day_items(&self, day: Id) -> Vec<&Item> {
        let mut v: Vec<&Item> = self.items.iter().filter(|i| i.day == day && !i.deleted).collect();
        v.sort_by_key(|i| (i.sort, i.id));
        v
    }

    pub fn stop(&self, id: Id) -> Option<&Stop> {
        self.stops.iter().find(|s| s.id == id)
    }

    pub fn day(&self, id: Id) -> Option<&Day> {
        self.days.iter().find(|d| d.id == id)
    }

    pub fn item(&self, id: Id) -> Option<&Item> {
        self.items.iter().find(|i| i.id == id)
    }

    /// The calendar date of a day, when the trip has dates.
    pub fn date_of(&self, day: &Day) -> Option<Date> {
        self.start_date.and_then(|d| d.checked_add(jiff::Span::new().days(i64::from(day.index))).ok())
    }

    /// Total nights over live stops.
    pub fn nights(&self) -> u32 {
        self.route().iter().map(|s| u32::from(s.nights)).sum()
    }
}
