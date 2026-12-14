//! Finding a cover photo for a stop: the lead photo of the place's
//! English Wikipedia article (usually its best-known view), Pexels when the
//! operator set a key, then a Wikimedia Commons search; none of these
//! needs a key. The search term is the stop's
//! name (a place, never a plan or a person). Pictures are downloaded from
//! the providers' image hosts only, then stored like uploads (`images`)
//! and served from this origin with their credit.
//!
//! Unsplash is not offered: its API terms require hotlinking its image
//! URLs, and every picture here is served from our own origin (the CSP
//! allows `img-src 'self'` only).

use std::time::Duration;

use reqwest::Url;
use serde::Deserialize;

use crate::images::{Credit, MAX_BYTES};

const USER_AGENT: &str = concat!("Tabidachi/", env!("CARGO_PKG_VERSION"), " (self-hosted trip planner)");
const WIKIMEDIA_API: &str = "https://commons.wikimedia.org/w/api.php";
const WIKIPEDIA_API: &str = "https://en.wikipedia.org/w/api.php";
const PEXELS_API: &str = "https://api.pexels.com/v1/search";
/// Pictures are fetched from these hosts and no others.
/// (Commons serves sized copies from thumb.wikimedia.org, originals from
/// upload.wikimedia.org.)
const IMAGE_HOSTS: [&str; 3] = ["thumb.wikimedia.org", "upload.wikimedia.org", "images.pexels.com"];

pub struct Covers {
    client: reqwest::Client,
    pexels_key: Option<String>,
}

/// A photo a provider offered.
#[derive(Debug, Clone)]
pub struct Found {
    pub url: Url,
    pub credit: Credit,
}

impl Covers {
    pub fn new(pexels_key: Option<String>) -> anyhow::Result<Self> {
        #[allow(deprecated)] // ring, not aws-lc: see geo.rs.
        let _ = rustls::crypto::ring::default_provider().install_default();
        let client = reqwest::Client::builder()
            .user_agent(USER_AGENT)
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(20))
            .build()?;
        Ok(Covers { client, pexels_key })
    }

    /// The `skip`th landscape photo for `q` over every provider (the
    /// Wikipedia lead photo first), wrapping around; None when nothing fits.
    pub async fn find(&self, q: &str, skip: usize) -> Option<Found> {
        let mut all = Vec::new();
        match self.wikipedia_lead(q).await {
            Ok(lead) => all.extend(lead),
            Err(e) => tracing::warn!(error = %e, "wikipedia lookup failed"),
        }
        if let Some(key) = &self.pexels_key {
            all.extend(self.pexels(q, key).await.unwrap_or_else(|e| {
                tracing::warn!(error = %e, "pexels search failed");
                vec![]
            }));
        }
        for f in self.wikimedia(q).await.unwrap_or_else(|e| {
            tracing::warn!(error = %e, "wikimedia search failed");
            vec![]
        }) {
            if !all.iter().any(|a: &Found| a.credit.source_url == f.credit.source_url) {
                all.push(f);
            }
        }
        if all.is_empty() {
            return None;
        }
        let n = skip % all.len();
        Some(all.swap_remove(n))
    }

    /// The picture's bytes, from an allowed host, at most `MAX_BYTES`.
    pub async fn download(&self, f: &Found) -> anyhow::Result<Vec<u8>> {
        anyhow::ensure!(
            f.url.scheme() == "https" && f.url.host_str().is_some_and(|h| IMAGE_HOSTS.contains(&h)),
            "not an image host"
        );
        let mut resp = self.client.get(f.url.clone()).send().await?.error_for_status()?;
        let mut out = Vec::new();
        while let Some(chunk) = resp.chunk().await? {
            out.extend_from_slice(&chunk);
            anyhow::ensure!(out.len() <= MAX_BYTES, "picture too large");
        }
        Ok(out)
    }

    async fn wikimedia(&self, q: &str) -> anyhow::Result<Vec<Found>> {
        let mut url = Url::parse(WIKIMEDIA_API)?;
        url.query_pairs_mut().extend_pairs([
            ("action", "query"),
            ("format", "json"),
            ("formatversion", "2"),
            ("generator", "search"),
            ("gsrnamespace", "6"),
            ("gsrsearch", &format!("{q} filetype:bitmap")),
            ("gsrlimit", "15"),
            ("prop", "imageinfo"),
            ("iiprop", "url|size|mime|extmetadata"),
            ("iiurlwidth", "1920"),
        ]);
        let body = self.client.get(url).send().await?.error_for_status()?.bytes().await?;
        parse_wikimedia(&body)
    }

    /// The free-licensed lead photo of the article titled `q`, with its
    /// credit from Commons.
    async fn wikipedia_lead(&self, q: &str) -> anyhow::Result<Vec<Found>> {
        let mut url = Url::parse(WIKIPEDIA_API)?;
        url.query_pairs_mut().extend_pairs([
            ("action", "query"),
            ("format", "json"),
            ("formatversion", "2"),
            ("redirects", "1"),
            ("titles", q),
            ("prop", "pageimages"),
            ("piprop", "name"),
            ("pilicense", "free"),
        ]);
        let body = self.client.get(url).send().await?.error_for_status()?.bytes().await?;
        let Some(name) = parse_lead(&body)? else { return Ok(vec![]) };
        let mut url = Url::parse(WIKIMEDIA_API)?;
        url.query_pairs_mut().extend_pairs([
            ("action", "query"),
            ("format", "json"),
            ("formatversion", "2"),
            ("titles", &format!("File:{name}")),
            ("prop", "imageinfo"),
            ("iiprop", "url|size|mime|extmetadata"),
            ("iiurlwidth", "1920"),
        ]);
        let body = self.client.get(url).send().await?.error_for_status()?.bytes().await?;
        parse_wikimedia(&body)
    }

    async fn pexels(&self, q: &str, key: &str) -> anyhow::Result<Vec<Found>> {
        let mut url = Url::parse(PEXELS_API)?;
        url.query_pairs_mut().extend_pairs([("query", q), ("orientation", "landscape"), ("per_page", "10")]);
        let body = self.client.get(url).header("Authorization", key).send().await?.error_for_status()?.bytes().await?;
        parse_pexels(&body)
    }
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

pub fn parse_wikimedia(body: &[u8]) -> anyhow::Result<Vec<Found>> {
    let a: WmAnswer = serde_json::from_slice(body)?;
    let mut pages = a.query.map(|q| q.pages).unwrap_or_default();
    pages.sort_by_key(|p| p.index);
    Ok(pages
        .into_iter()
        .filter_map(|p| {
            let i = p.imageinfo.into_iter().next()?;
            // Landscape photographs, large enough for a banner.
            if i.mime != "image/jpeg" || i.width < 1200 || i.width <= i.height {
                return None;
            }
            let url = Url::parse(&i.thumburl).ok()?;
            let meta = |k: &str| i.extmetadata.get(k).and_then(|m| m.value.as_str()).map(plain).unwrap_or_default();
            Some(Found {
                url,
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
}

/// The lead photo's file name, if the article has a free one.
pub fn parse_lead(body: &[u8]) -> anyhow::Result<Option<String>> {
    let a: LeadAnswer = serde_json::from_slice(body)?;
    Ok(a.query.and_then(|q| q.pages.into_iter().find_map(|p| p.pageimage)).filter(|n| n.len() < 300))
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
    src: PxSrc,
}
#[derive(Deserialize)]
struct PxSrc {
    large2x: String,
}

pub fn parse_pexels(body: &[u8]) -> anyhow::Result<Vec<Found>> {
    let a: PxAnswer = serde_json::from_slice(body)?;
    Ok(a.photos
        .into_iter()
        .filter_map(|p| {
            Some(Found {
                url: Url::parse(&p.src.large2x).ok()?,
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
    fn commons_answers_keep_landscape_photos_with_credit() {
        let body = br#"{"query":{"pages":[
          {"index":2,"imageinfo":[{"thumburl":"https://thumb.wikimedia.org/a/1920px-Kyoto.jpg","width":4000,"height":2600,
            "mime":"image/jpeg","descriptionurl":"https://commons.wikimedia.org/wiki/File:Kyoto.jpg",
            "extmetadata":{"Artist":{"value":"<a href=\"//x\">Jane <b>Doe</b></a>"},"LicenseShortName":{"value":"CC BY-SA 4.0"}}}]},
          {"index":1,"imageinfo":[{"thumburl":"https://upload.wikimedia.org/map.png","width":3000,"height":2000,"mime":"image/png"}]},
          {"index":3,"imageinfo":[{"thumburl":"https://upload.wikimedia.org/tall.jpg","width":2000,"height":3000,"mime":"image/jpeg"}]}
        ]}}"#;
        let f = parse_wikimedia(body).unwrap();
        assert_eq!(f.len(), 1, "no PNG maps, no portrait shots");
        assert_eq!(f[0].credit.author, "Jane Doe");
        assert_eq!(f[0].credit.license, "CC BY-SA 4.0");
        assert_eq!(f[0].url.host_str(), Some("thumb.wikimedia.org"));
        assert!(parse_wikimedia(b"{}").unwrap().is_empty());
    }

    #[test]
    fn wikipedia_names_the_lead_photo() {
        let body = br#"{"query":{"redirects":[{"from":"Nara","to":"Nara (city)"}],"pages":[{"title":"Nara (city)","pageimage":"T\u014ddai-ji_Kon-d\u014d.jpg"}]}}"#;
        assert_eq!(parse_lead(body).unwrap().as_deref(), Some("Tōdai-ji_Kon-dō.jpg"));
        assert_eq!(parse_lead(br#"{"query":{"pages":[{"title":"Nowhere","missing":true}]}}"#).unwrap(), None);
    }

    #[test]
    fn pexels_answers_carry_the_photographer() {
        let body = br#"{"photos":[{"url":"https://www.pexels.com/photo/1/","photographer":"Ken","src":{"large2x":"https://images.pexels.com/1.jpeg"}}]}"#;
        let f = parse_pexels(body).unwrap();
        assert_eq!((f[0].credit.author.as_str(), f[0].credit.source), ("Ken", "pexels"));
    }

    #[tokio::test]
    async fn downloads_only_from_image_hosts() {
        let c = Covers::new(None).unwrap();
        for bad in [
            "https://example.com/x.jpg",
            "http://upload.wikimedia.org/x.jpg",
            "https://upload.wikimedia.org.evil.test/x.jpg",
        ] {
            let f = Found { url: Url::parse(bad).unwrap(), credit: Credit::default() };
            assert!(c.download(&f).await.is_err(), "{bad}");
        }
    }
}
