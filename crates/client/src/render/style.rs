//! Visual constants shared by the CPU frame builder and (mirrored) in the WGSL shaders.
//! Screen-space sizes are in CSS px and get divided by zoom when converted to world units.

use super::tokens::{ACCENT, BLUE, GREEN, NEUTRAL, ORANGE, PINK, RED, Ramp, STICKY_PALETTE, VIOLET, YELLOW};
use xtt_doc::Color;

/// Canvas theme (DESIGN.md §8 tokens). Selected via `Overlay::theme`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Theme {
    #[default]
    Light,
    Dark,
}

/// The stored "default ink" (`Color::BLACK`, `#1e1e1e`). Documents keep it as written, and the
/// renderer draws it with the theme's ink (`Theme::color`).
pub const DEFAULT_INK: Color = Color::BLACK;
/// Ink as drawn (`--text`): neutral-950 on light, neutral-50 on dark.
pub const LIGHT_INK: Color = NEUTRAL.get(950);
pub const DARK_INK: Color = NEUTRAL.get(50);
/// Text on a dark peer color (neutral-25).
pub const PALE_INK: Color = NEUTRAL.get(25);
/// `--canvas-bg`.
pub const CANVAS_BG_LIGHT: Color = NEUTRAL.get(25);
pub const CANVAS_BG_DARK: Color = NEUTRAL.get(975);

/// Default fill of new rectangles, ellipses and diamonds: `--fill-default`, neutral-500 at
/// 15 %. Translucent, so it reads on both canvases and is drawn as stored on either theme.
pub const DEFAULT_FILL: Color = NEUTRAL.oklch(500).to_color(38);

/// A palette color and its dark variant: the same hue at the mirrored step (s -> 1000 - s).
const fn mirror(r: &Ramp, step: u16) -> (Color, Color) {
    (r.get(step), r.get(1000 - step))
}

/// `(light, dark)` pairs for the shape palettes (DESIGN.md §9.2–9.3). The document stores the
/// light value; on the dark theme the renderer draws the dark one. Strokes are step 600 → 400,
/// fills 200 → 800. The swatch values from before the OKLCH palette map to the dark variant of
/// their hue, so older boards adapt too. Sticky colors aren't listed: a note looks the same on
/// both themes. The default ink is handled by `Theme::color` itself.
#[rustfmt::skip]
pub const DARK_PAIRS: [(Color, Color); 28] = [
    mirror(&NEUTRAL, 600), mirror(&RED, 600), mirror(&ORANGE, 600), mirror(&GREEN, 600),
    mirror(&BLUE, 600), mirror(&VIOLET, 600), mirror(&PINK, 600),
    mirror(&NEUTRAL, 200), mirror(&RED, 200), mirror(&ORANGE, 200), mirror(&YELLOW, 200),
    mirror(&GREEN, 200), mirror(&BLUE, 200), mirror(&VIOLET, 200),
    // Legacy strokes: gray, red, orange, green, blue, violet, pink.
    (Color([134, 142, 150, 255]), NEUTRAL.get(400)),
    (Color([224, 49, 49, 255]), RED.get(400)),
    (Color([240, 140, 0, 255]), ORANGE.get(400)),
    (Color([47, 158, 68, 255]), GREEN.get(400)),
    (Color([25, 113, 194, 255]), BLUE.get(400)),
    (Color([103, 65, 217, 255]), VIOLET.get(400)),
    (Color([194, 37, 92, 255]), PINK.get(400)),
    // Legacy fills: gray, red, orange, yellow, green, blue, violet.
    (Color([233, 236, 239, 255]), NEUTRAL.get(800)),
    (Color([255, 201, 201, 255]), RED.get(800)),
    (Color([255, 216, 168, 255]), ORANGE.get(800)),
    (Color([255, 236, 153, 255]), YELLOW.get(800)),
    (Color([178, 242, 187, 255]), GREEN.get(800)),
    (Color([165, 216, 255, 255]), BLUE.get(800)),
    (Color([208, 191, 255, 255]), VIOLET.get(800)),
];

/// Dark variant of a palette color (alpha kept), or `None` for a color outside the palette.
pub fn dark_variant(c: Color) -> Option<Color> {
    let rgb = |c: &Color| [c.0[0], c.0[1], c.0[2]];
    DARK_PAIRS.iter().find(|(l, _)| rgb(l) == rgb(&c)).map(|(_, d)| with_alpha(*d, c.0[3]))
}

/// Theme-dependent renderer colors.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    /// `--selection`: selection box, handles, hover outline and marquee.
    pub accent: Color,
    /// `--canvas-grid`.
    pub grid_dot: Color,
    /// Handle centers: `--surface` on light, `--canvas-bg` on dark.
    pub handle_fill: Color,
    /// `--text-muted`: an array's indexes.
    pub muted: Color,
}

const LIGHT: Palette =
    Palette { accent: ACCENT.get(600), grid_dot: NEUTRAL.get(100), handle_fill: NEUTRAL.get(25), muted: NEUTRAL.get(700) };
const DARK: Palette =
    Palette { accent: ACCENT.get(400), grid_dot: NEUTRAL.get(900), handle_fill: NEUTRAL.get(975), muted: NEUTRAL.get(400) };

impl Theme {
    pub fn palette(self) -> Palette {
        match self {
            Theme::Light => LIGHT,
            Theme::Dark => DARK,
        }
    }
    /// Map a stored stroke or fill color for display: the default ink becomes the theme's ink;
    /// on the dark theme, palette colors become their dark variant (`DARK_PAIRS`). Colors outside
    /// the palette render as stored.
    pub fn color(self, c: Color) -> Color {
        match (self, c == DEFAULT_INK) {
            (Theme::Light, true) => LIGHT_INK,
            (Theme::Dark, true) => DARK_INK,
            (Theme::Light, false) => c,
            (Theme::Dark, false) => dark_variant(c).unwrap_or(c),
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

/// Text color on a peer color (DESIGN.md §9.1): whichever of `LIGHT_INK` and `PALE_INK` is
/// farther from it in OKLab lightness.
pub const fn ink_for(c: Color) -> Color {
    let l = c.lightness();
    if l - LIGHT_INK.lightness() > PALE_INK.lightness() - l { LIGHT_INK } else { PALE_INK }
}

/// Sticky notes with a transparent fill get this color (= `tools::STICKY_FILL`, yellow-300).
pub const STICKY_DEFAULT: Color = STICKY_PALETTE[0].1;
/// Sticky text is the light-theme ink in both themes: sticky colors don't change with the theme.
pub const STICKY_TEXT: Color = LIGHT_INK;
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
/// Diameter of an arrow's segment handle.
pub const SEGMENT_HANDLE_PX: f32 = 10.0;
/// Shortest segment with a handle.
pub const SEGMENT_HANDLE_MIN_PX: f32 = 20.0;
pub const ROTATE_HANDLE_PX: f32 = 10.0;
/// Diameter of the handle on each end of a selected arrow.
pub const END_HANDLE_PX: f32 = 10.0;
/// An attachment point, and the outline of the shape an end would attach to.
/// The ring round the end the keyboard is on.
pub const END_RING_RADIUS_PX: f32 = 8.0;
pub const ATTACH_DOT_RADIUS_PX: f32 = 4.0;
pub const ATTACH_STROKE_PX: f32 = 1.5;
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
    use crate::ui::format::color_to_hex;

    #[test]
    fn dark_pairs_are_unambiguous_and_light_renders_as_stored() {
        for (i, (l, _)) in DARK_PAIRS.iter().enumerate() {
            let rgb = |c: &Color| [c.0[0], c.0[1], c.0[2]];
            assert!(DARK_PAIRS[i + 1..].iter().all(|(o, _)| rgb(o) != rgb(l)), "duplicate light {}", color_to_hex(*l));
            let c = with_alpha(*l, 128);
            assert_eq!(Theme::Light.color(c), c);
            assert_eq!(Theme::Dark.color(c).0[3], 128, "alpha kept");
            assert_ne!(Theme::Dark.color(c), c);
        }
        assert_eq!(Theme::Dark.color(DEFAULT_INK), DARK_INK);
        assert_eq!(Theme::Light.color(DEFAULT_INK), LIGHT_INK);
        assert_eq!(Theme::Dark.color(DEFAULT_FILL), DEFAULT_FILL);
        assert_eq!(Theme::Dark.color(Color::TRANSPARENT), Color::TRANSPARENT);
        for (_, s) in STICKY_PALETTE {
            assert_eq!(Theme::Dark.color(s), s, "stickies look the same");
        }
        // The design system's `--fill-default` (oklch(68% 0.016 262 / .15)).
        assert_eq!(color_to_hex(DEFAULT_FILL), "#9399a226");
    }
}

