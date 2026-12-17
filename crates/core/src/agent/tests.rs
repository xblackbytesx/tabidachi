use std::collections::HashMap;

use serde_json::json;

use super::context::{self, Input};
use super::handles::{Handles, Node};
use super::prompt::{self, Facts, Tools};
use super::proposal::{self, Answer, Change, IdeaDraft, PlaceHint};
use super::tripwire::{Tripwire, normalize};
use super::*;
use crate::build::Built;
use crate::ops::Env;
use crate::private::Class;
use crate::traveler::{Pace, Traveler};
use crate::trip::{BookingStatus, Kind, Trip};

struct Fixture {
    trip: Trip,
    places: HashMap<Id, PlaceBrief>,
    private: Vec<Private>,
}

fn fixture(name: &str) -> Fixture {
    let path = format!("{}/fixtures/v1/{name}.json", env!("CARGO_MANIFEST_DIR"));
    let json = std::fs::read_to_string(path).unwrap();
    let mut n = 0u128;
    let mut ids = move || {
        n += 1;
        // Real-looking ids, so the no-id test means something.
        Id::from_u128(0x5f3a_9c41_7d2e_4b8a_9e61_0000_0000_0000 + n)
    };
    let zone_ok = |z: &str| z.contains('/');
    let built: Built = crate::import_v1::convert(
        &json,
        Id::from_u128(0x5f3a_9c41_7d2e_4b8a_9e61_ffff_0000_0000),
        Env { new_id: &mut ids, zone_ok: &zone_ok },
    )
    .unwrap();
    let mut private: Vec<Private> = built
        .private
        .iter()
        .map(|p| Private { owner: p.owner, class: p.class, label: p.label.clone(), value: p.value.clone() })
        .collect();
    // A value of every class, and one repeated in a note.
    let stop = built.trip.route()[0].id;
    for (c, v) in [
        (Class::Travelers, "Mira Okonkwo-Lind"),
        (Class::StayAddresses, "3-14 Sanjo Ohashi, Nakagyo-ku"),
        (Class::Contacts, "+31 6 1234 5678"),
        (Class::Money, "EUR 1,240.50"),
        (Class::PrivateNotes, "Gate code 4471 for the side door"),
    ] {
        private.push(Private { owner: Owner::Stop(stop), class: c, label: String::new(), value: v.into() });
    }
    let mut trip = built.trip;
    let first_day = trip.ordered_days()[0].id;
    let d = trip.days.iter_mut().find(|d| d.id == first_day).unwrap();
    d.notes.push_str(" Remember gate code 4471 for the side door; call +31 6 1234 5678.");
    let mut places: HashMap<Id, PlaceBrief> = built
        .places
        .iter()
        .map(|p| (p.id, PlaceBrief { name: p.name.clone(), area: p.area.clone(), lat: Some(p.lat), lon: Some(p.lon) }))
        .collect();
    // A brief that repeats a private value, and a home searched by street.
    trip.brief = crate::brief::Brief {
        place: "Kansai".into(),
        nights: Some(5),
        must_see: vec!["Nara".into()],
        notes: "Remember the gate code 4471 for the side door.".into(),
        ..Default::default()
    };
    let home = Id::from_u128(0x5f3a_9c41_7d2e_4b8a_9e61_dddd_0000_0001);
    places.insert(
        home,
        PlaceBrief { name: "Dorpsstraat 12".into(), area: "Utrecht".into(), lat: Some(52.0907), lon: Some(5.1214) },
    );
    trip.home = Some(home);
    Fixture { trip, places, private }
}

fn has_uuid(s: &str) -> bool {
    let b = s.as_bytes();
    let shape = |w: &[u8]| {
        w.iter().enumerate().all(|(k, c)| if [8, 13, 18, 23].contains(&k) { *c == b'-' } else { c.is_ascii_hexdigit() })
    };
    b.windows(36).any(shape)
}

fn profiles() -> Vec<Vec<Class>> {
    let mut v = vec![Vec::new(), Class::ALL.to_vec()];
    for c in Class::ALL {
        v.push(vec![c]);
        v.push(Class::ALL.into_iter().filter(|x| *x != c).collect());
    }
    v
}

fn focuses(t: &Trip) -> Vec<Focus> {
    let mut v = vec![Focus::Trip, Focus::Route, Focus::Wishlist, Focus::Draft];
    v.extend(t.route().iter().map(|s| Focus::Stop(s.id)));
    v.extend(t.ordered_days().iter().map(|d| Focus::Day(d.id)));
    v.extend(t.items.iter().filter(|i| !i.deleted).map(|i| Focus::Item(i.id)));
    v
}

#[test]
fn no_id_and_no_excluded_value_in_any_context() {
    let traveler = Traveler { interests: vec!["Food markets".into()], pace: Some(Pace::Slow), ..Traveler::default() };
    let mut checked = 0;
    for name in ["kansai", "loose"] {
        let f = fixture(name);
        let ideas = vec![IdeaBrief {
            id: Id::from_u128(0x5f3a_9c41_7d2e_4b8a_9e61_eeee_0000_0001),
            stop: Some(f.trip.route()[0].id),
            title: "Nishiki market".into(),
            kind: IdeaKind::Food,
            status: "kept".into(),
            minutes: None,
            place: None,
        }];
        for classes in profiles() {
            for focus in focuses(&f.trip) {
                let ctx = context::build(&Input {
                    trip: &f.trip,
                    places: &f.places,
                    private: &f.private,
                    ideas: &ideas,
                    traveler: &traveler,
                    focus,
                    classes: &classes,
                    photos: None,
                });
                assert!(!has_uuid(&ctx.text), "an id in the {name} context:\n{}", ctx.text);
                assert!(!ctx.text.contains("Dorpsstraat"), "home's street reached an agent");
                let lower = ctx.text.to_lowercase();
                let squashed = normalize(&ctx.text);
                for p in &f.private {
                    let v = p.value.trim().to_lowercase();
                    if classes.contains(&p.class) {
                        continue;
                    }
                    assert!(!lower.contains(&v), "{} ({:?}) leaked in {name}:\n{}", p.value, classes, ctx.text);
                    if normalize(&v).len() >= 6 {
                        assert!(!squashed.contains(&normalize(&v)), "{} leaked spaced out in {name}", p.value);
                    }
                }
                for p in f.private.iter().filter(|p| classes.contains(&p.class) && focus == Focus::Trip) {
                    if matches!(p.owner, Owner::Trip | Owner::Stop(_)) {
                        assert!(lower.contains(&p.value.trim().to_lowercase()), "{} not shown", p.value);
                    }
                }
                checked += 1;
            }
        }
    }
    assert!(checked > 200, "only {checked} contexts");
    let facts = Facts { hermes: true, classes: &Class::ALL, tools: &Tools::default() };
    assert!(!has_uuid(&prompt::system(&facts)));
}

#[test]
fn contexts_read_well() {
    let f = fixture("kansai");
    let stop = f.trip.route()[0].id;
    let traveler = Traveler { food: "Vegetarian".into(), ..Traveler::default() };
    let ctx = context::build(&Input {
        trip: &f.trip,
        places: &f.places,
        private: &f.private,
        ideas: &[],
        traveler: &traveler,
        focus: Focus::Stop(stop),
        classes: &[],
        photos: None,
    });
    assert!(ctx.text.contains("Route:\n- s1 "), "{}", ctx.text);
    assert!(ctx.text.contains("Food: Vegetarian"));
    assert!(ctx.text.contains("[traveler 1] (hidden from you)"));
    assert!(ctx.text.contains("Remember [private note 1]"), "{}", ctx.text);
    assert!(ctx.text.contains("The ask is about: s1."));
    assert_eq!(ctx.stop, Some(stop));
    assert!(ctx.text.contains("d1i1 "));
    // The stay's place is rounded when addresses are hidden.
    if let Some(p) = f.trip.route()[0].stay.as_ref().and_then(|s| s.place).and_then(|p| f.places.get(&p)) {
        assert!(ctx.text.contains(&format!("near {:.2}", p.lat.unwrap())));
    }
}

#[test]
fn handles_go_both_ways() {
    let f = fixture("kansai");
    let h = Handles::new(&f.trip, &[]);
    let s1 = f.trip.route()[0].id;
    assert_eq!(h.of(s1), Some("s1"));
    assert_eq!(h.get(" S1 ", Node::Stop), Some(s1));
    assert_eq!(h.get("s1", Node::Day), None);
    let d2 = f.trip.ordered_days()[1].id;
    assert_eq!(h.get("#d2", Node::Day), Some(d2));
    let first = f.trip.day_items(d2)[0].id;
    assert_eq!(h.get("d2i1", Node::Item), Some(first));
    assert_eq!(h.get("d999", Node::Day), None);
}

#[test]
fn the_tripwire_catches_values_however_written() {
    let private = vec![
        Private { owner: Owner::Trip, class: Class::BookingRefs, label: String::new(), value: "X7K-29Q".into() },
        Private { owner: Owner::Trip, class: Class::FlightNumbers, label: String::new(), value: "KL 861".into() },
        Private { owner: Owner::Trip, class: Class::Money, label: String::new(), value: "12".into() },
    ];
    let t = Tripwire::new(&private);
    assert_eq!(t.unchecked, 1);
    assert_eq!(t.check(&json!({"query": "booking x7k29q kyoto"})), Some(Class::BookingRefs));
    assert_eq!(t.check(&json!({"query": "status of kl861"})), Some(Class::FlightNumbers));
    assert_eq!(t.check(&json!({"a": ["kl", {"b": "861 delay"}]})), Some(Class::FlightNumbers));
    assert_eq!(t.check(&json!({"url": "https://example.org/?ref=X7K%2029Q"})), Some(Class::BookingRefs));
    assert_eq!(t.check(&json!({"url": "https://example.org/?q=%58%37K29q"})), Some(Class::BookingRefs));
    assert_eq!(t.check(&json!({"url": "https://example.org/?ref=X7K-29Q"})), Some(Class::BookingRefs));
    assert_eq!(t.check(&json!({"query": "ramen near kyoto station 12 minutes"})), None);
}

fn plan_env() -> (impl FnMut() -> Id, impl Fn(&str) -> bool) {
    let mut n = 0u128;
    (
        move || {
            n += 1;
            Id::from_u128(0xabc0_0000 + n)
        },
        |z: &str| z.contains('/'),
    )
}

#[test]
fn changes_apply_partly_and_say_why() {
    let mut f = fixture("kansai");
    let d1 = f.trip.ordered_days()[0].id;
    // Book the first plan of day 2: it must stay as it is.
    let d2 = f.trip.ordered_days()[1].id;
    let booked = f.trip.day_items(d2).iter().find(|i| i.kind != Kind::Transit).map(|i| i.id).unwrap();
    let it = f.trip.items.iter_mut().find(|i| i.id == booked).unwrap();
    it.booking =
        Some(crate::trip::Booking { id: Id::from_u128(77), status: BookingStatus::Booked, provider: String::new() });
    let ctx = context::build(&Input {
        trip: &f.trip,
        places: &f.places,
        private: &f.private,
        ideas: &[],
        traveler: &Traveler::default(),
        focus: Focus::Day(d1),
        classes: &[],
        photos: None,
    });
    let booked_h = ctx.handles.of(booked).unwrap().to_string();
    let list: Vec<Change> = serde_json::from_value(json!([
        {"op": "add_plan", "day": "d1", "kind": "meal", "title": "Dinner at Pontocho", "start": "19:00", "duration_min": 90, "place": "Pontocho"},
        {"op": "add_plan", "day": "d1", "kind": "transit", "title": "Taxi"},
        {"op": "remove_plan", "plan": booked_h},
        {"op": "set_day", "day": "d1", "notes": "Bring [booking ref 1]"},
        {"op": "set_day", "day": "d1", "label": "Arrival and Pontocho"},
        {"op": "add_plan", "day": "d99", "kind": "activity", "title": "Nowhere"},
        {"op": "add_plan", "day": "d1", "kind": "activity", "title": "", "start": "10:00"}
    ]))
    .unwrap();
    let place = Id::from_u128(4242);
    let place_of = |h: &PlaceHint| (*h == PlaceHint::Name { name: "Pontocho".into() }).then_some(place);
    let (mut ids, zone_ok) = plan_env();
    let (good, bad) =
        proposal::changes(&f.trip, &ctx, &list, &place_of, &mut Env { new_id: &mut ids, zone_ok: &zone_ok });
    let texts: Vec<&str> = good.iter().map(|p| p.text.as_str()).collect();
    assert_eq!(texts, ["Add \"Dinner at Pontocho\" to day 1 at 19:00", "Change the name of day 1"]);
    assert_eq!(good[0].ops.len(), 2, "the duration is a second op");
    let refused: Vec<usize> = bad.iter().map(|(n, _)| *n).collect();
    assert_eq!(refused, [1, 2, 3, 5, 6], "{bad:?}");
    assert!(bad[1].1.contains("booked"));
    assert!(bad[2].1.contains("placeholder"));
    // Applying the accepted ops to the real trip works and is the same.
    let mut t = f.trip.clone();
    let (mut ids, zone_ok) = plan_env();
    for p in &good {
        crate::ops::apply_all(&mut t, &p.ops, &mut Env { new_id: &mut ids, zone_ok: &zone_ok }).unwrap();
    }
    let added = t.items.iter().find(|i| i.title == "Dinner at Pontocho").unwrap();
    assert_eq!((added.place, added.duration_min), (Some(place), Some(90)));
}

#[test]
fn unknown_fields_and_odd_times_are_refused() {
    assert!(
        serde_json::from_value::<Change>(
            json!({"op": "add_plan", "day": "d1", "kind": "meal", "title": "x", "id": "abc"})
        )
        .is_err()
    );
    assert!(
        serde_json::from_value::<Change>(
            json!({"op": "add_plan", "day": "d1", "kind": "meal", "title": "x", "start": "25:00"})
        )
        .is_err()
    );
    assert!(serde_json::from_value::<Change>(json!({"op": "write_trip"})).is_err());
    let c: Change =
        serde_json::from_value(json!({"op": "edit_plan", "plan": "d1i1", "start": null, "end": "9:30"})).unwrap();
    match c {
        Change::EditPlan { start, end, .. } => {
            assert_eq!(start, Some(None));
            assert_eq!(end, Some(Some(jiff::civil::time(9, 30, 0, 0))));
        }
        _ => unreachable!(),
    }
    assert_eq!(PlaceHint::parse("osm:Node/123"), Some(PlaceHint::Osm { osm_type: "node".into(), osm_id: 123 }));
    assert_eq!(PlaceHint::parse("osm:file/1"), None);
}

#[test]
fn ideas_find_their_stop() {
    let f = fixture("kansai");
    let s2 = f.trip.route()[1].id;
    let base = |stop: Option<&str>| -> Context {
        let _ = stop;
        context::build(&Input {
            trip: &f.trip,
            places: &f.places,
            private: &f.private,
            ideas: &[],
            traveler: &Traveler::default(),
            focus: Focus::Trip,
            classes: &[],
            photos: None,
        })
    };
    let ctx = base(None);
    let drafts: Vec<IdeaDraft> = serde_json::from_value(json!([
        {"stop": "s2", "title": "Dotonbori at night", "kind": "sight", "why": "Neon and street food.", "minutes": 90, "place": "osm:way/5"},
        {"title": "Somewhere", "kind": "food", "why": "No stop given on a trip ask."},
        {"stop": "s2", "title": "Call [contact 1]", "kind": "other", "why": ""}
    ]))
    .unwrap();
    let (good, bad) = proposal::ideas(&ctx, &drafts);
    assert_eq!(good.len(), 1);
    assert_eq!(good[0].stop, Some(s2));
    assert_eq!(good[0].place, Some(PlaceHint::Osm { osm_type: "way".into(), osm_id: 5 }));
    assert_eq!(bad.iter().map(|(n, _)| *n).collect::<Vec<_>>(), [1, 2]);
}

use super::context::Context;

#[test]
fn hermes_answers_are_read_from_their_block() {
    let reply = "Here are three ideas near your ryokan.\n\n```tabidachi\n{\"summary\": \"Evening ideas\", \"ideas\": [{\"title\": \"Gion walk\", \"kind\": \"sight\", \"why\": \"Lanterns at dusk.\"}]}\n```\nEnjoy!";
    let a: Answer = proposal::answer_in(reply).unwrap().unwrap();
    assert_eq!(a.ideas.len(), 1);
    assert_eq!(proposal::prose_of(reply), "Here are three ideas near your ryokan.\n\n\nEnjoy!");
    assert!(proposal::answer_in("No block at all.").is_none());
    let bad = proposal::answer_in("```tabidachi\n{\"ideas\": [], \"extra\": 1}\n```").unwrap();
    assert!(bad.unwrap_err().contains("does not read"));
    let q = proposal::Choice { question: " Day trips? ".into(), answers: vec!["Yes".into(), " ".into()] };
    assert!(q.checked().is_err());
}

#[test]
fn photo_asks_read_and_marks_show_what_has_none() {
    let a = proposal::answer_in(
        "```tabidachi\n{\"summary\": \"Photos\", \"photos\": [{\"for\": \"s1\", \"query\": \"  Nara   park \"}]}\n```",
    )
    .unwrap()
    .unwrap();
    assert_eq!(a.photos.len(), 1);
    assert_eq!(a.photos[0].target, "s1");
    assert_eq!(a.photos[0].words().as_deref(), Some("Nara park"));
    let bad = proposal::answer_in(
        "```tabidachi\n{\"photos\": [{\"for\": \"s1\", \"query\": \"x\", \"url\": \"https://a\"}]}\n```",
    );
    assert!(bad.unwrap().is_err(), "an agent never gives a picture's address");
    assert_eq!(proposal::PhotoAsk { target: "s1".into(), query: " ".into() }.words(), None);

    let f = fixture("kansai");
    let traveler = Traveler::default();
    let input = |photos| Input {
        trip: &f.trip,
        places: &f.places,
        private: &f.private,
        ideas: &[],
        traveler: &traveler,
        focus: Focus::Trip,
        classes: &[],
        photos,
    };
    let off = context::build(&input(None));
    assert!(!off.text.contains("(no photo)"), "no marks when photos are off");
    let first = f.trip.route()[0].id;
    let have: std::collections::HashSet<Id> = f.trip.route().iter().skip(1).map(|s| s.id).collect();
    let on = context::build(&input(Some(&have)));
    let marked: Vec<&str> = on.text.lines().filter(|l| l.contains("(no photo)")).collect();
    let h = on.handles.of(first).unwrap();
    assert!(marked.iter().any(|l| l.starts_with(&format!("- {h} "))), "the first stop has none: {marked:?}");
    assert!(
        !marked.iter().any(|l| l.contains(" transit ") || l.contains(" note ")),
        "journeys and notes never get one: {marked:?}"
    );

    let t = Tools { photos: true, ..Tools::default() };
    for hermes in [false, true] {
        let s = prompt::system(&Facts { hermes, classes: &[], tools: &t });
        assert!(s.contains("never give a picture's web address"), "hermes={hermes}");
    }
    assert!(!prompt::system(&Facts { hermes: false, classes: &[], tools: &Tools::default() }).contains("Photos:"));
    let names: Vec<String> = prompt::tools(&t)
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x["function"]["name"].as_str().unwrap().to_string())
        .collect();
    assert!(names.contains(&"propose_photos".to_string()));
    assert!(!prompt::tools(&Tools::default()).to_string().contains("propose_photos"));
}

#[test]
fn the_system_prompt_follows_the_profile() {
    let t = Tools { places_near: true, ..Tools::default() };
    let none = prompt::system(&Facts { hermes: false, classes: &[], tools: &t });
    assert!(none.contains("hidden from you"));
    assert!(none.contains("propose_ideas"));
    let all = prompt::system(&Facts { hermes: true, classes: &Class::ALL, tools: &t });
    assert!(all.contains("Never put any of them in a search query"));
    assert!(all.contains("```tabidachi"));
    assert!(!all.contains("Others are hidden"));
    let names: Vec<String> = prompt::tools(&t)
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x["function"]["name"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(names, ["places_near", "propose_ideas", "propose_changes", "ask_choice"]);
}

#[test]
fn route_changes_use_new_stops_and_keep_what_is_booked() {
    let f = fixture("kansai");
    let ctx = context::build(&Input {
        trip: &f.trip,
        places: &f.places,
        private: &f.private,
        ideas: &[],
        traveler: &Traveler::default(),
        focus: Focus::Route,
        classes: &[],
        photos: None,
    });
    assert!(ctx.text.contains("The ask is about: the route"), "{}", ctx.text);
    assert!(
        ctx.text.contains("Home: Utrecht; the route starts there on Thu 2027-04-01 and ends there on Tue 2027-04-06."),
        "{}",
        ctx.text
    );
    assert!(ctx.text.contains("km from home"), "{}", ctx.text);
    assert!(ctx.text.contains("km from s1"), "{}", ctx.text);
    assert!(ctx.text.contains("The brief:\n- Where: Kansai\n- How long: about 5 nights"), "{}", ctx.text);
    assert!(ctx.text.contains("Notes: Remember the [private note 1]."), "{}", ctx.text);
    let list: Vec<Change> = serde_json::from_value(json!([
        {"op": "add_stop", "name": "Hiroshima", "nights": 2, "after": "s2"},
        {"op": "set_nights", "stop": "n1", "nights": 3},
        {"op": "move_stop", "stop": "n1", "after": "start"},
        {"op": "set_nights", "stop": "s1", "nights": 2},
        {"op": "remove_stop", "stop": "s2"},
        {"op": "set_nights", "stop": "n2", "nights": 1},
        {"op": "add_stop", "name": "Nara [private note 1]", "nights": 1},
        {"op": "set_nights", "stop": "s2", "nights": 1},
        {"op": "add_stop", "name": "Kobe", "nights": 1},
        {"op": "remove_stop", "stop": "n3"}
    ]))
    .unwrap();
    let hiroshima = Id::from_u128(4343);
    let place_of = |h: &PlaceHint| (*h == PlaceHint::Name { name: "Hiroshima".into() }).then_some(hiroshima);
    let (mut ids, zone_ok) = plan_env();
    let (good, bad) =
        proposal::changes(&f.trip, &ctx, &list, &place_of, &mut Env { new_id: &mut ids, zone_ok: &zone_ok });
    let texts: Vec<&str> = good.iter().map(|p| p.text.as_str()).collect();
    assert_eq!(
        texts,
        [
            "Add Hiroshima, 2 nights after Osaka",
            "Hiroshima: 2 to 3 nights",
            "Move Hiroshima to the start",
            "Add Kobe, 1 night at the end",
            "Remove Kobe"
        ]
    );
    let needs: Vec<Vec<usize>> = good.iter().map(|p| p.needs.clone()).collect();
    assert_eq!(needs, [vec![], vec![0], vec![0], vec![], vec![3]]);
    assert!(good.iter().all(|p| p.is_route()));
    let why: HashMap<usize, &str> = bad.iter().map(|(n, w)| (*n, w.as_str())).collect();
    assert_eq!(why.keys().copied().collect::<std::collections::BTreeSet<_>>(), [3, 4, 5, 6, 7].into());
    assert!(why[&3].contains("booked"), "{}", why[&3]);
    assert!(why[&4].contains("plan"), "{}", why[&4]);
    assert!(why[&5].contains("n2 was not added"), "{}", why[&5]);
    assert!(why[&6].contains("placeholder"), "{}", why[&6]);
    assert!(why[&7].contains("still has"), "the applier's own reason: {}", why[&7]);
    // Applied in order to the real trip: Hiroshima first with its place.
    let mut t = f.trip.clone();
    let (mut ids, zone_ok) = plan_env();
    for p in &good {
        crate::ops::apply_all(&mut t, &p.ops, &mut Env { new_id: &mut ids, zone_ok: &zone_ok }).unwrap();
    }
    let names: Vec<&str> = t.route().iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["Hiroshima", "Kyoto", "Osaka"]);
    assert_eq!((t.route()[0].nights, t.route()[0].place), (3, Some(hiroshima)));
}

#[test]
fn a_blank_trip_gets_a_route() {
    let trip = Trip {
        id: Id::from_u128(9),
        title: "Japan".into(),
        brief: crate::brief::Brief {
            place: "Japan".into(),
            nights: Some(14),
            when: "April".into(),
            ..Default::default()
        },
        ..Trip::default()
    };
    let places = HashMap::new();
    let ctx = context::build(&Input {
        trip: &trip,
        places: &places,
        private: &[],
        ideas: &[],
        traveler: &Traveler::default(),
        focus: Focus::Route,
        classes: &[],
        photos: None,
    });
    assert!(ctx.text.contains("Route:\n- no stops yet: the route is open."), "{}", ctx.text);
    assert!(ctx.text.contains("- When: April"));
    let list: Vec<Change> = serde_json::from_value(json!([
        {"op": "add_stop", "name": "Tokyo", "nights": 4},
        {"op": "add_stop", "name": "Kyoto", "nights": 4, "after": "n1"},
        {"op": "add_stop", "name": "Kanazawa", "nights": 2, "after": "n1"}
    ]))
    .unwrap();
    let (mut ids, zone_ok) = plan_env();
    let (good, bad) =
        proposal::changes(&trip, &ctx, &list, &|_| None, &mut Env { new_id: &mut ids, zone_ok: &zone_ok });
    assert!(bad.is_empty(), "{bad:?}");
    assert_eq!(good[2].needs, vec![0]);
    let mut t = trip.clone();
    let (mut ids, zone_ok) = plan_env();
    for p in &good {
        crate::ops::apply_all(&mut t, &p.ops, &mut Env { new_id: &mut ids, zone_ok: &zone_ok }).unwrap();
    }
    let names: Vec<&str> = t.route().iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["Tokyo", "Kanazawa", "Kyoto"]);
    assert_eq!(t.ordered_days().len(), 4 + 2 + 4 + 1, "days follow the new stops, and the way home");
}

/// A BC trip from bounds only (milestone 7): five nights from 1 July,
/// ending elsewhere, two family nights in Kelowna fixed on 3 and 4 July.
fn bounded() -> (Trip, HashMap<Id, PlaceBrief>, Vec<IdeaBrief>) {
    let p = |n: u128| Id::from_u128(0x7000 + n);
    let mut places = HashMap::new();
    let mut put = |id: Id, name: &str, area: &str, lat: f64, lon: f64| {
        places.insert(id, PlaceBrief { name: name.into(), area: area.into(), lat: Some(lat), lon: Some(lon) });
    };
    put(p(1), "Vancouver International Airport", "Richmond", 49.19, -123.18);
    put(p(2), "Calgary International Airport", "Calgary", 51.13, -114.01);
    put(p(3), "Kelowna", "Kelowna", 49.89, -119.49);
    put(p(4), "Stanley Park", "Vancouver", 49.30, -123.14);
    put(p(5), "Granville Island", "Vancouver", 49.27, -123.13);
    put(p(6), "Lake Louise", "Banff", 51.42, -116.18);
    let start = jiff::civil::date(2027, 7, 1);
    let trip = Trip {
        id: Id::from_u128(77),
        title: "British Columbia".into(),
        start_date: Some(start),
        home: Some(p(1)),
        end_place: Some(p(2)),
        brief: crate::brief::Brief {
            place: "British Columbia".into(),
            nights: Some(5),
            ends: Some(jiff::civil::date(2027, 7, 6)),
            fixed: vec![crate::brief::Fixed {
                date: jiff::civil::date(2027, 7, 3),
                nights: 2,
                place_name: "Kelowna".into(),
                place: Some(p(3)),
                what: "Family".into(),
            }],
            ..Default::default()
        },
        ..Trip::default()
    };
    let idea = |n: u128, title: &str, minutes: u16, place: u128, status: &str| IdeaBrief {
        id: Id::from_u128(0x9000 + n),
        stop: None,
        title: title.into(),
        kind: IdeaKind::Sight,
        status: status.into(),
        minutes: Some(minutes),
        place: Some(p(place)),
    };
    let ideas = vec![
        idea(1, "Stanley Park", 180, 4, "kept"),
        idea(2, "Granville Island", 120, 5, "kept"),
        idea(3, "Lake Louise", 240, 6, "kept"),
        idea(4, "Somewhere undecided", 60, 6, "new"),
    ];
    (trip, places, ideas)
}

fn draft_ctx(trip: &Trip, places: &HashMap<Id, PlaceBrief>, ideas: &[IdeaBrief]) -> context::Context {
    context::build(&Input {
        trip,
        places,
        private: &[],
        ideas,
        traveler: &Traveler::default(),
        focus: Focus::Draft,
        classes: &[],
        photos: None,
    })
}

#[test]
fn a_draft_context_gives_bounds_fixed_days_and_areas() {
    let (trip, places, ideas) = bounded();
    let ctx = draft_ctx(&trip, &places, &ideas);
    assert!(ctx.draft && ctx.trip_ideas && ctx.stop.is_none());
    let t = &ctx.text;
    assert!(t.contains("Starts: Richmond on Thu 2027-07-01."), "{t}");
    assert!(t.contains("Ends: Calgary on Tue 2027-07-06; the route ends there"), "{t}");
    assert!(t.contains("- f1 Sat 2027-07-03, 2 nights, in Kelowna"), "{t}");
    assert!(t.contains("\"Family\""), "{t}");
    assert!(t.contains("Wanted ideas, to build the draft from"), "{t}");
    assert!(t.contains("Area A: i1, i2"), "the two Vancouver ideas share an area: {t}");
    assert!(t.contains("Area B: i3"), "{t}");
    assert!(t.contains("Between areas: A-B"), "{t}");
    assert!(t.contains("i4 \"Somewhere undecided\" (sight, not decided yet, for the whole trip)"), "{t}");
    assert!(!has_uuid(t));
    assert!(prompt::ask(&ctx, "Build a draft").contains("How to draft"));
    let wish = context::build(&Input { focus: Focus::Wishlist, ..input_of(&trip, &places, &ideas) });
    assert!(prompt::ask(&wish, "Ideas along the way").contains("propose ideas for the whole trip"));
}

fn input_of<'a>(trip: &'a Trip, places: &'a HashMap<Id, PlaceBrief>, ideas: &'a [IdeaBrief]) -> Input<'a> {
    static TRAVELER: std::sync::OnceLock<Traveler> = std::sync::OnceLock::new();
    Input {
        trip,
        places,
        private: &[],
        ideas,
        traveler: TRAVELER.get_or_init(Traveler::default),
        focus: Focus::Trip,
        classes: &[],
        photos: None,
    }
}

#[test]
fn a_draft_keeps_fixed_days_and_places_wanted_ideas() {
    let (trip, places, ideas) = bounded();
    let ctx = draft_ctx(&trip, &places, &ideas);
    let list: Vec<Change> = serde_json::from_value(json!([
        {"op": "add_stop", "name": "Vancouver", "nights": 2},
        {"op": "add_stop", "fixed": "f1", "after": "n1"},
        {"op": "add_stop", "name": "Banff", "nights": 1, "after": "n2"},
        {"op": "place_idea", "idea": "i1", "day": "n1.1"},
        {"op": "place_idea", "idea": "i2", "day": "n1.2", "start": "10:00"},
        {"op": "place_idea", "idea": "i3", "day": "n3.1"},
        {"op": "place_idea", "idea": "i3", "day": "n3.1"},
        {"op": "set_day", "day": "n1.1", "label": "Seawall and forest"},
        {"op": "place_idea", "idea": "i9", "day": "n1.1"}
    ]))
    .unwrap();
    let (mut ids, zone_ok) = plan_env();
    let (good, bad) =
        proposal::changes(&trip, &ctx, &list, &|_| None, &mut Env { new_id: &mut ids, zone_ok: &zone_ok });
    let reasons: Vec<&str> = bad.iter().map(|b| b.1.as_str()).collect();
    assert_eq!(reasons, ["i3 is already on a day.", "i9 is not an idea."], "{bad:?}");
    assert_eq!(good.len(), 7);
    assert_eq!(good[1].text, "Add Kelowna, 2 nights after Vancouver (Family, fixed)");
    assert!(
        matches!(good[1].ops.last(), Some(crate::ops::Op::SetStay { stay: Some(s), .. }) if s.booking.status == BookingStatus::Held)
    );
    assert_eq!(good[3].text, "Put \"Stanley Park\" on day 1");
    assert_eq!(good[4].text, "Put \"Granville Island\" on day 2 at 10:00");
    assert_eq!(good[3].needs, vec![0], "a plan on a new stop's day waits for that stop");
    assert_eq!(good[3].idea, Some(Id::from_u128(0x9001)));
    assert_eq!(good[3].day_refs.len(), 1);

    // Accepted later, the new stops' days have other ids: the plans are
    // bound to them.
    let mut t = trip.clone();
    let mut n = 0u128;
    let mut other = move || {
        n += 1;
        Id::from_u128(0xdddd_0000 + n)
    };
    for p in &good {
        let ops = p.bound(&t).unwrap();
        crate::ops::apply_all(&mut t, &ops, &mut Env { new_id: &mut other, zone_ok: &zone_ok }).unwrap();
    }
    let names: Vec<&str> = t.route().iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["Vancouver", "Kelowna", "Banff"]);
    let day2 = t.ordered_days()[1].id;
    assert_eq!(t.day_items(day2)[0].title, "Granville Island");
    assert_eq!(t.ordered_days()[0].label, "Seawall and forest");
    let wanted: Vec<Id> = draft::wanted(&ideas).iter().map(|i| i.id).collect();
    assert_eq!(wanted.len(), 3);
    let placed: Vec<Id> = good.iter().filter_map(|p| p.idea).collect();
    let ok = draft::problems(&t, &places, &wanted, &placed, &[]);
    assert_eq!(ok, draft::Problems::default(), "fixed days kept, five nights, every wanted idea placed");

    // The family nights first: f1 moves, and the length is off.
    let list: Vec<Change> = serde_json::from_value(json!([
        {"op": "add_stop", "fixed": "f1"},
        {"op": "add_stop", "name": "Vancouver", "nights": 2, "after": "n1"}
    ]))
    .unwrap();
    let (mut ids, zone_ok) = plan_env();
    let (good, _) = proposal::changes(&trip, &ctx, &list, &|_| None, &mut Env { new_id: &mut ids, zone_ok: &zone_ok });
    let mut t = trip.clone();
    let (mut ids, zone_ok) = plan_env();
    for p in &good {
        crate::ops::apply_all(&mut t, &p.ops, &mut Env { new_id: &mut ids, zone_ok: &zone_ok }).unwrap();
    }
    let bad = draft::problems(&t, &places, &wanted, &[], &[Id::from_u128(0x9003)]);
    assert_eq!(bad.hard.len(), 2, "{:?}", bad.hard);
    assert!(bad.hard[0].starts_with("f1 (2 nights from Sat 2027-07-03 in Kelowna) is not kept"), "{:?}", bad.hard);
    assert!(bad.hard[1].contains("4 nights; the trip has 5"), "{:?}", bad.hard);
    assert_eq!(bad.missing, vec![Id::from_u128(0x9001), Id::from_u128(0x9002)], "i3 was left out with a reason");
}

#[test]
fn a_day_holds_about_nine_hours() {
    let (trip, places, mut ideas) = bounded();
    ideas[2].minutes = Some(400);
    ideas.push(IdeaBrief {
        id: Id::from_u128(0x9005),
        title: "Long hike".into(),
        minutes: Some(200),
        ..ideas[2].clone()
    });
    let ctx = draft_ctx(&trip, &places, &ideas);
    let list: Vec<Change> = serde_json::from_value(json!([
        {"op": "add_stop", "name": "Banff", "nights": 2},
        {"op": "place_idea", "idea": "i3", "day": "n1.1"},
        {"op": "place_idea", "idea": "i5", "day": "n1.1"},
        {"op": "place_idea", "idea": "i5", "day": "n1.2"},
        {"op": "place_idea", "idea": "i1", "day": "n1.3"}
    ]))
    .unwrap();
    let (mut ids, zone_ok) = plan_env();
    let (good, bad) =
        proposal::changes(&trip, &ctx, &list, &|_| None, &mut Env { new_id: &mut ids, zone_ok: &zone_ok });
    assert_eq!(good.len(), 3);
    assert_eq!(bad[0].1, "Day 1 would hold about 10 hours; put i5 on another day or leave it out.");
    assert_eq!(bad[1].1, "n1 has 2 days, so n1.3 is not one of them.");
}

#[test]
fn areas_and_links() {
    let groups = draft::areas(&[(49.3, -123.1), (51.42, -116.18), (49.27, -123.13), (51.40, -116.0)]);
    assert_eq!(groups, vec![vec![0, 2], vec![1, 3]]);
    assert_eq!(
        proposal::clean_url(" https://www.pc.gc.ca/en/pn-np/ab/banff "),
        "https://www.pc.gc.ca/en/pn-np/ab/banff"
    );
    for bad in [
        "http://example.com",
        "https://",
        "https://user@evil.com/",
        "https://exa mple.com",
        "javascript:alert(1)",
        "https://localhost/x",
    ] {
        assert_eq!(proposal::clean_url(bad), "", "{bad}");
    }
    let a: Answer = serde_json::from_str(
        r#"{"ideas": [{"title": "Butchart Gardens", "kind": "sight", "why": "Gardens", "url": "https://butchartgardens.com", "tickets": "advised", "tickets_note": "Timed entry in summer"}],
            "left_out": [{"idea": "i2", "reason": "Too far"}]}"#,
    )
    .unwrap();
    assert_eq!(a.ideas[0].tickets, Tickets::Advised);
    assert_eq!(a.left_out[0].reason, "Too far");
    let b = crate::brief::Brief { ends: Some(jiff::civil::date(2027, 7, 6)), ..Default::default() };
    assert_eq!(b.nights_from(Some(jiff::civil::date(2027, 7, 1))), Some(5));
    assert_eq!(b.nights_from(Some(jiff::civil::date(2027, 7, 9))), None);
}

#[test]
fn maybe_ideas_are_backups_and_groups_are_labels() {
    let (trip, places, mut ideas) = bounded();
    ideas.push(IdeaBrief {
        id: Id::from_u128(0x9006),
        title: "Capilano bridge".into(),
        minutes: Some(60),
        status: "maybe".into(),
        ..ideas[0].clone()
    });
    let ctx = draft_ctx(&trip, &places, &ideas);
    let t = &ctx.text;
    assert!(t.contains("Maybe ideas, backups") && t.contains("- i5 \"Capilano bridge\" (sight, about 60 min)"), "{t}");
    assert!(!t.contains("i5 \"Capilano bridge\" (sight, maybe"), "not on the board in a draft: {t}");
    let wish = context::build(&Input { focus: Focus::Wishlist, ..input_of(&trip, &places, &ideas) });
    assert!(
        wish.text.contains("i5 \"Capilano bridge\" (sight, maybe, kept for later, for the whole trip)"),
        "{}",
        wish.text
    );
    let asked = prompt::ask(&wish, "Ideas along the way");
    assert!(asked.contains("same short group"), "{asked}");
    let system = prompt::system(&Facts { hermes: false, classes: &[], tools: &Tools::default() });
    assert!(system.contains("Do not guess the traveler's taste from Maybe or turned down"), "{system}");
    assert!(system.contains("nice-to-sees are wishes, not requirements"), "{system}");
    assert!(prompt::ask(&ctx, "Build a draft").contains("Nice-to-sees in the brief are not required"));

    let list: Vec<Change> = serde_json::from_value(json!([
        {"op": "add_stop", "name": "Vancouver", "nights": 2},
        {"op": "place_idea", "idea": "i5", "day": "n1.1"}
    ]))
    .unwrap();
    let (mut ids, zone_ok) = plan_env();
    let (good, bad) =
        proposal::changes(&trip, &ctx, &list, &|_| None, &mut Env { new_id: &mut ids, zone_ok: &zone_ok });
    assert!(bad.is_empty(), "{bad:?}");
    assert_eq!(good[1].text, "Put \"Capilano bridge\" on day 1 (a backup from Maybe)");
    let wanted: Vec<Id> = draft::wanted(&ideas).iter().map(|i| i.id).collect();
    assert!(!wanted.contains(&Id::from_u128(0x9006)), "a Maybe idea is never required");

    let a: Answer = serde_json::from_str(
        r#"{"ideas": [{"title": "Lynn Canyon", "kind": "sight", "why": "Free bridge", "group": "  Vancouver   outdoors "}]}"#,
    )
    .unwrap();
    assert_eq!(a.ideas[0].group, "  Vancouver   outdoors ");
}
