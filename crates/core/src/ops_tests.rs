use jiff::civil::{Time, date};
use uuid::Uuid;

use super::*;
use crate::trip::{BookingStatus, Endpoint, Mode};

fn blank() -> Trip {
    Trip { id: Uuid::new_v4(), title: "Japan".into(), ..Trip::default() }
}

fn run(trip: &mut Trip, op: Op) -> Result<(), Refused> {
    let mut new_id = Uuid::new_v4;
    let zone_ok = |z: &str| ["UTC", "Asia/Tokyo", "Europe/Amsterdam"].contains(&z);
    let mut env = Env { new_id: &mut new_id, zone_ok: &zone_ok };
    apply(trip, &op, &mut env)
}

fn ok(trip: &mut Trip, op: Op) {
    run(trip, op).expect("applies");
}

fn add_stop(trip: &mut Trip, name: &str, nights: u16) -> Id {
    let id = Uuid::new_v4();
    ok(trip, Op::AddStop { id, name: name.into(), place: None, nights, tz: None, after: None });
    id
}

fn add_item(trip: &mut Trip, day: Id, title: &str, start: Option<Time>) -> Id {
    let id = Uuid::new_v4();
    ok(
        trip,
        Op::AddItem {
            id,
            day,
            kind: Kind::Activity,
            title: title.into(),
            start,
            end: None,
            place: None,
            notes: String::new(),
            optional: false,
            legs: vec![],
        },
    );
    id
}

fn t(h: i8, m: i8) -> Option<Time> {
    Some(Time::new(h, m, 0, 0).unwrap())
}

/// The stop name per day, "home" for the way home.
fn shape(trip: &Trip) -> Vec<String> {
    trip.ordered_days().iter().map(|d| d.stop.map_or("home".into(), |s| trip.stop(s).unwrap().name.clone())).collect()
}

fn titles(trip: &Trip, day: Id) -> Vec<String> {
    trip.day_items(day).iter().map(|i| i.title.clone()).collect()
}

fn day(trip: &Trip, n: usize) -> Id {
    trip.ordered_days()[n].id
}

#[test]
fn days_follow_nights() {
    let mut trip = blank();
    assert!(trip.ordered_days().is_empty());
    add_stop(&mut trip, "Tokyo", 3);
    let kyoto = add_stop(&mut trip, "Kyoto", 2);
    assert_eq!(shape(&trip), ["Tokyo", "Tokyo", "Tokyo", "Kyoto", "Kyoto", "home"]);
    let idx: Vec<u16> = trip.ordered_days().iter().map(|d| d.index).collect();
    assert_eq!(idx, [0, 1, 2, 3, 4, 5]);
    // Zero nights: a stop you pass through takes no day of its own.
    ok(&mut trip, Op::SetStop { id: kyoto, name: None, place: None, nights: Some(0), tz: None });
    assert_eq!(shape(&trip), ["Tokyo", "Tokyo", "Tokyo", "home"]);
}

#[test]
fn dates_are_optional_and_derived() {
    let mut trip = blank();
    add_stop(&mut trip, "Tokyo", 2);
    let d2 = trip.ordered_days()[2].clone();
    assert_eq!(trip.date_of(&d2), None);
    ok(
        &mut trip,
        Op::SetTrip { title: None, start_date: Some(Some(date(2027, 4, 1))), brief: None, home: None, end_place: None },
    );
    assert_eq!(trip.date_of(&d2), Some(date(2027, 4, 3)));
    ok(&mut trip, Op::SetTrip { title: None, start_date: Some(None), brief: None, home: None, end_place: None });
    assert_eq!(trip.start_date, None);
}

#[test]
fn plans_move_with_their_stop() {
    let mut trip = blank();
    let tokyo = add_stop(&mut trip, "Tokyo", 2);
    let kyoto = add_stop(&mut trip, "Kyoto", 1);
    let k = day(&trip, 2);
    add_item(&mut trip, k, "Kinkaku-ji", None);
    // Kyoto first: its day (and plan) goes along.
    ok(&mut trip, Op::MoveStop { id: kyoto, after: None });
    assert_eq!(shape(&trip), ["Kyoto", "Tokyo", "Tokyo", "home"]);
    assert_eq!(titles(&trip, day(&trip, 0)), ["Kinkaku-ji"]);
    ok(&mut trip, Op::MoveStop { id: kyoto, after: Some(tokyo) });
    assert_eq!(shape(&trip), ["Tokyo", "Tokyo", "Kyoto", "home"]);
}

#[test]
fn fewer_nights_never_lose_plans() {
    let mut trip = blank();
    let tokyo = add_stop(&mut trip, "Tokyo", 3);
    let last = day(&trip, 2);
    add_item(&mut trip, last, "Ghibli museum", None);
    let err =
        run(&mut trip, Op::SetStop { id: tokyo, name: None, place: None, nights: Some(2), tz: None }).unwrap_err();
    assert!(err.0.contains("still has 1 plan"), "{err}");
    assert_eq!(shape(&trip).len(), 4, "refused: unchanged");
    // Empty days go quietly; a removed plan does not hold a day.
    let id = trip.day_items(last)[0].id;
    ok(&mut trip, Op::RemoveItem { id });
    ok(&mut trip, Op::SetStop { id: tokyo, name: None, place: None, nights: Some(2), tz: None });
    assert_eq!(shape(&trip), ["Tokyo", "Tokyo", "home"]);
    assert!(trip.item(id).is_none(), "a removed plan goes with its day");
}

#[test]
fn removing_a_stop_can_be_undone() {
    let mut trip = blank();
    add_stop(&mut trip, "Tokyo", 1);
    let kyoto = add_stop(&mut trip, "Kyoto", 2);
    let k = day(&trip, 1);
    add_item(&mut trip, k, "Fushimi Inari", t(8, 0));
    ok(&mut trip, Op::RemoveStop { id: kyoto });
    assert_eq!(shape(&trip), ["Tokyo", "home"]);
    // Its days are hidden, not gone, and cannot take new plans.
    assert!(run(&mut trip, Op::SetDay { id: k, label: Some("x".into()), notes: None }).is_err());
    ok(&mut trip, Op::RestoreStop { id: kyoto });
    assert_eq!(shape(&trip), ["Tokyo", "Kyoto", "Kyoto", "home"]);
    assert_eq!(titles(&trip, k), ["Fushimi Inari"]);
}

#[test]
fn the_last_stop_keeps_the_way_home() {
    let mut trip = blank();
    let only = add_stop(&mut trip, "Lisbon", 2);
    let home = day(&trip, 2);
    add_item(&mut trip, home, "Taxi to the airport", None);
    assert!(run(&mut trip, Op::RemoveStop { id: only }).unwrap_err().0.contains("way home"));
}

#[test]
fn timed_plans_follow_their_time() {
    let mut trip = blank();
    add_stop(&mut trip, "Kyoto", 1);
    let d = day(&trip, 0);
    add_item(&mut trip, d, "Lunch", t(12, 0));
    add_item(&mut trip, d, "Temple", t(9, 0));
    add_item(&mut trip, d, "Wander", None);
    add_item(&mut trip, d, "Dinner", t(19, 0));
    assert_eq!(titles(&trip, d), ["Temple", "Lunch", "Wander", "Dinner"]);
    // Changing a time moves the plan to just before the next later one;
    // untimed plans keep their place.
    let temple = trip.day_items(d)[0].id;
    ok(&mut trip, Op::SetItem(ItemPatch { id: temple, start: Some(t(15, 0)), ..Default::default() }));
    assert_eq!(titles(&trip, d), ["Lunch", "Wander", "Temple", "Dinner"]);
    // Untimed plans go where they are dropped.
    let wander = trip.day_items(d)[1].id;
    ok(&mut trip, Op::MoveItem { id: wander, day: d, after: None });
    assert_eq!(titles(&trip, d), ["Wander", "Lunch", "Temple", "Dinner"]);
}

fn set_none(id: Id) -> Op {
    Op::SetItem(ItemPatch { id, ..Default::default() })
}

#[test]
fn moving_between_days() {
    let mut trip = blank();
    add_stop(&mut trip, "Kyoto", 2);
    let (a, b) = (day(&trip, 0), day(&trip, 1));
    let x = add_item(&mut trip, a, "Arashiyama", None);
    let y = add_item(&mut trip, b, "Nara", None);
    let z = add_item(&mut trip, b, "Uji", None);
    ok(&mut trip, Op::MoveItem { id: x, day: b, after: Some(y) });
    assert_eq!(titles(&trip, b), ["Nara", "Arashiyama", "Uji"]);
    assert!(titles(&trip, a).is_empty());
    // An anchor on another day is refused.
    assert!(run(&mut trip, Op::MoveItem { id: z, day: a, after: Some(y) }).is_err());
}

#[test]
fn crowded_keys_renumber() {
    let mut trip = blank();
    add_stop(&mut trip, "Kyoto", 1);
    let d = day(&trip, 0);
    let first = add_item(&mut trip, d, "first", None);
    let mut last = add_item(&mut trip, d, "second", None);
    // Keep inserting right after `first` until the gap is gone.
    for n in 0..40 {
        last = add_item(&mut trip, d, &format!("n{n}"), None);
        ok(&mut trip, Op::MoveItem { id: last, day: d, after: Some(first) });
    }
    let got = titles(&trip, d);
    assert_eq!(got.first().unwrap(), "first");
    assert_eq!(got[1], "n39");
    assert_eq!(got.last().unwrap(), "second");
    let keys: Vec<i64> = trip.day_items(d).iter().map(|i| i.sort).collect();
    assert!(keys.windows(2).all(|w| w[0] < w[1]), "{keys:?}");
    let _ = last;
}

#[test]
fn transit_starts_when_it_leaves() {
    let mut trip = blank();
    add_stop(&mut trip, "Osaka", 1);
    let d = day(&trip, 0);
    let leg = Leg {
        mode: Mode::Flight,
        carrier: "kl".into(),
        from: Endpoint { code: "ams".into(), time: t(11, 55), ..Default::default() },
        to: Endpoint {
            code: "KIX".into(),
            time: t(8, 35),
            day_offset: 1,
            tz: Some("Asia/Tokyo".into()),
            ..Default::default()
        },
    };
    let id = Uuid::new_v4();
    ok(
        &mut trip,
        Op::AddItem {
            id,
            day: d,
            kind: Kind::Transit,
            title: "Flight".into(),
            start: None,
            end: None,
            place: None,
            notes: String::new(),
            optional: false,
            legs: vec![leg.clone()],
        },
    );
    let item = trip.item(id).unwrap();
    assert_eq!(item.start, t(11, 55));
    assert_eq!(item.legs[0].from.code, "AMS");
    let mut bad = leg;
    bad.to.tz = Some("Mars/Olympus".into());
    let err = run(&mut trip, Op::SetItem(ItemPatch { id, legs: Some(vec![bad]), ..Default::default() })).unwrap_err();
    assert!(err.0.contains("not a time zone"));
}

#[test]
fn input_is_checked() {
    let mut trip = blank();
    assert!(
        run(
            &mut trip,
            Op::SetTrip { title: Some("  ".into()), start_date: None, brief: None, home: None, end_place: None }
        )
        .is_err()
    );
    assert!(
        run(
            &mut trip,
            Op::SetTrip { title: Some("x".repeat(201)), start_date: None, brief: None, home: None, end_place: None }
        )
        .is_err()
    );
    let id = Uuid::new_v4();
    let big = Op::AddStop { id, name: "Moon".into(), place: None, nights: 366, tz: None, after: None };
    assert!(run(&mut trip, big).is_err());
    add_stop(&mut trip, "Kyoto", 1);
    let d = day(&trip, 0);
    let i = add_item(&mut trip, d, "Temple", None);
    let js = Op::SetItem(ItemPatch { id: i, url: Some("javascript:alert(1)".into()), ..Default::default() });
    assert!(run(&mut trip, js).is_err());
    ok(&mut trip, Op::SetItem(ItemPatch { id: i, url: Some(" https://example.org ".into()), ..Default::default() }));
    assert_eq!(trip.item(i).unwrap().url, "https://example.org");
}

#[test]
fn stays_and_bookings() {
    let mut trip = blank();
    let s = add_stop(&mut trip, "Kyoto", 2);
    let stay = Stay {
        booking: Booking { id: Uuid::new_v4(), status: BookingStatus::Booked, provider: "Booking.com".into() },
        name: "Hotel Kanra".into(),
        place: None,
        check_in: t(15, 0),
        check_out: t(11, 0),
    };
    ok(&mut trip, Op::SetStay { stop: s, stay: Some(stay.clone()) });
    assert_eq!(trip.stop(s).unwrap().stay.as_ref(), Some(&stay));
    ok(&mut trip, Op::SetStay { stop: s, stay: None });
    assert!(trip.stop(s).unwrap().stay.is_none());
}

#[test]
fn all_or_nothing() {
    let mut trip = blank();
    let mut new_id = Uuid::new_v4;
    let zone_ok = |_: &str| true;
    let mut env = Env { new_id: &mut new_id, zone_ok: &zone_ok };
    let ops = [
        Op::SetTrip { title: Some("Changed".into()), start_date: None, brief: None, home: None, end_place: None },
        Op::RemoveItem { id: Uuid::new_v4() },
    ];
    assert!(apply_all(&mut trip, &ops, &mut env).is_err());
    assert_eq!(trip.title, "Japan");
}

#[test]
fn diff_names_the_rows() {
    let mut trip = blank();
    let s = add_stop(&mut trip, "Kyoto", 2);
    let before = trip.clone();
    ok(&mut trip, Op::SetStop { id: s, name: None, place: None, nights: Some(1), tz: None });
    let c = diff(&before, &trip);
    assert_eq!(c.stops, [s]);
    assert_eq!(c.gone_days.len(), 1);
    assert_eq!(c.days.len(), 1, "the way home moved up one");
    assert!(!c.trip);
    assert!(diff(&trip, &trip).is_empty());
}

#[test]
fn ops_read_from_json() {
    let id = Uuid::new_v4();
    let op: Op = serde_json::from_value(serde_json::json!({"op": "set_item", "id": id, "start": null})).unwrap();
    assert_eq!(op, Op::SetItem(ItemPatch { id, start: Some(None), ..Default::default() }));
    let op: Op = serde_json::from_value(serde_json::json!({"op": "set_item", "id": id, "start": "10:30"})).unwrap();
    assert_eq!(op, Op::SetItem(ItemPatch { id, start: Some(t(10, 30)), ..Default::default() }));
    let op: Op = serde_json::from_value(serde_json::json!({"op": "set_item", "id": id})).unwrap();
    assert_eq!(op, set_none(id));
    // Unknown fields are refused, not ignored.
    assert!(serde_json::from_value::<Op>(serde_json::json!({"op": "remove_item", "id": id, "why": 1})).is_err());
}

/// Stored operations (proposals, the journal) read back as written: an
/// untouched field stays untouched, a cleared one stays cleared.
#[test]
fn patches_survive_json() {
    let id = Uuid::new_v4();
    let only_duration = Op::SetItem(ItemPatch { id, duration_min: Some(Some(90)), ..ItemPatch::default() });
    let clears_start = Op::SetItem(ItemPatch { id, start: Some(None), ..ItemPatch::default() });
    for op in [only_duration, clears_start] {
        let back: Op = serde_json::from_str(&serde_json::to_string(&op).unwrap()).unwrap();
        assert_eq!(back, op);
    }
}
