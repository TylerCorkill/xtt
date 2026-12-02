//! Visual constants shared by the CPU frame builder and (mirrored) in the WGSL shaders.
//! Screen-space sizes are in CSS px and get divided by zoom when converted to world units.

use super::tokens::{ACCENT, NEUTRAL, STICKY_PALETTE};
use xtt_doc::Color;

/// Canvas theme (DESIGN.md §8 tokens). Selected via `Overlay::theme`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Theme {
    #[default]
    Light,
    Dark,
}

/// The stored "default ink" (`Color::BLACK`, `#1e1e1e`). Documents keep it as written, and the
/// renderer draws it with the theme's ink (`Theme::ink`).
pub const DEFAULT_INK: Color = Color::BLACK;
/// Ink as drawn (`--text`): neutral-950 on light, neutral-50 on dark.
pub const LIGHT_INK: Color = NEUTRAL.get(950);
pub const DARK_INK: Color = NEUTRAL.get(50);
/// Text on a dark peer color (neutral-25).
pub const PALE_INK: Color = NEUTRAL.get(25);
/// `--canvas-bg`.
pub const CANVAS_BG_LIGHT: Color = NEUTRAL.get(25);
pub const CANVAS_BG_DARK: Color = NEUTRAL.get(975);

/// Theme-dependent renderer colors.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    /// `--selection`: selection box, handles, hover outline and marquee.
    pub accent: Color,
    /// `--canvas-grid`.
    pub grid_dot: Color,
    /// Handle centers: `--surface` on light, `--canvas-bg` on dark.
    pub handle_fill: Color,
}

const LIGHT: Palette = Palette { accent: ACCENT.get(600), grid_dot: NEUTRAL.get(100), handle_fill: NEUTRAL.get(25) };
const DARK: Palette = Palette { accent: ACCENT.get(400), grid_dot: NEUTRAL.get(900), handle_fill: NEUTRAL.get(975) };

impl Theme {
    pub fn palette(self) -> Palette {
        match self {
            Theme::Light => LIGHT,
            Theme::Dark => DARK,
        }
    }
    /// Map document colors for display: the default ink becomes the theme's ink; the rest
    /// render as stored.
    pub fn ink(self, c: Color) -> Color {
        match (self, c == DEFAULT_INK) {
            (Theme::Light, true) => LIGHT_INK,
            (Theme::Dark, true) => DARK_INK,
            (_, false) => c,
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
