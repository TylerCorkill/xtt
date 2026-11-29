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
pub const DARK_INK: Color = Color([233, 236, 239, 255]);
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
    /// Map document colors for display (default ink → light ink on dark canvas).
    pub fn ink(self, c: Color) -> Color {
        if self == Theme::Dark && c == DEFAULT_INK { DARK_INK } else { c }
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
