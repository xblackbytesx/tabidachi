//! Building a whole trip from outside (a v1 export, a v2 document): every
//! node goes through the ordinary operations, so an imported trip obeys
//! the rules a typed one does. The result is the finished snapshot plus
//! what the server writes beside it (places, sealed values, extras) and
//! the report the person reads before confirming.

use serde::{Deserialize, Serialize};

use crate::extras::Phrasebook;
use crate::ops::{self, Env, Op, Refused};
use crate::private::{self, Class, Owner};
use crate::trip::{Id, Trip};

/// A place to create with the trip. The server fills `tz` from the
/// coordinates when it is None, and reuses a person's place with the same
/// OSM object instead of creating a second one.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NewPlace {
    pub id: Id,
    pub name: String,
    pub area: String,
    pub country: String,
    pub address: String,
    pub lat: f64,
    pub lon: f64,
    pub osm_type: String,
    pub osm_id: i64,
    pub tz: Option<String>,
}

/// A private value to seal with the trip.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewPrivate {
    pub owner: Owner,
    pub class: Class,
    pub label: String,
    pub value: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LineKind {
    /// Did not fit a field; kept as text in the nearest notes.
    KeptAsText,
    /// Changed to fit (nights from dates, a `+1`, two days merged).
    Adjusted,
    /// Not carried over, on purpose (images, flight tracking).
    Dropped,
}

impl LineKind {
    pub const ALL: [LineKind; 3] = [LineKind::KeptAsText, LineKind::Adjusted, LineKind::Dropped];

    pub fn label(self) -> &'static str {
        match self {
            LineKind::KeptAsText => "Kept as text",
            LineKind::Adjusted => "Adjusted",
            LineKind::Dropped => "Not carried over",
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            LineKind::KeptAsText => "kept_as_text",
            LineKind::Adjusted => "adjusted",
            LineKind::Dropped => "dropped",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Line {
    pub kind: LineKind,
    /// Where: "Kyoto · day 3 · Fushimi Inari".
    pub at: String,
    pub text: String,
}

/// Where a suggested value sits now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "in", content = "id", rename_all = "snake_case")]
pub enum NotesOf {
    Item(Id),
    Day(Id),
}

/// A likely private value found in notes, offered as "Move to private".
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Suggestion {
    pub notes: NotesOf,
    pub at: String,
    pub class: Class,
    pub value: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Counts {
    pub stops: usize,
    pub days: usize,
    pub plans: usize,
    pub places: usize,
    pub private: usize,
    pub phrasebooks: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Report {
    pub counts: Counts,
    pub lines: Vec<Line>,
    pub suggestions: Vec<Suggestion>,
}

impl Report {
    pub fn line(&mut self, kind: LineKind, at: impl Into<String>, text: impl Into<String>) {
        self.lines.push(Line { kind, at: at.into(), text: text.into() });
    }

    /// Lines per kind, for `import-v1 --check` and the preview's summary.
    pub fn tally(&self) -> Vec<(LineKind, usize)> {
        LineKind::ALL.iter().map(|k| (*k, self.lines.iter().filter(|l| l.kind == *k).count())).collect()
    }
}

#[derive(Debug, Clone)]
pub struct Built {
    pub trip: Trip,
    /// The operations that built it, for the journal.
    pub ops: Vec<Op>,
    pub places: Vec<NewPlace>,
    pub private: Vec<NewPrivate>,
    pub phrasebooks: Vec<Phrasebook>,
    pub report: Report,
}

impl Built {
    /// Move the chosen suggestions (by index) out of the notes into
    /// private values. Unknown indexes are ignored.
    pub fn move_to_private(&mut self, chosen: &[usize]) {
        for &k in chosen {
            let Some(s) = self.report.suggestions.get(k).cloned() else { continue };
            let owner = match s.notes {
                NotesOf::Item(id) => {
                    let Some(i) = self.trip.items.iter_mut().find(|i| i.id == id) else { continue };
                    if !i.notes.contains(&s.value) {
                        continue;
                    }
                    i.notes = tidy(&i.notes.replacen(&s.value, "", 1));
                    Owner::Item(id)
                }
                NotesOf::Day(id) => {
                    let Some(d) = self.trip.days.iter_mut().find(|d| d.id == id) else { continue };
                    if !d.notes.contains(&s.value) {
                        continue;
                    }
                    d.notes = tidy(&d.notes.replacen(&s.value, "", 1));
                    Owner::Trip
                }
            };
            self.private.push(NewPrivate { owner, class: s.class, label: s.class.label().into(), value: s.value });
        }
        self.report.counts.private = self.private.len();
    }

    /// Point every reference to place `from` at `to` (the server found the
    /// same OSM object among the person's places).
    pub fn replace_place(&mut self, from: Id, to: Id) {
        let swap = |p: &mut Option<Id>| {
            if *p == Some(from) {
                *p = Some(to);
            }
        };
        for s in &mut self.trip.stops {
            swap(&mut s.place);
            if let Some(st) = &mut s.stay {
                swap(&mut st.place);
            }
        }
        for i in &mut self.trip.items {
            swap(&mut i.place);
            for l in &mut i.legs {
                swap(&mut l.from.place);
                swap(&mut l.to.place);
            }
        }
        self.places.retain(|p| p.id != from);
    }

    /// Fill in the counts and the scan of every note.
    pub fn finish(&mut self, at: impl Fn(&Trip, NotesOf) -> String) {
        let t = &self.trip;
        let mut sugg = Vec::new();
        for i in t.items.iter().filter(|i| !i.deleted) {
            for (class, value) in private::scan(&i.notes) {
                sugg.push(Suggestion { notes: NotesOf::Item(i.id), at: at(t, NotesOf::Item(i.id)), class, value });
            }
        }
        for d in &t.days {
            for (class, value) in private::scan(&d.notes) {
                sugg.push(Suggestion { notes: NotesOf::Day(d.id), at: at(t, NotesOf::Day(d.id)), class, value });
            }
        }
        self.report.suggestions = sugg;
        self.report.counts = Counts {
            stops: t.route().len(),
            days: t.ordered_days().len(),
            plans: t.items.iter().filter(|i| !i.deleted).count(),
            places: self.places.len(),
            private: self.private.len(),
            phrasebooks: self.phrasebooks.len(),
        };
    }
}

/// Notes after a value was taken out: no doubled spaces or empty lines.
/// Notes with a moved value taken out: blank and punctuation-only lines go.
pub fn tidy(s: &str) -> String {
    s.lines()
        .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|l| !l.trim_matches(|c: char| c.is_ascii_punctuation() || c.is_whitespace()).is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

/// Applies operations one at a time, keeping them for the journal.
pub struct Builder<'a> {
    pub trip: Trip,
    pub ops: Vec<Op>,
    env: Env<'a>,
}

impl<'a> Builder<'a> {
    pub fn new(id: Id, env: Env<'a>) -> Self {
        let trip = Trip { id, ..Trip::default() };
        Builder { trip, ops: vec![], env }
    }

    pub fn id(&mut self) -> Id {
        (self.env.new_id)()
    }

    pub fn zone_ok(&self, z: &str) -> bool {
        (self.env.zone_ok)(z)
    }

    pub fn op(&mut self, op: Op) -> Result<(), Refused> {
        ops::apply(&mut self.trip, &op, &mut self.env)?;
        self.ops.push(op);
        Ok(())
    }

    /// The live day ids in trip order.
    pub fn days(&self) -> Vec<Id> {
        self.trip.ordered_days().iter().map(|d| d.id).collect()
    }
}

/// Where an item or day is, for report lines: "Kyoto · day 3 · Fushimi Inari".
pub fn locate(t: &Trip, n: NotesOf) -> String {
    let day_text = |day: Id| {
        t.day(day).map_or(String::new(), |d| {
            let stop = d.stop.and_then(|s| t.stop(s)).map_or("The way home".to_string(), |s| s.name.clone());
            format!("{stop} · day {}", d.index + 1)
        })
    };
    match n {
        NotesOf::Day(d) => day_text(d),
        NotesOf::Item(i) => t.item(i).map_or(String::new(), |i| format!("{} · {}", day_text(i.day), i.title)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tidy_drops_what_a_moved_value_leaves() {
        assert_eq!(tidy("Ref:  \nTake the 9:10 bus"), "Ref:\nTake the 9:10 bus");
        assert_eq!(tidy("PNR  please"), "PNR please");
        assert_eq!(tidy(" , \nok"), "ok");
    }
}
