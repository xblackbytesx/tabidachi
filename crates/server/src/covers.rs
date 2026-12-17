//! Finding photos for stops and plans (AGENTS.md, "Photos plan"). Sources,
//! the most precise first: the photo Wikidata names for a place (its P18),
//! the lead photo of the English Wikipedia article of that name (never a
//! disambiguation page), then the libraries: Pexels when the operator set
//! a key, and a Wikimedia Commons search. Library searches serve stops and
//! the picker, where a person chooses; a plan found on its own gets a
//! precise photo or none. Pictures are downloaded from the providers' image
//! hosts only, then stored like uploads (`images`) and served from this
//! origin with their credit.
//!
//! Unsplash is not offered: its API terms require hotlinking its image
//! URLs, and every picture here is served from our own origin (the CSP
//! allows `img-src 'self'` only).

use std::time::Duration;

use reqwest::{StatusCode, Url};
use serde::Deserialize;

use crate::images::{Credit, MAX_BYTES};

const USER_AGENT: &str = concat!("Tabidachi/", env!("CARGO_PKG_VERSION"), " (self-hosted trip planner)");
/// Commons serves these widths from its cache; others are made on request
/// and throttled.
const BIG: u32 = 1920;
const THUMB: u32 = 330;

/// Where the providers answer, and the only origins pictures come from.
#[derive(Debug, Clone)]
pub struct Endpoints {
    pub wikipedia: String,
    pub commons: String,
    pub wikidata: String,
    pub pexels: String,
    /// `scheme://host[:port]` of the image hosts. (Commons serves sized
    /// copies from thumb.wikimedia.org, originals from upload.wikimedia.org.)
    pub image_origins: Vec<String>,
}

impl Default for Endpoints {
    fn default() -> Self {
        Endpoints {
            wikipedia: "https://en.wikipedia.org/w/api.php".into(),
            commons: "https://commons.wikimedia.org/w/api.php".into(),
            wikidata: "https://www.wikidata.org/w/api.php".into(),
            pexels: "https://api.pexels.com/v1/search".into(),
            image_origins: ["https://thumb.wikimedia.org", "https://upload.wikimedia.org", "https://images.pexels.com"]
                .map(String::from)
                .to_vec(),
        }
    }
}

/// What a photo is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Need {
    /// A stop's banner: landscape, wide enough for the page's width.
    Banner,
    /// A plan's photo: any shape, shown smaller.
    Plan,
}

impl Need {
    pub fn fits(self, width: u32, height: u32) -> bool {
        match self {
            Need::Banner => width >= 1200 && width > height,
            Need::Plan => width.min(height) >= 480,
        }
    }
}

pub struct Covers {
    client: reqwest::Client,
    pexels_key: Option<String>,
    ep: Endpoints,
}

/// A photo a provider offered.
#[derive(Debug, Clone)]
pub struct Found {
    /// The size that is stored.
    pub url: Url,
    /// A small copy, for choosing.
    pub thumb: Url,
    pub width: u32,
    pub height: u32,
    pub credit: Credit,
}

/// What a lookup found; `busy` when a provider asked us to slow down
/// (HTTP 429), so an empty answer may be worth trying again later.
#[derive(Debug, Default)]
pub struct Searched {
    pub found: Vec<Found>,
    pub busy: bool,
}

enum Fail {
    Busy,
    Other(anyhow::Error),
}

impl<E: Into<anyhow::Error>> From<E> for Fail {
    fn from(e: E) -> Self {
        Fail::Other(e.into())
    }
}

impl Covers {
    pub fn new(pexels_key: Option<String>) -> anyhow::Result<Self> {
        Self::with_endpoints(pexels_key, Endpoints::default())
    }

    /// Other providers' addresses: tests point these at a stand-in.
    pub fn with_endpoints(pexels_key: Option<String>, ep: Endpoints) -> anyhow::Result<Self> {
        #[allow(deprecated)] // ring, not aws-lc: see geo.rs.
        let _ = rustls::crypto::ring::default_provider().install_default();
        let client = reqwest::Client::builder()
            .user_agent(USER_AGENT)
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(20))
            .build()?;
        Ok(Covers { client, pexels_key, ep })
    }

    /// Every photo for `q` that fits: the Wikipedia lead photo first, then
    /// Pexels, then Commons, without repeats.
    pub async fn search(&self, q: &str, need: Need) -> Searched {
        let mut out = Searched::default();
        let lead = self.lead(q).await;
        self.add(&mut out, lead, need, "wikipedia lookup failed");
        if let Some(key) = &self.pexels_key {
            let px = self.pexels(q, key).await;
            self.add(&mut out, px, need, "pexels search failed");
        }
        let wm = self.commons(q).await;
        self.add(&mut out, wm, need, "wikimedia search failed");
        out
    }

    /// The photo of exactly this place: Wikidata's when the place has a
    /// Wikidata id, else the lead photo of the article titled `title`.
    /// Never a library search.
    pub async fn precise(&self, wikidata: &str, title: &str, need: Need) -> Searched {
        let mut out = Searched::default();
        if is_qid(wikidata) {
            let p18 = self.wikidata_photo(wikidata).await;
            self.add(&mut out, p18, need, "wikidata lookup failed");
        }
        if out.found.is_empty() && !title.trim().is_empty() {
            let lead = self.lead(title.trim()).await;
            self.add(&mut out, lead, need, "wikipedia lookup failed");
        }
        out
    }

    fn add(&self, out: &mut Searched, got: Result<Vec<Found>, Fail>, need: Need, what: &str) {
        match got {
            Ok(list) => {
                for f in list {
                    if need.fits(f.width, f.height)
                        && !out.found.iter().any(|a| a.credit.source_url == f.credit.source_url)
                    {
                        out.found.push(f);
                    }
                }
            }
            Err(Fail::Busy) => {
                tracing::info!("{what}: busy (429)");
                out.busy = true;
            }
            Err(Fail::Other(e)) => tracing::warn!(error = %e, "{what}"),
        }
    }

    /// The stored size's bytes.
    pub async fn download(&self, f: &Found) -> anyhow::Result<Vec<u8>> {
        self.fetch_image(&f.url).await
    }

    /// The small copy's bytes.
    pub async fn download_thumb(&self, f: &Found) -> anyhow::Result<Vec<u8>> {
        self.fetch_image(&f.thumb).await
    }

    /// A picture from an allowed image host, at most `MAX_BYTES`.
    async fn fetch_image(&self, url: &Url) -> anyhow::Result<Vec<u8>> {
        let origin = url.origin().ascii_serialization();
        anyhow::ensure!(self.ep.image_origins.contains(&origin), "not an image host");
        let mut resp = self.client.get(url.clone()).send().await?.error_for_status()?;
        let mut out = Vec::new();
        while let Some(chunk) = resp.chunk().await? {
            out.extend_from_slice(&chunk);
            anyhow::ensure!(out.len() <= MAX_BYTES, "picture too large");
        }
        Ok(out)
    }

    async fn get(&self, url: Url, key: Option<&str>) -> Result<axum::body::Bytes, Fail> {
        let mut req = self.client.get(url);
        if let Some(k) = key {
            req = req.header("Authorization", k);
        }
        let resp = req.send().await?;
        if resp.status() == StatusCode::TOO_MANY_REQUESTS {
            return Err(Fail::Busy);
        }
        Ok(resp.error_for_status()?.bytes().await?)
    }

    fn url(&self, base: &str, pairs: &[(&str, &str)]) -> Result<Url, Fail> {
        let mut url = Url::parse(base)?;
        url.query_pairs_mut().extend_pairs(pairs);
        Ok(url)
    }

    async fn commons(&self, q: &str) -> Result<Vec<Found>, Fail> {
        let search = format!("{q} filetype:bitmap");
        let w = BIG.to_string();
        let url = self.url(
            &self.ep.commons,
            &[
                ("action", "query"),
                ("format", "json"),
                ("formatversion", "2"),
                ("generator", "search"),
                ("gsrnamespace", "6"),
                ("gsrsearch", &search),
                ("gsrlimit", "15"),
                ("prop", "imageinfo"),
                ("iiprop", "url|size|mime|extmetadata"),
                ("iiurlwidth", &w),
            ],
        )?;
        Ok(parse_wikimedia(&self.get(url, None).await?)?)
    }

    /// A Commons file by name, with its credit.
    async fn file(&self, name: &str) -> Result<Vec<Found>, Fail> {
        let title = format!("File:{name}");
        let w = BIG.to_string();
        let url = self.url(
            &self.ep.commons,
            &[
                ("action", "query"),
                ("format", "json"),
                ("formatversion", "2"),
                ("titles", &title),
                ("prop", "imageinfo"),
                ("iiprop", "url|size|mime|extmetadata"),
                ("iiurlwidth", &w),
            ],
        )?;
        Ok(parse_wikimedia(&self.get(url, None).await?)?)
    }

    /// The free-licensed lead photo of the article titled `q` (not of a
    /// disambiguation page), with its credit from Commons.
    async fn lead(&self, q: &str) -> Result<Vec<Found>, Fail> {
        let url = self.url(
            &self.ep.wikipedia,
            &[
                ("action", "query"),
                ("format", "json"),
                ("formatversion", "2"),
                ("redirects", "1"),
                ("titles", q),
                ("prop", "pageimages|pageprops"),
                ("piprop", "name"),
                ("pilicense", "free"),
                ("ppprop", "disambiguation"),
            ],
        )?;
        let Some(name) = parse_lead(&self.get(url, None).await?)? else { return Ok(vec![]) };
        self.file(&name).await
    }

    /// The photo Wikidata names for an item (property P18).
    async fn wikidata_photo(&self, qid: &str) -> Result<Vec<Found>, Fail> {
        let url = self.url(
            &self.ep.wikidata,
            &[("action", "wbgetclaims"), ("format", "json"), ("entity", qid), ("property", "P18")],
        )?;
        let Some(name) = parse_p18(&self.get(url, None).await?)? else { return Ok(vec![]) };
        self.file(&name).await
    }

    async fn pexels(&self, q: &str, key: &str) -> Result<Vec<Found>, Fail> {
        let url = self.url(&self.ep.pexels, &[("query", q), ("orientation", "landscape"), ("per_page", "10")])?;
        Ok(parse_pexels(&self.get(url, Some(key)).await?)?)
    }
}

/// A Wikidata item id: `Q` and digits.
pub fn is_qid(s: &str) -> bool {
    s.len() > 1 && s.len() < 16 && s.starts_with('Q') && s[1..].bytes().all(|b| b.is_ascii_digit())
}

/// A Commons thumbnail's address at another width (`.../330px-Name.jpg`);
/// an address that is not a thumbnail stays as it is.
pub fn sized(url: &Url, width: u32) -> Url {
    if !url.path().contains("/thumb/") {
        return url.clone();
    }
    let mut out = url.clone();
    let Some(last) = url.path_segments().and_then(|mut s| s.next_back()).map(str::to_string) else {
        return out;
    };
    let Some((px, rest)) = last.split_once("px-") else { return out };
    if px.is_empty() || !px.bytes().all(|b| b.is_ascii_digit()) {
        return out;
    }
    if let Ok(mut segs) = out.path_segments_mut() {
        segs.pop().push(&format!("{width}px-{rest}"));
    }
    out
}

#[derive(Deserialize)]
struct WmAnswer {
    #[serde(default)]
    query: Option<WmQuery>,
}
#[derive(Deserialize)]
struct WmQuery {
    #[serde(default)]
    pages: Vec<WmPage>,
}
#[derive(Deserialize)]
struct WmPage {
    #[serde(default)]
    index: i64,
    #[serde(default)]
    imageinfo: Vec<WmInfo>,
}
#[derive(Deserialize)]
struct WmInfo {
    #[serde(default)]
    thumburl: String,
    #[serde(default)]
    width: u32,
    #[serde(default)]
    height: u32,
    #[serde(default)]
    mime: String,
    #[serde(default)]
    descriptionurl: String,
    #[serde(default)]
    extmetadata: std::collections::HashMap<String, WmMeta>,
}
#[derive(Deserialize)]
struct WmMeta {
    #[serde(default)]
    value: serde_json::Value,
}

/// Text without markup (Commons artist fields are HTML).
fn plain(s: &str) -> String {
    let mut out = String::new();
    let mut in_tag = false;
    for c in s.chars() {
        match c {
            '<' => in_tag = true,
            '>' => in_tag = false,
            c if !in_tag => out.push(c),
            _ => {}
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(120).collect()
}

/// Photographs from a Commons answer (JPEG only: PNGs are maps and
/// diagrams), in the answer's order, with their size and credit.
pub fn parse_wikimedia(body: &[u8]) -> anyhow::Result<Vec<Found>> {
    let a: WmAnswer = serde_json::from_slice(body)?;
    let mut pages = a.query.map(|q| q.pages).unwrap_or_default();
    pages.sort_by_key(|p| p.index);
    Ok(pages
        .into_iter()
        .filter_map(|p| {
            let i = p.imageinfo.into_iter().next()?;
            if i.mime != "image/jpeg" || i.width == 0 || i.height == 0 {
                return None;
            }
            let url = Url::parse(&i.thumburl).ok()?;
            let meta = |k: &str| i.extmetadata.get(k).and_then(|m| m.value.as_str()).map(plain).unwrap_or_default();
            Some(Found {
                thumb: sized(&url, THUMB),
                url,
                width: i.width,
                height: i.height,
                credit: Credit {
                    source: "wikimedia",
                    source_url: i.descriptionurl.chars().take(500).collect(),
                    author: meta("Artist"),
                    license: meta("LicenseShortName"),
                },
            })
        })
        .collect())
}

#[derive(Deserialize)]
struct LeadAnswer {
    #[serde(default)]
    query: Option<LeadQuery>,
}
#[derive(Deserialize)]
struct LeadQuery {
    #[serde(default)]
    pages: Vec<LeadPage>,
}
#[derive(Deserialize)]
struct LeadPage {
    #[serde(default)]
    pageimage: Option<String>,
    #[serde(default)]
    pageprops: Option<serde_json::Map<String, serde_json::Value>>,
}

/// The lead photo's file name, if the article has a free one and is not a
/// disambiguation page.
pub fn parse_lead(body: &[u8]) -> anyhow::Result<Option<String>> {
    let a: LeadAnswer = serde_json::from_slice(body)?;
    Ok(a.query
        .and_then(|q| {
            q.pages.into_iter().find_map(|p| {
                let disambiguation = p.pageprops.as_ref().is_some_and(|m| m.contains_key("disambiguation"));
                p.pageimage.filter(|_| !disambiguation)
            })
        })
        .filter(|n| n.len() < 300))
}

/// The file name of an item's image claim (P18), the first one.
pub fn parse_p18(body: &[u8]) -> anyhow::Result<Option<String>> {
    let v: serde_json::Value = serde_json::from_slice(body)?;
    Ok(v.pointer("/claims/P18/0/mainsnak/datavalue/value")
        .and_then(serde_json::Value::as_str)
        .map(str::to_string)
        .filter(|n| !n.is_empty() && n.len() < 300))
}

#[derive(Deserialize)]
struct PxAnswer {
    #[serde(default)]
    photos: Vec<PxPhoto>,
}
#[derive(Deserialize)]
struct PxPhoto {
    #[serde(default)]
    url: String,
    #[serde(default)]
    photographer: String,
    #[serde(default)]
    width: u32,
    #[serde(default)]
    height: u32,
    src: PxSrc,
}
#[derive(Deserialize)]
struct PxSrc {
    large2x: String,
    #[serde(default)]
    medium: String,
}

pub fn parse_pexels(body: &[u8]) -> anyhow::Result<Vec<Found>> {
    let a: PxAnswer = serde_json::from_slice(body)?;
    Ok(a.photos
        .into_iter()
        .filter_map(|p| {
            let url = Url::parse(&p.src.large2x).ok()?;
            Some(Found {
                thumb: Url::parse(&p.src.medium).unwrap_or_else(|_| url.clone()),
                url,
                width: p.width,
                height: p.height,
                credit: Credit {
                    source: "pexels",
                    source_url: p.url.chars().take(500).collect(),
                    author: plain(&p.photographer),
                    license: "Pexels License".into(),
                },
            })
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commons_answers_keep_photographs_with_size_and_credit() {
        let body = br#"{"query":{"pages":[
          {"index":2,"imageinfo":[{"thumburl":"https://upload.wikimedia.org/wikipedia/commons/thumb/a/ab/Kyoto.jpg/1920px-Kyoto.jpg","width":4000,"height":2600,
            "mime":"image/jpeg","descriptionurl":"https://commons.wikimedia.org/wiki/File:Kyoto.jpg",
            "extmetadata":{"Artist":{"value":"<a href=\"//x\">Jane <b>Doe</b></a>"},"LicenseShortName":{"value":"CC BY-SA 4.0"}}}]},
          {"index":1,"imageinfo":[{"thumburl":"https://upload.wikimedia.org/map.png","width":3000,"height":2000,"mime":"image/png"}]},
          {"index":3,"imageinfo":[{"thumburl":"https://upload.wikimedia.org/tall.jpg","width":2000,"height":3000,"mime":"image/jpeg"}]}
        ]}}"#;
        let f = parse_wikimedia(body).unwrap();
        assert_eq!(f.len(), 2, "no PNG maps");
        assert_eq!(f[0].credit.author, "Jane Doe");
        assert_eq!(f[0].credit.license, "CC BY-SA 4.0");
        assert_eq!(
            f[0].thumb.as_str(),
            "https://upload.wikimedia.org/wikipedia/commons/thumb/a/ab/Kyoto.jpg/330px-Kyoto.jpg"
        );
        assert_eq!(f[1].thumb.as_str(), "https://upload.wikimedia.org/tall.jpg", "not a thumbnail: as it is");
        assert!(parse_wikimedia(b"{}").unwrap().is_empty());
    }

    #[test]
    fn banners_are_wide_and_plans_need_size_only() {
        assert!(Need::Banner.fits(4000, 2600));
        assert!(!Need::Banner.fits(2000, 3000), "no portrait banners");
        assert!(!Need::Banner.fits(1000, 600), "too small for the page");
        assert!(Need::Plan.fits(2000, 3000));
        assert!(!Need::Plan.fits(800, 300));
    }

    #[test]
    fn wikipedia_names_the_lead_photo_but_not_of_a_disambiguation_page() {
        let body = br#"{"query":{"redirects":[{"from":"Nara","to":"Nara (city)"}],"pages":[{"title":"Nara (city)","pageimage":"T\u014ddai-ji_Kon-d\u014d.jpg"}]}}"#;
        assert_eq!(parse_lead(body).unwrap().as_deref(), Some("Tōdai-ji_Kon-dō.jpg"));
        assert_eq!(parse_lead(br#"{"query":{"pages":[{"title":"Nowhere","missing":true}]}}"#).unwrap(), None);
        let dab = br#"{"query":{"pages":[{"title":"Gion","pageimage":"Gion.jpg","pageprops":{"disambiguation":""}}]}}"#;
        assert_eq!(parse_lead(dab).unwrap(), None);
    }

    #[test]
    fn wikidata_names_an_image() {
        let body = br#"{"claims":{"P18":[{"mainsnak":{"snaktype":"value","property":"P18","datavalue":{"value":"Kinkaku-ji.jpg","type":"string"}}}]}}"#;
        assert_eq!(parse_p18(body).unwrap().as_deref(), Some("Kinkaku-ji.jpg"));
        assert_eq!(parse_p18(br#"{"claims":{}}"#).unwrap(), None);
        assert!(is_qid("Q42") && !is_qid("Q") && !is_qid("42") && !is_qid("Q4x") && !is_qid(""));
    }

    #[test]
    fn pexels_answers_carry_the_photographer() {
        let body = br#"{"photos":[{"url":"https://www.pexels.com/photo/1/","photographer":"Ken","width":5000,"height":3000,"src":{"large2x":"https://images.pexels.com/1.jpeg","medium":"https://images.pexels.com/1-m.jpeg"}}]}"#;
        let f = parse_pexels(body).unwrap();
        assert_eq!((f[0].credit.author.as_str(), f[0].credit.source), ("Ken", "pexels"));
        assert_eq!(f[0].thumb.as_str(), "https://images.pexels.com/1-m.jpeg");
    }

    #[tokio::test]
    async fn downloads_only_from_image_hosts() {
        let c = Covers::new(None).unwrap();
        for bad in [
            "https://example.com/x.jpg",
            "http://upload.wikimedia.org/x.jpg",
            "https://upload.wikimedia.org.evil.test/x.jpg",
            "https://upload.wikimedia.org:8443/x.jpg",
        ] {
            let u = Url::parse(bad).unwrap();
            let f = Found { url: u.clone(), thumb: u, width: 1, height: 1, credit: Credit::default() };
            assert!(c.download(&f).await.is_err(), "{bad}");
            assert!(c.download_thumb(&f).await.is_err(), "{bad}");
        }
    }
}
