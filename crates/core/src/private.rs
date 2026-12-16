//! Sensitive values. Each is stored once, sealed, in `private_values`,
//! with a class; disclosure profiles (milestone 4) decide per agent and
//! per class what an agent may see. Pages show them masked until asked.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Class {
    BookingRefs,
    FlightNumbers,
    Travelers,
    StayAddresses,
    Contacts,
    Money,
    PrivateNotes,
}

impl Class {
    pub const ALL: [Class; 7] = [
        Class::BookingRefs,
        Class::FlightNumbers,
        Class::Travelers,
        Class::StayAddresses,
        Class::Contacts,
        Class::Money,
        Class::PrivateNotes,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Class::BookingRefs => "booking_refs",
            Class::FlightNumbers => "flight_numbers",
            Class::Travelers => "travelers",
            Class::StayAddresses => "stay_addresses",
            Class::Contacts => "contacts",
            Class::Money => "money",
            Class::PrivateNotes => "private_notes",
        }
    }

    pub fn parse(s: &str) -> Option<Class> {
        Class::ALL.into_iter().find(|c| c.as_str() == s)
    }

    pub fn label(self) -> &'static str {
        match self {
            Class::BookingRefs => "Booking reference",
            Class::FlightNumbers => "Flight or train number",
            Class::Travelers => "Traveler names",
            Class::StayAddresses => "Address",
            Class::Contacts => "Phone or email",
            Class::Money => "Price",
            Class::PrivateNotes => "Private note",
        }
    }
}

pub const MAX_VALUE: usize = 1000;
pub const MAX_LABEL: usize = 60;

/// A masked form for pages: bullets and the last few characters, enough
/// to tell two values apart, never enough to use one.
pub fn mask(value: &str) -> String {
    let chars: Vec<char> = value.trim().chars().collect();
    let show = (chars.len() / 3).min(4);
    let tail: String = chars[chars.len() - show..].iter().collect();
    if show == 0 { "••••".to_string() } else { format!("•••• {tail}") }
}

/// What a private value belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", content = "id", rename_all = "snake_case")]
pub enum Owner {
    Trip,
    Stop(uuid::Uuid),
    Item(uuid::Uuid),
}

/// Likely private values in free text: each with the class it would go
/// in. A suggestion only: nothing is moved unless the person says so.
/// Looks for emails and phone numbers (`contacts`), card-like numbers
/// (`money`), flight-number shapes (`flight_numbers`), and booking codes:
/// short mixed letter-and-digit tokens, or whatever follows "ref",
/// "booking", "confirmation", "PNR" or "code" (`booking_refs`).
pub fn scan(text: &str) -> Vec<(Class, String)> {
    let mut out: Vec<(Class, String)> = Vec::new();
    let mut push = |c: Class, v: &str| {
        let v = v.trim().to_string();
        if !v.is_empty() && !out.iter().any(|(_, o)| *o == v) {
            out.push((c, v));
        }
    };
    let trim = |w: &str| w.trim_matches(|c: char| ".,;:!?()[]{}\"'".contains(c)).to_string();
    let words: Vec<String> = text.split_whitespace().map(trim).collect();
    const KEYS: [&str; 7] = ["ref", "reference", "booking", "confirmation", "pnr", "code", "conf"];
    // Values after a keyword first: "Ref: 4021-338" is a reference even
    // when it looks like a phone number.
    for (k, w) in words.iter().enumerate() {
        if KEYS.contains(&w.to_lowercase().as_str()) {
            // "Ref: X7K2", "booking no. 48211", "PNR #ABC123".
            let next = words[k + 1..]
                .iter()
                .find(|n| !["no", "nr", "#", "number", "is", ""].contains(&n.to_lowercase().as_str()));
            if let Some(n) = next {
                let n = n.trim_start_matches('#');
                if n.len() >= 4
                    && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
                    && n.chars().any(|c| c.is_ascii_digit())
                {
                    push(Class::BookingRefs, n);
                }
            }
        }
    }
    // Number runs: phones and cards.
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let starts = chars[i] == '+' || chars[i].is_ascii_digit();
        let fresh = i == 0 || !chars[i - 1].is_alphanumeric();
        if starts && fresh {
            let mut j = i;
            while j < chars.len() && (chars[j].is_ascii_digit() || " +-()./".contains(chars[j])) {
                j += 1;
            }
            while j > i && !chars[j - 1].is_ascii_digit() {
                j -= 1;
            }
            let run: String = chars[i..j].iter().collect();
            let digits = run.chars().filter(char::is_ascii_digit).count();
            let tail_ok = j >= chars.len() || !chars[j].is_alphanumeric();
            if tail_ok {
                let grouped = run.chars().all(|c| c.is_ascii_digit() || c == ' ' || c == '-');
                if (13..=19).contains(&digits) && grouped && !run.starts_with('+') {
                    push(Class::Money, &run);
                } else if run.starts_with('+') && (8..=15).contains(&digits)
                    || (10..=12).contains(&digits) && run.chars().any(|c| " -()".contains(c))
                {
                    push(Class::Contacts, &run);
                }
            }
            i = j.max(i + 1);
        } else {
            i += 1;
        }
    }
    let pair = |w: &str| {
        w.len() == 2
            && w.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
            && w.chars().any(|c| c.is_ascii_uppercase())
    };
    let flight = |w: &str| {
        let b = w.as_bytes();
        // ASCII first: `w[..2]` cuts bytes, and a word like a lone dash is
        // one character of three bytes.
        w.is_ascii() && (3..=6).contains(&b.len()) && pair(&w[..2]) && b[2..].iter().all(u8::is_ascii_digit)
    };
    for (k, w) in words.iter().enumerate() {
        if w.contains('@') {
            let (a, b) = w.split_once('@').unwrap_or_default();
            if !a.is_empty() && b.contains('.') && !b.ends_with('.') {
                push(Class::Contacts, w);
            }
        } else if flight(w) {
            push(Class::FlightNumbers, w);
        } else if pair(w)
            && let Some(n) = words.get(k + 1)
            && (1..=4).contains(&n.len())
            && n.bytes().all(|b| b.is_ascii_digit())
        {
            push(Class::FlightNumbers, &format!("{w} {n}"));
        } else if (5..=8).contains(&w.len())
            && w.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
            && w.chars().any(|c| c.is_ascii_uppercase())
            && w.chars().any(|c| c.is_ascii_digit())
        {
            push(Class::BookingRefs, w);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_scan_takes_any_text() {
        // Words whose first character is wider than one byte (a lone dash,
        // a yen sign, kana) once cut a character in half and panicked.
        for text in [
            "Yanaka \u{2014} old Tokyo",
            "\u{2014}\u{2014}\u{2014}",
            "\u{a5}20 extra",
            "\u{4e07} \u{a5}10,000",
            "\u{e9}\u{e9}12 AY\u{2014}1",
        ] {
            let _ = scan(text);
        }
        let found = scan("Flight AY0062 \u{2014} then home");
        assert!(found.contains(&(Class::FlightNumbers, "AY0062".into())), "{found:?}");
    }

    #[test]
    fn the_scan_finds_likely_values_and_little_else() {
        let found = scan(
            "Hotel ref: 4021-338-1170, call +81 75 541 1234 or mail desk@kanra.jp. \
             Flight KL 861 then NH204; PNR X7K2QP. Paid with 4111 1111 1111 1111.",
        );
        let classes: Vec<(Class, &str)> = found.iter().map(|(c, v)| (*c, v.as_str())).collect();
        assert!(classes.contains(&(Class::BookingRefs, "4021-338-1170")), "{classes:?}");
        assert!(classes.contains(&(Class::Contacts, "+81 75 541 1234")), "{classes:?}");
        assert!(classes.contains(&(Class::Contacts, "desk@kanra.jp")), "{classes:?}");
        assert!(classes.contains(&(Class::FlightNumbers, "KL 861")), "{classes:?}");
        assert!(classes.contains(&(Class::FlightNumbers, "NH204")), "{classes:?}");
        assert!(classes.contains(&(Class::BookingRefs, "X7K2QP")), "{classes:?}");
        assert!(classes.contains(&(Class::Money, "4111 1111 1111 1111")), "{classes:?}");
        // Plain travel notes stay quiet.
        assert!(scan("Arrive 2027-04-03 at 10:00, 3 nights, walk 20 min to Gion. Buy an ICOCA card.").is_empty());
    }

    #[test]
    fn masks_keep_little() {
        assert_eq!(mask("ABC"), "•••• C");
        assert_eq!(mask("XY"), "••••");
        assert_eq!(mask("KL861"), "•••• 1");
        assert_eq!(mask("ABCD7Q2B"), "•••• 2B");
        assert_eq!(mask("1234 5678 9012 3456"), "•••• 3456");
        assert_eq!(mask("  "), "••••");
    }

    #[test]
    fn classes_round_trip() {
        for c in Class::ALL {
            assert_eq!(Class::parse(c.as_str()), Some(c));
        }
    }
}
