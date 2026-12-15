//! The trip brief: the rough idea a trip starts from (AGENTS.md, milestone
//! 5). Trip data like notes: exported, read by agents through the same
//! placeholder pass as all text, never on share links. Who is going is
//! counts and ages only (choice 2): names are the `travelers` class.

use jiff::civil::Date;
use serde::{Deserialize, Serialize};

use crate::trip::Id;

pub const MAX_LINE: usize = 200;
pub const MAX_NOTES: usize = 2000;
pub const MAX_LIST: usize = 12;
pub const MAX_NIGHTS: u16 = 365;
pub const MAX_PEOPLE: u8 = 20;
/// Fixed days a brief holds, and nights one of them may span.
pub const MAX_FIXED: usize = 8;
pub const MAX_FIXED_NIGHTS: u16 = 30;

/// A day the trip must keep (milestone 7): a family visit, park tickets.
/// With nights it is a stay; without, a plan on that date. A draft keeps
/// it, and accepting the draft makes it a held stay or a booked plan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fixed {
    pub date: Date,
    /// 0: a plan on `date`; otherwise nights from `date`.
    #[serde(default)]
    pub nights: u16,
    /// Where, in the traveler's words ("Kelowna").
    pub place_name: String,
    /// The place found for it, when place search is on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<Id>,
    /// What it is ("Family", "Park tickets").
    pub what: String,
}

impl Fixed {
    /// The last night's date (a plan: its date).
    pub fn last(&self) -> Date {
        let n = i64::from(self.nights.saturating_sub(1));
        self.date.checked_add(jiff::Span::new().days(n)).unwrap_or(self.date)
    }

    /// "Mon 12 Jul, 2 nights in Kelowna: Family".
    pub fn text(&self) -> String {
        let when = self.date.strftime("%a %-d %b");
        let len = match self.nights {
            0 => String::new(),
            1 => ", 1 night".into(),
            n => format!(", {n} nights"),
        };
        let what = if self.what.is_empty() { String::new() } else { format!(": {}", self.what) };
        format!("{when}{len} in {}{what}", self.place_name)
    }
}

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
    /// Children's ages, in years, as far as given.
    pub children: Vec<u8>,
    /// How many children, when more than the ages given (milestone 7
    /// additions): "2 children", ages optional.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub children_count: Option<u8>,
    /// Plan around these.
    pub must_see: Vec<String>,
    /// Would be lovely, not required: in when they fit, fine to leave out.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub nice_to_see: Vec<String>,
    pub avoid: Vec<String>,
    pub notes: String,
    /// The last day, when known (milestone 7); the trip's own start date is
    /// the first. With both, "how long" follows from them.
    pub ends: Option<Date>,
    /// Days the trip must keep, by date.
    pub fixed: Vec<Fixed>,
}

fn line(s: &str, n: usize) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(n).collect()
}

fn fixed(v: &[Fixed]) -> Vec<Fixed> {
    let mut out: Vec<Fixed> = v
        .iter()
        .map(|f| Fixed {
            date: f.date,
            nights: f.nights.min(MAX_FIXED_NIGHTS),
            place_name: line(&f.place_name, MAX_LINE),
            place: f.place,
            what: line(&f.what, MAX_LINE),
        })
        .filter(|f| !f.place_name.is_empty() || !f.what.is_empty())
        .collect();
    out.sort_by_key(|f| f.date);
    out.truncate(MAX_FIXED);
    out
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
            // Kept only when it says more than the ages do.
            children_count: self
                .children_count
                .map(|n| n.min(MAX_PEOPLE))
                .filter(|n| usize::from(*n) > self.children.len().min(usize::from(MAX_PEOPLE))),
            must_see: list(&self.must_see),
            // A must-see is not also a nice-to-see.
            nice_to_see: list(&self.nice_to_see)
                .into_iter()
                .filter(|x| !self.must_see.iter().any(|m| m.trim().eq_ignore_ascii_case(x)))
                .collect(),
            avoid: list(&self.avoid),
            notes: self.notes.trim().chars().take(MAX_NOTES).collect(),
            ends: self.ends,
            fixed: fixed(&self.fixed),
        }
    }

    /// Nights between a start date and `ends`, when both are known and in
    /// order.
    pub fn nights_from(&self, start: Option<Date>) -> Option<u16> {
        let (a, b) = (start?, self.ends?);
        let n = a.until(b).ok()?.get_days();
        (1..=i32::from(MAX_NIGHTS)).contains(&n).then_some(n as u16)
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
        let ages = match self.children.as_slice() {
            [] => String::new(),
            [a] => a.to_string(),
            ages => {
                let (last, rest) = ages.split_last().unwrap_or((&0, &[]));
                let rest: Vec<String> = rest.iter().map(u8::to_string).collect();
                format!("{} and {last}", rest.join(", "))
            }
        };
        let count = self.children_count_total();
        let kids = match (count, ages.is_empty(), count > self.children.len()) {
            (0, _, _) => String::new(),
            (1, true, _) => "1 child".to_string(),
            (1, false, _) => format!("1 child ({ages})"),
            (n, true, _) => format!("{n} children"),
            (n, false, false) => format!("{n} children ({ages})"),
            (n, false, true) => format!("{n} children ({ages}; other ages not given)"),
        };
        match (adults.is_empty(), kids.is_empty()) {
            (false, false) => format!("{adults} and {kids}"),
            (false, true) => adults,
            (true, false) => kids,
            (true, true) => String::new(),
        }
    }

    /// Children, counting those without an age.
    pub fn children_count_total(&self) -> usize {
        usize::from(self.children_count.unwrap_or(0)).max(self.children.len())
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
        if let Some(e) = self.ends {
            out.push(format!("Ends: {}", e.strftime("%a %-d %b %Y")));
        }
        let party = self.party();
        if !party.is_empty() {
            out.push(format!("Who: {party}"));
        }
        if !self.must_see.is_empty() {
            out.push(format!("Must see: {}", self.must_see.join("; ")));
        }
        if !self.nice_to_see.is_empty() {
            out.push(format!("Nice to see: {}", self.nice_to_see.join("; ")));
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
            nice_to_see: vec!["NARA".into(), "Naoshima".into()],
            ..Brief::default()
        }
        .cleaned();
        assert_eq!(b.place, "Japan and Seoul");
        assert_eq!((b.nights, b.nights_max), (Some(16), None), "a max below the minimum is dropped");
        assert_eq!(b.children, vec![7, 17]);
        assert_eq!(b.must_see, vec!["Nara"]);
        assert_eq!(b.party(), "2 adults and 2 children (7 and 17)");
        let two = Brief { children_count: Some(2), ..Brief::default() }.cleaned();
        assert_eq!(two.party(), "2 children");
        let three = Brief { adults: Some(1), children: vec![4], children_count: Some(3), ..Brief::default() }.cleaned();
        assert_eq!(three.party(), "1 adult and 3 children (4; other ages not given)");
        let same = Brief { children: vec![4, 9], children_count: Some(2), ..Brief::default() }.cleaned();
        assert_eq!(same.children_count, None, "the ages say it already");
        assert_eq!(Brief { children: vec![9], ..Brief::default() }.party(), "1 child (9)");
        assert_eq!(
            b.lines(),
            vec![
                "Where: Japan and Seoul",
                "How long: about 16 nights",
                "When: April",
                "Who: 2 adults and 2 children (7 and 17)",
                "Must see: Nara",
                "Nice to see: Naoshima"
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
