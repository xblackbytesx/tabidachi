//! The context an agent is sent, built from typed fields (tripsmith's
//! "constructed, not copied"). A private value in a class the agent's
//! profile includes is written in; any other becomes a stable placeholder
//! (`[booking ref 1]`), and a last pass replaces the value wherever else it
//! turns up (a note that repeats a booking code), so an excluded value never
//! reaches the prompt.

use std::collections::HashMap;
use std::fmt::Write;

use super::handles::Handles;
use super::{Focus, IdeaBrief, PlaceBrief, Private};
use crate::private::{Class, Owner};
use crate::traveler::Traveler;
use crate::trip::{Day, Id, Item, Kind, Stop, Trip};

pub struct Input<'a> {
    pub trip: &'a Trip,
    pub places: &'a HashMap<Id, PlaceBrief>,
    pub private: &'a [Private],
    pub ideas: &'a [IdeaBrief],
    pub traveler: &'a Traveler,
    pub focus: Focus,
    /// The classes the agent may see.
    pub classes: &'a [Class],
    /// Stops and plans that have a photo, when the server looks photos up
    /// (Photos plan): the others are marked "(no photo)". None: no marks.
    pub photos: Option<&'a std::collections::HashSet<Id>>,
}

#[derive(Debug, Clone)]
pub struct Context {
    pub text: String,
    pub handles: Handles,
    /// The handle of what the ask is about ("the trip" for the trip).
    pub focus: String,
    /// The stop the ask belongs to, when there is one: where new ideas go.
    pub stop: Option<Id>,
    /// New ideas without a stop go on the trip's wishlist (milestone 7):
    /// asks from the Wishlist view, drafts, and trips without stops.
    pub trip_ideas: bool,
    /// The ask is for a draft: route and days from the wanted ideas.
    pub draft: bool,
    /// The ideas the handles name (for placing one on a day).
    pub ideas: Vec<IdeaBrief>,
    /// Every placeholder used, so proposals that copy one are refused.
    pub placeholders: Vec<String>,
}

/// The short name in a placeholder.
pub fn short(c: Class) -> &'static str {
    match c {
        Class::BookingRefs => "booking ref",
        Class::FlightNumbers => "flight number",
        Class::Travelers => "traveler",
        Class::StayAddresses => "address",
        Class::Contacts => "contact",
        Class::Money => "price",
        Class::PrivateNotes => "private note",
    }
}

struct Shown {
    owner: Owner,
    line: String,
}

pub fn build(input: &Input) -> Context {
    let trip = input.trip;
    let handles = Handles::new(trip, input.ideas);
    let h = |id: Id| handles.of(id).unwrap_or("?").to_string();

    // Placeholders numbered per class in the order the values were made.
    let mut counts: HashMap<Class, usize> = HashMap::new();
    let mut shown: Vec<Shown> = Vec::new();
    let mut hidden: Vec<(String, String)> = Vec::new();
    let mut placeholders = Vec::new();
    for p in input.private {
        let n = counts.entry(p.class).or_insert(0);
        *n += 1;
        let ph = format!("[{} {}]", short(p.class), n);
        let label = if p.label.trim().is_empty() { p.class.label() } else { p.label.trim() };
        let line = if input.classes.contains(&p.class) {
            format!("{label}: {}", p.value.trim())
        } else {
            hidden.push((p.value.trim().to_string(), ph.clone()));
            format!("{label}: {ph} (hidden from you)")
        };
        placeholders.push(ph);
        shown.push(Shown { owner: p.owner, line });
    }
    let private_of =
        |o: Owner| -> Vec<&str> { shown.iter().filter(|s| s.owner == o).map(|s| s.line.as_str()).collect() };
    let exact = input.classes.contains(&Class::StayAddresses);

    let mut t = String::new();
    let days = trip.ordered_days();
    let nights = trip.nights();
    let _ = write!(t, "Trip: {}; {} night{}", quote(&trip.title), nights, if nights == 1 { "" } else { "s" });
    // Without stops there are no days yet: the brief's last day says how
    // far the dates go (milestone 7).
    let last_day = match trip.start_date {
        Some(d) if !days.is_empty() => Some(end(d, days.len())),
        _ => trip.brief.ends,
    };
    match (trip.start_date, last_day) {
        (Some(d), Some(e)) => {
            let _ = writeln!(t, ", from {} to {}.", day_date(d), day_date(e));
        }
        (Some(d), None) => {
            let _ = writeln!(t, ", from {}; the last day is not set yet.", day_date(d));
        }
        (None, _) => {
            let _ = writeln!(t, ", dates not set yet (days are numbered).");
        }
    }
    for line in private_of(Owner::Trip) {
        let _ = writeln!(t, "- {line}");
    }
    let brief = trip.brief.lines();
    if !brief.is_empty() {
        let _ = writeln!(t, "\nThe brief:");
        for l in brief {
            let _ = writeln!(t, "- {l}");
        }
    }
    // Home is a place, but only its town reaches an agent, never a street,
    // and its position only to about 10 km. So is the end (milestone 7).
    let home = trip.home.and_then(|p| input.places.get(&p));
    let end_place = trip.end_place.and_then(|p| input.places.get(&p));
    // Only the town, as for home: never coordinates or a street.
    let town = |p: &PlaceBrief| one_line(if p.area.trim().is_empty() { p.name.trim() } else { p.area.trim() });
    let on = |d: Option<jiff::civil::Date>| d.map(|d| format!(" on {}", day_date(d))).unwrap_or_default();
    match (home, end_place) {
        (Some(h), None) => {
            let (a, b) = (on(trip.start_date), on(last_day));
            if a.is_empty() && b.is_empty() {
                let _ = writeln!(t, "\nHome: {}; the route starts and ends there.", town(h));
            } else {
                let _ = writeln!(t, "\nHome: {}; the route starts there{a} and ends there{b}.", town(h));
            }
        }
        (h, Some(e)) => {
            let _ = writeln!(t);
            if let Some(h) = h {
                let _ = writeln!(t, "Starts: {}{}.", town(h), on(trip.start_date));
            }
            let _ = writeln!(t, "Ends: {}{}; the route ends there, not back at the start.", town(e), on(last_day));
        }
        (None, None) => {}
    }
    if !trip.brief.fixed.is_empty() {
        let _ = writeln!(t, "\nFixed days (the traveler must be there; keep them exactly; f1, f2 are their handles):");
        for (n, f) in trip.brief.fixed.iter().enumerate() {
            let at = f
                .place
                .and_then(|p| input.places.get(&p))
                .map(|p| place_text(p, false, &f.place_name))
                .unwrap_or_default();
            let what = if f.what.is_empty() { String::new() } else { format!(": {}", quote(&f.what)) };
            let len = match f.nights {
                0 => "a plan that day".to_string(),
                1 => "1 night".to_string(),
                k => format!("{k} nights"),
            };
            let done = if super::draft::fixed_on_trip(trip, input.places, f) { " (already on the trip)" } else { "" };
            let _ =
                writeln!(t, "- f{} {}, {len}, in {}{at}{what}{done}", n + 1, day_date(f.date), one_line(&f.place_name));
        }
    }
    let home_at = home.and_then(|p| Some(((p.lat? * 10.0).round() / 10.0, (p.lon? * 10.0).round() / 10.0)));

    let _ = writeln!(t, "\nRoute:");
    let route = trip.route();
    if route.is_empty() {
        let _ = writeln!(t, "- no stops yet: the route is open.");
    }
    let mut prev: Option<((f64, f64), String)> = home_at.map(|a| (a, "home".to_string()));
    for s in route {
        let own: Vec<&&Day> = days.iter().filter(|d| d.stop == Some(s.id)).collect();
        let span = match (own.first(), own.last()) {
            (Some(a), Some(b)) if a.id != b.id => format!(", days {}-{}", h(a.id), h(b.id)),
            (Some(a), _) => format!(", day {}", h(a.id)),
            _ => String::new(),
        };
        let _ = write!(t, "- {} {}", h(s.id), s.name.trim());
        if let Some(p) = s.place.and_then(|p| input.places.get(&p)) {
            let _ = write!(t, "{}", place_text(p, true, &s.name));
        }
        let plans: usize = own.iter().map(|d| trip.day_items(d.id).len()).sum();
        let plans = match plans {
            0 => String::new(),
            1 => ", 1 plan".to_string(),
            n => format!(", {n} plans"),
        };
        let at = anchor(trip, input.places, s.id);
        let from = match (&prev, at) {
            (Some((a, what)), Some(b)) => format!("; {} from {what}", super::km_text(super::km(*a, b))),
            _ => String::new(),
        };
        if let Some(b) = at {
            prev = Some((b, h(s.id)));
        }
        let bare = if input.photos.is_some_and(|p| !p.contains(&s.id)) { " (no photo)" } else { "" };
        let _ = writeln!(t, ": {} night{}{span}{plans}{from}{bare}", s.nights, if s.nights == 1 { "" } else { "s" });
        if let Some(stay) = &s.stay {
            let _ = write!(t, "  Stay: {}", quote(&stay.name));
            if let Some(p) = stay.place.and_then(|p| input.places.get(&p)) {
                let _ = write!(t, "{}", place_text(p, exact, &stay.name));
            }
            if let Some(c) = stay.check_in {
                let _ = write!(t, "; check-in {}", hm(c));
            }
            if let Some(c) = stay.check_out {
                let _ = write!(t, "; check-out {}", hm(c));
            }
            let _ = writeln!(t, " ({})", stay.booking.status.label().to_lowercase());
        }
        for line in private_of(Owner::Stop(s.id)) {
            let _ = writeln!(t, "  {line}");
        }
    }
    if let Some(home) = days.iter().find(|d| d.stop.is_none()) {
        let _ = writeln!(t, "- the way home: day {}", h(home.id));
    }

    let profile = input.traveler.lines();
    if !profile.is_empty() {
        let _ = writeln!(t, "\nThe traveler:");
        for l in profile {
            let _ = writeln!(t, "- {l}");
        }
    }

    // The window: which days are written out in full.
    let (focus, stop, full): (String, Option<Id>, Vec<Id>) = match input.focus {
        Focus::Trip => ("the trip".into(), None, Vec::new()),
        Focus::Route => ("the route: its stops, their order and nights".into(), None, Vec::new()),
        Focus::Wishlist => ("ideas for the whole trip, within its start, end and fixed days".into(), None, Vec::new()),
        Focus::Draft => ("a first draft: the route and days, built from the wanted ideas".into(), None, Vec::new()),
        Focus::Stop(s) => (h(s), Some(s), days.iter().filter(|d| d.stop == Some(s)).map(|d| d.id).collect()),
        Focus::Day(d) => (h(d), trip.day(d).and_then(|d| d.stop), around(&days, d)),
        Focus::Item(i) => match trip.item(i) {
            Some(it) => (h(i), trip.day(it.day).and_then(|d| d.stop), around(&days, it.day)),
            None => ("the trip".into(), None, Vec::new()),
        },
    };

    let _ = writeln!(t, "\nDays:");
    for d in &days {
        let head = day_head(trip, d, &h);
        if !full.contains(&d.id) {
            let n = trip.day_items(d.id).len();
            let _ = writeln!(t, "- {head}: {n} plan{}", if n == 1 { "" } else { "s" });
            continue;
        }
        let _ = writeln!(t, "- {head}");
        if !d.notes.trim().is_empty() {
            let _ = writeln!(t, "  Notes: {}", one_line(&d.notes));
        }
        if let Some(s) = d.stop.and_then(|s| trip.stop(s))
            && let Some(stay) = &s.stay
        {
            let first = days.iter().find(|x| x.stop == Some(s.id)).map(|x| x.id);
            if first == Some(d.id) {
                let at = stay.check_in.map(|c| format!(" from {}", hm(c))).unwrap_or_default();
                let _ = writeln!(t, "  Check in at {}{at}", quote(&stay.name));
            }
        }
        let items = trip.day_items(d.id);
        if items.is_empty() {
            let _ = writeln!(t, "  (nothing planned)");
        }
        for i in items {
            let _ = writeln!(t, "  {}", item_line(i, input, &h));
            for line in private_of(Owner::Item(i.id)) {
                let _ = writeln!(t, "    {line}");
            }
        }
    }

    let draft = input.focus == Focus::Draft;
    let trip_ideas = matches!(input.focus, Focus::Wishlist | Focus::Draft)
        || (matches!(input.focus, Focus::Trip | Focus::Route) && trip.route().is_empty());
    let mine = |i: &&IdeaBrief| stop.is_none() || i.stop == stop;
    fn status(i: &IdeaBrief) -> &str {
        match i.status.as_str() {
            "kept" => "wanted",
            "new" => "not decided yet",
            "placed" => "on a day",
            "maybe" => "maybe, kept for later",
            x => x,
        }
    }
    let board: Vec<&IdeaBrief> = input
        .ideas
        .iter()
        .filter(|i| i.status != "dismissed" && mine(i))
        .filter(|i| !(draft && matches!(i.status.as_str(), "kept" | "maybe") && i.stop.is_none()))
        .collect();
    if !board.is_empty() {
        let _ = writeln!(t, "\nIdeas already on the board (do not offer these again):");
        for i in board {
            let at = match i.stop {
                Some(s) => format!("at {}", h(s)),
                None => "for the whole trip".into(),
            };
            let _ = writeln!(
                t,
                "- {} {} ({}, {}, {at})",
                h(i.id),
                quote(&i.title),
                i.kind.label().to_lowercase(),
                status(i)
            );
        }
    }
    if draft {
        super::draft::wanted_section(&mut t, trip, input, &h);
        super::draft::maybe_section(&mut t, input, &h);
    }
    let dismissed: Vec<&IdeaBrief> = input.ideas.iter().filter(|i| i.status == "dismissed" && mine(i)).collect();
    if !dismissed.is_empty() {
        let names: Vec<String> = dismissed.iter().map(|i| quote(&i.title)).collect();
        let _ = writeln!(t, "Ideas the traveler turned down (not these, nor close copies): {}", names.join(", "));
    }

    let _ = writeln!(t, "\nThe ask is about: {focus}.");

    // The last pass: an excluded value anywhere else becomes its placeholder.
    hidden.sort_by_key(|(v, _)| std::cmp::Reverse(v.len()));
    for (value, ph) in &hidden {
        if value.chars().count() >= 3 {
            t = replace_caseless(&t, value, ph);
        }
    }
    Context { text: t, handles, focus, stop, trip_ideas, draft, ideas: input.ideas.to_vec(), placeholders }
}

/// The day before, the day and the day after.
/// Where a stop is, for distances and `places_near`: its stay, else its
/// place, else (imported stops often have neither) the median of its days'
/// plans with places, journeys left out so a day trip's far end does not
/// pull it.
pub fn anchor(trip: &Trip, places: &HashMap<Id, PlaceBrief>, stop: Id) -> Option<(f64, f64)> {
    let s = trip.stop(stop)?;
    let at = |p: Option<Id>| p.and_then(|p| places.get(&p)).and_then(|p| Some((p.lat?, p.lon?)));
    at(s.stay.as_ref().and_then(|x| x.place)).or_else(|| at(s.place)).or_else(|| {
        let days: Vec<Id> = trip.days.iter().filter(|d| d.stop == Some(stop)).map(|d| d.id).collect();
        let mut pts: Vec<(f64, f64)> = trip
            .items
            .iter()
            .filter(|i| !i.deleted && days.contains(&i.day) && i.kind != Kind::Transit)
            .filter_map(|i| at(i.place))
            .collect();
        if pts.is_empty() {
            return None;
        }
        let mid = pts.len() / 2;
        pts.sort_by(|a, b| a.0.total_cmp(&b.0));
        let lat = pts[mid].0;
        pts.sort_by(|a, b| a.1.total_cmp(&b.1));
        Some((lat, pts[mid].1))
    })
}

fn around(days: &[&Day], id: Id) -> Vec<Id> {
    let Some(n) = days.iter().position(|d| d.id == id) else { return Vec::new() };
    days[n.saturating_sub(1)..(n + 2).min(days.len())].iter().map(|d| d.id).collect()
}

fn end(start: jiff::civil::Date, days: usize) -> jiff::civil::Date {
    start.checked_add(jiff::Span::new().days(days.saturating_sub(1) as i64)).unwrap_or(start)
}

pub(super) fn day_date(d: jiff::civil::Date) -> String {
    d.strftime("%a %Y-%m-%d").to_string()
}

fn hm(t: jiff::civil::Time) -> String {
    t.strftime("%H:%M").to_string()
}

pub(super) fn quote(s: &str) -> String {
    format!("\"{}\"", one_line(s))
}

/// Notes on one line; a line that ends without punctuation gets a period,
/// so "Region: Kansai" and the next line stay apart.
fn one_line(s: &str) -> String {
    let lines: Vec<String> =
        s.lines().map(|l| l.split_whitespace().collect::<Vec<_>>().join(" ")).filter(|l| !l.is_empty()).collect();
    let n = lines.len();
    lines
        .into_iter()
        .enumerate()
        .map(|(k, l)| if k + 1 < n && !l.ends_with(['.', '!', '?', ':', ';', ',']) { format!("{l}.") } else { l })
        .collect::<Vec<_>>()
        .join(" ")
}

fn day_head(trip: &Trip, d: &Day, h: &dyn Fn(Id) -> String) -> String {
    let mut s = h(d.id);
    match trip.date_of(d) {
        Some(date) => {
            let _ = write!(s, " {}", day_date(date));
        }
        None => {
            let _ = write!(s, " day {}", d.index + 1);
        }
    }
    match d.stop.and_then(|s| trip.stop(s)) {
        Some(st) => {
            let _ = write!(s, " in {} ({})", st.name.trim(), h(st.id));
        }
        None => s.push_str(", the way home"),
    }
    if !d.label.trim().is_empty() {
        let _ = write!(s, ", {}", quote(&d.label));
    }
    s
}

/// ` at Name (area, 35.0116, 135.7681)`; coordinates of a stay are rounded
/// to about a kilometer when the agent may not see addresses.
pub(super) fn place_text(p: &PlaceBrief, exact: bool, title: &str) -> String {
    let mut parts = Vec::new();
    if !p.area.trim().is_empty() {
        parts.push(one_line(&p.area));
    }
    if let (Some(lat), Some(lon)) = (p.lat, p.lon) {
        parts.push(if exact { format!("{lat:.4}, {lon:.4}") } else { format!("near {lat:.2}, {lon:.2}") });
    }
    let name = if p.name.trim().is_empty() || p.name.trim() == title.trim() {
        String::new()
    } else {
        format!(" at {}", quote(&p.name))
    };
    if parts.is_empty() { name } else { format!("{name} ({})", parts.join(", ")) }
}

fn item_line(i: &Item, input: &Input, h: &dyn Fn(Id) -> String) -> String {
    let mut s = h(i.id);
    match (i.start, i.end) {
        (Some(a), Some(b)) => {
            let _ = write!(s, " {}-{}", hm(a), hm(b));
        }
        (Some(a), None) => {
            let _ = write!(s, " {}", hm(a));
        }
        _ => {}
    }
    let _ = write!(s, " {} {}", i.kind.as_str(), quote(&i.title));
    if let Some(m) = i.duration_min {
        let _ = write!(s, ", about {m} min");
    }
    if i.optional {
        s.push_str(", optional");
    }
    if let Some(p) = i.place.and_then(|p| input.places.get(&p)) {
        s.push_str(&place_text(p, true, &i.title));
    }
    if matches!(i.kind, Kind::Activity | Kind::Meal) && input.photos.is_some_and(|p| !p.contains(&i.id)) {
        s.push_str(" (no photo)");
    }
    if i.kind == Kind::Transit {
        for l in &i.legs {
            let end = |e: &crate::trip::Endpoint| {
                let mut x = if e.code.is_empty() { e.name.clone() } else { format!("{} {}", e.name, e.code) };
                if let Some(t) = e.time {
                    let _ = write!(x, " {}", hm(t));
                    if e.day_offset != 0 {
                        let _ = write!(x, "{:+}", e.day_offset);
                    }
                }
                x.trim().to_string()
            };
            let _ = write!(s, "; {} {} {} -> {}", l.mode.label().to_lowercase(), l.carrier, end(&l.from), end(&l.to));
        }
    }
    if let Some(b) = &i.booking {
        let _ = write!(s, " ({}", b.status.label().to_lowercase());
        if !b.provider.trim().is_empty() {
            let _ = write!(s, " with {}", b.provider.trim());
        }
        s.push(')');
    }
    if !i.notes.trim().is_empty() {
        let _ = write!(s, ". Notes: {}", one_line(&i.notes));
    }
    s
}

/// Every occurrence of `needle`, case ignored, replaced.
fn replace_caseless(hay: &str, needle: &str, with: &str) -> String {
    let lower = hay.to_lowercase();
    let n = needle.to_lowercase();
    // Offsets carry over only if lowercasing keeps every character's byte
    // length (equal totals are not enough: one can grow as another shrinks).
    let same_widths = hay.chars().all(|c| c.to_lowercase().map(char::len_utf8).sum::<usize>() == c.len_utf8());
    if !same_widths || n.is_empty() {
        // Lowercasing changed byte offsets: replace exact matches only.
        return hay.replace(needle, with);
    }
    let mut out = String::with_capacity(hay.len());
    let mut at = 0;
    while let Some(k) = lower[at..].find(&n) {
        out.push_str(&hay[at..at + k]);
        out.push_str(with);
        at += k + n.len();
    }
    out.push_str(&hay[at..]);
    out
}

/// The stop a day or plan belongs to, for asks opened from them.
pub fn stop_of(trip: &Trip, focus: Focus) -> Option<&Stop> {
    let id = match focus {
        Focus::Trip | Focus::Route | Focus::Wishlist | Focus::Draft => return None,
        Focus::Stop(s) => Some(s),
        Focus::Day(d) => trip.day(d).and_then(|d| d.stop),
        Focus::Item(i) => trip.item(i).and_then(|i| trip.day(i.day)).and_then(|d| d.stop),
    };
    id.and_then(|s| trip.stop(s))
}

#[cfg(test)]
mod tests {
    use super::replace_caseless;

    #[test]
    fn caseless_replacing_keeps_to_character_boundaries() {
        assert_eq!(replace_caseless("Kyoto and KYOTO", "kyoto", "[x]"), "[x] and [x]");
        // The Kelvin sign lowercases to a one-byte k and the dotted I grows:
        // the total length can match while the offsets do not.
        let hay = "\u{212a}yoto \u{130}\u{130} Kyoto";
        // Offsets no longer line up, so only exact matches are replaced (none
        // here); the old code cut at shifted offsets and scrambled the text.
        assert_eq!(replace_caseless(hay, "kyoto", "[x]"), hay);
    }
}
