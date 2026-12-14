//! Quick add: one typed line becomes one plan. It understands a leading
//! time or range, flights (`KL861 AMS 11:55 KIX 08:35+1`), train, bus and
//! ferry lines (`train 14:05 Kyoto to Nara`), meal words, `maybe` and
//! `note:`. Anything else is an activity titled with the line: it never
//! refuses a non-empty line and never looks anything up (AGENTS.md,
//! "Places and time zones": lookups are explicit).

use jiff::civil::Time;

use crate::private::Class;
use crate::trip::{Endpoint, Kind, Leg, Mode};

/// What a line means, before it becomes an `AddItem`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Draft {
    pub kind: Kind,
    pub title: String,
    pub start: Option<Time>,
    pub end: Option<Time>,
    pub optional: bool,
    pub legs: Vec<Leg>,
    /// Values to store sealed, never in the title: (class, label, value).
    pub private: Vec<(Class, &'static str, String)>,
}

const MEALS: [&str; 9] = ["breakfast", "brunch", "lunch", "dinner", "supper", "drinks", "coffee", "snack", "picnic"];

/// Parse one line. None only for a blank line.
pub fn parse(line: &str) -> Option<Draft> {
    let line = line.trim();
    if line.is_empty() {
        return None;
    }
    let mut d = Draft {
        kind: Kind::Activity,
        title: String::new(),
        start: None,
        end: None,
        optional: false,
        legs: Vec::new(),
        private: Vec::new(),
    };
    let mut rest = line;
    if let Some(r) = strip_word(rest, "maybe") {
        d.optional = true;
        rest = r;
    }
    if let Some(r) = strip_prefix_ci(rest, "note:") {
        d.kind = Kind::Note;
        d.title = r.trim().to_string();
        if d.title.is_empty() {
            d.title = line.to_string();
        }
        return Some(d);
    }
    if let Some(f) = flight(rest) {
        d.kind = Kind::Transit;
        d.title = f.0;
        d.start = f.1.from.time;
        d.legs = vec![f.1];
        d.private.push((Class::FlightNumbers, "Flight number", f.2));
        return Some(d);
    }
    if let Some((mode, r)) = mode_word(rest) {
        d.kind = Kind::Transit;
        let (times, words) = take_times(r);
        let text = words.join(" ");
        let (from, to) = split_route(&text);
        let mut leg = Leg { mode, carrier: String::new(), from: Endpoint::default(), to: Endpoint::default() };
        leg.from.name = from.to_string();
        leg.to.name = to.unwrap_or("").to_string();
        leg.from.time = times.first().map(|t| t.0);
        leg.to.time = times.get(1).map(|t| t.0);
        leg.to.day_offset = times.get(1).map_or(0, |t| t.1);
        d.title = match to {
            Some(to) if !from.is_empty() => format!("{} {from} → {to}", mode.label()),
            Some(to) => format!("{} to {to}", mode.label()),
            None if !text.is_empty() => format!("{} {text}", mode.label()),
            None => mode.label().to_string(),
        };
        d.start = leg.from.time;
        d.legs = vec![leg];
        return Some(d);
    }
    // A leading time or range.
    let (first, after) = split_first(rest);
    if let Some((a, b)) = range(first) {
        d.start = Some(a);
        d.end = b;
        rest = after;
    } else if let Some(t) = time(first) {
        d.start = Some(t);
        rest = after;
        // `10:00 - 12:00 museum` and `10:00 to 12:00 museum`.
        let (sep, after_sep) = split_first(rest);
        if matches!(sep, "-" | "–" | "to")
            && let (second, tail) = split_first(after_sep)
            && let Some(e) = time(second)
        {
            d.end = Some(e);
            rest = tail;
        }
    }
    let title = rest.trim();
    d.title = if title.is_empty() { line.to_string() } else { title.to_string() };
    if is_meal(&d.title) {
        d.kind = Kind::Meal;
    }
    Some(d)
}

/// Whether a title names a meal ("dinner in Gion"): the word list quick
/// add uses, shared with the v1 import.
pub fn is_meal(title: &str) -> bool {
    let lower = title.to_lowercase();
    lower.split(|c: char| !c.is_alphanumeric()).any(|w| MEALS.contains(&w))
}

fn strip_prefix_ci<'a>(s: &'a str, p: &str) -> Option<&'a str> {
    let head = s.get(..p.len())?;
    head.eq_ignore_ascii_case(p).then(|| &s[p.len()..])
}

fn strip_word<'a>(s: &'a str, w: &str) -> Option<&'a str> {
    let (first, rest) = split_first(s);
    (first.eq_ignore_ascii_case(w) && !rest.trim().is_empty()).then_some(rest)
}

fn split_first(s: &str) -> (&str, &str) {
    let s = s.trim_start();
    match s.find(char::is_whitespace) {
        Some(i) => (&s[..i], s[i..].trim_start()),
        None => (s, ""),
    }
}

fn mode_word(s: &str) -> Option<(Mode, &str)> {
    let (w, rest) = split_first(s);
    let mode = match w.to_lowercase().as_str() {
        "train" | "shinkansen" | "tram" | "metro" | "subway" => Mode::Train,
        "bus" | "coach" => Mode::Bus,
        "ferry" | "boat" => Mode::Ferry,
        "drive" | "car" | "taxi" => Mode::Car,
        "walk" => Mode::Walk,
        "flight" | "fly" => Mode::Flight,
        _ => return None,
    };
    (!rest.is_empty()).then_some((mode, rest))
}

/// `Kyoto to Nara`, `Kyoto → Nara`, `Kyoto - Nara`, `to Nara`.
fn split_route(s: &str) -> (&str, Option<&str>) {
    for sep in [" → ", " -> ", " > ", " - ", " – ", " to "] {
        if let Some(i) = s.find(sep) {
            return (s[..i].trim(), Some(s[i + sep.len()..].trim()));
        }
    }
    if let Some(r) = strip_prefix_ci(s, "to ") {
        return ("", Some(r.trim()));
    }
    (s.trim(), None)
}

/// Times anywhere in the words, with any `+1`; the remaining words.
fn take_times(s: &str) -> (Vec<(Time, i8)>, Vec<&str>) {
    let mut times = Vec::new();
    let mut words = Vec::new();
    for w in s.split_whitespace() {
        match time_offset(w) {
            Some(t) => times.push(t),
            None => words.push(w),
        }
    }
    (times, words)
}

/// `08:35+1` → (08:35, 1).
fn time_offset(w: &str) -> Option<(Time, i8)> {
    match w.split_once('+') {
        Some((t, n)) => {
            let n: i8 = n.parse().ok().filter(|n| (1..=3).contains(n))?;
            Some((time(t)?, n))
        }
        None => Some((time(w)?, 0)),
    }
}

/// `10:00`, `9.30`, `7pm`, `7:30pm`, `19h30`. A bare number is not a time:
/// "3 temples" stays a title.
pub fn time(w: &str) -> Option<Time> {
    let lower = w.to_ascii_lowercase();
    let (body, pm) = if let Some(b) = lower.strip_suffix("pm") {
        (b, Some(true))
    } else if let Some(b) = lower.strip_suffix("am") {
        (b, Some(false))
    } else {
        (lower.as_str(), None)
    };
    let (h, m) = match body.split_once([':', '.', 'h']) {
        Some((h, m)) => (h, if m.is_empty() { "0" } else { m }),
        None if pm.is_some() => (body, "0"),
        None => return None,
    };
    if h.is_empty() || h.len() > 2 || m.len() > 2 || !h.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    if !m.bytes().all(|b| b.is_ascii_digit()) || (m.len() == 1 && m != "0") {
        return None;
    }
    let mut h: i8 = h.parse().ok()?;
    let m: i8 = m.parse().ok()?;
    if let Some(pm) = pm {
        if !(1..=12).contains(&h) {
            return None;
        }
        h = match (pm, h) {
            (false, 12) => 0,
            (true, 12) => 12,
            (true, h) => h + 12,
            (false, h) => h,
        };
    }
    Time::new(h, m, 0, 0).ok()
}

/// `10-12`, `10:00-12:30`, `9.30–11`. Bare hours are times only in a range.
fn range(w: &str) -> Option<(Time, Option<Time>)> {
    let (a, b) = w.split_once(['-', '–'])?;
    let hour = |s: &str| -> Option<Time> {
        time(s).or_else(|| {
            let h: i8 = s.parse().ok().filter(|_| !s.is_empty() && s.len() <= 2)?;
            Time::new(h, 0, 0, 0).ok()
        })
    };
    Some((hour(a)?, Some(hour(b)?)))
}

fn is_code(w: &str) -> bool {
    w.len() == 3 && w.bytes().all(|b| b.is_ascii_uppercase())
}

/// An IATA-style flight number: two characters (one a letter at least,
/// as `U2` and `9W` are airlines too), then one to four digits.
fn flight_number(w: &str) -> Option<(String, String)> {
    let w = w.trim_end_matches(',');
    let b = w.as_bytes();
    if !(3..=7).contains(&b.len()) {
        return None;
    }
    let (al, num) = w.split_at(2);
    let al_ok =
        al.bytes().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit()) && al.bytes().any(|c| c.is_ascii_uppercase());
    let num = num.trim_start();
    let digits = num.trim_end_matches(|c: char| c.is_ascii_uppercase());
    let num_ok =
        (1..=4).contains(&digits.len()) && digits.bytes().all(|c| c.is_ascii_digit()) && num.len() - digits.len() <= 1;
    (al_ok && num_ok).then(|| (al.to_string(), format!("{al}{num}")))
}

/// (title, leg, flight number). Needs a flight number and two airport
/// codes; times are taken in order (departure, then arrival).
fn flight(s: &str) -> Option<(String, Leg, String)> {
    let mut words: Vec<&str> = s.split_whitespace().collect();
    if words.first().is_some_and(|w| w.eq_ignore_ascii_case("flight")) {
        words.remove(0);
    }
    // `KL 861` as two words.
    let (carrier, number, rest) = match words.as_slice() {
        [a, b, rest @ ..] if a.len() == 2 && b.bytes().all(|c| c.is_ascii_digit()) && !b.is_empty() => {
            let (c, n) = flight_number(&format!("{a}{b}"))?;
            (c, n, rest.to_vec())
        }
        [a, rest @ ..] => {
            let (c, n) = flight_number(a)?;
            (c, n, rest.to_vec())
        }
        [] => return None,
    };
    let mut codes = Vec::new();
    let mut times = Vec::new();
    for w in rest {
        for part in w.split(['-', '>', '→']).filter(|p| !p.is_empty()) {
            if is_code(part) {
                codes.push(part.to_string());
            } else if let Some(t) = time_offset(part) {
                times.push(t);
            } else if part != "to" {
                return None;
            }
        }
    }
    if codes.len() != 2 || times.len() > 2 {
        return None;
    }
    let mut leg = Leg { mode: Mode::Flight, carrier, from: Endpoint::default(), to: Endpoint::default() };
    leg.from.code = codes[0].clone();
    leg.to.code = codes[1].clone();
    leg.from.time = times.first().map(|t| t.0);
    leg.from.day_offset = 0;
    leg.to.time = times.get(1).map(|t| t.0);
    leg.to.day_offset = times.get(1).map_or(0, |t| t.1);
    Some((format!("Flight {} → {}", codes[0], codes[1]), leg, number))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(h: i8, m: i8) -> Option<Time> {
        Some(Time::new(h, m, 0, 0).unwrap())
    }

    #[test]
    fn times() {
        assert_eq!(time("10:00"), t(10, 0));
        assert_eq!(time("9.30"), t(9, 30));
        assert_eq!(time("7pm"), t(19, 0));
        assert_eq!(time("7:30pm"), t(19, 30));
        assert_eq!(time("12am"), t(0, 0));
        assert_eq!(time("12pm"), t(12, 0));
        assert_eq!(time("19h30"), t(19, 30));
        assert_eq!(time("19h"), t(19, 0));
        assert_eq!(time("3"), None);
        assert_eq!(time("25:00"), None);
        assert_eq!(time("10:5"), None);
        assert_eq!(time("13pm"), None);
        assert_eq!(time("v1.2"), None);
    }

    #[test]
    fn plain_lines() {
        let d = parse("10:00 Fushimi Inari").unwrap();
        assert_eq!((d.kind, d.title.as_str(), d.start, d.end), (Kind::Activity, "Fushimi Inari", t(10, 0), None));
        let d = parse("10-12 Nishiki market").unwrap();
        assert_eq!((d.start, d.end, d.title.as_str()), (t(10, 0), t(12, 0), "Nishiki market"));
        let d = parse("10:00 - 12:30 museum").unwrap();
        assert_eq!((d.start, d.end, d.title.as_str()), (t(10, 0), t(12, 30), "museum"));
        let d = parse("Gion at dusk").unwrap();
        assert_eq!((d.kind, d.start, d.title.as_str()), (Kind::Activity, None, "Gion at dusk"));
        let d = parse("3 temples in Higashiyama").unwrap();
        assert_eq!((d.start, d.title.as_str()), (None, "3 temples in Higashiyama"));
        assert_eq!(parse("   "), None);
    }

    #[test]
    fn meals_maybe_and_notes() {
        let d = parse("19:30 dinner with Marco").unwrap();
        assert_eq!((d.kind, d.title.as_str(), d.start), (Kind::Meal, "dinner with Marco", t(19, 30)));
        assert_eq!(parse("Lunch at Ippudo").unwrap().kind, Kind::Meal);
        assert_eq!(parse("Dinnerware shop").unwrap().kind, Kind::Activity);
        let d = parse("maybe 15:00 onsen").unwrap();
        assert!(d.optional);
        assert_eq!((d.title.as_str(), d.start), ("onsen", t(15, 0)));
        assert!(!parse("maybe").unwrap().optional);
        let d = parse("note: shops close at 17:00").unwrap();
        assert_eq!((d.kind, d.title.as_str(), d.start), (Kind::Note, "shops close at 17:00", None));
    }

    #[test]
    fn flights() {
        let d = parse("KL861 AMS 11:55 KIX 08:35+1").unwrap();
        assert_eq!(d.kind, Kind::Transit);
        assert_eq!(d.title, "Flight AMS → KIX");
        assert_eq!(d.start, t(11, 55));
        let l = &d.legs[0];
        assert_eq!((l.mode, l.carrier.as_str()), (Mode::Flight, "KL"));
        assert_eq!((l.from.code.as_str(), l.to.code.as_str()), ("AMS", "KIX"));
        assert_eq!((l.to.time, l.to.day_offset), (t(8, 35), 1));
        assert_eq!(d.private, vec![(Class::FlightNumbers, "Flight number", "KL861".to_string())]);
        // The number never reaches the title.
        assert!(!d.title.contains("861"));

        let d = parse("U2 1234 AMS-LGW 07:10 07:25").unwrap();
        assert_eq!(d.private[0].2, "U21234");
        assert_eq!(d.legs[0].to.time, t(7, 25));
        assert_eq!(parse("flight 9W5 BOM to DEL").unwrap().legs[0].carrier, "9W");
        // Not flights: no codes, or words in between.
        assert_eq!(parse("KL861 then lunch").unwrap().kind, Kind::Meal);
        assert_eq!(parse("A380 tour").unwrap().kind, Kind::Activity);
        assert_eq!(parse("NH10 NRT").unwrap().kind, Kind::Activity);
    }

    #[test]
    fn ground_transit() {
        let d = parse("train 14:05 Kyoto to Nara").unwrap();
        assert_eq!((d.kind, d.title.as_str(), d.start), (Kind::Transit, "Train Kyoto → Nara", t(14, 5)));
        assert_eq!((d.legs[0].from.name.as_str(), d.legs[0].to.name.as_str()), ("Kyoto", "Nara"));
        let d = parse("Shinkansen Tokyo → Kyoto 09:00 11:15").unwrap();
        assert_eq!((d.legs[0].mode, d.legs[0].to.time), (Mode::Train, t(11, 15)));
        let d = parse("bus to Shirakawa-go").unwrap();
        assert_eq!(d.title, "Bus to Shirakawa-go");
        let d = parse("ferry 08:00 Miyajima").unwrap();
        assert_eq!(d.title, "Ferry Miyajima");
        // A mode word alone is an activity.
        assert_eq!(parse("walk").unwrap().kind, Kind::Activity);
    }
}
