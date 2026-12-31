//! Wireframe shapes, listed in the "Process and wireframe" pack after the BPMN ones. Sizes,
//! paths and points are the mock's "Process and wireframe" board, resized where 20 px text
//! needs the room.

use super::Seg::{self, Arc, Close, Line, Move};
use super::{Band, Label, LineAreas, Pin, Rect, Sections, ShapeDef, Side, sides};

const fn centred(x: f32, y: f32, w: f32, h: f32) -> Label {
    Label::Centred(Rect { x, y, w, h })
}

/// A `w` x `h` box at `x`, `y` with corners of radius `r`.
macro_rules! round_box {
    ($x:expr, $y:expr, $w:expr, $h:expr, $r:expr) => {
        &[
            Move($x + $r, $y),
            Line($x + $w - $r, $y),
            Arc($r, $r, false, true, $x + $w, $y + $r),
            Line($x + $w, $y + $h - $r),
            Arc($r, $r, false, true, $x + $w - $r, $y + $h),
            Line($x + $r, $y + $h),
            Arc($r, $r, false, true, $x, $y + $h - $r),
            Line($x, $y + $r),
            Arc($r, $r, false, true, $x + $r, $y),
            Close,
        ]
    };
}

/// A dot of radius 2.5 centred at `x` on the phone's bottom bar.
macro_rules! dot {
    ($x:expr) => {
        [
            Move($x - 2.5, 96.0),
            Arc(2.5, 2.5, false, true, $x + 2.5, 96.0),
            Arc(2.5, 2.5, false, true, $x - 2.5, 96.0),
            Close,
        ]
    };
}

const DOTS: [[Seg; 4]; 3] = [dot!(15.0), dot!(30.0), dot!(45.0)];

pub(super) const WINDOW: ShapeDef = ShapeDef {
    id: "bp.window",
    name: "Window",
    words: "wireframe ui dialog browser modal screen app",
    width: 152.0,
    height: 120.0,
    outline: round_box!(0.0, 0.0, 152.0, 120.0, 6.0),
    // The title bar's rule and a close cross.
    lines: &[
        Move(0.0, 32.0),
        Line(152.0, 32.0),
        Move(133.0, 12.0),
        Line(141.0, 20.0),
        Move(141.0, 12.0),
        Line(133.0, 20.0),
    ],
    label: centred(0.0, 0.0, 128.0, 32.0),
    label_left: true,
    band: Band::Title,
    fixed_x: &[(0.0, 8.0), (128.0, 152.0)],
    fixed_y: &[(0.0, 32.0), (112.0, 120.0)],
    pins: &sides(152.0, 120.0),
    frame: true,
    starting_text: "Window",
    ..ShapeDef::DEFAULT
};

pub(super) const PHONE: ShapeDef = ShapeDef {
    id: "bp.phone-screen",
    name: "Phone screen",
    words: "wireframe ui mobile device app",
    width: 60.0,
    height: 104.0,
    outline: round_box!(0.0, 0.0, 60.0, 104.0, 10.0),
    // The speaker, and the rules under the status bar and over the buttons.
    lines: &[
        Move(22.0, 7.0),
        Line(38.0, 7.0),
        Move(0.0, 15.0),
        Line(60.0, 15.0),
        Move(0.0, 88.0),
        Line(60.0, 88.0),
    ],
    details: &[
        DOTS[0][0], DOTS[0][1], DOTS[0][2], DOTS[0][3], DOTS[1][0], DOTS[1][1], DOTS[1][2], DOTS[1][3], DOTS[2][0],
        DOTS[2][1], DOTS[2][2], DOTS[2][3],
    ],
    label: centred(0.0, 15.0, 60.0, 73.0),
    fixed_x: &[(0.0, 10.0), (12.5, 47.5), (50.0, 60.0)],
    fixed_y: &[(0.0, 15.0), (88.0, 104.0)],
    pins: &sides(60.0, 104.0),
    frame: true,
    ..ShapeDef::DEFAULT
};

pub(super) const BUTTON: ShapeDef = ShapeDef {
    id: "bp.button",
    name: "Button",
    words: "wireframe ui action submit",
    width: 120.0,
    height: 44.0,
    outline: round_box!(0.0, 0.0, 120.0, 44.0, 8.0),
    label: centred(0.0, 0.0, 120.0, 44.0),
    fixed_x: &[(0.0, 8.0), (112.0, 120.0)],
    fixed_y: &[(0.0, 8.0), (36.0, 44.0)],
    pins: &sides(120.0, 44.0),
    starting_text: "Button",
    ..ShapeDef::DEFAULT
};

/// The first line of the text is the field's label above it, the second the placeholder in it.
pub(super) const INPUT: ShapeDef = ShapeDef {
    id: "bp.input",
    name: "Text input",
    words: "wireframe ui field form textbox entry",
    width: 216.0,
    height: 72.0,
    outline: round_box!(0.0, 28.0, 216.0, 44.0, 5.0),
    // The text cursor.
    lines: &[Move(12.0, 38.0), Line(12.0, 62.0)],
    label: centred(0.0, 0.0, 216.0, 72.0),
    line_areas: Some(LineAreas::Stacked(&[
        Rect { x: 0.0, y: 0.0, w: 216.0, h: 28.0 },
        Rect { x: 19.0, y: 28.0, w: 189.0, h: 44.0 },
    ])),
    label_outside_outline: true,
    own_label_sizing: true,
    fixed_x: &[(0.0, 19.0), (208.0, 216.0)],
    fixed_y: &[(0.0, 33.0), (67.0, 72.0)],
    pins: &[
        Pin { x: 108.0, y: 28.0, side: Side::Top },
        Pin { x: 216.0, y: 50.0, side: Side::Right },
        Pin { x: 108.0, y: 72.0, side: Side::Bottom },
        Pin { x: 0.0, y: 50.0, side: Side::Left },
    ],
    starting_text: "Email\nyou@example.com",
    ..ShapeDef::DEFAULT
};

pub(super) const CHECKBOX: ShapeDef = ShapeDef {
    id: "bp.checkbox",
    name: "Checkbox",
    words: "wireframe ui tick check option toggle form",
    width: 180.0,
    height: 44.0,
    outline: round_box!(0.0, 12.0, 20.0, 20.0, 4.0),
    // The tick.
    lines: &[Move(5.0, 22.0), Line(9.0, 26.5), Line(15.5, 17.5)],
    // As far left as the square allows, so thumbnails' wide estimate keeps the text on a line.
    label: centred(19.0, 0.0, 161.0, 44.0),
    label_left: true,
    label_outside_outline: true,
    pins_only: true,
    fixed_x: &[(0.0, 22.0)],
    fixed_y: &[(12.0, 32.0)],
    pins: &[Pin { x: 0.0, y: 22.0, side: Side::Left }],
    starting_text: "Remember me",
    ..ShapeDef::DEFAULT
};

pub(super) const MENU: ShapeDef = ShapeDef {
    id: "bp.menu",
    name: "Menu",
    words: "wireframe ui dropdown context list options",
    width: 116.0,
    height: 112.0,
    outline: round_box!(0.0, 0.0, 116.0, 112.0, 6.0),
    label: centred(0.0, 0.0, 116.0, 112.0),
    sections: Some(Sections::LEFT),
    pins: &sides(116.0, 112.0),
    starting_text: "Rename\nShare\n---\nDelete",
    ..ShapeDef::DEFAULT
};

pub(super) const IMAGE: ShapeDef = ShapeDef {
    id: "bp.image",
    name: "Image",
    words: "wireframe ui picture photo placeholder media",
    width: 120.0,
    height: 88.0,
    outline: round_box!(0.0, 0.0, 120.0, 88.0, 4.0),
    // A sun over mountains.
    lines: &[
        Move(23.0, 26.0),
        Arc(9.0, 9.0, false, true, 41.0, 26.0),
        Arc(9.0, 9.0, false, true, 23.0, 26.0),
        Close,
        Move(0.0, 74.0),
        Line(34.0, 46.0),
        Line(58.0, 66.0),
        Line(84.0, 38.0),
        Line(120.0, 70.0),
    ],
    label: centred(0.0, 0.0, 120.0, 88.0),
    pins: &sides(120.0, 88.0),
    ..ShapeDef::DEFAULT
};

/// Each line of the text heads a column.
pub(super) const TABLE: ShapeDef = ShapeDef {
    id: "bp.table",
    name: "Data grid",
    words: "wireframe ui table columns rows spreadsheet",
    width: 228.0,
    height: 104.0,
    outline: round_box!(0.0, 0.0, 228.0, 104.0, 4.0),
    lines: &[
        Move(0.0, 32.0),
        Line(228.0, 32.0),
        Move(0.0, 56.0),
        Line(228.0, 56.0),
        Move(0.0, 80.0),
        Line(228.0, 80.0),
    ],
    label: centred(0.0, 0.0, 228.0, 104.0),
    line_areas: Some(LineAreas::Columns { row: Rect { x: 0.0, y: 0.0, w: 228.0, h: 32.0 }, pad: 10.0 }),
    own_label_sizing: true,
    fixed_y: &[(0.0, 32.0)],
    pins: &sides(228.0, 104.0),
    starting_text: "Name\nQty\n£",
    ..ShapeDef::DEFAULT
};
