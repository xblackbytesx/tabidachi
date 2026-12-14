//! Tabidachi's own lookup tools for agents (AGENTS.md, "Tools Tabidachi
//! offers its agents"): `places_near` (Overpass), `guide` (Wikivoyage),
//! `search` (SearXNG) and `read_page` (public HTTPS pages only). Every
//! call's arguments have passed the tripwire before they get here. Answers
//! are cached a day per argument.

use std::collections::HashMap;
use std::net::IpAddr;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

pub const DEFAULT_OVERPASS: &str = "https://overpass-api.de/api/interpreter";
pub const DEFAULT_WIKIVOYAGE: &str = "https://en.wikivoyage.org/w/api.php";

const CACHE_FOR: Duration = Duration::from_secs(24 * 3600);
const CACHE_MAX: usize = 500;
pub const PAGE_MAX_BYTES: usize = 1024 * 1024;
pub const PAGE_MAX_TEXT: usize = 12_000;
const GUIDE_MAX_TEXT: usize = 12_000;

#[derive(Default)]
pub struct Cache {
    map: std::sync::Mutex<HashMap<String, (Instant, String)>>,
}

impl Cache {
    pub fn get(&self, key: &str) -> Option<String> {
        let map = self.map.lock().ok()?;
        map.get(key).filter(|(at, _)| at.elapsed() < CACHE_FOR).map(|(_, v)| v.clone())
    }

    pub fn put(&self, key: String, value: String) {
        let Ok(mut map) = self.map.lock() else { return };
        if map.len() >= CACHE_MAX {
            map.retain(|_, (at, _)| at.elapsed() < CACHE_FOR);
            if map.len() >= CACHE_MAX
                && let Some(oldest) = map.iter().min_by_key(|(_, (at, _))| *at).map(|(k, _)| k.clone())
            {
                map.remove(&oldest);
            }
        }
        map.insert(key, (Instant::now(), value));
    }
}

/// A place `places_near` found, remembered for the run so an idea or plan
/// can name it as `osm:node/123`.
#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    pub name: String,
    pub osm_type: String,
    pub osm_id: i64,
    pub lat: f64,
    pub lon: f64,
    pub area: String,
}

fn filters(kind: &str) -> Option<&'static [&'static str]> {
    Some(match kind {
        "sights" => &[
            r#"["tourism"~"^(attraction|viewpoint|artwork)$"]"#,
            r#"["historic"~"^(castle|monument|memorial|ruins|archaeological_site|building)$"]"#,
            r#"["amenity"="place_of_worship"]["historic"]"#,
            r#"["amenity"="place_of_worship"]["tourism"]"#,
        ],
        "food" => &[r#"["amenity"~"^(restaurant|food_court|fast_food)$"]"#],
        "cafes" => &[r#"["amenity"~"^(cafe|ice_cream)$"]"#, r#"["shop"~"^(bakery|confectionery|tea)$"]"#],
        "nature" => {
            &[r#"["leisure"~"^(park|garden|nature_reserve)$"]"#, r#"["natural"~"^(peak|beach|waterfall|cliff)$"]"#]
        }
        "museums" => &[r#"["tourism"~"^(museum|gallery)$"]"#],
        "shops" => &[
            r#"["shop"~"^(mall|department_store|gift|books|craft|antiques|art|second_hand)$"]"#,
            r#"["amenity"="marketplace"]"#,
        ],
        "nightlife" => &[r#"["amenity"~"^(bar|pub|nightclub|biergarten)$"]"#],
        _ => return None,
    })
}

pub fn overpass_query(kind: &str, lat: f64, lon: f64, radius: u32) -> Option<String> {
    let mut q = String::from("[out:json][timeout:20];(");
    for f in filters(kind)? {
        q.push_str(&format!("nwr(around:{radius},{lat:.5},{lon:.5})[\"name\"]{f};"));
    }
    q.push_str(");out center tags 60;");
    Some(q)
}

/// Meters between two points (haversine).
pub fn distance(a: (f64, f64), b: (f64, f64)) -> f64 {
    let r = 6_371_000.0_f64;
    let (la1, la2) = (a.0.to_radians(), b.0.to_radians());
    let dla = la2 - la1;
    let dlo = (b.1 - a.1).to_radians();
    let h = (dla / 2.0).sin().powi(2) + la1.cos() * la2.cos() * (dlo / 2.0).sin().powi(2);
    2.0 * r * h.sqrt().asin()
}

/// The Overpass answer as the agent sees it, nearest first, and what to
/// remember of each place.
pub fn overpass_answer(body: &str, from: (f64, f64), area: &str) -> Result<(Value, Vec<Found>), String> {
    let v: Value = serde_json::from_str(body).map_err(|_| "The map data answer did not read.".to_string())?;
    let mut rows: Vec<(f64, Value, Found)> = Vec::new();
    for e in v["elements"].as_array().into_iter().flatten() {
        let tags = &e["tags"];
        let Some(name) = tags["name:en"].as_str().or(tags["name"].as_str()) else { continue };
        let (lat, lon) = match (e["lat"].as_f64(), e["lon"].as_f64()) {
            (Some(a), Some(b)) => (a, b),
            _ => match (e["center"]["lat"].as_f64(), e["center"]["lon"].as_f64()) {
                (Some(a), Some(b)) => (a, b),
                _ => continue,
            },
        };
        let (Some(t), Some(id)) = (e["type"].as_str(), e["id"].as_i64()) else { continue };
        let d = distance(from, (lat, lon));
        let what = ["tourism", "amenity", "leisure", "historic", "natural", "shop"]
            .iter()
            .find_map(|k| tags[*k].as_str())
            .unwrap_or("place")
            .replace('_', " ");
        let mut row = json!({
            "name": name,
            "what": what,
            "distance_m": (d / 10.0).round() * 10.0,
            "place": format!("osm:{t}/{id}"),
        });
        for k in ["cuisine", "opening_hours", "fee", "wheelchair"] {
            if let Some(x) = tags[k].as_str() {
                row[k] = json!(x.chars().take(120).collect::<String>());
            }
        }
        if let Some(local) = tags["name"].as_str().filter(|n| *n != name) {
            row["local_name"] = json!(local);
        }
        let found =
            Found { name: name.to_string(), osm_type: t.to_string(), osm_id: id, lat, lon, area: area.to_string() };
        rows.push((d, row, found));
    }
    rows.sort_by(|a, b| a.0.total_cmp(&b.0));
    rows.dedup_by(|a, b| a.2.name == b.2.name);
    rows.truncate(25);
    let found = rows.iter().map(|r| r.2.clone()).collect();
    let list: Vec<Value> = rows.into_iter().map(|r| r.1).collect();
    Ok((json!({"places": list, "source": "OpenStreetMap"}), found))
}

pub async fn places_near(
    client: &reqwest::Client,
    base: &str,
    kind: &str,
    at: (f64, f64),
    radius: u32,
) -> Result<String, String> {
    let q = overpass_query(kind, at.0, at.1, radius).ok_or("Unknown kind of place.")?;
    let r = client
        .post(base)
        .header(reqwest::header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(format!("data={}", encode(&q)))
        .timeout(Duration::from_secs(30))
        .send()
        .await
        .map_err(|_| "The map data service did not answer.".to_string())?;
    if !r.status().is_success() {
        return Err(format!("The map data service answered {}.", r.status().as_u16()));
    }
    r.text().await.map_err(|_| "The map data service did not answer.".to_string())
}

/// Percent-encoding for a query value.
pub fn encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 3);
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

async fn get_json(client: &reqwest::Client, url: String) -> Result<Value, String> {
    let r = client
        .get(url)
        .timeout(Duration::from_secs(20))
        .send()
        .await
        .map_err(|_| "The source did not answer.".to_string())?;
    if !r.status().is_success() {
        return Err(format!("The source answered {}.", r.status().as_u16()));
    }
    let t = r.text().await.map_err(|_| "The source did not answer.".to_string())?;
    serde_json::from_str(&t).map_err(|_| "The source's answer did not read.".to_string())
}

/// The See, Do, Eat and Drink sections of a Wikivoyage article, as text.
pub async fn guide(client: &reqwest::Client, api: &str, destination: &str) -> Result<String, String> {
    let found = get_json(
        client,
        format!("{api}?action=opensearch&format=json&limit=1&namespace=0&search={}", encode(destination.trim())),
    )
    .await?;
    let Some(title) = found[1][0].as_str().map(str::to_string) else {
        return Ok(format!("Wikivoyage has no article for {destination}."));
    };
    let sections =
        get_json(client, format!("{api}?action=parse&format=json&prop=sections&redirects=1&page={}", encode(&title)))
            .await?;
    let wanted = ["See", "Do", "Eat", "Drink"];
    let mut out = format!("Wikivoyage: {title} (CC BY-SA)\n");
    for s in sections["parse"]["sections"].as_array().into_iter().flatten() {
        let name = s["line"].as_str().unwrap_or("");
        if s["toclevel"].as_i64() != Some(1) || !wanted.contains(&name) {
            continue;
        }
        let Some(index) = s["index"].as_str() else { continue };
        let text = get_json(
            client,
            format!(
                "{api}?action=parse&format=json&prop=wikitext&redirects=1&page={}&section={}",
                encode(&title),
                encode(index)
            ),
        )
        .await?;
        let wikitext = text["parse"]["wikitext"]["*"].as_str().unwrap_or("");
        out.push_str(&format!("\n## {name}\n{}\n", wiki_text(wikitext)));
        if out.len() > GUIDE_MAX_TEXT {
            break;
        }
    }
    Ok(cut(&out, GUIDE_MAX_TEXT))
}

/// Wikitext to plain lines: listings (`{{see|name=..|content=..}}`) as
/// "- name: content", links as their text, other templates and markup
/// dropped.
pub fn wiki_text(w: &str) -> String {
    let mut out = String::new();
    let mut rest = w;
    while let Some(start) = rest.find("{{") {
        out.push_str(&plain(&rest[..start]));
        let mut depth = 0;
        let mut end = rest.len();
        let b = rest.as_bytes();
        let mut k = start;
        while k + 1 < b.len() {
            if &b[k..k + 2] == b"{{" {
                depth += 1;
                k += 2;
            } else if &b[k..k + 2] == b"}}" {
                depth -= 1;
                k += 2;
                if depth == 0 {
                    end = k;
                    break;
                }
            } else {
                k += 1;
            }
        }
        let inner = without_templates(&rest[start + 2..end.saturating_sub(2).max(start + 2)]);
        let inner = inner.as_str();
        let head = inner.split('|').next().unwrap_or("").trim().to_lowercase();
        if ["see", "do", "eat", "drink", "buy", "listing", "sleep"].contains(&head.as_str()) {
            let field = |k: &str| {
                inner
                    .split('|')
                    .find_map(|p| p.trim().strip_prefix(k).and_then(|v| v.trim_start().strip_prefix('=')))
                    .map(|v| plain(v).trim().to_string())
                    .unwrap_or_default()
            };
            let name = field("name");
            if !name.is_empty() {
                let content = field("content");
                let hours = field("hours");
                out.push_str(&format!("\n- {name}"));
                if !content.is_empty() {
                    out.push_str(&format!(": {content}"));
                }
                if !hours.is_empty() {
                    out.push_str(&format!(" (hours: {hours})"));
                }
                out.push('\n');
            }
        }
        rest = &rest[end.min(rest.len())..];
    }
    out.push_str(&plain(rest));
    let lines: Vec<String> = out
        .lines()
        .map(|l| l.trim_start_matches(['*', '#', ':', ';']).split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|l| !l.is_empty())
        .collect();
    lines.join("\n")
}

/// Nested `{{...}}` removed (a template inside a listing's field).
fn without_templates(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut depth = 0usize;
    let b = s.as_bytes();
    let mut k = 0;
    while k < b.len() {
        if b[k..].starts_with(b"{{") {
            depth += 1;
            k += 2;
        } else if depth > 0 && b[k..].starts_with(b"}}") {
            depth -= 1;
            k += 2;
        } else {
            if depth == 0 {
                let ch = s[k..].chars().next().unwrap_or(' ');
                out.push(ch);
                k += ch.len_utf8();
                continue;
            }
            k += 1;
        }
    }
    out
}

fn plain(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(a) = rest.find("[[") {
        out.push_str(&rest[..a]);
        let Some(b) = rest[a..].find("]]") else {
            rest = &rest[a + 2..];
            continue;
        };
        let inner = &rest[a + 2..a + b];
        if !inner.contains(':') {
            out.push_str(inner.rsplit('|').next().unwrap_or(inner));
        }
        rest = &rest[a + b + 2..];
    }
    out.push_str(rest);
    let out = out.replace("'''", "").replace("''", "");
    // `<ref>` and other tags dropped; `==` headings kept as lines.
    strip_tags(&out).replace("==", "")
}

pub async fn search(client: &reqwest::Client, base: &str, query: &str) -> Result<String, String> {
    let v = get_json(client, format!("{base}/search?format=json&q={}", encode(query.trim()))).await?;
    let results: Vec<Value> = v["results"]
        .as_array()
        .into_iter()
        .flatten()
        .take(8)
        .map(|r| {
            json!({
                "title": r["title"].as_str().unwrap_or(""),
                "url": r["url"].as_str().unwrap_or(""),
                "snippet": cut(r["content"].as_str().unwrap_or(""), 300),
            })
        })
        .collect();
    Ok(json!({"results": results}).to_string())
}

/// Whether an address may be fetched: public unicast only.
pub fn is_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v) => {
            let o = v.octets();
            !(v.is_private()
                || v.is_loopback()
                || v.is_link_local()
                || v.is_broadcast()
                || v.is_documentation()
                || v.is_unspecified()
                || v.is_multicast()
                || o[0] == 0
                || (o[0] == 100 && (64..128).contains(&o[1]))
                || (o[0] == 192 && o[1] == 0 && o[2] == 0)
                || (o[0] == 198 && (18..20).contains(&o[1]))
                || o[0] >= 240)
        }
        IpAddr::V6(v) => {
            if let Some(m) = v.to_ipv4_mapped() {
                return is_public(IpAddr::V4(m));
            }
            let s = v.segments();
            !(v.is_loopback()
                || v.is_unspecified()
                || v.is_multicast()
                || (s[0] & 0xfe00) == 0xfc00
                || (s[0] & 0xffc0) == 0xfe80
                || (s[0] == 0x2001 && s[1] == 0x0db8)
                || (s[0] == 0x64 && s[1] == 0xff9b))
        }
    }
}

/// An HTTPS page as text: the host resolved and every address checked
/// public, the connection pinned to a checked address, no redirects
/// followed (the answer names where it points), 1 MB at most.
pub async fn read_page(raw: &str) -> Result<String, String> {
    let url = reqwest::Url::parse(raw.trim()).map_err(|_| "That is not a web address.".to_string())?;
    if url.scheme() != "https" {
        return Err("Only https:// pages can be read.".into());
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err("Addresses with credentials are not read.".into());
    }
    let host = url.host_str().ok_or("That address has no host.")?.to_string();
    let port = url.port_or_known_default().unwrap_or(443);
    if port != 443 {
        return Err("Only the standard https port is read.".into());
    }
    let addrs: Vec<std::net::SocketAddr> = tokio::time::timeout(
        Duration::from_secs(10),
        tokio::net::lookup_host((host.trim_start_matches('[').trim_end_matches(']'), port)),
    )
    .await
    .map_err(|_| "The address did not resolve in time.".to_string())?
    .map_err(|_| "The address does not resolve.".to_string())?
    .collect();
    if addrs.is_empty() || addrs.iter().any(|a| !is_public(a.ip())) {
        return Err("That address is not on the public internet.".into());
    }
    let client = reqwest::Client::builder()
        .user_agent(super::USER_AGENT)
        .redirect(reqwest::redirect::Policy::none())
        .resolve(&host, addrs[0])
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|_| "Could not read pages.".to_string())?;
    let mut r = client.get(url.clone()).send().await.map_err(|_| "The page did not answer.".to_string())?;
    if r.status().is_redirection() {
        let to = r.headers().get(reqwest::header::LOCATION).and_then(|l| l.to_str().ok()).unwrap_or("?");
        return Ok(format!("The page redirects to {}; read that address instead if it is useful.", cut(to, 300)));
    }
    if !r.status().is_success() {
        return Err(format!("The page answered {}.", r.status().as_u16()));
    }
    let ctype =
        r.headers().get(reqwest::header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or("").to_ascii_lowercase();
    if !(ctype.starts_with("text/") || ctype.contains("xhtml") || ctype.is_empty()) {
        return Err("That page is not text.".into());
    }
    let mut body = Vec::new();
    while let Some(c) = r.chunk().await.map_err(|_| "The page stopped answering.".to_string())? {
        body.extend_from_slice(&c);
        if body.len() >= PAGE_MAX_BYTES {
            body.truncate(PAGE_MAX_BYTES);
            break;
        }
    }
    let text = String::from_utf8_lossy(&body);
    let text = if ctype.starts_with("text/plain") { text.into_owned() } else { html_text(&text) };
    Ok(cut(&text, PAGE_MAX_TEXT))
}

/// HTML to readable text: scripts, styles and other non-content dropped,
/// block ends as line breaks, entities decoded.
pub fn html_text(html: &str) -> String {
    let lower = html.to_ascii_lowercase();
    let mut keep = String::with_capacity(html.len());
    let mut at = 0;
    // Drop whole elements whose content is never text.
    'outer: while at < html.len() {
        let next = ["<script", "<style", "<noscript", "<svg", "<template", "<head"]
            .iter()
            .filter_map(|t| lower[at..].find(t).map(|k| (at + k, *t)))
            .min_by_key(|(k, _)| *k);
        match next {
            Some((k, t)) => {
                keep.push_str(&html[at..k]);
                let close = format!("</{}", &t[1..]);
                match lower[k..].find(&close) {
                    Some(c) => {
                        let end = lower[k + c..].find('>').map(|e| k + c + e + 1).unwrap_or(html.len());
                        at = end;
                    }
                    None => break 'outer,
                }
            }
            None => {
                keep.push_str(&html[at..]);
                break;
            }
        }
    }
    let blocks = ["</p", "<br", "</div", "</li", "</h1", "</h2", "</h3", "</h4", "</tr", "</section", "</article"];
    let mut marked = String::with_capacity(keep.len());
    let lk = keep.to_ascii_lowercase();
    let mut k = 0;
    while k < keep.len() {
        if keep.as_bytes()[k] == b'<' && blocks.iter().any(|b| lk[k..].starts_with(b)) {
            marked.push('\n');
        }
        let ch = keep[k..].chars().next().unwrap_or(' ');
        marked.push(ch);
        k += ch.len_utf8();
    }
    let text = decode_entities(&strip_tags(&marked));
    let lines: Vec<String> =
        text.lines().map(|l| l.split_whitespace().collect::<Vec<_>>().join(" ")).filter(|l| !l.is_empty()).collect();
    lines.join("\n")
}

fn strip_tags(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut inside = false;
    for c in s.chars() {
        match c {
            '<' => inside = true,
            '>' if inside => inside = false,
            c if !inside => out.push(c),
            _ => {}
        }
    }
    out
}

fn decode_entities(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(a) = rest.find('&') {
        out.push_str(&rest[..a]);
        let tail = &rest[a..];
        let end = tail.find(';').filter(|e| *e <= 10);
        let Some(e) = end else {
            out.push('&');
            rest = &tail[1..];
            continue;
        };
        let name = &tail[1..e];
        let ch = match name {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" | "#39" => Some('\''),
            "nbsp" => Some(' '),
            n if n.starts_with("#x") || n.starts_with("#X") => {
                u32::from_str_radix(&n[2..], 16).ok().and_then(char::from_u32)
            }
            n if n.starts_with('#') => n[1..].parse().ok().and_then(char::from_u32),
            _ => None,
        };
        match ch {
            Some(c) => {
                out.push(c);
                rest = &tail[e + 1..];
            }
            None => {
                out.push('&');
                rest = &tail[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

pub fn cut(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let mut t: String = s.chars().take(max).collect();
    t.push_str(" [cut]");
    t
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_public_addresses_are_read() {
        for a in [
            "127.0.0.1",
            "10.1.2.3",
            "192.168.1.10",
            "172.16.0.1",
            "169.254.169.254",
            "100.64.0.1",
            "0.0.0.0",
            "::1",
            "fd00::1",
            "fe80::1",
            "::ffff:192.168.1.1",
        ] {
            assert!(!is_public(a.parse().unwrap()), "{a}");
        }
        for a in ["1.1.1.1", "151.101.1.69", "2606:4700::1111"] {
            assert!(is_public(a.parse().unwrap()), "{a}");
        }
    }

    #[test]
    fn pages_become_text() {
        let html = "<html><head><title>x</title><style>p{}</style></head><body><script>alert(1)</script><h1>Fushimi&nbsp;Inari</h1><p>Gates &amp; foxes.<br>Open 24 h &#8212; free.</p></body></html>";
        assert_eq!(html_text(html), "Fushimi Inari\nGates & foxes.\nOpen 24 h \u{2014} free.");
    }

    #[test]
    fn wikitext_listings_read_well() {
        let w = "Intro with [[Gion|the geisha district]] and '''bold'''.\n* {{see | name=Kinkaku-ji | alt=Golden Pavilion | content=A [[Zen]] temple covered in gold leaf.{{ref}} | hours=09:00-17:00 }}\n{{seealso|Kyoto/Eastern}}";
        let t = wiki_text(w);
        assert!(t.contains("Intro with the geisha district and bold."), "{t}");
        assert!(t.contains("- Kinkaku-ji: A Zen temple covered in gold leaf. (hours: 09:00-17:00)"), "{t}");
        assert!(!t.contains("seealso"));
    }

    #[test]
    fn overpass_answers_are_sorted_and_remembered() {
        let body = r#"{"elements":[
            {"type":"way","id":7,"center":{"lat":35.0040,"lon":135.7750},"tags":{"name":"八坂神社","name:en":"Yasaka Shrine","amenity":"place_of_worship","historic":"yes"}},
            {"type":"node","id":5,"lat":35.0100,"lon":135.7700,"tags":{"name":"Nishiki Market","amenity":"marketplace","opening_hours":"09:00-18:00"}},
            {"type":"node","id":6,"lat":35.0,"lon":135.0,"tags":{"amenity":"bar"}}
        ]}"#;
        let (v, found) = overpass_answer(body, (35.0095, 135.7705), "Nakagyo").unwrap();
        let names: Vec<&str> = v["places"].as_array().unwrap().iter().map(|p| p["name"].as_str().unwrap()).collect();
        assert_eq!(names, ["Nishiki Market", "Yasaka Shrine"]);
        assert_eq!(v["places"][1]["place"], "osm:way/7");
        assert_eq!(v["places"][1]["local_name"], "八坂神社");
        assert_eq!(found[1].osm_type, "way");
        assert!(overpass_query("sights", 35.0, 135.7, 1500).unwrap().contains("around:1500,35.00000,135.70000"));
        assert!(overpass_query("bunkers", 35.0, 135.7, 1500).is_none());
    }
}
