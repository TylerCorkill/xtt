//! Entries that exist only for tests (feature `testing`), one for each part of the format
//! that no released shape uses yet. [`super::get`] finds them; [`super::all`] leaves them out.

use super::Seg::{Arc, Close, Line, Move};
use super::{Label, Pin, Rect, Sections, Seg, ShapeDef, Side};

const BOX: &[Seg] = &[Move(0.0, 0.0), Line(80.0, 0.0), Line(80.0, 40.0), Line(0.0, 40.0), Close];

const SIDES: &[Pin] = &[
    Pin { x: 40.0, y: 0.0, side: Side::Top },
    Pin { x: 80.0, y: 20.0, side: Side::Right },
    Pin { x: 40.0, y: 40.0, side: Side::Bottom },
    Pin { x: 0.0, y: 20.0, side: Side::Left },
];

pub const SHAPES: &[ShapeDef] = &[
    // Two details in the stroke colour, no label, arrows at its points only.
    ShapeDef {
        id: "test.details",
        name: "Test details",
        width: 80.0,
        height: 40.0,
        outline: BOX,
        details: &[
            Move(16.0, 20.0),
            Arc(4.0, 4.0, false, true, 24.0, 20.0),
            Arc(4.0, 4.0, false, true, 16.0, 20.0),
            Close,
            Move(56.0, 20.0),
            Arc(4.0, 4.0, false, true, 64.0, 20.0),
            Arc(4.0, 4.0, false, true, 56.0, 20.0),
            Close,
        ],
        pins: SIDES,
        pins_only: true,
        ..ShapeDef::DEFAULT
    },
    // Filled but open at the sides, starting unfilled and dashed, labelled at the top left.
    ShapeDef {
        id: "test.open-sides",
        name: "Test open sides",
        width: 80.0,
        height: 40.0,
        outline: BOX,
        edges: Some(&[Move(0.0, 0.0), Line(80.0, 0.0), Move(0.0, 40.0), Line(80.0, 40.0)]),
        label: Label::TopLeft(Rect { x: 0.0, y: 0.0, w: 80.0, h: 40.0 }),
        pins: SIDES,
        no_fill: true,
        dashed: true,
        ..ShapeDef::DEFAULT
    },
    // A label below, attachment points on one extra line (the other has none).
    ShapeDef {
        id: "test.below",
        name: "Test label below",
        width: 80.0,
        height: 60.0,
        outline: BOX,
        lines: &[Move(0.0, 50.0), Line(80.0, 50.0), Move(40.0, 40.0), Line(40.0, 50.0)],
        label: Label::Below,
        pins: &[
            Pin { x: 0.0, y: 50.0, side: Side::Left },
            Pin { x: 80.0, y: 50.0, side: Side::Right },
            Pin { x: 40.0, y: 0.0, side: Side::Top },
        ],
        ..ShapeDef::DEFAULT
    },
    // No outline, only lines.
    ShapeDef {
        id: "test.lines",
        name: "Test lines only",
        width: 40.0,
        height: 40.0,
        lines: &[Move(20.0, 0.0), Line(20.0, 20.0), Move(0.0, 20.0), Line(40.0, 20.0)],
        pins: &[Pin { x: 20.0, y: 0.0, side: Side::Top }],
        ..ShapeDef::DEFAULT
    },
    // A label beside the outline, with its own sizing rule.
    ShapeDef {
        id: "test.beside",
        name: "Test label beside",
        width: 120.0,
        height: 40.0,
        outline: &[Move(0.0, 10.0), Line(20.0, 10.0), Line(20.0, 30.0), Line(0.0, 30.0), Close],
        label: Label::Centred(Rect { x: 28.0, y: 0.0, w: 92.0, h: 40.0 }),
        pins: &[Pin { x: 0.0, y: 20.0, side: Side::Left }],
        label_outside_outline: true,
        own_label_sizing: true,
        ..ShapeDef::DEFAULT
    },
    // An underlined label.
    ShapeDef {
        id: "test.underline",
        name: "Test underline",
        width: 120.0,
        height: 60.0,
        outline: &[Move(0.0, 0.0), Line(120.0, 0.0), Line(120.0, 60.0), Line(0.0, 60.0), Close],
        label: Label::Centred(Rect { x: 0.0, y: 0.0, w: 120.0, h: 60.0 }),
        underline: true,
        ..ShapeDef::DEFAULT
    },
    // Sections with the first one's last line underlined.
    ShapeDef {
        id: "test.underlined-title",
        name: "Test underlined title",
        width: 120.0,
        height: 100.0,
        outline: &[Move(0.0, 0.0), Line(120.0, 0.0), Line(120.0, 100.0), Line(0.0, 100.0), Close],
        label: Label::Centred(Rect { x: 0.0, y: 0.0, w: 120.0, h: 100.0 }),
        sections: Some(Sections::TITLED),
        underline: true,
        ..ShapeDef::DEFAULT
    },
    // A frame, such as a region, titled at the top left.
    ShapeDef {
        id: "test.frame",
        name: "Test frame",
        width: 80.0,
        height: 40.0,
        outline: BOX,
        label: Label::TopLeft(Rect { x: 0.0, y: 0.0, w: 80.0, h: 40.0 }),
        pins: SIDES,
        frame: true,
        ..ShapeDef::DEFAULT
    },
];
