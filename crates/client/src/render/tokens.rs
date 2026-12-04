//! Design-system color tokens (docs/DESIGN.md §8), authored in OKLCH and converted to sRGB at
//! compile time. `frontend/src/styles/style.css` defines the same ramps as CSS custom properties; the
//! `css_matches` test keeps the two, and the style panel's swatch values, in step.
//!
//! Nine hue ramps share thirteen steps. A step fixes OKLab lightness and a chroma curve, so a
//! step looks equally light in every hue; the chroma listed here is already lowered where
//! the hue's peak doesn't fit sRGB. Dark mode mirrors the step (s → 1000 − s).

use xtt_doc::Color;
use xtt_doc::oklab::Oklch;

pub const STEPS: [u16; 13] = [25, 50, 100, 200, 300, 400, 500, 600, 700, 800, 900, 950, 975];

/// One hue's ramp: (OKLab L, chroma) per step in [`STEPS`] order.
pub struct Ramp {
    pub name: &'static str,
    pub hue: f64,
    pub lc: [(f64, f64); 13],
}

impl Ramp {
    pub const fn oklch(&self, step: u16) -> Oklch {
        let mut i = 0;
        while i < STEPS.len() {
            if STEPS[i] == step {
                return Oklch::new(self.lc[i].0, self.lc[i].1, self.hue);
            }
            i += 1;
        }
        panic!("not a ramp step");
    }

    /// The step as opaque sRGB. In a `const` this is evaluated by the compiler.
    pub const fn get(&self, step: u16) -> Color {
        self.oklch(step).to_color(255)
    }
}

const fn ramp(name: &'static str, hue: f64, c: [f64; 13]) -> Ramp {
    const L: [f64; 13] = [0.995, 0.978, 0.952, 0.905, 0.850, 0.770, 0.680, 0.590, 0.510, 0.420, 0.330, 0.255, 0.205];
    let mut lc = [(0.0, 0.0); 13];
    let mut i = 0;
    while i < 13 {
        lc[i] = (L[i], c[i]);
        i += 1;
    }
    Ramp { name, hue, lc }
}

#[rustfmt::skip]
pub const NEUTRAL: Ramp = ramp("neutral", 262.0, [0.001, 0.002, 0.004, 0.007, 0.011, 0.014, 0.016, 0.016, 0.015, 0.013, 0.010, 0.007, 0.005]);
#[rustfmt::skip]
pub const ACCENT: Ramp = ramp("accent", 284.0, [0.002, 0.011, 0.024, 0.048, 0.077, 0.122, 0.175, 0.200, 0.184, 0.160, 0.124, 0.090, 0.064]);
#[rustfmt::skip]
pub const BLUE: Ramp = ramp("blue", 252.0, [0.002, 0.011, 0.024, 0.047, 0.076, 0.121, 0.165, 0.165, 0.152, 0.126, 0.099, 0.074, 0.053]);
#[rustfmt::skip]
pub const RED: Ramp = ramp("red", 25.0, [0.002, 0.011, 0.024, 0.049, 0.082, 0.136, 0.205, 0.205, 0.189, 0.164, 0.127, 0.092, 0.066]);
#[rustfmt::skip]
pub const ORANGE: Ramp = ramp("orange", 52.0, [0.003, 0.012, 0.027, 0.056, 0.093, 0.152, 0.175, 0.152, 0.131, 0.108, 0.085, 0.066, 0.054]);
#[rustfmt::skip]
pub const YELLOW: Ramp = ramp("yellow", 88.0, [0.006, 0.017, 0.036, 0.074, 0.115, 0.149, 0.139, 0.121, 0.104, 0.086, 0.068, 0.053, 0.043]);
#[rustfmt::skip]
pub const GREEN: Ramp = ramp("green", 148.0, [0.008, 0.017, 0.036, 0.074, 0.115, 0.149, 0.165, 0.165, 0.148, 0.122, 0.096, 0.074, 0.053]);
/// Shape violet, 8° from `ACCENT` so a violet shape never reads as selected.
#[rustfmt::skip]
pub const VIOLET: Ramp = ramp("violet", 292.0, [0.003, 0.011, 0.025, 0.050, 0.081, 0.128, 0.185, 0.190, 0.175, 0.152, 0.118, 0.086, 0.061]);
#[rustfmt::skip]
pub const PINK: Ramp = ramp("pink", 355.0, [0.003, 0.012, 0.027, 0.055, 0.092, 0.154, 0.180, 0.180, 0.166, 0.144, 0.112, 0.081, 0.058]);

pub const RAMPS: [&Ramp; 9] = [&NEUTRAL, &ACCENT, &BLUE, &RED, &ORANGE, &YELLOW, &GREEN, &VIOLET, &PINK];

// ---- Canvas palettes (DESIGN.md §9.3–9.4). Documents store these sRGB values. ----

/// Stroke swatches after ink: step 600. Ink itself is stored as `Color::BLACK` and drawn
/// with the theme's ink (`style::Theme::color`).
pub const STROKE_PALETTE: [(&str, Color); 7] = [
    ("Gray", NEUTRAL.get(600)),
    ("Red", RED.get(600)),
    ("Orange", ORANGE.get(600)),
    ("Green", GREEN.get(600)),
    ("Blue", BLUE.get(600)),
    ("Violet", VIOLET.get(600)),
    ("Pink", PINK.get(600)),
];

/// Fill swatches after "none": step 200.
pub const FILL_PALETTE: [(&str, Color); 7] = [
    ("Gray", NEUTRAL.get(200)),
    ("Red", RED.get(200)),
    ("Orange", ORANGE.get(200)),
    ("Yellow", YELLOW.get(200)),
    ("Green", GREEN.get(200)),
    ("Blue", BLUE.get(200)),
    ("Violet", VIOLET.get(200)),
];

/// Sticky notes: step 300 in both themes. The first is the default.
pub const STICKY_PALETTE: [(&str, Color); 6] = [
    ("Yellow", YELLOW.get(300)),
    ("Pink", PINK.get(300)),
    ("Blue", BLUE.get(300)),
    ("Green", GREEN.get(300)),
    ("Orange", ORANGE.get(300)),
    ("Violet", VIOLET.get(300)),
];

/// Sticky colors before the OKLCH palette. Boards made earlier still hold them, and the
/// sticky tool keeps treating them as sticky colors.
pub const LEGACY_STICKY: [Color; 6] = [
    Color([255, 224, 102, 255]),
    Color([250, 162, 193, 255]),
    Color([116, 192, 252, 255]),
    Color([140, 233, 154, 255]),
    Color([255, 192, 120, 255]),
    Color([177, 151, 252, 255]),
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::format::{color_to_hex, parse_hex_color};
    use xtt_doc::oklab::contrast;

    const CSS: &str = include_str!("../../../../frontend/src/styles/style.css");
    const HTML: &str = include_str!("../../../../frontend/src/pages/index.astro");

    /// `--name: oklch(L% C H)` declarations in style.css.
    fn css_oklch(name: &str) -> Option<(f64, f64, f64)> {
        let decl = format!("--{name}: oklch(");
        let rest = &CSS[CSS.find(&decl)? + decl.len()..];
        let inner = &rest[..rest.find(')')?];
        let mut it = inner.split_whitespace();
        let l = it.next()?.strip_suffix('%')?.parse::<f64>().ok()? / 100.0;
        Some((l, it.next()?.parse().ok()?, it.next()?.parse().ok()?))
    }

    /// Chroma is written to three decimals, which can push a step a hair past the sRGB edge;
    /// the conversion clamps, which must stay well under one 8-bit step.
    #[test]
    fn ramps_in_gamut() {
        for r in RAMPS {
            for s in STEPS {
                let lin = r.oklch(s).to_oklab().to_linear_srgb();
                let over = lin.iter().map(|v| (-v).max(v - 1.0)).fold(0.0, f64::max);
                assert!(over < 0.005, "{}-{s} is {over} outside sRGB", r.name);
            }
        }
    }

    #[test]
    fn css_matches() {
        for r in RAMPS {
            for s in STEPS {
                let name = format!("{}-{s}", r.name);
                let (l, c, h) =
                    css_oklch(&name).unwrap_or_else(|| panic!("--{name} missing from frontend/src/styles/style.css"));
                let want = r.oklch(s);
                assert!(
                    (l - want.l).abs() < 1e-9 && (c - want.c).abs() < 1e-9 && (h - want.h).abs() < 1e-9,
                    "--{name}: css {l} {c} {h} vs {want:?}"
                );
            }
        }
    }

    /// Each swatch's `data-value` (what gets stored) is the sRGB of the ramp var its `--c` names,
    /// and its `--cd` (shown on the dark theme) is what the renderer draws there.
    #[test]
    fn swatches_match_tokens() {
        use crate::render::style::{DEFAULT_FILL, Theme};
        let ramp_var = |var: &str| {
            let (name, step) = var.rsplit_once('-').unwrap();
            RAMPS.iter().find(|r| r.name == name).unwrap().get(step.parse().unwrap())
        };
        let mut seen = 0;
        let mut dark = 0;
        for tag in HTML.split("<button").skip(1).map(|t| &t[..t.find('>').unwrap()]) {
            if !tag.contains("class=\"swatch") {
                continue;
            }
            let attr = |a: &str| {
                let k = format!(" {a}=\"");
                tag.find(&k).map(|i| &tag[i + k.len()..][..tag[i + k.len()..].find('"').unwrap()])
            };
            let value = parse_hex_color(attr("data-value").unwrap()).unwrap();
            let Some(style) = attr("style") else {
                assert_eq!(value, Color::TRANSPARENT, "only \"none\" has no --c: {tag}");
                continue;
            };
            let (c, cd) = style.split_once(';').map_or((style, None), |(c, d)| (c, Some(d)));
            let var = c.strip_prefix("--c:var(--").and_then(|s| s.strip_suffix(')')).expect(tag);
            seen += 1;
            match var {
                "ink" => assert_eq!(value, Color::BLACK, "{tag}"),
                "fill-default" => assert_eq!(value, DEFAULT_FILL, "{tag}"),
                _ => assert_eq!(color_to_hex(value), color_to_hex(ramp_var(var)), "{tag}"),
            }
            if let Some(cd) = cd {
                let var = cd.strip_prefix("--cd:var(--").and_then(|s| s.strip_suffix(')')).expect(tag);
                assert_eq!(color_to_hex(Theme::Dark.color(value)), color_to_hex(ramp_var(var)), "{tag}");
                dark += 1;
            } else if tag.contains("data-sticky=\"false\"") || tag.contains("data-style=\"stroke\"") {
                // Only the theme-aware ink and the translucent default fill need no --cd.
                assert!(matches!(var, "ink" | "fill-default"), "missing --cd: {tag}");
            }
        }
        // Ink + 7 strokes; none, default and the fills but gray (it stays in the palette for
        // boards that use it); the stickies.
        assert_eq!(seen, 1 + STROKE_PALETTE.len() + 1 + (FILL_PALETTE.len() - 1) + STICKY_PALETTE.len());
        assert_eq!(dark, STROKE_PALETTE.len() + FILL_PALETTE.len() - 1);
    }

    /// The design system's ramp hexes for a few steps, to catch a conversion drift. Its
    /// generator converts unrounded chroma, so a channel may be off by one.
    #[test]
    fn matches_design_system_hex() {
        for (c, hex) in [
            (NEUTRAL.get(25), "#fdfdfeff"),
            (NEUTRAL.get(975), "#16171aff"),
            (ACCENT.get(600), "#7463edff"),
            (BLUE.get(500), "#3e9bfaff"),
            (YELLOW.get(300), "#edca71ff"),
            (GREEN.get(700), "#007c2fff"),
            (PINK.get(400), "#ff87b9ff"),
            (VIOLET.get(800), "#523597ff"),
            (ORANGE.get(975), "#290e00ff"),
        ] {
            let want = parse_hex_color(hex).unwrap();
            let off = (0..3).map(|i| c.0[i].abs_diff(want.0[i])).max().unwrap();
            assert!(off <= 1, "{} vs {hex}", color_to_hex(c));
        }
    }

    #[test]
    fn canvas_palettes_pass_aa() {
        let (bg_l, bg_d) = (NEUTRAL.get(25), NEUTRAL.get(975));
        let ink = NEUTRAL.get(950);
        for (name, c) in STROKE_PALETTE {
            assert!(contrast(c, bg_l) >= 3.0, "stroke {name} on canvas");
        }
        for (name, c) in FILL_PALETTE.iter().chain(&STICKY_PALETTE) {
            assert!(contrast(ink, *c) >= 4.5, "ink on {name}");
        }
        assert!(contrast(NEUTRAL.get(50), bg_d) >= 4.5);
    }
}
