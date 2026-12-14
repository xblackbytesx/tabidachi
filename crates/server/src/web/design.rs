//! `/design`: the design system's reference, in the reader's theme. Every
//! color role, the type scale, the controls, and the itinerary pieces the
//! next milestones build on, with sample stop accents.

use askama::Template;
use axum::response::Response;

use super::session::WebUser;
use super::{Nav, html};
use crate::error::Error;

/// The color roles, as `app.css` names them, with what each is for.
pub const ROLES: &[(&str, &str)] = &[
    ("canvas", "the page behind everything"),
    ("surface", "panels and cards"),
    ("surface-raised", "a card on a panel, menus"),
    ("surface-sunken", "inputs, the navigation"),
    ("text", "body text"),
    ("text-muted", "secondary text"),
    ("text-faint", "hints and labels"),
    ("line", "hairlines"),
    ("line-strong", "control borders"),
    ("brand", "Tabidachi indigo: primary actions, the current page"),
    ("sunrise", "the logo's sun, today, highlights"),
    ("positive", "done, booked"),
    ("warning", "needs a look"),
    ("danger", "destructive, errors"),
    ("focus", "the keyboard focus ring"),
];

pub const STEPS: &[(&str, &str)] = &[
    ("5", "Trip title"),
    ("4", "Stop name"),
    ("3", "Page title"),
    ("2", "Section"),
    ("1", "Day heading"),
    ("0", "Body text, what you read most"),
    ("-1", "Times, hints and labels"),
];

pub struct Sample {
    pub place: &'static str,
    pub region: &'static str,
    pub dates: &'static str,
    pub nights: &'static str,
    pub accent: &'static str,
}

/// Stop accents as milestone 2 will take them from cover photos.
pub const SAMPLES: &[Sample] = &[
    Sample { place: "Kyoto", region: "Kansai", dates: "28 Mar to 2 Apr", nights: "5 nights", accent: "#c2462e" },
    Sample { place: "Lisbon", region: "Portugal", dates: "12 to 15 Jun", nights: "3 nights", accent: "#2f7fb8" },
    Sample { place: "Lofoten", region: "Norway", dates: "3 to 9 Aug", nights: "6 nights", accent: "#3f8f6b" },
];

#[derive(Template)]
#[template(path = "design.html")]
struct DesignPage {
    nav: Option<Nav>,
    roles: &'static [(&'static str, &'static str)],
    steps: &'static [(&'static str, &'static str)],
    samples: &'static [Sample],
}

pub async fn page(user: WebUser) -> Result<Response, Error> {
    html(DesignPage { nav: Some(Nav::new(&user.account, "design")), roles: ROLES, steps: STEPS, samples: SAMPLES })
}
