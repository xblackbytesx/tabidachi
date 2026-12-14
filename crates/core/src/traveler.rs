//! The traveler profile: what a travel agent learns about you, kept
//! across trips and read into every agent context (AGENTS.md, milestone 4,
//! choice 2). Everything is optional; nothing here is private by class.

use serde::{Deserialize, Serialize};

/// Interests offered as chips; your own may be added.
pub const INTERESTS: [&str; 18] = [
    "Food markets",
    "Street food",
    "Fine dining",
    "Coffee",
    "Architecture",
    "Temples and shrines",
    "Museums",
    "Art",
    "History",
    "Nature",
    "Hiking",
    "Gardens",
    "Shopping",
    "Nightlife",
    "Photography",
    "Local life",
    "Day trips",
    "Beaches",
];

pub const MAX_INTERESTS: usize = 30;
pub const MAX_INTEREST: usize = 40;
pub const MAX_TEXT: usize = 300;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Pace {
    Slow,
    Steady,
    Packed,
}

impl Pace {
    pub const ALL: [Pace; 3] = [Pace::Slow, Pace::Steady, Pace::Packed];

    pub fn as_str(self) -> &'static str {
        match self {
            Pace::Slow => "slow",
            Pace::Steady => "steady",
            Pace::Packed => "packed",
        }
    }

    pub fn parse(s: &str) -> Option<Pace> {
        Pace::ALL.into_iter().find(|p| p.as_str() == s)
    }

    pub fn label(self) -> &'static str {
        match self {
            Pace::Slow => "Slow: one or two things a day, time to wander",
            Pace::Steady => "Steady: a full day with breaks",
            Pace::Packed => "Packed: see as much as possible",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Budget {
    Thrifty,
    Comfortable,
    Treat,
}

impl Budget {
    pub const ALL: [Budget; 3] = [Budget::Thrifty, Budget::Comfortable, Budget::Treat];

    pub fn as_str(self) -> &'static str {
        match self {
            Budget::Thrifty => "thrifty",
            Budget::Comfortable => "comfortable",
            Budget::Treat => "treat",
        }
    }

    pub fn parse(s: &str) -> Option<Budget> {
        Budget::ALL.into_iter().find(|b| b.as_str() == s)
    }

    pub fn label(self) -> &'static str {
        match self {
            Budget::Thrifty => "Thrifty: free and cheap first",
            Budget::Comfortable => "Comfortable: good value",
            Budget::Treat => "Treat: worth it when it is special",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Traveler {
    pub interests: Vec<String>,
    pub pace: Option<Pace>,
    pub budget: Option<Budget>,
    /// "Bad knee, no long climbs."
    pub mobility: String,
    /// "Vegetarian, no shellfish."
    pub food: String,
}

impl Traveler {
    /// Trimmed, deduplicated (case ignored) and capped.
    pub fn cleaned(mut self) -> Traveler {
        let mut seen: Vec<String> = Vec::new();
        self.interests = self
            .interests
            .into_iter()
            .map(|i| i.split_whitespace().collect::<Vec<_>>().join(" "))
            .filter(|i| !i.is_empty())
            .map(|i| i.chars().take(MAX_INTEREST).collect::<String>())
            .filter(|i| {
                let k = i.to_lowercase();
                if seen.contains(&k) {
                    false
                } else {
                    seen.push(k);
                    true
                }
            })
            .take(MAX_INTERESTS)
            .collect();
        self.mobility = self.mobility.trim().chars().take(MAX_TEXT).collect();
        self.food = self.food.trim().chars().take(MAX_TEXT).collect();
        self
    }

    pub fn is_empty(&self) -> bool {
        self.interests.is_empty()
            && self.pace.is_none()
            && self.budget.is_none()
            && self.mobility.is_empty()
            && self.food.is_empty()
    }

    /// Lines for an agent's context.
    pub fn lines(&self) -> Vec<String> {
        let mut out = Vec::new();
        if !self.interests.is_empty() {
            out.push(format!("Interests: {}", self.interests.join(", ")));
        }
        if let Some(p) = self.pace {
            out.push(format!("Pace: {}", p.label()));
        }
        if let Some(b) = self.budget {
            out.push(format!("Budget: {}", b.label()));
        }
        if !self.mobility.is_empty() {
            out.push(format!("Mobility: {}", self.mobility));
        }
        if !self.food.is_empty() {
            out.push(format!("Food: {}", self.food));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profiles_are_cleaned() {
        let t = Traveler {
            interests: vec!["  Food   markets ".into(), "food markets".into(), "".into(), "Ramen".into()],
            mobility: "  no stairs ".into(),
            ..Traveler::default()
        }
        .cleaned();
        assert_eq!(t.interests, ["Food markets", "Ramen"]);
        assert_eq!(t.mobility, "no stairs");
        assert_eq!(t.lines(), ["Interests: Food markets, Ramen", "Mobility: no stairs"]);
        assert!(Traveler::default().is_empty());
    }
}
