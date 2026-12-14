//! The design system's rules, checked on the files: semantic classes only
//! and all of them styled, nothing the CSP would block, the light theme
//! complete and identical in both places, htmx as vetted.

use std::collections::BTreeSet;
use std::path::Path;

fn read(rel: &str) -> String {
    std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(rel)).unwrap()
}

fn templates() -> Vec<(String, String)> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("templates");
    let mut v: Vec<(String, String)> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "html"))
        .map(|p| (p.file_name().unwrap().to_string_lossy().into_owned(), std::fs::read_to_string(&p).unwrap()))
        .collect();
    v.sort();
    v
}

/// `s` with every `{% ... %}` and `{{ ... }}` removed, so a class inside a
/// template condition (`row{% if off %} row-off{% endif %}`) still counts
/// and the condition's words do not.
fn strip_tags(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find(['{']) {
        let tail = &rest[i..];
        let close = if tail.starts_with("{%") {
            Some("%}")
        } else if tail.starts_with("{{") {
            Some("}}")
        } else {
            None
        };
        match close.and_then(|c| tail.find(c).map(|j| (j, c.len()))) {
            Some((j, n)) => {
                out.push_str(&rest[..i]);
                out.push(' ');
                rest = &tail[j + n..];
            }
            None => {
                out.push_str(&rest[..=i]);
                rest = &rest[i + 1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// Class names written in templates.
fn template_classes() -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for (_, t) in templates() {
        for part in t.split("class=\"").skip(1) {
            for c in strip_tags(attr_value(part)).split_whitespace() {
                out.insert(c.to_string());
            }
        }
    }
    out
}

/// The attribute value at the start of `part`, skipping quotes that sit
/// inside template tags.
fn attr_value(part: &str) -> &str {
    let mut depth = 0usize;
    let bytes = part.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'{' && i + 1 < bytes.len() && (bytes[i + 1] == b'%' || bytes[i + 1] == b'{') {
            depth += 1;
            i += 2;
            continue;
        }
        if depth > 0 && (bytes[i] == b'%' || bytes[i] == b'}') && i + 1 < bytes.len() && bytes[i + 1] == b'}' {
            depth -= 1;
            i += 2;
            continue;
        }
        if depth == 0 && bytes[i] == b'"' {
            return &part[..i];
        }
        i += 1;
    }
    part
}

#[test]
fn tag_stripping() {
    assert_eq!(
        strip_tags("row{% if p.off %} row-off{% endif %}").split_whitespace().collect::<Vec<_>>(),
        ["row", "row-off"]
    );
    assert_eq!(attr_value(r#"row{% if a == "x" %} on{% endif %}" id="z""#), r#"row{% if a == "x" %} on{% endif %}"#);
}

#[test]
fn every_class_in_the_templates_is_styled() {
    let css = read("static/app.css");
    let missing: Vec<String> = template_classes().into_iter().filter(|c| !css.contains(&format!(".{c}"))).collect();
    assert!(missing.is_empty(), "classes used but not styled (or a typo): {missing:?}");
}

#[test]
fn no_utility_classes() {
    let suspicious = |c: &str| {
        let utility_prefixes =
            ["mt-", "mb-", "ml-", "mr-", "p-", "px-", "py-", "m-", "text-", "bg-", "flex-", "w-", "h-", "col-"];
        utility_prefixes.iter().any(|p| c.starts_with(p)) || ["flex", "grid", "hidden", "block"].contains(&c)
    };
    let found: Vec<String> = template_classes().into_iter().filter(|c| suspicious(c)).collect();
    assert!(found.is_empty(), "utility classes: {found:?}");
}

#[test]
fn nothing_the_csp_would_block() {
    for (name, t) in templates() {
        assert!(!t.contains(" style=\""), "{name}: inline style attribute");
        assert!(!t.contains("<style"), "{name}: style element");
        for part in t.split("<script").skip(1) {
            let tag = part.split('>').next().unwrap_or("");
            assert!(tag.contains("src=\""), "{name}: inline script");
        }
        assert!(!t.contains("javascript:"), "{name}: javascript URL");
        for attr in ["onclick=", "onload=", "onsubmit=", "onchange=", "oninput=", "onerror="] {
            assert!(!t.contains(attr), "{name}: inline handler {attr}");
        }
        assert!(!t.contains("hx-on"), "{name}: hx-on needs eval");
        assert!(!t.contains("http://") && !t.contains("https://"), "{name}: external URL");
    }
}

/// The custom properties a block sets.
fn props(block: &str) -> BTreeSet<String> {
    block
        .lines()
        .filter_map(|l| l.trim().strip_prefix("--"))
        .filter_map(|l| l.split(':').next())
        .map(|p| p.to_string())
        .collect()
}

/// The body of the first `{ ... }` after `marker`.
fn block_after(css: &str, marker: &str) -> String {
    let start = css.find(marker).unwrap_or_else(|| panic!("{marker} missing")) + marker.len();
    let open = css[start..].find('{').unwrap() + start + 1;
    let mut depth = 1;
    for (i, c) in css[open..].char_indices() {
        match c {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return css[open..open + i].to_string();
                }
            }
            _ => {}
        }
    }
    panic!("unclosed block after {marker}");
}

#[test]
fn the_light_theme_is_complete_and_identical_in_both_places() {
    let css = read("static/app.css");
    let chosen = block_after(&css, ":root[data-theme=\"light\"]");
    let system = block_after(&css, ":root:not([data-theme])");
    let norm = |s: &str| s.lines().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join("\n");
    assert_eq!(norm(&chosen), norm(&system), "the two light blocks drifted apart");

    let dark = props(&block_after(&css, "  :root "));
    let light = props(&chosen);
    let roles = [
        "brand",
        "on-brand",
        "sunrise",
        "canvas",
        "surface",
        "surface-raised",
        "surface-sunken",
        "text",
        "text-muted",
        "text-faint",
        "line",
        "line-strong",
        "focus",
        "positive",
        "warning",
        "danger",
        "scrim",
        "ground",
        "shadow-raised",
        "shadow-overlay",
        "accent-hero",
        "accent-card",
        "accent-text",
    ];
    for r in roles {
        assert!(dark.contains(r), "dark lacks --{r}");
        assert!(light.contains(r), "light lacks --{r}");
    }
    // Light redefines roles only: nothing new appears there.
    let extra: Vec<&String> = light.iter().filter(|p| !roles.contains(&p.as_str())).collect();
    assert!(extra.is_empty(), "light sets non-role properties: {extra:?}");
}

#[test]
fn every_design_reference_role_has_a_swatch_rule() {
    let css = read("static/app.css");
    let src = read("src/web/design.rs");
    let roles = src.split("pub const ROLES").nth(1).unwrap().split("];").next().unwrap();
    for name in roles.lines().filter_map(|l| l.trim().strip_prefix("(\"")).map(|l| l.split('"').next().unwrap()) {
        assert!(css.contains(&format!(".swatch[data-role=\"{name}\"]")), "no swatch rule for {name}");
        assert!(css.contains(&format!("--{name}:")), "--{name} is not a token");
    }
}

#[test]
fn htmx_is_the_vetted_build() {
    use sha2::{Digest, Sha256};
    let bytes = std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("static/htmx.min.js")).unwrap();
    let hex = hex::encode(Sha256::digest(&bytes));
    assert_eq!(hex, "d6fdc75f204e6bdefa99b69bf1e6d4ac69b8a364f77929f45c13476b4000f717", "htmx 2.0.11 as vetted");
}

/// Photo accents are fitted for contrast against the themes' text and
/// surface (core `color::THEMES`); those numbers must be the stylesheet's.
#[test]
fn accent_contrast_uses_the_stylesheets_numbers() {
    let css = read("static/app.css");
    let (dark, light) = css.split_at(css.find("prefers-color-scheme: light").expect("light theme"));
    let value = |part: &str, name: &str| -> String {
        let i = part.find(&format!("{name}:")).unwrap_or_else(|| panic!("{name} missing"));
        part[i + name.len() + 1..].split(';').next().unwrap().trim().to_string()
    };
    let lch = |(l, c, h): (f64, f64, f64)| format!("oklch({l} {c} {h})");
    for (part, (text, surface, share)) in [dark, light].into_iter().zip(tabidachi_core::color::THEMES) {
        assert_eq!(value(part, "--text"), lch(text));
        assert_eq!(value(part, "--surface"), lch(surface));
        assert_eq!(value(part, "--accent-text"), format!("{}%", (share * 100.0).round()));
    }
    assert!(css.contains("--accent-ink: color-mix(in oklab, var(--accent-source) var(--accent-text), var(--text));"));
}
