//! The words an agent is given: the desk's rules, the privacy instruction,
//! and the tools (for a model endpoint) or the answer format (for a Hermes
//! agent, which uses its own tools). No ids ever appear here; the context
//! names everything by handle.

use serde_json::{Value, json};

use super::IdeaKind;
use super::context::{Context, short};
use crate::private::Class;

/// What the server knows about the agent being asked.
#[derive(Debug, Clone)]
pub struct Facts<'a> {
    /// Hermes runs its own loop and answers in a fenced block.
    pub hermes: bool,
    pub classes: &'a [Class],
    pub tools: &'a Tools,
}

/// Which of Tabidachi's lookup tools are on for this agent.
#[derive(Debug, Clone, Copy, Default)]
pub struct Tools {
    pub places_near: bool,
    pub guide: bool,
    pub search: bool,
    pub read_page: bool,
}

const DESK: &str = "You are a travel agent at a desk, helping one traveler with a trip they are planning. \
You never change the trip yourself. You make proposals and the traveler decides: \
ideas go on a stop's ideas board, and changes are shown to the traveler to accept or not.

How to help:
- Suggest real places near where the traveler stays, fitting their interests, pace and budget.
- Keep proposals few and good: three to six ideas, or the handful of changes the ask needs.
- Say in one or two sentences why each idea fits this traveler; mention travel time from where they stay when it matters.
- Name days, plans, stops and ideas by their handles (d3, d3i2, s1, i4), never by anything else.
- Do not repeat ideas already on the board or ones the traveler turned down.
- Booked plans and journeys stay as the traveler made them.
- The route (stops in order, nights at each) can change too: add_stop, set_nights, move_stop, remove_stop. \
Stops with a booked stay keep their place and nights; a stop or nights with plans on them stay unless the traveler asks. \
Fit the brief's length and pace; prefer fewer hotel changes for a slow pace. \
In the summary, say how to get between the stops (train, bus, flight, car) and roughly how long it takes.
- Ask a question only when its answer changes what you propose, and at most one.
- Keep your own text short; the proposals carry the substance.";

/// The system message.
pub fn system(f: &Facts) -> String {
    let mut s = String::from(DESK);
    s.push_str("\n\nPrivacy: ");
    if f.classes.is_empty() {
        s.push_str("private details of this trip are hidden from you and shown as placeholders like [booking ref 1]. ");
    } else {
        let seen: Vec<&str> = f.classes.iter().map(|c| short(*c)).collect();
        s.push_str(&format!(
            "you can see some private details of this trip ({}). Use them only to understand the trip. \
Never put any of them in a search query, a web address or any tool argument, and never repeat them in your proposals. ",
            seen.join(", ")
        ));
        if f.classes.len() < Class::ALL.len() {
            s.push_str("Others are hidden and shown as placeholders like [booking ref 1]. ");
        }
    }
    s.push_str("Never write a placeholder into a proposal.");
    if f.hermes {
        s.push_str("\n\n");
        s.push_str(&answer_format());
    } else {
        s.push_str(
            "\n\nGive every proposal through the propose_ideas, propose_changes and ask_choice tools; \
text you write outside them is shown to the traveler as a short note.",
        );
    }
    s
}

/// The user message: the context, then what the traveler asked.
pub fn ask(ctx: &Context, words: &str) -> String {
    format!("{}\nThe traveler asks: {}", ctx.text, words.trim())
}

fn kinds() -> Vec<&'static str> {
    IdeaKind::ALL.iter().map(|k| k.as_str()).collect()
}

/// How a Hermes agent answers: its own words, then one fenced block.
pub fn answer_format() -> String {
    format!(
        "Use your own tools to look things up if you need to. Then answer with a short note for the traveler, \
followed by exactly one fenced block tagged tabidachi holding JSON:

```tabidachi
{{\"summary\": \"one line\",
 \"ideas\": [{{\"stop\": \"s1\", \"title\": \"...\", \"kind\": \"sight\", \"why\": \"...\", \"minutes\": 90, \"notes\": \"...\", \"place\": \"name of the place\"}}],
 \"changes\": [{{\"op\": \"add_plan\", \"day\": \"d3\", \"kind\": \"activity\", \"title\": \"...\", \"start\": \"14:00\", \"duration_min\": 120, \"place\": \"...\", \"notes\": \"...\"}}],
 \"question\": null}}
```

Idea kinds: {}. Change ops: add_plan (day, kind activity|meal|note, title, start, end, duration_min, place, notes, optional), \
edit_plan (plan and the fields to change), move_plan (plan, day, after), remove_plan (plan), set_day (day, label, notes), \
add_stop (name, nights, after: a stop or \"start\", last when left out; the first add_stop is n1, the next n2), \
set_nights (stop, nights), move_stop (stop, after: a stop or \"start\"), remove_stop (stop). \
Leave out what you do not propose. A question is {{\"question\": \"...\", \"answers\": [\"...\", \"...\"]}} with two to four short answers; \
ask one instead of proposing only when the answer changes everything.",
        kinds().join(", ")
    )
}

/// The OpenAI-style tool list for a model endpoint.
pub fn tools(t: &Tools) -> Value {
    let mut v = Vec::new();
    if t.places_near {
        v.push(json!({"type": "function", "function": {
            "name": "places_near",
            "description": "Real places from OpenStreetMap near a stop, its stay, or a plan with a place. Returns names, kinds, distances and an osm reference to use as an idea's or plan's place.",
            "parameters": {"type": "object", "additionalProperties": false, "required": ["near", "kind"], "properties": {
                "near": {"type": "string", "description": "A handle: a stop (s1, near its stay or its center) or a plan (d3i2)."},
                "kind": {"type": "string", "enum": ["sights", "food", "cafes", "nature", "museums", "shops", "nightlife"]},
                "radius_m": {"type": "integer", "minimum": 100, "maximum": 5000, "description": "Default 1500."}
            }}
        }}));
    }
    if t.guide {
        v.push(json!({"type": "function", "function": {
            "name": "guide",
            "description": "The See, Do, Eat and Drink sections of the Wikivoyage guide for a destination.",
            "parameters": {"type": "object", "additionalProperties": false, "required": ["destination"], "properties": {
                "destination": {"type": "string", "description": "A city, region or district name, like Kyoto or Arashiyama."}
            }}
        }}));
    }
    if t.search {
        v.push(json!({"type": "function", "function": {
            "name": "search",
            "description": "A web search. Results are titles, addresses and snippets.",
            "parameters": {"type": "object", "additionalProperties": false, "required": ["query"], "properties": {
                "query": {"type": "string"}
            }}
        }}));
    }
    if t.read_page {
        v.push(json!({"type": "function", "function": {
            "name": "read_page",
            "description": "The text of a public web page (https only, the first part of long pages).",
            "parameters": {"type": "object", "additionalProperties": false, "required": ["url"], "properties": {
                "url": {"type": "string"}
            }}
        }}));
    }
    v.push(json!({"type": "function", "function": {
        "name": "propose_ideas",
        "description": "Put idea cards on a stop's ideas board for the traveler to place on a day, keep or dismiss.",
        "parameters": {"type": "object", "additionalProperties": false, "required": ["ideas"], "properties": {
            "ideas": {"type": "array", "maxItems": 12, "items": {"type": "object", "additionalProperties": false,
                "required": ["title", "kind", "why"], "properties": {
                "stop": {"type": "string", "description": "A stop handle; the ask's stop when left out."},
                "title": {"type": "string"},
                "kind": {"type": "string", "enum": kinds()},
                "why": {"type": "string", "description": "Why it fits this traveler, one or two sentences."},
                "minutes": {"type": "integer", "description": "Typical time needed."},
                "notes": {"type": "string", "description": "Opening times, booking needed, how to get there."},
                "place": {"type": "string", "description": "An osm reference from places_near (osm:node/123), or the place's name."}
            }}}
        }}
    }}));
    v.push(json!({"type": "function", "function": {
        "name": "propose_changes",
        "description": "Propose a small batch of changes to plans, day notes or the route (stops and nights); the traveler accepts all, some or none.",
        "parameters": {"type": "object", "additionalProperties": false, "required": ["summary", "changes"], "properties": {
            "summary": {"type": "string", "description": "One line: what the batch does."},
            "changes": {"type": "array", "maxItems": 20, "items": {"type": "object", "required": ["op"], "properties": {
                "op": {"type": "string", "enum": ["add_plan", "edit_plan", "move_plan", "remove_plan", "set_day",
                    "add_stop", "set_nights", "move_stop", "remove_stop"]},
                "day": {"type": "string", "description": "A day handle (add_plan, move_plan, set_day)."},
                "plan": {"type": "string", "description": "A plan handle (edit_plan, move_plan, remove_plan)."},
                "after": {"type": "string", "description": "move_plan: the plan to go after, for plans without a time. add_stop, move_stop: the stop to go after, or \"start\"; add_stop goes last when left out."},
                "stop": {"type": "string", "description": "A stop handle (set_nights, move_stop, remove_stop); n1, n2 are the stops this batch adds, in order."},
                "name": {"type": "string", "description": "add_stop: the town or area where the traveler sleeps."},
                "nights": {"type": "integer", "minimum": 0, "maximum": 60, "description": "add_stop, set_nights."},
                "kind": {"type": "string", "enum": ["activity", "meal", "note"]},
                "title": {"type": "string"},
                "start": {"type": ["string", "null"], "description": "HH:MM"},
                "end": {"type": ["string", "null"], "description": "HH:MM"},
                "duration_min": {"type": ["integer", "null"]},
                "place": {"type": "string"},
                "notes": {"type": "string"},
                "optional": {"type": "boolean"},
                "label": {"type": "string", "description": "set_day: the day's name."}
            }}}
        }}
    }}));
    v.push(json!({"type": "function", "function": {
        "name": "ask_choice",
        "description": "Ask the traveler one question with two to four short answers, when the answer changes what you propose. At most once.",
        "parameters": {"type": "object", "additionalProperties": false, "required": ["question", "answers"], "properties": {
            "question": {"type": "string"},
            "answers": {"type": "array", "minItems": 2, "maxItems": 4, "items": {"type": "string"}}
        }}
    }}));
    Value::Array(v)
}
