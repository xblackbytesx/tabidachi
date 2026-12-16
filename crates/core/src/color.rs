//! Accents: a stop's color, taken from its cover photo and adjusted until
//! the text the stylesheet derives from it reads well in both themes.
//!
//! The stylesheet mixes `--accent-ink` as `color-mix(in oklab, accent N%,
//! --text)` and shows it on `--surface` (app.css); `THEMES` mirrors those
//! numbers, and a test in the server keeps them in step with the CSS.

/// An OKLCH color: (L, C, h).
pub type Lch = (f64, f64, f64);

/// (text, surface, accent share in the ink) per theme.
pub const THEMES: [(Lch, Lch, f64); 2] = [
    // Dark: --text, --surface, --accent-text.
    ((0.96, 0.006, 265.0), (0.205, 0.016, 265.0), 0.55),
    // Light.
    ((0.2, 0.02, 265.0), (0.96, 0.007, 265.0), 0.70),
];

/// WCAG AA for the small bold labels the ink is used for.
pub const MIN_CONTRAST: f64 = 4.5;

type Lab = [f64; 3];

fn lin(c: f64) -> f64 {
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

fn delin(c: f64) -> f64 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.003_130_8 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 }
}

/// sRGB (0..=255) to linear RGB.
fn linear(rgb: [u8; 3]) -> [f64; 3] {
    rgb.map(|c| lin(f64::from(c) / 255.0))
}

fn lin_to_oklab([r, g, b]: [f64; 3]) -> Lab {
    let l = (0.412_221_470_8 * r + 0.536_332_536_3 * g + 0.051_445_992_9 * b).cbrt();
    let m = (0.211_903_498_2 * r + 0.680_699_545_1 * g + 0.107_396_956_6 * b).cbrt();
    let s = (0.088_302_461_9 * r + 0.281_718_837_6 * g + 0.629_978_700_5 * b).cbrt();
    [
        0.210_454_255_3 * l + 0.793_617_785 * m - 0.004_072_046_8 * s,
        1.977_998_495_1 * l - 2.428_592_205 * m + 0.450_593_709_9 * s,
        0.025_904_037_1 * l + 0.782_771_766_2 * m - 0.808_675_766 * s,
    ]
}

fn oklab_to_lin([l, a, b]: Lab) -> [f64; 3] {
    let l_ = l + 0.396_337_777_4 * a + 0.215_803_757_3 * b;
    let m_ = l - 0.105_561_345_8 * a - 0.063_854_172_8 * b;
    let s_ = l - 0.089_484_177_5 * a - 1.291_485_548 * b;
    let (l3, m3, s3) = (l_.powi(3), m_.powi(3), s_.powi(3));
    [
        4.076_741_662_1 * l3 - 3.307_711_591_3 * m3 + 0.230_969_929_2 * s3,
        -1.268_438_004_6 * l3 + 2.609_757_401_1 * m3 - 0.341_319_396_5 * s3,
        -0.004_196_086_3 * l3 - 0.703_418_614_7 * m3 + 1.707_614_701 * s3,
    ]
}

fn lch_to_lab((l, c, h): Lch) -> Lab {
    let h = h.to_radians();
    [l, c * h.cos(), c * h.sin()]
}

fn lab_to_lch([l, a, b]: Lab) -> Lch {
    (l, (a * a + b * b).sqrt(), b.atan2(a).to_degrees().rem_euclid(360.0))
}

fn in_gamut(lin: [f64; 3]) -> bool {
    lin.iter().all(|c| (-1e-4..=1.0001).contains(c))
}

fn luminance(lin: [f64; 3]) -> f64 {
    let [r, g, b] = lin.map(|c| c.clamp(0.0, 1.0));
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

pub fn contrast(a: f64, b: f64) -> f64 {
    let (hi, lo) = if a > b { (a, b) } else { (b, a) };
    (hi + 0.05) / (lo + 0.05)
}

/// The ink's contrast on the surface in each theme, for an accent.
pub fn ink_contrasts(accent: Lab) -> [f64; 2] {
    THEMES.map(|(text, surface, share)| {
        let t = lch_to_lab(text);
        let ink = [0, 1, 2].map(|i| accent[i] * share + t[i] * (1.0 - share));
        contrast(luminance(oklab_to_lin(ink)), luminance(oklab_to_lin(lch_to_lab(surface))))
    })
}

pub fn hex(rgb: [u8; 3]) -> String {
    format!("#{:02x}{:02x}{:02x}", rgb[0], rgb[1], rgb[2])
}

pub fn parse_hex(s: &str) -> Option<[u8; 3]> {
    let s = s.strip_prefix('#')?;
    // ASCII first: the pairs below are cut by bytes.
    if s.len() != 6 || !s.is_ascii() {
        return None;
    }
    let p = |i: usize| u8::from_str_radix(&s[i..i + 2], 16).ok();
    Some([p(0)?, p(2)?, p(4)?])
}

fn to_rgb(lab: Lab) -> [u8; 3] {
    oklab_to_lin(lab).map(|c| (delin(c) * 255.0).round() as u8)
}

/// Bring a color into the accent range: chroma calm enough for large
/// washes, lightness as close to the original as AA allows in both themes.
pub fn fit(rgb: [u8; 3]) -> [u8; 3] {
    let (l0, c0, h) = lab_to_lch(lin_to_oklab(linear(rgb)));
    let c = c0.clamp(0.05, 0.16);
    let mut best: Option<(f64, Lab)> = None;
    for step in 0..=40 {
        let l = 0.35 + f64::from(step) * 0.01;
        let mut lab = lch_to_lab((l, c, h));
        // Pull chroma in until the color exists in sRGB.
        let mut cc = c;
        while !in_gamut(oklab_to_lin(lab)) && cc > 0.0 {
            cc -= 0.005;
            lab = lch_to_lab((l, cc.max(0.0), h));
        }
        if ink_contrasts(lab).iter().all(|k| *k >= MIN_CONTRAST) {
            let d = (l - l0).abs();
            if best.is_none_or(|(bd, _)| d < bd) {
                best = Some((d, lab));
            }
        }
    }
    match best {
        Some((_, lab)) => to_rgb(lab),
        // Nothing passes (cannot happen with today's themes): a calm indigo.
        None => [0x5a, 0x63, 0xb8],
    }
}

/// The accent of a picture, from its pixels: the most vivid of its common
/// colors (counted in coarse buckets, weighted by chroma), then fitted.
pub fn accent(pixels: impl Iterator<Item = [u8; 3]>) -> [u8; 3] {
    let mut buckets: std::collections::HashMap<u16, (u32, [u64; 3])> = std::collections::HashMap::new();
    for p in pixels {
        let key = (u16::from(p[0] >> 4) << 8) | (u16::from(p[1] >> 4) << 4) | u16::from(p[2] >> 4);
        let e = buckets.entry(key).or_insert((0, [0; 3]));
        e.0 += 1;
        for i in 0..3 {
            e.1[i] += u64::from(p[i]);
        }
    }
    let best = buckets
        .values()
        .map(|(n, sum)| {
            let mean = sum.map(|s| (s / u64::from(*n)) as u8);
            let (l, c, _) = lab_to_lch(lin_to_oklab(linear(mean)));
            // Vivid and common; neither near-black nor near-white.
            let usable = if (0.2..=0.92).contains(&l) { 1.0 } else { 0.1 };
            (f64::from(*n).sqrt() * (c + 0.01).powf(1.5) * usable, mean)
        })
        .max_by(|a, b| a.0.total_cmp(&b.0))
        .map(|b| b.1)
        .unwrap_or([0x5a, 0x63, 0xb8]);
    fit(best)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_colors_are_ascii() {
        assert_eq!(parse_hex("#c2462e"), Some([194, 70, 46]));
        assert_eq!(parse_hex("#a\u{2014}bc"), None);
        assert_eq!(parse_hex("#\u{e9}\u{e9}\u{e9}"), None);
    }

    fn ok(rgb: [u8; 3]) -> bool {
        ink_contrasts(lin_to_oklab(linear(rgb))).iter().all(|k| *k >= MIN_CONTRAST)
    }

    #[test]
    fn conversions_round_trip() {
        for rgb in [[0, 0, 0], [255, 255, 255], [194, 70, 46], [47, 127, 184], [12, 200, 90]] {
            assert_eq!(to_rgb(lin_to_oklab(linear(rgb))), rgb);
        }
        assert!((contrast(1.0, 0.0) - 21.0).abs() < 1e-9);
        assert_eq!(parse_hex("#c2462e"), Some([0xc2, 0x46, 0x2e]));
        assert_eq!(hex([0xc2, 0x46, 0x2e]), "#c2462e");
        assert_eq!(parse_hex("c2462e"), None);
    }

    #[test]
    fn fitted_accents_read_in_both_themes() {
        for rgb in
            [[255, 255, 0], [0, 0, 0], [255, 255, 255], [250, 120, 200], [20, 20, 120], [0, 255, 0], [128, 128, 128]]
        {
            let f = fit(rgb);
            assert!(ok(f), "{} -> {} fails AA", hex(rgb), hex(f));
        }
    }

    #[test]
    fn a_photos_accent_is_its_vivid_part() {
        // Mostly grey sky and a red torii gate: red wins.
        let mut px = vec![[150u8, 150, 155]; 900];
        px.extend(vec![[200u8, 50, 30]; 150]);
        let a = accent(px.into_iter());
        assert!(a[0] > a[1] && a[0] > a[2], "{}", hex(a));
        assert!(ok(a));
    }
}
