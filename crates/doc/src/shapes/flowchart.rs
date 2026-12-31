//! Flowchart shapes. Sizes, paths and points are the mock's "Flowchart" board.

use super::Seg::{self, Arc, Close, Cubic, Line, Move};
use super::{Label, Pack, Pin, Rect, ShapeDef, Side};

pub const PACK: Pack = Pack { id: "flow", name: "Flowchart", shapes: SHAPES };

/// A 144 x 80 box with 2-unit corners.
const SOFT_BOX: &[Seg] = &[
    Move(2.0, 0.0),
    Line(142.0, 0.0),
    Arc(2.0, 2.0, false, true, 144.0, 2.0),
    Line(144.0, 78.0),
    Arc(2.0, 2.0, false, true, 142.0, 80.0),
    Line(2.0, 80.0),
    Arc(2.0, 2.0, false, true, 0.0, 78.0),
    Line(0.0, 2.0),
    Arc(2.0, 2.0, false, true, 2.0, 0.0),
    Close,
];

const fn centred(x: f32, y: f32, w: f32, h: f32) -> Label {
    Label::Centred(Rect { x, y, w, h })
}

const fn pin(x: f32, y: f32, side: Side) -> Pin {
    Pin { x, y, side }
}

const SHAPES: &[ShapeDef] = &[
    ShapeDef {
        id: "flow.process",
        name: "Process",
        width: 144.0,
        height: 80.0,
        outline: SOFT_BOX,
        label: centred(0.0, 0.0, 144.0, 80.0),
        pins: &[
            pin(72.0, 0.0, Side::Top),
            pin(144.0, 40.0, Side::Right),
            pin(72.0, 80.0, Side::Bottom),
            pin(0.0, 40.0, Side::Left),
        ],
        ..ShapeDef::DEFAULT
    },
    ShapeDef {
        id: "flow.decision",
        name: "Decision",
        width: 144.0,
        height: 96.0,
        outline: &[Move(72.0, 0.0), Line(144.0, 48.0), Line(72.0, 96.0), Line(0.0, 48.0), Close],
        label: centred(28.8, 28.8, 86.4, 38.4),
        pins: &[
            pin(72.0, 0.0, Side::Top),
            pin(144.0, 48.0, Side::Right),
            pin(72.0, 96.0, Side::Bottom),
            pin(0.0, 48.0, Side::Left),
        ],
        ..ShapeDef::DEFAULT
    },
    ShapeDef {
        id: "flow.terminator",
        name: "Terminator",
        width: 144.0,
        height: 56.0,
        outline: &[
            Move(28.0, 0.0),
            Line(116.0, 0.0),
            Arc(28.0, 28.0, false, true, 144.0, 28.0),
            Arc(28.0, 28.0, false, true, 116.0, 56.0),
            Line(28.0, 56.0),
            Arc(28.0, 28.0, false, true, 0.0, 28.0),
            Arc(28.0, 28.0, false, true, 28.0, 0.0),
            Close,
        ],
        label: centred(14.0, 0.0, 116.0, 56.0),
        pins: &[
            pin(72.0, 0.0, Side::Top),
            pin(144.0, 28.0, Side::Right),
            pin(72.0, 56.0, Side::Bottom),
            pin(0.0, 28.0, Side::Left),
        ],
        ..ShapeDef::DEFAULT
    },
    ShapeDef {
        id: "flow.data",
        name: "Data",
        width: 144.0,
        height: 76.0,
        outline: &[Move(24.0, 0.0), Line(144.0, 0.0), Line(120.0, 76.0), Line(0.0, 76.0), Close],
        label: centred(24.0, 0.0, 96.0, 76.0),
        pins: &[
            pin(72.0, 0.0, Side::Top),
            pin(132.0, 38.0, Side::Right),
            pin(72.0, 76.0, Side::Bottom),
            pin(12.0, 38.0, Side::Left),
        ],
        ..ShapeDef::DEFAULT
    },
    ShapeDef {
        id: "flow.document",
        name: "Document",
        width: 144.0,
        height: 84.0,
        outline: &[
            Move(0.0, 0.0),
            Line(144.0, 0.0),
            Line(144.0, 74.0),
            Cubic(120.0, 58.0, 96.0, 58.0, 72.0, 72.0),
            Cubic(48.0, 86.0, 24.0, 88.0, 0.0, 74.0),
            Close,
        ],
        label: centred(0.0, 0.0, 144.0, 68.0),
        pins: &[
            pin(72.0, 0.0, Side::Top),
            pin(144.0, 40.0, Side::Right),
            pin(72.0, 72.0, Side::Bottom),
            pin(0.0, 40.0, Side::Left),
        ],
        ..ShapeDef::DEFAULT
    },
    ShapeDef {
        id: "flow.multi-document",
        name: "Multi-document",
        width: 144.0,
        height: 92.0,
        outline: &[
            Move(0.0, 16.0),
            Line(122.0, 16.0),
            Line(122.0, 82.0),
            Cubic(102.0, 68.0, 82.0, 68.0, 61.0, 80.0),
            Cubic(40.0, 92.0, 20.0, 94.0, 0.0, 82.0),
            Close,
            Move(11.0, 16.0),
            Line(11.0, 8.0),
            Line(133.0, 8.0),
            Line(133.0, 72.0),
            Line(122.0, 72.0),
            Line(122.0, 16.0),
            Close,
            Move(22.0, 8.0),
            Line(22.0, 0.0),
            Line(144.0, 0.0),
            Line(144.0, 62.0),
            Line(133.0, 62.0),
            Line(133.0, 8.0),
            Close,
        ],
        label: centred(0.0, 16.0, 122.0, 56.0),
        pins: &[
            pin(83.0, 0.0, Side::Top),
            pin(144.0, 30.0, Side::Right),
            pin(61.0, 80.0, Side::Bottom),
            pin(0.0, 50.0, Side::Left),
        ],
        ..ShapeDef::DEFAULT
    },
    ShapeDef {
        id: "flow.database",
        name: "Database",
        words: "cylinder sql storage",
        width: 104.0,
        height: 100.0,
        outline: &[
            Move(0.0, 14.0),
            Arc(52.0, 14.0, false, true, 104.0, 14.0),
            Line(104.0, 86.0),
            Arc(52.0, 14.0, false, true, 0.0, 86.0),
            Close,
        ],
        lines: &[Move(0.0, 14.0), Arc(52.0, 14.0, false, false, 104.0, 14.0)],
        label: centred(6.0, 30.0, 92.0, 58.0),
        pins: &[
            pin(52.0, 0.0, Side::Top),
            pin(104.0, 50.0, Side::Right),
            pin(52.0, 100.0, Side::Bottom),
            pin(0.0, 50.0, Side::Left),
        ],
        ..ShapeDef::DEFAULT
    },
    ShapeDef {
        id: "flow.predefined",
        name: "Predefined process",
        width: 144.0,
        height: 80.0,
        outline: SOFT_BOX,
        lines: &[Move(14.0, 0.0), Line(14.0, 80.0), Move(130.0, 0.0), Line(130.0, 80.0)],
        label: centred(14.0, 0.0, 116.0, 80.0),
        pins: &[
            pin(72.0, 0.0, Side::Top),
            pin(144.0, 40.0, Side::Right),
            pin(72.0, 80.0, Side::Bottom),
            pin(0.0, 40.0, Side::Left),
        ],
        ..ShapeDef::DEFAULT
    },
    ShapeDef {
        id: "flow.manual-input",
        name: "Manual input",
        width: 144.0,
        height: 80.0,
        outline: &[Move(0.0, 24.0), Line(144.0, 0.0), Line(144.0, 80.0), Line(0.0, 80.0), Close],
        label: centred(0.0, 20.0, 144.0, 60.0),
        pins: &[
            pin(72.0, 12.0, Side::Top),
            pin(144.0, 40.0, Side::Right),
            pin(72.0, 80.0, Side::Bottom),
            pin(0.0, 52.0, Side::Left),
        ],
        ..ShapeDef::DEFAULT
    },
    ShapeDef {
        id: "flow.manual-operation",
        name: "Manual operation",
        width: 144.0,
        height: 76.0,
        outline: &[Move(0.0, 0.0), Line(144.0, 0.0), Line(118.0, 76.0), Line(26.0, 76.0), Close],
        label: centred(26.0, 0.0, 92.0, 76.0),
        pins: &[
            pin(72.0, 0.0, Side::Top),
            pin(131.0, 38.0, Side::Right),
            pin(72.0, 76.0, Side::Bottom),
            pin(13.0, 38.0, Side::Left),
        ],
        ..ShapeDef::DEFAULT
    },
    ShapeDef {
        id: "flow.preparation",
        name: "Preparation",
        width: 144.0,
        height: 76.0,
        outline: &[
            Move(24.0, 0.0),
            Line(120.0, 0.0),
            Line(144.0, 38.0),
            Line(120.0, 76.0),
            Line(24.0, 76.0),
            Line(0.0, 38.0),
            Close,
        ],
        label: centred(24.0, 0.0, 96.0, 76.0),
        pins: &[
            pin(72.0, 0.0, Side::Top),
            pin(144.0, 38.0, Side::Right),
            pin(72.0, 76.0, Side::Bottom),
            pin(0.0, 38.0, Side::Left),
        ],
        ..ShapeDef::DEFAULT
    },
    ShapeDef {
        id: "flow.delay",
        name: "Delay",
        width: 144.0,
        height: 76.0,
        outline: &[Move(0.0, 0.0), Line(106.0, 0.0), Arc(38.0, 38.0, false, true, 106.0, 76.0), Line(0.0, 76.0), Close],
        label: centred(0.0, 0.0, 134.0, 76.0),
        pins: &[
            pin(72.0, 0.0, Side::Top),
            pin(144.0, 38.0, Side::Right),
            pin(72.0, 76.0, Side::Bottom),
            pin(0.0, 38.0, Side::Left),
        ],
        ..ShapeDef::DEFAULT
    },
];
