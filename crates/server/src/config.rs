use anyhow::{Context, Result, bail};
use base64::Engine as _;

pub struct Config {
    pub database_url: String,
    pub bind: String,
    /// Master key for sealed values (32 bytes). Required from the first
    /// start, so it exists before the first sealed value does.
    pub secret_key: [u8; 32],
    /// `Secure` on the session cookie. On by default; turn off only for a
    /// plain-http LAN setup, or browsers will not send the cookie back.
    pub cookie_secure: bool,
    /// This server as people reach it (`https://trips.example.com`), for
    /// invite links. Without it the request's own host is used.
    pub public_url: Option<String>,
    /// `TABIDACHI_BEHIND_PROXY`: the right-most `X-Forwarded-For` entry is
    /// the client (what Traefik saw). Declared, never guessed: off, the
    /// header is ignored, because anyone can send one.
    pub behind_proxy: bool,
    /// `TABIDACHI_NOMINATIM_URL`: place search. The public instance by
    /// default; set it to your own, or to an empty value to turn place
    /// search off.
    pub nominatim_url: Option<String>,
    /// `TABIDACHI_DATA_DIR`: where covers are stored (the image's volume).
    pub data_dir: std::path::PathBuf,
    /// `TABIDACHI_COVER_SEARCH=false` stops looking up cover photos for new
    /// stops (uploads still work).
    pub cover_search: bool,
    /// `TABIDACHI_PEXELS_KEY`: Pexels joins Wikipedia and Commons as a source.
    pub pexels_key: Option<String>,
    /// `TABIDACHI_TILE_URL`: map tiles; None turns the maps off.
    pub tile_url: Option<String>,
    /// The agents' lookup tools: `TABIDACHI_OVERPASS_URL` and
    /// `TABIDACHI_WIKIVOYAGE_URL` (public instances by default, empty turns
    /// them off) and `TABIDACHI_SEARXNG_URL` (off unless set).
    pub sources: crate::desk::Sources,
}

impl Config {
    pub fn from_env() -> Result<Self> {
        Ok(Self {
            database_url: var("DATABASE_URL").context("DATABASE_URL is required")?,
            bind: var("TABIDACHI_BIND").unwrap_or_else(|| "0.0.0.0:8080".into()),
            secret_key: secret_key(var("TABIDACHI_SECRET_KEY").as_deref())?,
            cookie_secure: !is_off(var("TABIDACHI_COOKIE_SECURE").as_deref()),
            public_url: public_url(var("TABIDACHI_PUBLIC_URL").as_deref())?,
            behind_proxy: is_on(var("TABIDACHI_BEHIND_PROXY").as_deref()),
            nominatim_url: nominatim_url(std::env::var("TABIDACHI_NOMINATIM_URL").ok().as_deref())?,
            data_dir: var("TABIDACHI_DATA_DIR").unwrap_or_else(|| "/data".into()).into(),
            cover_search: !is_off(var("TABIDACHI_COVER_SEARCH").as_deref()),
            pexels_key: var("TABIDACHI_PEXELS_KEY"),
            tile_url: tile_url(std::env::var("TABIDACHI_TILE_URL").ok().as_deref())?,
            sources: crate::desk::Sources {
                overpass: source(
                    "TABIDACHI_OVERPASS_URL",
                    std::env::var("TABIDACHI_OVERPASS_URL").ok().as_deref(),
                    Some(crate::desk::tools::DEFAULT_OVERPASS),
                )?,
                wikivoyage: source(
                    "TABIDACHI_WIKIVOYAGE_URL",
                    std::env::var("TABIDACHI_WIKIVOYAGE_URL").ok().as_deref(),
                    Some(crate::desk::tools::DEFAULT_WIKIVOYAGE),
                )?,
                searxng: source("TABIDACHI_SEARXNG_URL", std::env::var("TABIDACHI_SEARXNG_URL").ok().as_deref(), None)?,
            },
        })
    }
}

fn is_off(v: Option<&str>) -> bool {
    matches!(v, Some("false" | "0" | "no" | "off"))
}

fn is_on(v: Option<&str>) -> bool {
    matches!(v, Some("true" | "1" | "yes" | "on"))
}

/// Declared, never generated on the fly: a key made at startup and lost with
/// the container would silently orphan every sealed value.
/// 32 bytes, base64 only: one way to write it. A rejected key that is all
/// hex digits (`openssl rand -hex 32` reads as 48 bytes of base64) gets its
/// own message, so the slip is plain.
pub fn secret_key(v: Option<&str>) -> Result<[u8; 32]> {
    const HOW: &str = "32 random bytes as base64 (`openssl rand -base64 32`)";
    let Some(v) = v else { bail!("TABIDACHI_SECRET_KEY is required: {HOW}") };
    let decoded = base64::engine::general_purpose::STANDARD.decode(v);
    if let Ok(Ok(key)) = decoded.as_deref().map(<[u8; 32]>::try_from) {
        return Ok(key);
    }
    if v.bytes().all(|b| b.is_ascii_hexdigit()) {
        bail!("TABIDACHI_SECRET_KEY looks like hex (`openssl rand -hex 32`); it must be {HOW}");
    }
    match decoded {
        Ok(b) => bail!("TABIDACHI_SECRET_KEY must be {HOW}; this one is {} bytes", b.len()),
        Err(_) => bail!("TABIDACHI_SECRET_KEY must be {HOW}"),
    }
}

/// Unset: the public instance. Empty: off. Otherwise an http(s) URL.
/// Unset: OpenStreetMap's tile server. Empty: no maps.
pub fn tile_url(v: Option<&str>) -> Result<Option<String>> {
    match v.map(str::trim) {
        None => Ok(Some(crate::maps::DEFAULT_TILE_URL.to_string())),
        Some("") => Ok(None),
        Some(u) if u.starts_with("https://") || u.starts_with("http://") => Ok(Some(u.to_string())),
        Some(_) => bail!("TABIDACHI_TILE_URL must start with https:// (or be empty to turn maps off)"),
    }
}

pub fn nominatim_url(v: Option<&str>) -> Result<Option<String>> {
    match v.map(str::trim) {
        None => Ok(Some(crate::geo::DEFAULT_URL.to_string())),
        Some("") => Ok(None),
        Some(u) if u.starts_with("https://") || u.starts_with("http://") => Ok(Some(u.to_string())),
        Some(_) => bail!("TABIDACHI_NOMINATIM_URL must start with https:// (or be empty to turn place search off)"),
    }
}

/// Unset: the default (or off when there is none). Empty: off.
pub fn source(name: &str, v: Option<&str>, default: Option<&str>) -> Result<Option<String>> {
    match v.map(str::trim) {
        None => Ok(default.map(str::to_string)),
        Some("") => Ok(None),
        Some(u) if u.starts_with("https://") || u.starts_with("http://") => {
            Ok(Some(u.trim_end_matches('/').to_string()))
        }
        Some(_) => bail!("{name} must start with https:// (or be empty to turn it off)"),
    }
}

pub fn public_url(v: Option<&str>) -> Result<Option<String>> {
    let Some(v) = v else { return Ok(None) };
    if !(v.starts_with("https://") || v.starts_with("http://")) {
        bail!("TABIDACHI_PUBLIC_URL must start with https:// (or http:// on a LAN)");
    }
    Ok(Some(v.trim_end_matches('/').to_string()))
}

/// Trimmed; empty means unset.
fn var(name: &str) -> Option<String> {
    std::env::var(name).ok().map(|v| v.trim().to_string()).filter(|v| !v.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secret_key_is_32_bytes_of_base64() {
        assert!(secret_key(None).is_err());
        assert!(secret_key(Some("not base64!")).is_err());
        assert!(secret_key(Some("c2hvcnQ=")).unwrap_err().to_string().contains("this one is 5 bytes"));
        assert_eq!(
            secret_key(Some("ZGV2LW9ubHktZGV2LW9ubHktZGV2LW9ubHktZGV2LW8=")).unwrap(),
            *b"dev-only-dev-only-dev-only-dev-o"
        );
        // `openssl rand -hex 32` is refused, with a message that says so.
        let hex = "6465762d6f6e6c792d6465762d6f6e6c792d6465762d6f6e6c792d6465762d6f";
        assert!(secret_key(Some(hex)).unwrap_err().to_string().contains("looks like hex"));
        assert!(secret_key(Some(&hex.to_uppercase())).unwrap_err().to_string().contains("looks like hex"));
    }

    #[test]
    fn public_url_is_a_base_url() {
        assert_eq!(public_url(None).unwrap(), None);
        assert_eq!(public_url(Some("https://t.example.com/")).unwrap().as_deref(), Some("https://t.example.com"));
        assert!(public_url(Some("t.example.com")).is_err());
    }

    #[test]
    fn switches_default_safe() {
        assert!(!is_off(None), "cookie Secure stays on unless turned off");
        assert!(!is_on(None), "X-Forwarded-For is ignored unless declared");
        assert!(is_on(Some("true")) && is_off(Some("false")));
    }
}
