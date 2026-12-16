use super::*;
use crate::build::NotesOf;
use crate::private::Class;
use crate::trip::{BookingStatus, Kind, Mode, Trip};

fn convert_fixture(json: &str) -> Built {
    let mut n = 0u128;
    let mut ids = move || {
        n += 1;
        Id::from_u128(n)
    };
    let zone_ok = |z: &str| z.contains('/');
    convert(json, Id::from_u128(1_000_000), Env { new_id: &mut ids, zone_ok: &zone_ok }).unwrap()
}

fn item<'a>(t: &'a Trip, title: &str) -> &'a crate::trip::Item {
    t.items.iter().find(|i| i.title == title).unwrap_or_else(|| panic!("no plan {title}"))
}

fn day_no(t: &Trip, i: &crate::trip::Item) -> u16 {
    t.day(i.day).unwrap().index + 1
}

/// The report as text, compared with a committed copy. Set
/// `UPDATE_GOLDEN=1` to rewrite the copies after a deliberate change.
fn golden(name: &str, r: &Report) {
    let mut text = String::new();
    for l in &r.lines {
        text.push_str(&format!("{} | {} | {}\n", l.kind.as_str(), l.at, l.text));
    }
    for s in &r.suggestions {
        text.push_str(&format!("suggest {} | {} | {}\n", s.class.as_str(), s.at, s.value));
    }
    let path = format!("{}/fixtures/v1/{name}.report.txt", env!("CARGO_MANIFEST_DIR"));
    if std::env::var_os("UPDATE_GOLDEN").is_some() {
        std::fs::write(&path, &text).unwrap();
    }
    let want = std::fs::read_to_string(&path).unwrap_or_default();
    assert_eq!(text, want, "the {name} report changed; rerun with UPDATE_GOLDEN=1 if that is intended");
}

#[test]
fn a_v1_trip_comes_over_whole() {
    let b = convert_fixture(include_str!("../fixtures/v1/kansai.json"));
    let t = &b.trip;
    assert_eq!(t.title, "Kansai in spring");
    assert_eq!(t.start_date, Some("2027-04-01".parse().unwrap()));
    let route = t.route();
    assert_eq!(route.iter().map(|s| (s.name.as_str(), s.nights)).collect::<Vec<_>>(), [("Kyoto", 3), ("Osaka", 2)]);
    assert!(route.iter().all(|s| s.tz.as_deref() == Some("Asia/Tokyo")));
    assert_eq!(t.ordered_days().len(), 6);

    // The stay, its booking reference and address sealed apart.
    let stay = route[0].stay.as_ref().unwrap();
    assert_eq!((stay.name.as_str(), stay.booking.status), ("Hotel Kanra Kyoto", BookingStatus::Booked));
    assert_eq!(stay.check_in, Some("15:00".parse().unwrap()));
    assert_eq!(route[1].stay.as_ref().unwrap().booking.status, BookingStatus::Idea);
    let private: Vec<(Class, &str)> = b.private.iter().map(|p| (p.class, p.value.as_str())).collect();
    for want in [
        (Class::BookingRefs, "4021-338-1170"),
        (Class::StayAddresses, "190 Kitamachi, Shimogyo Ward, Kyoto"),
        (Class::FlightNumbers, "KL867"),
        (Class::FlightNumbers, "KL868"),
        (Class::BookingRefs, "TBL88213"),
    ] {
        assert!(private.contains(&want), "{want:?} in {private:?}");
    }
    assert!(t.items.iter().all(|i| !i.notes.contains("KL867") && !i.notes.contains("4021")), "never in notes");

    // The flight: +1 on arrival, codes kept, places from the coordinates.
    let fly = item(t, "Flight to Osaka");
    assert_eq!((fly.kind, fly.legs[0].mode, day_no(t, fly)), (Kind::Transit, Mode::Flight, 1));
    assert_eq!(
        (fly.legs[0].from.code.as_str(), fly.legs[0].to.code.as_str(), fly.legs[0].to.day_offset),
        ("AMS", "KIX", 1)
    );
    assert_eq!(fly.start, Some("21:05".parse().unwrap()));
    assert!(fly.legs[0].from.place.is_some());
    // The check-in event folded into the stay, not a plan.
    assert!(!t.items.iter().any(|i| i.title.contains("Check in")));

    let inari = item(t, "Fushimi Inari");
    assert_eq!((day_no(t, inari), inari.duration_min, inari.url.as_str()), (2, Some(180), "https://inari.jp"));
    let place = b.places.iter().find(|p| Some(p.id) == inari.place).unwrap();
    assert_eq!(
        (place.lat, place.lon, place.address.as_str()),
        (34.9671, 135.7727, "68 Fukakusa Yabunouchicho, Fushimi Ward")
    );
    assert_eq!(item(t, "Lunch at Nishiki Market").kind, Kind::Meal);
    let grove = item(t, "Bamboo grove");
    let p = b.places.iter().find(|p| Some(p.id) == grove.place).unwrap();
    assert_eq!(p.name, "Bamboo grove", "a place without its own name is named after the plan");
    assert!(!item(t, "Flight home").notes.contains("Where:"));
    let kiyomizu = item(t, "Kiyomizu-dera evening illumination");
    assert!(kiyomizu.optional && kiyomizu.place.is_none() && kiyomizu.notes.contains("Where: Kiyomizu-dera"));
    assert_eq!(kiyomizu.booking.as_ref().map(|b| b.status), Some(BookingStatus::Idea));

    // Options: the chosen one is plans, the other is notes on its day.
    let day3 = t.ordered_days()[2];
    assert_eq!(day_no(t, item(t, "Bamboo grove")), 3);
    assert!(
        day3.notes.contains("Option: Nara day trip") && day3.notes.contains("- 09:30 Train to Nara"),
        "{}",
        day3.notes
    );
    assert_eq!(day3.label, "Flexible");

    // 4 April: Kyoto's travel day and Osaka's first day are one v2 day.
    let shinkansen = item(t, "Kyoto to Osaka");
    let dinner = item(t, "Dinner in Dotonbori");
    assert_eq!((day_no(t, shinkansen), day_no(t, dinner)), (4, 4));
    assert_eq!(shinkansen.legs[0].mode, Mode::Train);
    assert_eq!(t.ordered_days()[3].label, "Travel");
    assert_eq!(day_no(t, item(t, "Flight home")), 6, "the way home");
    let first = t.ordered_days()[0];
    assert!(first.notes.contains("Region: Kansai") && first.notes.contains("Staying in Shimogyo"), "{}", first.notes);

    assert_eq!(b.phrasebooks.len(), 1);
    assert_eq!(b.report.counts.stops, 2);
    assert_eq!(b.report.counts.private, 5);
    // The phone number in the dinner's notes is offered, not moved.
    assert_eq!(b.report.suggestions.len(), 1);
    assert_eq!(b.report.suggestions[0].class, Class::Contacts);
    golden("kansai", &b.report);
}

#[test]
fn a_loose_file_is_read_as_far_as_it_goes() {
    let mut b = convert_fixture(include_str!("../fixtures/v1/loose.json"));
    let t = &b.trip;
    let route = t.route();
    assert_eq!(route.iter().map(|s| (s.name.as_str(), s.nights)).collect::<Vec<_>>(), [("Lisbon", 3), ("Porto", 3)]);
    let tram = item(t, "Tram 28");
    assert_eq!((tram.start, tram.duration_min), (Some("10:00".parse().unwrap()), Some(90)));
    assert_eq!(item(t, "Fado dinner").start, Some("19:00".parse().unwrap()));
    let sintra = item(t, "Sintra");
    let p = b.places.iter().find(|p| Some(p.id) == sintra.place).unwrap();
    assert_eq!((p.lat, p.lon), (38.79, -9.39));
    assert!(sintra.notes.contains("Start: morning"));
    assert!(item(t, "Cabo da Roca").notes.contains("Coordinates: near Sintra"));
    assert_eq!(item(t, "Pastéis de Belém").kind, Kind::Note);
    let train = item(t, "Train north");
    assert_eq!((train.legs[0].mode, train.start), (Mode::Other, Some("09:30".parse().unwrap())));
    assert_eq!(train.legs[0].to.time, Some("12:45".parse().unwrap()));
    let lello = item(t, "Livraria Lello");
    assert!(
        lello.url.is_empty()
            && lello.notes.contains("Link: livrarialello.pt")
            && lello.notes.contains("Duration: a while")
    );
    assert!(t.day(lello.day).unwrap().stop.is_none(), "a date past the end lands on the last day");
    let text: Vec<&str> = b.report.lines.iter().map(|l| l.text.as_str()).collect();
    assert!(text.iter().any(|l| l.contains("trip.budget") && l.contains("event.rating")), "{text:?}");

    // The booking code in the dinner's notes, moved on request.
    let k = b.report.suggestions.iter().position(|s| s.value == "X7K2QP").expect("suggested");
    assert!(matches!(b.report.suggestions[k].notes, NotesOf::Item(_)));
    b.move_to_private(&[k]);
    let dinner = item(&b.trip, "Fado dinner");
    assert!(!dinner.notes.contains("X7K2QP"), "{}", dinner.notes);
    assert!(b.private.iter().any(|p| p.value == "X7K2QP" && p.class == Class::BookingRefs));
    golden("loose", &b.report);
}

#[test]
fn files_that_are_not_v1_trips_are_refused() {
    let mut ids = || Id::from_u128(1);
    let zone_ok = |_: &str| true;
    for bad in ["{\"title\":\"x\"}", "not json", "[1,2]"] {
        let e = convert(bad, Id::from_u128(2), Env { new_id: &mut ids, zone_ok: &zone_ok }).unwrap_err();
        assert!(e.0.contains("JSON") || e.0.contains("no legs"), "{bad}: {e}");
    }
}

#[test]
fn loose_values_parse() {
    for (raw, want) in [
        ("10:00", "10:00"),
        ("7pm", "19:00"),
        ("10:00 AM", "10:00"),
        ("12am", "00:00"),
        ("12:30 pm", "12:30"),
        ("19h30", "19:30"),
    ] {
        assert_eq!(time(raw), Some(want.parse().unwrap()), "{raw}");
    }
    assert_eq!(time("morning"), None);
    for (raw, want) in [
        ("2h", Some(120)),
        ("90 min", Some(90)),
        ("1h30", Some(90)),
        ("1.5 hours", Some(90)),
        ("1:30", Some(90)),
        ("half a day", None),
    ] {
        assert_eq!(duration(raw), want, "{raw}");
    }
    assert_eq!(date("2027-04-01T09:00:00Z"), Some("2027-04-01".parse().unwrap()));
    assert_eq!(date("late March"), None);
}

/// A real 1.x export crashed the import (a 502 behind the proxy): the
/// private-value scan cut a dash in half. Dashes, yen signs and kana in
/// every kind of text, invented content.
#[test]
fn any_characters_come_over() {
    let json = r#"{"schemaVersion": "1.0", "title": "Dash — test", "startDate": "2027-04-01", "endDate": "2027-04-03",
      "timezone": "Asia/Tokyo",
      "legs": [{"sequence": 1, "destination": "Tokyo", "startDate": "2027-04-01", "endDate": "2027-04-03",
        "notes": "Holiday — crowds",
        "days": [{"date": "2027-04-02", "label": "Old town — slow", "notes": "Buses sell out — book ahead.",
          "events": [{"sequence": 1, "type": "activity", "title": "Temple — Great Buddha", "notes": "— extra ¥20 —",
            "startTime": "8:10"}],
          "options": [{"sequence": 1, "title": "Option — one", "description": "Calm — no hiking.",
            "events": [{"sequence": 1, "type": "activity", "title": "万 — ¥", "notes": "—"}]}]}]}],
      "phrasebooks": [{"language": "Japanese", "phrases": [{"category": "Basics", "english": "Excuse me",
        "local": "すみません", "notes": "Versatile — use it often."}]}]}"#;
    let b = convert_fixture(json);
    assert!(b.trip.items.iter().any(|i| i.title == "Temple \u{2014} Great Buddha"));
}
