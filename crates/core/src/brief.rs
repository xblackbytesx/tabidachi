//! The trip brief: the rough idea a trip starts from (AGENTS.md, milestone
//! 5). Trip data like notes: exported, read by agents through the same
//! placeholder pass as all text, never on share links. Who is going is
//! counts and ages only (choice 2): names are the `travelers` class.

use serde::{Deserialize, Serialize};

pub const MAX_LINE: usize = 200;
pub const MAX_NOTES: usize = 2000;
pub const MAX_LIST: usize = 12;
pub const MAX_NIGHTS: u16 = 365;
pub const MAX_PEOPLE: u8 = 20;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Brief {
    /// Free words: "Japan", "Northern Italy and a bit of Slovenia".
    #[serde(rename = "where")]
    pub place: String,
    /// About this many nights; with `nights_max`, a range.
    pub nights: Option<u16>,
    pub nights_max: Option<u16>,
    /// Months or a season while the trip has no dates: "April".
    pub when: String,
    pub adults: Option<u8>,
    /// Children's ages, in years.
    pub children: Vec<u8>,
    pub must_see: Vec<String>,
    pub avoid: Vec<String>,
    pub notes: String,
}

fn line(s: &str, n: usize) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(n).collect()
}

fn list(v: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for x in v.iter().map(|x| line(x, MAX_LINE)).filter(|x| !x.is_empty()) {
        if !out.iter().any(|o| o.eq_ignore_ascii_case(&x)) && out.len() < MAX_LIST {
            out.push(x);
        }
    }
    out
}

impl Brief {
    /// Trimmed, capped and consistent; never fails.
    pub fn cleaned(&self) -> Brief {
        let nights = self.nights.filter(|n| *n > 0).map(|n| n.min(MAX_NIGHTS));
        let nights_max = match (nights, self.nights_max.filter(|n| *n > 0).map(|n| n.min(MAX_NIGHTS))) {
            (Some(a), Some(b)) if b > a => Some(b),
            (None, Some(b)) => Some(b),
            _ => None,
        };
        let (nights, nights_max) = match (nights, nights_max) {
            (None, Some(b)) => (Some(b), None),
            x => x,
        };
        Brief {
            place: line(&self.place, MAX_LINE),
            nights,
            nights_max,
            when: line(&self.when, MAX_LINE),
            adults: self.adults.map(|a| a.min(MAX_PEOPLE)).filter(|a| *a > 0),
            children: self.children.iter().map(|a| (*a).min(17)).take(usize::from(MAX_PEOPLE)).collect(),
            must_see: list(&self.must_see),
            avoid: list(&self.avoid),
            notes: self.notes.trim().chars().take(MAX_NOTES).collect(),
        }
    }

    pub fn is_empty(&self) -> bool {
        *self == Brief::default()
    }

    /// "about 14 nights", "12 to 16 nights", or empty.
    pub fn length(&self) -> String {
        match (self.nights, self.nights_max) {
            (Some(a), Some(b)) => format!("{a} to {b} nights"),
            (Some(1), None) => "about 1 night".into(),
            (Some(a), None) => format!("about {a} nights"),
            _ => String::new(),
        }
    }

    /// "2 adults and a child of 7", or empty.
    pub fn party(&self) -> String {
        let adults = match self.adults {
            Some(1) => "1 adult".to_string(),
            Some(n) => format!("{n} adults"),
            None => String::new(),
        };
        let kids = match self.children.as_slice() {
            [] => String::new(),
            [a] => format!("a child of {a}"),
            ages => {
                let (last, rest) = ages.split_last().unwrap_or((&0, &[]));
                let rest: Vec<String> = rest.iter().map(u8::to_string).collect();
                format!("children of {} and {last}", rest.join(", "))
            }
        };
        match (adults.is_empty(), kids.is_empty()) {
            (false, false) => format!("{adults} and {kids}"),
            (false, true) => adults,
            (true, false) => kids,
            (true, true) => String::new(),
        }
    }

    /// Lines for an agent's context and the Route view, in a fixed order.
    pub fn lines(&self) -> Vec<String> {
        let mut out = Vec::new();
        if !self.place.is_empty() {
            out.push(format!("Where: {}", self.place));
        }
        let len = self.length();
        if !len.is_empty() {
            out.push(format!("How long: {len}"));
        }
        if !self.when.is_empty() {
            out.push(format!("When: {}", self.when));
        }
        let party = self.party();
        if !party.is_empty() {
            out.push(format!("Who: {party}"));
        }
        if !self.must_see.is_empty() {
            out.push(format!("Must see: {}", self.must_see.join("; ")));
        }
        if !self.avoid.is_empty() {
            out.push(format!("Avoid: {}", self.avoid.join("; ")));
        }
        if !self.notes.is_empty() {
            out.push(format!("Notes: {}", self.notes.split_whitespace().collect::<Vec<_>>().join(" ")));
        }
        out
    }

    /// Whether `total` nights fits the brief's length (None: no length).
    pub fn fits(&self, total: u32) -> Option<bool> {
        let a = u32::from(self.nights?);
        Some(match self.nights_max {
            Some(b) => (a..=u32::from(b)).contains(&total),
            None => total.abs_diff(a) <= (a / 10).max(1),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn briefs_clean_and_read_well() {
        let b = Brief {
            place: "  Japan \n and Seoul ".into(),
            nights: Some(16),
            nights_max: Some(12),
            when: "April".into(),
            adults: Some(2),
            children: vec![7, 30],
            must_see: vec!["Nara".into(), "nara".into(), " ".into()],
            ..Brief::default()
        }
        .cleaned();
        assert_eq!(b.place, "Japan and Seoul");
        assert_eq!((b.nights, b.nights_max), (Some(16), None), "a max below the minimum is dropped");
        assert_eq!(b.children, vec![7, 17]);
        assert_eq!(b.must_see, vec!["Nara"]);
        assert_eq!(b.party(), "2 adults and children of 7 and 17");
        assert_eq!(
            b.lines(),
            vec![
                "Where: Japan and Seoul",
                "How long: about 16 nights",
                "When: April",
                "Who: 2 adults and children of 7 and 17",
                "Must see: Nara"
            ]
        );
        let r = Brief { nights: None, nights_max: Some(10), ..Brief::default() }.cleaned();
        assert_eq!((r.nights, r.nights_max), (Some(10), None));
        let range = Brief { nights: Some(12), nights_max: Some(16), ..Brief::default() };
        assert_eq!(range.length(), "12 to 16 nights");
        assert_eq!((range.fits(14), range.fits(17)), (Some(true), Some(false)));
        assert_eq!(Brief { nights: Some(14), ..Brief::default() }.fits(13), Some(true));
        assert!(Brief::default().cleaned().is_empty());
        let json = serde_json::to_string(&b).unwrap();
        assert!(json.contains("\"where\""));
        assert_eq!(serde_json::from_str::<Brief>(&json).unwrap(), b);
    }
}
