//! Static maps: OpenStreetMap tiles fetched by the server and cached on
//! disk (`TABIDACHI_DATA_DIR/tiles`), composed into one picture per stop
//! and per day with markers in the stop's accent. Day markers carry the
//! numbers the timeline shows. No map library, no script, it prints; the
//! credit line sits under the picture in the page.
//!
//! Tile usage policy (operations.osmfoundation.org/policies/tiles): a
//! User-Agent naming the software, tiles cached for at least a week (30
//! days here), at most two connections, no prefetching. A picture is drawn
//! only when someone opens a page that shows it, from at most `MAX_TILES`.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use image::{Rgb, RgbImage};
use tokio::sync::Semaphore;

pub const DEFAULT_TILE_URL: &str = "https://tile.openstreetmap.org";
const USER_AGENT: &str = concat!("Tabidachi/", env!("CARGO_PKG_VERSION"), " (self-hosted trip planner)");
const TILE: u32 = 256;
const MAX_TILES: usize = 24;
const TILE_TTL: Duration = Duration::from_secs(30 * 24 * 3600);
const QUALITY: u8 = 86;
/// Painted where a tile could not be fetched: the map still shows its markers.
const PAPER: Rgb<u8> = Rgb([232, 230, 224]);

/// What a marker stands for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Mark {
    /// A plan on a day map: the timeline's number.
    Number(u16),
    /// The stop itself on its map.
    Center,
    /// Where you sleep.
    Stay,
    /// A plan on a stop's map.
    Dot,
    /// Home on the route map: where the route starts and ends.
    Home,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pin {
    pub lat: f64,
    pub lon: f64,
    pub mark: Mark,
}

/// A picture to draw: its size, its markers, their color, and whether the
/// numbered markers are joined in order.
#[derive(Debug, Clone, PartialEq)]
pub struct Spec {
    pub width: u32,
    pub height: u32,
    pub pins: Vec<Pin>,
    pub accent: [u8; 3],
    pub path: bool,
}

pub const DAY: (u32, u32) = (640, 280);
pub const STOP: (u32, u32) = (960, 300);
pub const ROUTE: (u32, u32) = (960, 380);

impl Spec {
    /// A short stable name for this exact picture (FNV-1a over its inputs),
    /// so a page can link it with a far-future cache lifetime.
    pub fn key(&self) -> String {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        let mut eat = |bytes: &[u8]| {
            for b in bytes {
                h ^= u64::from(*b);
                h = h.wrapping_mul(0x0100_0000_01b3);
            }
        };
        eat(&self.width.to_le_bytes());
        eat(&self.height.to_le_bytes());
        eat(&self.accent);
        eat(&[u8::from(self.path)]);
        for p in &self.pins {
            eat(&p.lat.to_le_bytes());
            eat(&p.lon.to_le_bytes());
            let m = match p.mark {
                Mark::Number(n) => u32::from(n),
                Mark::Center => 100_001,
                Mark::Stay => 100_002,
                Mark::Dot => 100_003,
                Mark::Home => 100_004,
            };
            eat(&m.to_le_bytes());
        }
        format!("{h:016x}")
    }
}

/// A position in world pixels at zoom `z`.
pub fn project(lat: f64, lon: f64, z: u8) -> (f64, f64) {
    let size = f64::from(TILE) * f64::from(1u32 << z);
    let lat = lat.clamp(-85.05, 85.05).to_radians();
    let x = (lon + 180.0) / 360.0 * size;
    let y = (1.0 - (lat.tan() + 1.0 / lat.cos()).ln() / std::f64::consts::PI) / 2.0 * size;
    (x, y)
}

/// The closest zoom at which every pin fits with room for its marker, and
/// the world-pixel position of the picture's top-left corner.
pub fn frame(s: &Spec) -> (u8, (f64, f64)) {
    const PAD: f64 = 34.0;
    let one = s.pins.len() == 1 || s.pins.windows(2).all(|w| w[0].lat == w[1].lat && w[0].lon == w[1].lon);
    let mut z = if one { 15 } else { 17 };
    loop {
        let pts: Vec<(f64, f64)> = s.pins.iter().map(|p| project(p.lat, p.lon, z)).collect();
        let (x0, x1) = pts.iter().fold((f64::MAX, f64::MIN), |(a, b), p| (a.min(p.0), b.max(p.0)));
        let (y0, y1) = pts.iter().fold((f64::MAX, f64::MIN), |(a, b), p| (a.min(p.1), b.max(p.1)));
        let fits = x1 - x0 <= f64::from(s.width) - 2.0 * PAD && y1 - y0 <= f64::from(s.height) - 2.0 * PAD;
        if fits || z <= 2 {
            let cx = (x0 + x1) / 2.0;
            let cy = (y0 + y1) / 2.0;
            return (z, ((cx - f64::from(s.width) / 2.0).floor(), (cy - f64::from(s.height) / 2.0).floor()));
        }
        z -= 1;
    }
}

/// Tiles (x, y) a frame needs, x not yet wrapped.
fn tiles_for(s: &Spec, z: u8, (left, top): (f64, f64)) -> Vec<(i64, i64)> {
    let t = f64::from(TILE);
    let (x0, x1) = ((left / t).floor() as i64, ((left + f64::from(s.width) - 1.0) / t).floor() as i64);
    let (y0, y1) = ((top / t).floor() as i64, ((top + f64::from(s.height) - 1.0) / t).floor() as i64);
    let max = 1i64 << z;
    (y0..=y1).filter(|y| (0..max).contains(y)).flat_map(|y| (x0..=x1).map(move |x| (x, y))).collect()
}

pub struct Maps {
    client: reqwest::Client,
    base: String,
    dir: PathBuf,
    connections: Semaphore,
}

impl Maps {
    pub fn new(base: &str, data_dir: &Path) -> anyhow::Result<Self> {
        #[allow(deprecated)] // ring, not aws-lc: see geo.rs.
        let _ = rustls::crypto::ring::default_provider().install_default();
        let client = reqwest::Client::builder()
            .user_agent(USER_AGENT)
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(15))
            .build()?;
        Ok(Maps {
            client,
            base: base.trim_end_matches('/').to_string(),
            dir: data_dir.join("tiles"),
            connections: Semaphore::new(2),
        })
    }

    /// A tile from the cache, or fetched and cached. None when it cannot
    /// be had; a stale cached copy beats none (keep the last good copy).
    async fn tile(&self, z: u8, x: i64, y: i64) -> Option<Vec<u8>> {
        let path = self.dir.join(z.to_string()).join(x.to_string()).join(format!("{y}.png"));
        let cached = tokio::fs::read(&path).await.ok();
        let fresh = tokio::fs::metadata(&path)
            .await
            .ok()
            .and_then(|m| m.modified().ok())
            .and_then(|t| SystemTime::now().duration_since(t).ok())
            .is_some_and(|age| age < TILE_TTL);
        if fresh && cached.is_some() {
            return cached;
        }
        let _slot = self.connections.acquire().await.ok()?;
        let url = format!("{}/{z}/{x}/{y}.png", self.base);
        let got = async {
            let resp = self.client.get(&url).send().await?.error_for_status()?;
            resp.bytes().await
        }
        .await;
        match got {
            Ok(bytes) if bytes.len() < 2 * 1024 * 1024 => {
                if let Some(parent) = path.parent() {
                    let _ = tokio::fs::create_dir_all(parent).await;
                }
                let tmp = path.with_extension("part");
                if tokio::fs::write(&tmp, &bytes).await.is_ok() {
                    let _ = tokio::fs::rename(&tmp, &path).await;
                }
                Some(bytes.to_vec())
            }
            Ok(_) => cached,
            Err(e) => {
                tracing::warn!(error = %e, "map tile not fetched");
                cached
            }
        }
    }

    /// The picture as JPEG bytes.
    pub async fn render(&self, s: Spec) -> anyhow::Result<Vec<u8>> {
        anyhow::ensure!(!s.pins.is_empty(), "nothing to show");
        let (z, origin) = frame(&s);
        let wanted = tiles_for(&s, z, origin);
        anyhow::ensure!(wanted.len() <= MAX_TILES, "map too large");
        let wrap = 1i64 << z;
        let mut tiles = Vec::with_capacity(wanted.len());
        for (x, y) in wanted {
            tiles.push(((x, y), self.tile(z, x.rem_euclid(wrap), y).await));
        }
        tokio::task::spawn_blocking(move || draw(&s, z, origin, tiles)).await?
    }
}

type Tiles = Vec<((i64, i64), Option<Vec<u8>>)>;

fn draw(s: &Spec, z: u8, (left, top): (f64, f64), tiles: Tiles) -> anyhow::Result<Vec<u8>> {
    let mut img = RgbImage::from_pixel(s.width, s.height, PAPER);
    for ((tx, ty), bytes) in tiles {
        let Some(tile) = bytes.and_then(|b| image::load_from_memory(&b).ok()).map(|t| t.to_rgb8()) else { continue };
        let ox = (tx * i64::from(TILE)) as f64 - left;
        let oy = (ty * i64::from(TILE)) as f64 - top;
        image::imageops::overlay(&mut img, &tile, ox as i64, oy as i64);
    }
    // Calm the map a little so the markers lead.
    for p in img.pixels_mut() {
        for c in &mut p.0 {
            *c = ((u16::from(*c) * 3 + 255) / 4) as u8;
        }
    }
    let at = |p: &Pin| {
        let (x, y) = project(p.lat, p.lon, z);
        (x - left, y - top)
    };
    let accent = Rgb(s.accent);
    let white = Rgb([255, 255, 255]);
    if s.path {
        let numbered: Vec<(f64, f64)> =
            s.pins.iter().filter(|p| matches!(p.mark, Mark::Number(_) | Mark::Home)).map(at).collect();
        for w in numbered.windows(2) {
            line(&mut img, w[0], w[1], 2.0, accent, 0.75);
        }
    }
    // Dots first, then the stay, the stop and the numbers on top.
    let rank = |m: Mark| match m {
        Mark::Dot => 0,
        Mark::Stay => 1,
        Mark::Center | Mark::Home => 2,
        Mark::Number(_) => 3,
    };
    let mut pins = s.pins.clone();
    pins.sort_by_key(|p| rank(p.mark));
    for p in &pins {
        let c = at(p);
        match p.mark {
            Mark::Dot => {
                disc(&mut img, c, 6.5, white, 1.0);
                disc(&mut img, c, 4.5, accent, 1.0);
            }
            Mark::Stay => {
                disc(&mut img, c, 10.0, white, 1.0);
                disc(&mut img, c, 8.0, accent, 1.0);
                disc(&mut img, c, 3.5, white, 1.0);
            }
            Mark::Home => {
                disc(&mut img, c, 11.0, white, 1.0);
                disc(&mut img, c, 8.0, Rgb([0x33, 0x33, 0x3a]), 1.0);
                disc(&mut img, c, 3.0, white, 1.0);
            }
            Mark::Center => {
                disc(&mut img, c, 15.0, accent, 0.25);
                disc(&mut img, c, 9.0, white, 1.0);
                disc(&mut img, c, 7.0, accent, 1.0);
            }
            Mark::Number(n) => {
                disc(&mut img, c, 13.0, white, 1.0);
                disc(&mut img, c, 11.0, accent, 1.0);
                number(&mut img, c, n, ink_on(s.accent));
            }
        }
    }
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, QUALITY).encode_image(&img)?;
    Ok(out)
}

/// White on the accent while it reaches 3:1 (bold numerals), else black.
/// app.js applies the same rule to the list's numbers.
fn ink_on(rgb: [u8; 3]) -> Rgb<u8> {
    let lin = |c: u8| {
        let c = f64::from(c) / 255.0;
        if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
    };
    let l = 0.2126 * lin(rgb[0]) + 0.7152 * lin(rgb[1]) + 0.0722 * lin(rgb[2]);
    if 1.05 / (l + 0.05) >= 3.0 { Rgb([255, 255, 255]) } else { Rgb([0, 0, 0]) }
}

fn blend(img: &mut RgbImage, x: i64, y: i64, c: Rgb<u8>, a: f64) {
    if x < 0 || y < 0 || x >= i64::from(img.width()) || y >= i64::from(img.height()) || a <= 0.0 {
        return;
    }
    let p = img.get_pixel_mut(x as u32, y as u32);
    for i in 0..3 {
        p.0[i] = (f64::from(p.0[i]) * (1.0 - a) + f64::from(c.0[i]) * a).round() as u8;
    }
}

/// A filled circle with a soft edge.
fn disc(img: &mut RgbImage, (cx, cy): (f64, f64), r: f64, c: Rgb<u8>, alpha: f64) {
    let (x0, x1) = ((cx - r - 1.0).floor() as i64, (cx + r + 1.0).ceil() as i64);
    let (y0, y1) = ((cy - r - 1.0).floor() as i64, (cy + r + 1.0).ceil() as i64);
    for y in y0..=y1 {
        for x in x0..=x1 {
            let d = ((x as f64 + 0.5 - cx).powi(2) + (y as f64 + 0.5 - cy).powi(2)).sqrt();
            blend(img, x, y, c, (r + 0.5 - d).clamp(0.0, 1.0) * alpha);
        }
    }
}

/// A line `w` pixels wide.
fn line(img: &mut RgbImage, (ax, ay): (f64, f64), (bx, by): (f64, f64), w: f64, c: Rgb<u8>, alpha: f64) {
    let (dx, dy) = (bx - ax, by - ay);
    let len2 = (dx * dx + dy * dy).max(1e-9);
    let (x0, x1) = ((ax.min(bx) - w - 1.0).floor() as i64, (ax.max(bx) + w + 1.0).ceil() as i64);
    let (y0, y1) = ((ay.min(by) - w - 1.0).floor() as i64, (ay.max(by) + w + 1.0).ceil() as i64);
    for y in y0..=y1 {
        for x in x0..=x1 {
            let (px, py) = (x as f64 + 0.5, y as f64 + 0.5);
            let t = (((px - ax) * dx + (py - ay) * dy) / len2).clamp(0.0, 1.0);
            let d = ((px - ax - t * dx).powi(2) + (py - ay - t * dy).powi(2)).sqrt();
            blend(img, x, y, c, (w / 2.0 + 0.5 - d).clamp(0.0, 1.0) * alpha);
        }
    }
}

/// Digits 0-9 as 3x5 bitmaps, one row per entry, high bit on the left.
const DIGITS: [[u8; 5]; 10] = [
    [0b111, 0b101, 0b101, 0b101, 0b111],
    [0b010, 0b110, 0b010, 0b010, 0b111],
    [0b111, 0b001, 0b111, 0b100, 0b111],
    [0b111, 0b001, 0b011, 0b001, 0b111],
    [0b101, 0b101, 0b111, 0b001, 0b001],
    [0b111, 0b100, 0b111, 0b001, 0b111],
    [0b111, 0b100, 0b111, 0b101, 0b111],
    [0b111, 0b001, 0b010, 0b010, 0b010],
    [0b111, 0b101, 0b111, 0b101, 0b111],
    [0b111, 0b101, 0b111, 0b001, 0b111],
];

/// A number centered on `c`: 3x5 digits drawn with 3-pixel (one digit)
/// or 2-pixel (two digits) cells, so it fits its marker.
fn number(img: &mut RgbImage, (cx, cy): (f64, f64), n: u16, ink: Rgb<u8>) {
    let digits: Vec<usize> = n.min(99).to_string().bytes().map(|b| usize::from(b - b'0')).collect();
    let cell: i64 = if digits.len() == 1 { 3 } else { 2 };
    let gap = cell;
    let width = digits.len() as i64 * 3 * cell + (digits.len() as i64 - 1) * gap;
    let x0 = cx.round() as i64 - width / 2;
    let y0 = cy.round() as i64 - 5 * cell / 2;
    for (k, d) in digits.iter().enumerate() {
        let left = x0 + k as i64 * (3 * cell + gap);
        for (row, bits) in DIGITS[*d].iter().enumerate() {
            for col in 0..3 {
                if bits & (0b100 >> col) != 0 {
                    for yy in 0..cell {
                        for xx in 0..cell {
                            blend(img, left + col * cell + xx, y0 + row as i64 * cell + yy, ink, 1.0);
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(pins: &[(f64, f64)]) -> Spec {
        Spec {
            width: DAY.0,
            height: DAY.1,
            pins: pins
                .iter()
                .enumerate()
                .map(|(i, (lat, lon))| Pin { lat: *lat, lon: *lon, mark: Mark::Number(i as u16 + 1) })
                .collect(),
            accent: [0x5a, 0x63, 0xb8],
            path: true,
        }
    }

    #[test]
    fn projection_matches_the_tile_grid() {
        // Null Island is the middle of the world; zoom 1 has four tiles.
        let (x, y) = project(0.0, 0.0, 1);
        assert!((x - 256.0).abs() < 1e-9 && (y - 256.0).abs() < 1e-9);
        // Kyoto station at zoom 15 lies in tile 28741/12980 (the OSM wiki's
        // slippy-map formula, computed separately).
        let (x, y) = project(34.9858, 135.7588, 15);
        assert_eq!(((x / 256.0) as i64, (y / 256.0) as i64), (28741, 12980));
    }

    #[test]
    fn frames_zoom_out_until_everything_fits() {
        let near = spec(&[(34.9671, 135.7727), (34.9949, 135.7850)]);
        let far = spec(&[(34.9671, 135.7727), (34.6851, 135.8048)]);
        let (zn, _) = frame(&near);
        let (zf, _) = frame(&far);
        assert!(zn > zf, "{zn} > {zf}");
        let (z1, _) = frame(&spec(&[(34.9671, 135.7727)]));
        assert_eq!(z1, 15, "one place: a neighborhood, not a doorstep");
        for s in [&near, &far] {
            let (z, origin) = frame(s);
            for p in &s.pins {
                let (x, y) = project(p.lat, p.lon, z);
                let (x, y) = (x - origin.0, y - origin.1);
                assert!(x >= 30.0 && y >= 30.0 && x <= f64::from(s.width) - 30.0 && y <= f64::from(s.height) - 30.0);
            }
            assert!(tiles_for(s, z, origin).len() <= MAX_TILES);
        }
    }

    #[test]
    fn keys_change_with_what_is_drawn() {
        let a = spec(&[(34.9671, 135.7727), (34.9949, 135.7850)]);
        let mut b = a.clone();
        assert_eq!(a.key(), b.key());
        b.accent = [1, 2, 3];
        assert_ne!(a.key(), b.key());
        let mut c = a.clone();
        c.pins.swap(0, 1);
        assert_ne!(a.key(), c.key());
    }

    #[test]
    fn markers_are_drawn_without_tiles() {
        let s = spec(&[(34.9671, 135.7727), (34.9949, 135.7850)]);
        let (z, origin) = frame(&s);
        let jpeg = draw(&s, z, origin, vec![]).unwrap();
        let img = image::load_from_memory(&jpeg).unwrap().to_rgb8();
        assert_eq!(img.dimensions(), DAY);
        let (x, y) = project(s.pins[0].lat, s.pins[0].lon, z);
        let edge = img.get_pixel((x - origin.0 + 9.0) as u32, (y - origin.1) as u32);
        assert!(edge.0[2] > edge.0[0] + 40, "the accent marker is there: {edge:?}");
        assert_eq!(ink_on([250, 230, 120]), Rgb([0, 0, 0]));
        assert_eq!(ink_on([40, 50, 120]), Rgb([255, 255, 255]));
        assert_eq!(ink_on([0x3a, 0x7f, 0xc0]), Rgb([255, 255, 255]), "mid blue takes white");
    }
}
