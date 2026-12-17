//! Places: search through Nominatim, time zones from coordinates.
//!
//! Lookups are explicit (AGENTS.md, "Places and time zones"): this runs
//! only when someone presses Search in a place field, never for a typed
//! plan. Nominatim's usage policy is kept: at most one request a second
//! for the whole server, no autocomplete, results cached, and a
//! User-Agent that names the software only (never a person or this
//! server's address). The client talks to the configured base URL only
//! and follows no redirects.
//!
//! Zones come from an offline boundary table (`tzf-rs`), and are only
//! ever suggested: a person confirms a stop's zone.

use std::collections::HashMap;
use std::sync::LazyLock;
use std::time::{Duration, Instant};

use reqwest::Url;
use serde::Deserialize;
use tokio::sync::Mutex;

pub const DEFAULT_URL: &str = "https://nominatim.openstreetmap.org";
const USER_AGENT: &str = concat!("Tabidachi/", env!("CARGO_PKG_VERSION"), " (self-hosted trip planner)");
const SPACING: Duration = Duration::from_millis(1100);
const CACHE_FOR: Duration = Duration::from_secs(24 * 3600);
const CACHE_MAX: usize = 500;

/// One search result.
#[derive(Debug, Clone, PartialEq)]
pub struct Hit {
    pub name: String,
    /// The neighborhood, town or region, for telling places apart.
    pub area: String,
    pub country: String,
    pub lat: f64,
    pub lon: f64,
    pub osm_type: String,
    pub osm_id: i64,
    /// The OSM `wikidata` tag ('Q12345'), or empty: the way to the place's
    /// own photo.
    pub wikidata: String,
}

#[derive(Debug, thiserror::Error)]
pub enum GeoError {
    #[error("place search did not answer; try again in a moment")]
    Unreachable,
    #[error("place search answered with something unexpected")]
    Garbled,
}

pub struct Geo {
    client: reqwest::Client,
    base: Url,
    /// When the last request left; held across the wait, so requests queue.
    last: Mutex<Option<Instant>>,
    cache: Mutex<HashMap<String, (Instant, Vec<Hit>)>>,
}

impl Geo {
    pub fn new(base: &str) -> anyhow::Result<Self> {
        // ring, not aws-lc (cmake in every build image). rustls 0.23.48
        // deprecated it for lacking post-quantum key exchange, which a
        // place search does not need.
        #[allow(deprecated)]
        let _ = rustls::crypto::ring::default_provider().install_default();
        let base = Url::parse(base)?;
        anyhow::ensure!(matches!(base.scheme(), "https" | "http"), "TABIDACHI_NOMINATIM_URL must be http(s)");
        let client = reqwest::Client::builder()
            .user_agent(USER_AGENT)
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(10))
            .build()?;
        Ok(Geo { client, base, last: Mutex::new(None), cache: Mutex::new(HashMap::new()) })
    }

    /// Up to six places for `q`, preferring ones near `near` (lat, lon).
    pub async fn search(&self, q: &str, near: Option<(f64, f64)>) -> Result<Vec<Hit>, GeoError> {
        let q = q.trim();
        if q.is_empty() {
            return Ok(vec![]);
        }
        let key = match near {
            Some((lat, lon)) => format!("{}@{lat:.1},{lon:.1}", q.to_lowercase()),
            None => q.to_lowercase(),
        };
        if let Some((at, hits)) = self.cache.lock().await.get(&key)
            && at.elapsed() < CACHE_FOR
        {
            return Ok(hits.clone());
        }
        let mut params: Vec<(&str, String)> = vec![
            ("q", q.to_string()),
            ("format", "jsonv2".into()),
            ("addressdetails", "1".into()),
            ("extratags", "1".into()),
            ("limit", "6".into()),
            ("accept-language", "en".into()),
        ];
        if let Some((lat, lon)) = near {
            // A soft preference for the stop's area, not a fence.
            params.push(("viewbox", format!("{},{},{},{}", lon - 0.6, lat + 0.6, lon + 0.6, lat - 0.6)));
        }
        let mut url = self.base.join("search").map_err(|_| GeoError::Garbled)?;
        url.query_pairs_mut().extend_pairs(params.iter().map(|(k, v)| (*k, v.as_str())));
        {
            let mut last = self.last.lock().await;
            if let Some(t) = *last {
                let wait = SPACING.saturating_sub(t.elapsed());
                tokio::time::sleep(wait).await;
            }
            *last = Some(Instant::now());
        }
        let resp = self.client.get(url).send().await.map_err(|e| {
            tracing::warn!(error = %e, "place search failed");
            GeoError::Unreachable
        })?;
        if !resp.status().is_success() {
            tracing::warn!(status = %resp.status(), "place search refused");
            return Err(GeoError::Unreachable);
        }
        let body = resp.bytes().await.map_err(|_| GeoError::Unreachable)?;
        let hits = parse(&body)?;
        let mut cache = self.cache.lock().await;
        if cache.len() >= CACHE_MAX {
            cache.clear();
        }
        cache.insert(key, (Instant::now(), hits.clone()));
        Ok(hits)
    }
}

#[derive(Deserialize)]
struct Raw {
    #[serde(default)]
    name: String,
    #[serde(default)]
    display_name: String,
    lat: String,
    lon: String,
    #[serde(default)]
    osm_type: String,
    #[serde(default)]
    osm_id: i64,
    #[serde(default)]
    address: HashMap<String, String>,
    #[serde(default)]
    extratags: Option<HashMap<String, serde_json::Value>>,
}

/// Nominatim's jsonv2 answer, as hits.
pub fn parse(body: &[u8]) -> Result<Vec<Hit>, GeoError> {
    let raw: Vec<Raw> = serde_json::from_slice(body).map_err(|_| GeoError::Garbled)?;
    Ok(raw
        .into_iter()
        .filter_map(|r| {
            let lat: f64 = r.lat.parse().ok()?;
            let lon: f64 = r.lon.parse().ok()?;
            if !(-90.0..=90.0).contains(&lat) || !(-180.0..=180.0).contains(&lon) {
                return None;
            }
            let name = if r.name.is_empty() {
                r.display_name.split(',').next().unwrap_or("").trim().to_string()
            } else {
                r.name
            };
            if name.is_empty() {
                return None;
            }
            let area = ["suburb", "city_district", "city", "town", "village", "county", "state"]
                .iter()
                .filter_map(|k| r.address.get(*k))
                .find(|a| **a != name)
                .cloned()
                .unwrap_or_default();
            Some(Hit {
                name: clip(&name, 200),
                area: clip(&area, 120),
                country: clip(r.address.get("country").map_or("", |c| c.as_str()), 80),
                lat,
                lon,
                osm_type: clip(&r.osm_type, 16),
                osm_id: r.osm_id,
                wikidata: r
                    .extratags
                    .as_ref()
                    .and_then(|t| t.get("wikidata"))
                    .and_then(serde_json::Value::as_str)
                    .filter(|q| crate::covers::is_qid(q))
                    .unwrap_or_default()
                    .to_string(),
            })
        })
        .collect())
}

fn clip(s: &str, max: usize) -> String {
    s.chars().take(max).collect()
}

static FINDER: LazyLock<tzf_rs::DefaultFinder> = LazyLock::new(tzf_rs::DefaultFinder::new);

/// The time zone at a point, when the boundary table and jiff's zone
/// database agree it is one. A suggestion only.
pub fn zone_at(lat: f64, lon: f64) -> Option<String> {
    let name = FINDER.get_tz_name(lon, lat);
    (!name.is_empty() && crate::clock::zone(name).is_some()).then(|| name.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zones_from_coordinates() {
        assert_eq!(zone_at(35.0116, 135.7681).as_deref(), Some("Asia/Tokyo"));
        assert_eq!(zone_at(38.7223, -9.1393).as_deref(), Some("Europe/Lisbon"));
        assert_eq!(zone_at(40.7128, -74.006).as_deref(), Some("America/New_York"));
    }

    #[test]
    fn nominatim_answers_become_hits() {
        let body = br#"[
          {"name":"Fushimi Inari-taisha","display_name":"Fushimi Inari-taisha, Fushimi Ward, Kyoto, Japan",
           "lat":"34.9671","lon":"135.7727","osm_type":"way","osm_id":123,
           "address":{"suburb":"Fukakusa","city":"Kyoto","country":"Japan"}},
          {"name":"","display_name":"Kyoto Station, Shimogyo, Kyoto, Japan","lat":"34.98","lon":"135.75",
           "osm_type":"node","osm_id":7,"address":{"city":"Kyoto","country":"Japan"}},
          {"name":"Nowhere","lat":"95","lon":"0"}
        ]"#;
        let hits = parse(body).unwrap();
        assert_eq!(hits.len(), 2, "out-of-range coordinates are dropped");
        assert_eq!(
            (hits[0].name.as_str(), hits[0].area.as_str(), hits[0].country.as_str()),
            ("Fushimi Inari-taisha", "Fukakusa", "Japan")
        );
        assert_eq!(hits[1].name, "Kyoto Station");
        assert!(parse(b"<html>").is_err());
    }
}
