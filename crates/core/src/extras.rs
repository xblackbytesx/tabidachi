//! Trip extras: sections beside the itinerary. Milestone 3 has one kind,
//! the phrasebook, read-only (it arrives through an import); editing
//! extras comes later.

use serde::{Deserialize, Serialize};

pub const MAX_PHRASEBOOKS: usize = 12;
pub const MAX_PHRASES: usize = 500;
const MAX_FIELD: usize = 500;

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Phrase {
    #[serde(default)]
    pub category: String,
    /// What it means, in English.
    pub english: String,
    /// In the language's own script.
    pub local: String,
    #[serde(default)]
    pub pronunciation: String,
    #[serde(default)]
    pub notes: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Phrasebook {
    pub language: String,
    pub phrases: Vec<Phrase>,
}

fn clip(s: &str, n: usize) -> String {
    s.trim().chars().take(n).collect()
}

impl Phrasebook {
    /// Trimmed and within the limits; None when nothing usable is left.
    /// Returns how many phrases were left out.
    pub fn cleaned(&self) -> (Option<Phrasebook>, usize) {
        let language = clip(&self.language, 60);
        let mut phrases = Vec::new();
        let mut left_out = 0;
        for p in &self.phrases {
            let q = Phrase {
                category: clip(&p.category, 60),
                english: clip(&p.english, MAX_FIELD),
                local: clip(&p.local, MAX_FIELD),
                pronunciation: clip(&p.pronunciation, MAX_FIELD),
                notes: clip(&p.notes, MAX_FIELD),
            };
            if (q.english.is_empty() && q.local.is_empty()) || phrases.len() >= MAX_PHRASES {
                left_out += 1;
            } else {
                phrases.push(q);
            }
        }
        if language.is_empty() || phrases.is_empty() {
            return (None, left_out + phrases.len());
        }
        (Some(Phrasebook { language, phrases }), left_out)
    }

    /// Phrases grouped by category, in first-seen order, for pages.
    pub fn grouped(&self) -> Vec<(String, Vec<&Phrase>)> {
        let mut out: Vec<(String, Vec<&Phrase>)> = Vec::new();
        for p in &self.phrases {
            let cat = if p.category.is_empty() { "Phrases".to_string() } else { p.category.clone() };
            match out.iter_mut().find(|(c, _)| *c == cat) {
                Some((_, v)) => v.push(p),
                None => out.push((cat, vec![p])),
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phrasebooks_are_cleaned_and_grouped() {
        let book = Phrasebook {
            language: " Japanese ".into(),
            phrases: vec![
                Phrase {
                    category: "Greetings".into(),
                    english: "Hello".into(),
                    local: "こんにちは".into(),
                    ..Phrase::default()
                },
                Phrase {
                    category: "Dining".into(),
                    english: "The bill, please".into(),
                    local: "お会計お願いします".into(),
                    ..Phrase::default()
                },
                Phrase {
                    category: "Greetings".into(),
                    english: "Thank you".into(),
                    local: "ありがとう".into(),
                    ..Phrase::default()
                },
                Phrase::default(),
            ],
        };
        let (clean, left_out) = book.cleaned();
        let clean = clean.unwrap();
        assert_eq!((clean.language.as_str(), clean.phrases.len(), left_out), ("Japanese", 3, 1));
        let groups = clean.grouped();
        assert_eq!(
            groups.iter().map(|g| (g.0.as_str(), g.1.len())).collect::<Vec<_>>(),
            [("Greetings", 2), ("Dining", 1)]
        );
        assert_eq!(Phrasebook { language: "French".into(), phrases: vec![] }.cleaned().0, None);
    }
}
