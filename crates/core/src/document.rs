//! The trip document: v2's own versioned JSON, the one shape behind the
//! export file, a re-import and the API (`docs/api.md`). Stops in route
//! order, each with its days (one per night) and their plans in display
//! order; the way home last. Covers travel as credits only; private values
//! only when asked for.

use std::collections::HashMap;

use jiff::civil::{Date, Time};
use serde::{Deserialize, Serialize};

use crate::brief::Brief;
use crate::build::{Builder, Built, LineKind, NewPlace, NewPrivate, Report, locate};
use crate::extras::Phrasebook;
use crate::ops::{Env, ItemPatch, Op, Refused};
use crate::private::{Class, Owner};
use crate::trip::{Booking, Day, Id, Item, Kind, Leg, Stay, Trip};

pub const FORMAT: &str = "tabidachi-trip";
pub const VERSION: u32 = 2;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Document {
    pub format: String,
    pub version: u32,
    pub id: Id,
    pub title: String,
    #[serde(default)]
    pub start_date: Option<Date>,
    #[serde(default)]
    pub stops: Vec<DocStop>,
    /// The last day: the way home.
    #[serde(default)]
    pub home: Option<DocDay>,
    /// The trip brief (milestone 5); absent when empty.
    #[serde(default, skip_serializing_if = "Brief::is_empty")]
    pub brief: Brief,
    /// Where the route starts and ends: one of `places`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub home_place: Option<Id>,
    /// Where the route ends, when not at home (milestone 7): one of `places`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_place: Option<Id>,
    #[serde(default)]
    pub places: Vec<DocPlace>,
    #[serde(default)]
    pub phrasebooks: Vec<Phrasebook>,
    /// Whether private values were asked for; `private` is empty otherwise.
    #[serde(default)]
    pub private_included: bool,
    #[serde(default)]
    pub private: Vec<DocPrivate>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DocStop {
    pub id: Id,
    pub name: String,
    #[serde(default)]
    pub place: Option<Id>,
    pub nights: u16,
    #[serde(default)]
    pub tz: Option<String>,
    #[serde(default)]
    pub stay: Option<Stay>,
    #[serde(default)]
    pub cover: Option<DocCover>,
    #[serde(default)]
    pub days: Vec<DocDay>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DocDay {
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub items: Vec<DocItem>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DocItem {
    pub id: Id,
    pub kind: Kind,
    pub title: String,
    #[serde(default)]
    pub start: Option<Time>,
    #[serde(default)]
    pub end: Option<Time>,
    #[serde(default)]
    pub duration_min: Option<u16>,
    #[serde(default)]
    pub place: Option<Id>,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub optional: bool,
    #[serde(default)]
    pub booking: Option<Booking>,
    #[serde(default)]
    pub legs: Vec<Leg>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DocPlace {
    pub id: Id,
    pub name: String,
    #[serde(default)]
    pub area: String,
    #[serde(default)]
    pub country: String,
    #[serde(default)]
    pub address: String,
    pub lat: f64,
    pub lon: f64,
    #[serde(default)]
    pub osm_type: String,
    #[serde(default)]
    pub osm_id: i64,
    #[serde(default)]
    pub tz: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DocPrivate {
    pub owner: Owner,
    pub class: Class,
    pub label: String,
    pub value: String,
}

/// A cover's credit; the picture itself is not in the document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DocCover {
    /// The stored picture, for API clients (`/api/v1/images/{image}/{width}`,
    /// or a share link's images). Ignored on import: covers are looked up again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<Id>,
    pub source: String,
    #[serde(default)]
    pub source_url: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub license: String,
}

/// What the server adds to the snapshot to make a document.
pub struct Extras<'a> {
    pub places: Vec<DocPlace>,
    pub covers: &'a HashMap<Id, DocCover>,
    pub phrasebooks: Vec<Phrasebook>,
    /// None leaves private values out.
    pub private: Option<Vec<DocPrivate>>,
}

fn doc_day(t: &Trip, d: &Day) -> DocDay {
    DocDay {
        label: d.label.clone(),
        notes: d.notes.clone(),
        items: t.day_items(d.id).into_iter().map(doc_item).collect(),
    }
}

fn doc_item(i: &Item) -> DocItem {
    DocItem {
        id: i.id,
        kind: i.kind,
        title: i.title.clone(),
        start: i.start,
        end: i.end,
        duration_min: i.duration_min,
        place: i.place,
        notes: i.notes.clone(),
        url: i.url.clone(),
        optional: i.optional,
        booking: i.booking.clone(),
        legs: i.legs.clone(),
    }
}

impl Document {
    pub fn from_trip(t: &Trip, x: Extras) -> Document {
        let days = t.ordered_days();
        let stops = t
            .route()
            .into_iter()
            .map(|s| DocStop {
                id: s.id,
                name: s.name.clone(),
                place: s.place,
                nights: s.nights,
                tz: s.tz.clone(),
                stay: s.stay.clone(),
                cover: x.covers.get(&s.id).cloned(),
                days: days.iter().filter(|d| d.stop == Some(s.id)).map(|d| doc_day(t, d)).collect(),
            })
            .collect();
        let live_places: Vec<Id> = places_used(t);
        Document {
            format: FORMAT.into(),
            version: VERSION,
            id: t.id,
            title: t.title.clone(),
            start_date: t.start_date,
            stops,
            home: days.iter().find(|d| d.stop.is_none()).map(|d| doc_day(t, d)),
            brief: t.brief.clone(),
            home_place: t.home,
            end_place: t.end_place,
            places: x.places.into_iter().filter(|p| live_places.contains(&p.id)).collect(),
            phrasebooks: x.phrasebooks,
            private_included: x.private.is_some(),
            private: x.private.unwrap_or_default(),
        }
    }

    /// Build a trip from this document under `trip_id`: every node gets a
    /// new id (ids are global, and the original may still exist), every
    /// node goes through the operations.
    pub fn build(&self, trip_id: Id, env: Env) -> Result<Built, Refused> {
        if self.format != FORMAT {
            return Err(Refused("This is not a Tabidachi trip file.".into()));
        }
        if self.version > VERSION {
            return Err(Refused(format!(
                "This file is from a newer Tabidachi (format {}); update this server first.",
                self.version
            )));
        }
        let mut b = Builder::new(trip_id, env);
        let mut report = Report::default();
        b.op(Op::SetTrip {
            title: Some(self.title.clone()),
            start_date: Some(self.start_date),
            brief: None,
            home: None,
            end_place: None,
        })?;

        let mut place_ids: HashMap<Id, Id> = HashMap::new();
        let mut places = Vec::new();
        for p in &self.places {
            if !(-90.0..=90.0).contains(&p.lat) || !(-180.0..=180.0).contains(&p.lon) || p.name.trim().is_empty() {
                report.line(LineKind::Dropped, &p.name, "A place with impossible coordinates was left out.");
                continue;
            }
            let id = b.id();
            place_ids.insert(p.id, id);
            places.push(NewPlace {
                id,
                name: p.name.trim().chars().take(200).collect(),
                area: p.area.chars().take(120).collect(),
                country: p.country.chars().take(80).collect(),
                address: p.address.chars().take(300).collect(),
                lat: p.lat,
                lon: p.lon,
                osm_type: p.osm_type.chars().take(16).collect(),
                osm_id: p.osm_id,
                tz: p.tz.clone().filter(|z| b.zone_ok(z)),
            });
        }
        let map_place = |p: Option<Id>| p.and_then(|p| place_ids.get(&p).copied());
        if !self.brief.is_empty() || self.home_place.is_some() || self.end_place.is_some() {
            let mut brief = self.brief.clone();
            for f in &mut brief.fixed {
                f.place = map_place(f.place);
            }
            b.op(Op::SetTrip {
                title: None,
                start_date: None,
                brief: Some(brief),
                home: Some(map_place(self.home_place)),
                end_place: Some(map_place(self.end_place)),
            })?;
        }
        let map_legs = |legs: &[Leg]| -> Vec<Leg> {
            legs.iter()
                .cloned()
                .map(|mut l| {
                    l.from.place = map_place(l.from.place);
                    l.to.place = map_place(l.to.place);
                    l
                })
                .collect()
        };

        let mut owners: HashMap<Id, Owner> = HashMap::new();
        let mut stop_days: Vec<(Id, &DocStop)> = Vec::new();
        for s in &self.stops {
            let id = b.id();
            owners.insert(s.id, Owner::Stop(id));
            let tz = match &s.tz {
                Some(z) if b.zone_ok(z) => Some(z.clone()),
                Some(z) => {
                    report.line(
                        LineKind::Dropped,
                        &s.name,
                        format!("The time zone {z} is unknown here; set it again."),
                    );
                    None
                }
                None => None,
            };
            b.op(Op::AddStop {
                id,
                name: s.name.clone(),
                place: map_place(s.place),
                nights: s.nights,
                tz,
                after: None,
            })?;
            if let Some(st) = &s.stay {
                let mut stay = st.clone();
                stay.booking.id = b.id();
                stay.place = map_place(stay.place);
                b.op(Op::SetStay { stop: id, stay: Some(stay) })?;
            }
            stop_days.push((id, s));
        }

        let all_days: Vec<Id> = b.days();
        let mut todo: Vec<(Id, &DocDay, String)> = Vec::new();
        for (sid, s) in &stop_days {
            let mine: Vec<Id> =
                all_days.iter().copied().filter(|d| b.trip.day(*d).is_some_and(|d| d.stop == Some(*sid))).collect();
            for (k, dd) in s.days.iter().enumerate() {
                match mine.get(k).or(mine.last()) {
                    Some(day) => {
                        if k >= mine.len() {
                            report.line(
                                LineKind::Adjusted,
                                &s.name,
                                "The file had more days than nights here; the extra day's plans are on the last day.",
                            );
                        }
                        todo.push((*day, dd, s.name.clone()));
                    }
                    None => report.line(
                        LineKind::Dropped,
                        &s.name,
                        format!("A stop without nights had a day with {} plans; they were left out.", dd.items.len()),
                    ),
                }
            }
        }
        if let (Some(h), Some(last)) = (&self.home, all_days.last()) {
            todo.push((*last, h, "The way home".into()));
        }
        for (day, dd, _) in &todo {
            let cur = b.trip.day(*day).cloned();
            let (label, notes) = match cur {
                Some(c) if !c.label.is_empty() || !c.notes.is_empty() => (
                    if c.label.is_empty() { dd.label.clone() } else { c.label },
                    [c.notes.as_str(), dd.notes.as_str()]
                        .iter()
                        .filter(|s| !s.is_empty())
                        .copied()
                        .collect::<Vec<_>>()
                        .join("\n\n"),
                ),
                _ => (dd.label.clone(), dd.notes.clone()),
            };
            if !label.is_empty() || !notes.is_empty() {
                b.op(Op::SetDay { id: *day, label: Some(label), notes: Some(notes) })?;
            }
            for it in &dd.items {
                let id = b.id();
                owners.insert(it.id, Owner::Item(id));
                b.op(Op::AddItem {
                    id,
                    day: *day,
                    kind: it.kind,
                    title: it.title.clone(),
                    start: it.start,
                    end: it.end,
                    place: map_place(it.place),
                    notes: it.notes.clone(),
                    optional: it.optional,
                    legs: map_legs(&it.legs),
                })?;
                let booking = it.booking.clone().map(|mut bk| {
                    bk.id = b.id();
                    bk
                });
                if it.duration_min.is_some() || !it.url.is_empty() || booking.is_some() {
                    b.op(Op::SetItem(ItemPatch {
                        id,
                        duration_min: Some(it.duration_min),
                        url: Some(it.url.clone()),
                        booking: Some(booking),
                        ..ItemPatch::default()
                    }))?;
                }
            }
        }

        let mut private = Vec::new();
        for p in &self.private {
            let owner = match p.owner {
                Owner::Trip => Owner::Trip,
                Owner::Stop(o) | Owner::Item(o) => match owners.get(&o) {
                    Some(n) => *n,
                    None => {
                        report.line(
                            LineKind::Adjusted,
                            p.label.as_str(),
                            "A private value whose plan is not in the file now belongs to the trip.",
                        );
                        Owner::Trip
                    }
                },
            };
            private.push(NewPrivate { owner, class: p.class, label: p.label.clone(), value: p.value.clone() });
        }
        let mut phrasebooks = Vec::new();
        for pb in &self.phrasebooks {
            let (clean, left_out) = pb.cleaned();
            if left_out > 0 {
                report.line(
                    LineKind::Dropped,
                    &pb.language,
                    format!("{left_out} empty or excess phrases were left out."),
                );
            }
            phrasebooks.extend(clean);
        }
        let mut built = Built { trip: b.trip, ops: b.ops, places, private, phrasebooks, report };
        built.finish(locate);
        // A document's notes are as their owner left them: no suggestions.
        built.report.suggestions.clear();
        Ok(built)
    }
}

/// Places the live trip points at.
pub fn places_used(t: &Trip) -> Vec<Id> {
    let mut v: Vec<Id> = t.home.into_iter().chain(t.end_place).collect();
    v.extend(t.brief.fixed.iter().filter_map(|f| f.place));
    for s in t.route() {
        v.extend(s.place);
        v.extend(s.stay.as_ref().and_then(|st| st.place));
    }
    for i in t.items.iter().filter(|i| !i.deleted) {
        v.extend(i.place);
        for l in &i.legs {
            v.extend(l.from.place);
            v.extend(l.to.place);
        }
    }
    v.sort();
    v.dedup();
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::Env;
    use crate::trip::{BookingStatus, Endpoint, Mode};

    fn env_ids() -> impl FnMut() -> Id {
        let mut n = 0u128;
        move || {
            n += 1;
            Id::from_u128(n)
        }
    }

    /// Ids replaced by their order of first appearance, so two documents
    /// built with different ids compare by shape.
    fn shape(d: &Document) -> serde_json::Value {
        let s = serde_json::to_string(d).unwrap();
        let mut seen: Vec<String> = Vec::new();
        let mut out = String::new();
        let mut rest = s.as_str();
        while let Some(i) = rest.find('"') {
            out.push_str(&rest[..=i]);
            rest = &rest[i + 1..];
            let j = rest.find('"').unwrap();
            let word = &rest[..j];
            if word.len() == 36 && Id::parse_str(word).is_ok() {
                let k = seen.iter().position(|w| w == word).unwrap_or_else(|| {
                    seen.push(word.into());
                    seen.len() - 1
                });
                out.push_str(&format!("id{k}"));
            } else {
                out.push_str(word);
            }
            out.push('"');
            rest = &rest[j + 1..];
        }
        out.push_str(rest);
        serde_json::from_str(&out).unwrap()
    }

    pub fn sample(ids: &mut dyn FnMut() -> Id) -> (Trip, Vec<DocPlace>) {
        let zone_ok = |z: &str| z.contains('/');
        let mut b = Builder::new(ids(), Env { new_id: ids, zone_ok: &zone_ok });
        let kyoto = b.id();
        let place = b.id();
        let t = |s: &str| Some(s.parse::<Time>().unwrap());
        b.op(Op::SetTrip {
            title: Some("Kansai".into()),
            start_date: Some(Some("2027-04-01".parse().unwrap())),
            brief: None,
            home: None,
            end_place: None,
        })
        .unwrap();
        b.op(Op::AddStop {
            id: kyoto,
            name: "Kyoto".into(),
            place: Some(place),
            nights: 2,
            tz: Some("Asia/Tokyo".into()),
            after: None,
        })
        .unwrap();
        let stay = crate::trip::Stay {
            booking: Booking { id: b.id(), status: BookingStatus::Booked, provider: "Booking.com".into() },
            name: "Hotel Kanra".into(),
            place: None,
            check_in: t("15:00"),
            check_out: t("11:00"),
        };
        b.op(Op::SetStay { stop: kyoto, stay: Some(stay) }).unwrap();
        let osaka = b.id();
        b.op(Op::AddStop { id: osaka, name: "Osaka".into(), place: None, nights: 1, tz: None, after: Some(kyoto) })
            .unwrap();
        let days = b.days();
        b.op(Op::SetDay { id: days[0], label: Some("Arrival".into()), notes: Some("Buy an ICOCA card".into()) })
            .unwrap();
        let fly = b.id();
        let leg = Leg {
            mode: Mode::Flight,
            carrier: "KL".into(),
            from: Endpoint { name: "Amsterdam".into(), code: "AMS".into(), time: t("14:00"), ..Endpoint::default() },
            to: Endpoint {
                name: "Osaka Kansai".into(),
                code: "KIX".into(),
                time: t("08:35"),
                day_offset: 1,
                ..Endpoint::default()
            },
        };
        b.op(Op::AddItem {
            id: fly,
            day: days[0],
            kind: Kind::Transit,
            title: "Flight AMS → KIX".into(),
            start: None,
            end: None,
            place: None,
            notes: String::new(),
            optional: false,
            legs: vec![leg],
        })
        .unwrap();
        for (title, start, p) in [("Gion walk", None, None), ("Fushimi Inari", t("15:00"), Some(place))] {
            let id = b.id();
            b.op(Op::AddItem {
                id,
                day: days[1],
                kind: Kind::Activity,
                title: title.into(),
                start,
                end: None,
                place: p,
                notes: "Wear good shoes".into(),
                optional: start.is_none(),
                legs: vec![],
            })
            .unwrap();
            b.op(Op::SetItem(ItemPatch {
                id,
                url: Some("https://inari.jp".into()),
                duration_min: Some(Some(90)),
                ..ItemPatch::default()
            }))
            .unwrap();
        }
        let places = vec![DocPlace {
            id: place,
            name: "Fushimi Inari-taisha".into(),
            area: "Fushimi Ward".into(),
            country: "Japan".into(),
            address: String::new(),
            lat: 34.9671,
            lon: 135.7727,
            osm_type: "way".into(),
            osm_id: 123,
            tz: Some("Asia/Tokyo".into()),
        }];
        (b.trip, places)
    }

    #[test]
    fn documents_survive_a_round_trip() {
        let mut ids = env_ids();
        let (trip, places) = sample(&mut ids);
        let covers = HashMap::new();
        let phrasebooks = vec![Phrasebook {
            language: "Japanese".into(),
            phrases: vec![crate::extras::Phrase {
                english: "Hello".into(),
                local: "こんにちは".into(),
                ..Default::default()
            }],
        }];
        let private = vec![DocPrivate {
            owner: Owner::Stop(trip.route()[0].id),
            class: Class::BookingRefs,
            label: "Booking reference".into(),
            value: "4021-338".into(),
        }];
        let doc = Document::from_trip(
            &trip,
            Extras {
                places: places.clone(),
                covers: &covers,
                phrasebooks: phrasebooks.clone(),
                private: Some(private),
            },
        );
        // Through JSON, as a file would go.
        let doc: Document = serde_json::from_str(&serde_json::to_string_pretty(&doc).unwrap()).unwrap();
        let zone_ok = |z: &str| z.contains('/');
        let mut other = move || Id::from_u128(9_000_000 + rand_free());
        let built = doc.build(Id::from_u128(777), Env { new_id: &mut other, zone_ok: &zone_ok }).unwrap();
        assert!(built.report.lines.is_empty(), "{:?}", built.report.lines);
        assert_eq!(built.report.counts.plans, 3);
        let places2: Vec<DocPlace> = built
            .places
            .iter()
            .map(|p| DocPlace {
                id: p.id,
                name: p.name.clone(),
                area: p.area.clone(),
                country: p.country.clone(),
                address: p.address.clone(),
                lat: p.lat,
                lon: p.lon,
                osm_type: p.osm_type.clone(),
                osm_id: p.osm_id,
                tz: p.tz.clone(),
            })
            .collect();
        let private2 = built
            .private
            .iter()
            .map(|p| DocPrivate { owner: p.owner, class: p.class, label: p.label.clone(), value: p.value.clone() })
            .collect();
        let again = Document::from_trip(
            &built.trip,
            Extras {
                places: places2,
                covers: &covers,
                phrasebooks: built.phrasebooks.clone(),
                private: Some(private2),
            },
        );
        assert_ne!(again.id, doc.id, "new ids");
        assert_eq!(shape(&again), shape(&doc));
    }

    /// A counter for the second id space, without randomness.
    fn rand_free() -> u128 {
        use std::sync::atomic::{AtomicU64, Ordering};
        static N: AtomicU64 = AtomicU64::new(0);
        u128::from(N.fetch_add(1, Ordering::Relaxed))
    }

    #[test]
    fn foreign_files_are_refused_plainly() {
        let mut ids = env_ids();
        let zone_ok = |_: &str| true;
        let mut doc: Document = serde_json::from_str(
            r#"{"format":"tabidachi-trip","version":2,"id":"00000000-0000-0000-0000-000000000001","title":"x"}"#,
        )
        .unwrap();
        doc.version = 3;
        let e = doc.build(Id::from_u128(5), Env { new_id: &mut ids, zone_ok: &zone_ok }).unwrap_err();
        assert!(e.0.contains("newer Tabidachi"));
        doc.format = "something".into();
        assert!(doc.build(Id::from_u128(5), Env { new_id: &mut ids, zone_ok: &zone_ok }).is_err());
        assert!(serde_json::from_str::<Document>(r#"{"format":"tabidachi-trip","version":2,"id":"00000000-0000-0000-0000-000000000001","title":"x","extra":1}"#).is_err());
    }
}
