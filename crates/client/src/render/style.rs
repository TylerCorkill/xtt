//! Visual constants shared by the CPU frame builder and (mirrored) in the WGSL shaders.
//! Screen-space sizes are in CSS px and get divided by zoom when converted to world units.

use xtt_doc::Color;

/// Canvas theme (DESIGN.md §8 tokens). Selected via `Overlay::theme`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Theme {
    #[default]
    Light,
    Dark,
}

/// Default ink (`#1e1e1e`); rendered as `DARK_INK` on the dark theme (strokes + text).
pub const DEFAULT_INK: Color = Color([30, 30, 30, 255]);
/// Design system neutral-50 (`oklch(97.8% 0.002 262)`).
pub const DARK_INK: Color = Color([0xf7, 0xf8, 0xf9, 255]);

/// Default fill of new rectangles, ellipses and diamonds: design system `--fill-default`,
/// neutral-500 at 15 % (`oklch(68% 0.016 262 / .15)`). Translucent, so it reads on both
/// canvases and is drawn as stored on either theme.
pub const DEFAULT_FILL: Color = Color([0x93, 0x99, 0xa2, 38]);

const fn hex(v: u32) -> [u8; 3] {
    [(v >> 16) as u8, (v >> 8) as u8, v as u8]
}

/// Shape palette, `(light, dark)` RGB (design system "Canvas colors", #40/#42). The document
/// stores the light value; on the dark theme the renderer draws the dark one, which is the same
/// OKLCH hue at the mirrored lightness step (strokes: step 600 → 400, fills: 200 → 800). Older
/// swatch values (before the OKLCH palette) map to the dark variant of their hue, so existing
/// boards adapt too and look unchanged on the light theme. Sticky colors are not listed: a note
/// looks the same on both themes.
pub const PALETTE: &[([u8; 3], [u8; 3])] = &[
    // Strokes. Ink: neutral-950 / 50 (`DEFAULT_INK` is the stored default).
    (hex(0x1e1e1e), hex(0xf7f8f9)),
    (hex(0x212326), hex(0xf7f8f9)),
    (hex(0x787d87), hex(0xafb4be)), // gray
    (hex(0xdd3438), hex(0xff9088)), // red
    (hex(0xc15d00), hex(0xff954f)), // orange
    (hex(0x13963e), hex(0x6bce7c)), // green
    (hex(0x1a7fdb), hex(0x79b9ff)), // blue
    (hex(0x8360e2), hex(0xb6a5ff)), // violet
    (hex(0xca4383), hex(0xff87b9)), // pink
    // Fills.
    (hex(0xdde0e5), hex(0x494d54)), // gray
    (hex(0xffd4cf), hex(0x920b18)), // red
    (hex(0xffd6be), hex(0x793800)), // orange
    (hex(0xf4dea7), hex(0x614900)), // yellow
    (hex(0xbfeec4), hex(0x005e22)), // green
    (hex(0xcae2ff), hex(0x004d8f)), // blue
    (hex(0xe0daff), hex(0x523597)), // violet
    // Legacy strokes.
    (hex(0x868e96), hex(0xafb4be)),
    (hex(0xe03131), hex(0xff9088)),
    (hex(0xf08c00), hex(0xff954f)),
    (hex(0x2f9e44), hex(0x6bce7c)),
    (hex(0x1971c2), hex(0x79b9ff)),
    (hex(0x6741d9), hex(0xb6a5ff)),
    (hex(0xc2255c), hex(0xff87b9)),
    // Legacy fills.
    (hex(0xe9ecef), hex(0x494d54)),
    (hex(0xffc9c9), hex(0x920b18)),
    (hex(0xffd8a8), hex(0x793800)),
    (hex(0xffec99), hex(0x614900)),
    (hex(0xb2f2bb), hex(0x005e22)),
    (hex(0xa5d8ff), hex(0x004d8f)),
    (hex(0xd0bfff), hex(0x523597)),
];

/// Dark variant of a palette color (alpha kept), or `None` for a color outside the palette.
pub fn dark_variant(c: Color) -> Option<Color> {
    let [r, g, b, a] = c.0;
    PALETTE.iter().find(|(l, _)| *l == [r, g, b]).map(|(_, d)| Color([d[0], d[1], d[2], a]))
}
pub const CANVAS_BG_LIGHT: Color = Color([255, 255, 255, 255]);
pub const CANVAS_BG_DARK: Color = Color([18, 20, 23, 255]);

/// Theme-dependent renderer colors.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    pub accent: Color,
    pub grid_dot: Color,
    pub handle_fill: Color,
}

impl Theme {
    pub fn palette(self) -> Palette {
        match self {
            Theme::Light => Palette { accent: Color([91, 76, 204, 255]), grid_dot: Color([206, 212, 218, 255]), handle_fill: Color([255, 255, 255, 255]) },
            Theme::Dark => Palette { accent: Color([167, 155, 255, 255]), grid_dot: Color([52, 58, 64, 255]), handle_fill: Color([18, 20, 23, 255]) },
        }
    }
    /// Map a stored stroke or fill color for display: on the dark theme, palette colors become
    /// their dark variant (`PALETTE`); colors outside the palette render as stored.
    pub fn color(self, c: Color) -> Color {
        match self {
            Theme::Light => c,
            Theme::Dark => dark_variant(c).unwrap_or(c),
        }
    }
    pub fn background(self) -> Color {
        match self {
            Theme::Light => CANVAS_BG_LIGHT,
            Theme::Dark => CANVAS_BG_DARK,
        }
    }
}

pub fn with_alpha(c: Color, a: u8) -> Color {
    Color([c.0[0], c.0[1], c.0[2], a])
}

/// Text color on a peer color (DESIGN.md §9.1): `#1e1e1e` when relative luminance > 0.207, else white.
pub fn ink_for(c: Color) -> Color {
    let lin = |v: u8| {
        let v = v as f32 / 255.0;
        if v <= 0.03928 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    };
    let l = 0.2126 * lin(c.0[0]) + 0.7152 * lin(c.0[1]) + 0.0722 * lin(c.0[2]);
    if l > 0.207 { DEFAULT_INK } else { Color([255, 255, 255, 255]) }
}

/// Sticky notes with a transparent fill get this color (= `tools::STICKY_FILL`, spec yellow).
pub const STICKY_DEFAULT: Color = Color([255, 224, 102, 255]);
pub const STICKY_TEXT: Color = DEFAULT_INK;
/// Opacity multiplier for elements about to be erased (`Overlay::erasing`).
pub const ERASING_OPACITY: f32 = 0.3;

// DESIGN.md §4 / §6 sizes (CSS px).
pub const SELECTION_STROKE_PX: f32 = 1.0;
pub const HOVER_STROKE_PX: f32 = 1.5;
pub const HOVER_ALPHA: u8 = 128;
pub const REMOTE_SEL_STROKE_PX: f32 = 2.0;
pub const REMOTE_SEL_OFFSET_PX: f32 = 3.0;
pub const MARQUEE_ALPHA: u8 = 20; // 8 %
pub const HANDLE_PX: f32 = 8.0;
pub const ROTATE_HANDLE_PX: f32 = 10.0;
pub const ROTATE_HANDLE_OFFSET_PX: f32 = 16.0;
pub const CURSOR_LABEL_FONT_PX: f32 = 12.0;
pub const CURSOR_LABEL_H_PX: f32 = 19.0;
pub const CURSOR_LABEL_PAD_PX: f32 = 6.0;
/// Pill offset from the cursor tip. Spec says 6/12 px, but at that offset the pill covers the
/// 16 px arrow glyph, so it sits just past the glyph's tail instead (flagged to designer).
pub const CURSOR_LABEL_DX_PX: f32 = 8.0;
pub const CURSOR_LABEL_DY_PX: f32 = 18.0;

/// Base world spacing of the dot grid (doubled while dots would be < GRID_MIN_PX apart on screen).
pub const GRID_SPACING: f32 = 20.0;
pub const GRID_MIN_PX: f32 = 14.0;
pub const GRID_DOT_RADIUS_PX: f32 = 1.1;

/// Rectangle corner radius in world units (capped at a quarter of the short side).
pub const RECT_CORNER_RADIUS: f32 = 4.0;
pub const STICKY_CORNER_RADIUS: f32 = 6.0;
/// Must match the DOM text editor padding (16 × zoom px, DESIGN.md §9.4).
pub const STICKY_PADDING: f32 = 16.0;

/// Line height = font_size × this.
pub const LINE_HEIGHT: f32 = 1.25;

/// Dash pattern (world units, as a function of stroke width). Mirrored in shape.wgsl.
pub fn dash_pattern(stroke_width: f32) -> (f32, f32) {
    (3.5 * stroke_width + 4.0, 2.5 * stroke_width + 4.0)
}
/// Dotted: spacing between dot centers. Mirrored in shape.wgsl.
pub fn dot_spacing(stroke_width: f32) -> f32 {
    2.5 * stroke_width + 3.0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(hex: &str) -> [u8; 3] {
        let v = u32::from_str_radix(hex.trim_start_matches('#'), 16).unwrap();
        [(v >> 16) as u8, (v >> 8) as u8, v as u8]
    }

    /// Every stroke/fill swatch in the style panel shows (`--cd`) the dark variant the renderer
    /// draws, and its stored value (`--c`) is in the palette.
    #[test]
    fn index_html_swatches_match_palette() {
        let html = include_str!("../../../../web/index.html");
        let mut n = 0;
        for tag in html.split("<button").filter(|t| t.contains("class=\"swatch\"") && t.contains("--cd:")) {
            let attr = |k: &str| {
                let i = tag.find(k).unwrap() + k.len();
                tag[i..].split([';', '"']).next().unwrap().to_string()
            };
            let light = parse(&attr("--c:"));
            let dark = parse(&attr("--cd:"));
            let value = attr("data-value=\"");
            assert_eq!(parse(&value[..7]), light, "data-value and --c agree");
            let got = Theme::Dark.color(Color([light[0], light[1], light[2], 255]));
            assert_eq!([got.0[0], got.0[1], got.0[2]], dark, "swatch {value}");
            n += 1;
        }
        assert_eq!(n, 8 + 6, "8 stroke and 6 fill swatches carry a dark variant");
        assert!(html.contains(r##"data-value="#9399a226""##), "default fill swatch");
        assert_eq!(DEFAULT_FILL.0, [0x93, 0x99, 0xa2, 0x26]);
    }

    #[test]
    fn palette_is_unambiguous_and_light_only_on_light() {
        for (i, (l, _)) in PALETTE.iter().enumerate() {
            assert!(PALETTE[i + 1..].iter().all(|(o, _)| o != l), "duplicate light {l:?}");
            let c = Color([l[0], l[1], l[2], 128]);
            assert_eq!(Theme::Light.color(c), c);
            assert_eq!(Theme::Dark.color(c).0[3], 128, "alpha kept");
        }
        assert_eq!(Theme::Dark.color(DEFAULT_INK), DARK_INK);
        assert_eq!(Theme::Dark.color(DEFAULT_FILL), DEFAULT_FILL);
        assert_eq!(Theme::Dark.color(Color::TRANSPARENT), Color::TRANSPARENT);
        assert_eq!(Theme::Dark.color(STICKY_DEFAULT), STICKY_DEFAULT, "stickies look the same");
    }
}
