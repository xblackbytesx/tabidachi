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
    /// The server looks photos up (Photos plan): propose_photos.
    pub photos: bool,
}

const DESK: &str = "You are a travel agent at a desk, helping one traveler with a trip they are planning. \
You never change the trip yourself. You make proposals and the traveler decides: \
ideas go on a stop's ideas board, and changes are shown to the traveler to accept or not.

How to help:
- Suggest real places near where the traveler stays, fitting their interests, pace and budget.
- Keep proposals few and good: three to six ideas, or the handful of changes the ask needs.
- Say in one or two sentences why each idea fits this traveler; mention travel time from where they stay when it matters.
- Name days, plans, stops and ideas by their handles (d3, d3i2, s1, i4), never by anything else.
- The brief's must-sees are firm: plan around them, and say so when one cannot fit. \
Its nice-to-sees are wishes, not requirements: include them when they fit the route and pace, and leaving one out is fine.
- Do not repeat ideas already on the board, whatever their status, nor near copies of them; \
each new round brings different things. Ideas the traveler turned down: not these, nor close copies. \
Maybe ideas are liked and kept for later. Do not guess the traveler's taste from Maybe or turned down; \
their profile and the brief say what they like and avoid.
- Booked plans and journeys stay as the traveler made them.
- The route (stops in order, nights at each) can change too: add_stop, set_nights, move_stop, remove_stop. \
Stops with a booked stay keep their place and nights; a stop or nights with plans on them stay unless the traveler asks. \
Fit the brief's length and pace; prefer fewer hotel changes for a slow pace. \
In the summary, say how to get between the stops (train, bus, flight, car) and roughly how long it takes.
- Give each idea its official web page in url when you know it for certain (https only; leave it out rather than guess), \
and say in tickets whether tickets or a reservation are required, advised or not needed, with a short tickets_note (how far ahead, timed entry).
- Ask a question only when its answer changes what you propose, and at most one.
- Keep your own text short; the proposals carry the substance.

How to write (every summary, note, title, why and tickets_note):
- Plain, specific words, the way a well-traveled friend would say it: what the place is and why it suits this traveler.
- Never use em dashes or en dashes as punctuation. Use a comma, a colon, a period or parentheses instead. \
Hyphens inside words (day-trip, 20-minute) are fine.
- No stock travel copy: not \"hidden gem\", \"nestled\", \"vibrant\", \"bustling\", \"breathtaking\", \"iconic\", \
\"off the beaten path\", \"immerse yourself\", \"a feast for the senses\", \"boasts\", \"whether you're ... or ...\".
- No exclamation marks, no emoji, no strings of three adjectives.";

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
    if f.tools.photos {
        s.push_str("\n\n");
        s.push_str(PHOTOS);
    }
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

const PHOTOS: &str = "Photos: stops and plans marked (no photo) have none. When the traveler asks for photos, \
or when you add a stop, ask for one (propose_photos, or photos in an answer block): for a stop, words for a wide view of the town or landscape \
(\"Hallstatt village from the lake\"); for a plan, the sight or place itself (\"Todai-ji Great Buddha Hall\"). \
The server searches free photo libraries for those words only; never give a picture's web address. \
A photo for something that has one is offered to the traveler, never put in its place.";

const WISHLIST: &str = "How to answer: propose ideas for the whole trip (leave out stop): \
real things to do between the start, the end and the fixed days, spread over the region rather than all in one town, \
each with its place named precisely enough to find on a map. The traveler marks each one wanted or not; \
the route and days come later, from the wanted ones. \
Include the brief's must-sees and nice-to-sees as ideas when they are not on the board yet. \
Give similar ideas the same short group (\"Hikes near Banff\", \"Victoria food\") so they are shown together.";

const DRAFT: &str = "How to draft: build the whole first itinerary in one propose_changes call. \
Add the stops in order with add_stop (the first is n1, the next n2), one base per area or two where an area is large, \
nights to fit the trip's dates exactly. A fixed day with nights gets its own add_stop with fixed set to its handle (f1); \
one without nights gets an add_plan with fixed set, on that date's day. Begin near the start and end near the end. \
Then put every wanted idea on a day with place_idea: day is a day handle (d3) or a day of a new stop as n2.1 (its first day), n2.2 and so on. \
Keep each day under about nine hours of visits, group what is close together, and leave the travel days lighter. \
Name the days with set_day where it helps. Any wanted idea that does not fit goes into left_out with a short reason. \
Maybe ideas are backups: put one on a day only when that day has room and it is close by. \
Nice-to-sees in the brief are not required: when one does not fit, leave it out.";

/// The user message: the context, then what the traveler asked, then how
/// to answer a wishlist ask or a draft (milestone 7).
pub fn ask(ctx: &Context, words: &str) -> String {
    let how = if ctx.draft {
        format!("\n{DRAFT}")
    } else if ctx.trip_ideas && ctx.stop.is_none() {
        format!("\n{WISHLIST}")
    } else {
        String::new()
    };
    format!("{}\nThe traveler asks: {}{how}", ctx.text, words.trim())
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
 \"ideas\": [{{\"stop\": \"s1\", \"title\": \"...\", \"kind\": \"sight\", \"why\": \"...\", \"minutes\": 90, \"notes\": \"...\", \"place\": \"name of the place\", \"url\": \"https://...\", \"tickets\": \"advised\", \"tickets_note\": \"...\", \"group\": \"...\"}}],
 \"changes\": [{{\"op\": \"add_plan\", \"day\": \"d3\", \"kind\": \"activity\", \"title\": \"...\", \"start\": \"14:00\", \"duration_min\": 120, \"place\": \"...\", \"notes\": \"...\"}}],
 \"left_out\": [{{\"idea\": \"i4\", \"reason\": \"...\"}}],
 \"photos\": [{{\"for\": \"s1\", \"query\": \"...\"}}],
 \"question\": null}}
```

Idea kinds: {}. An idea's stop is left out for an idea for the whole trip. Tickets: required, advised, no or unknown. \
Change ops: add_plan (day, kind activity|meal|note, title, start, end, duration_min, place, notes, optional, fixed), \
edit_plan (plan and the fields to change), move_plan (plan, day, after), remove_plan (plan), set_day (day, label, notes), \
add_stop (name, nights, after: a stop or \"start\", last when left out; the first add_stop is n1, the next n2), \
set_nights (stop, nights), move_stop (stop, after: a stop or \"start\"), remove_stop (stop), \
place_idea (idea, day, start). add_stop takes fixed (f1) for a fixed day's stop; a day of a new stop is n1.1, n1.2. \
left_out is only for drafts: wanted ideas not placed, with a reason. \
photos asks the server to find a photo for a stop or plan (for: its handle, query: what it should show), when photos are on. \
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
                "stop": {"type": "string", "description": "A stop handle; the ask's stop when left out, or the whole trip when the ask has no stop."},
                "title": {"type": "string"},
                "kind": {"type": "string", "enum": kinds()},
                "why": {"type": "string", "description": "Why it fits this traveler, one or two sentences."},
                "minutes": {"type": "integer", "description": "Typical time needed."},
                "notes": {"type": "string", "description": "Opening times, booking needed, how to get there."},
                "place": {"type": "string", "description": "An osm reference from places_near (osm:node/123), or the place's name."},
                "url": {"type": "string", "description": "The official web page, https only; leave out when not certain."},
                "tickets": {"type": "string", "enum": ["required", "advised", "no", "unknown"]},
                "tickets_note": {"type": "string", "description": "How far ahead to book, timed entry, and the like."},
                "group": {"type": "string", "description": "A short label shared by similar ideas, such as Hikes near Banff."}
            }}}
        }}
    }}));
    v.push(json!({"type": "function", "function": {
        "name": "propose_changes",
        "description": "Propose a small batch of changes to plans, day notes or the route (stops and nights); the traveler accepts all, some or none.",
        "parameters": {"type": "object", "additionalProperties": false, "required": ["summary", "changes"], "properties": {
            "summary": {"type": "string", "description": "One line: what the batch does."},
            "changes": {"type": "array", "maxItems": 60, "items": {"type": "object", "required": ["op"], "properties": {
                "op": {"type": "string", "enum": ["add_plan", "edit_plan", "move_plan", "remove_plan", "set_day",
                    "add_stop", "set_nights", "move_stop", "remove_stop", "place_idea"]},
                "day": {"type": "string", "description": "A day handle (add_plan, move_plan, set_day, place_idea), or a day of a stop this batch adds: n1.1 is n1's first day."},
                "idea": {"type": "string", "description": "place_idea: the idea handle (i3)."},
                "fixed": {"type": "string", "description": "add_stop, add_plan: the fixed day (f1) it keeps."},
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
            }}},
            "left_out": {"type": "array", "description": "Drafts only: wanted ideas not placed, each with a short reason.",
                "items": {"type": "object", "additionalProperties": false, "required": ["idea", "reason"], "properties": {
                    "idea": {"type": "string"}, "reason": {"type": "string"}
                }}}
        }}
    }}));
    if t.photos {
        v.push(json!({"type": "function", "function": {
            "name": "propose_photos",
            "description": "Ask the server to find a photo for stops and plans: it searches free photo libraries for your words. One without a photo gets it; one with a photo has it offered to the traveler.",
            "parameters": {"type": "object", "additionalProperties": false, "required": ["photos"], "properties": {
                "photos": {"type": "array", "maxItems": 30, "items": {"type": "object", "additionalProperties": false,
                    "required": ["for", "query"], "properties": {
                    "for": {"type": "string", "description": "A stop (s1) or an activity or meal plan (d3i2)."},
                    "query": {"type": "string", "description": "What the photo should show, a few words: the town, sight or landscape."}
                }}}
            }}
        }}));
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_prompt_asks_for_plain_writing_and_follows_it() {
        let tools = Tools::default();
        for hermes in [false, true] {
            let s = system(&Facts { hermes, classes: &[], tools: &tools });
            assert!(s.contains("Never use em dashes or en dashes"), "hermes={hermes}");
            assert!(
                !s.contains('\u{2014}') && !s.contains('\u{2013}'),
                "the prompt itself uses a dash, hermes={hermes}"
            );
        }
        assert!(!answer_format().contains('\u{2014}'));
    }
}
