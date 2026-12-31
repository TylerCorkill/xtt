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

/// A circle 56 across.
const CIRCLE: &[Seg] =
    &[Move(0.0, 28.0), Arc(28.0, 28.0, true, true, 56.0, 28.0), Arc(28.0, 28.0, true, true, 0.0, 28.0), Close];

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
        words: "step rectangle action",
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
        words: "if branch condition diamond",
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
        words: "start end stop pill",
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
        words: "input output io parallelogram",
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
        words: "paper report file",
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
        words: "papers reports files",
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
        words: "cylinder sql storage db data",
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
        words: "subroutine function call",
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
        words: "keyboard type",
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
        words: "by hand trapezoid",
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
        words: "setup init hexagon loop",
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
        words: "wait pause",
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
    ShapeDef {
        id: "flow.display",
        name: "Display",
        words: "screen output",
        width: 144.0,
        height: 76.0,
        outline: &[
            Move(0.0, 38.0),
            Line(26.0, 0.0),
            Line(116.0, 0.0),
            Arc(28.0, 38.0, false, true, 116.0, 76.0),
            Line(26.0, 76.0),
            Close,
        ],
        label: centred(25.0, 1.5, 98.0, 73.0),
        pins: &[
            pin(72.0, 0.0, Side::Top),
            pin(144.0, 38.0, Side::Right),
            pin(72.0, 76.0, Side::Bottom),
            pin(0.0, 38.0, Side::Left),
        ],
        ..ShapeDef::DEFAULT
    },
    ShapeDef {
        id: "flow.stored-data",
        name: "Stored data",
        words: "storage file",
        width: 144.0,
        height: 76.0,
        outline: &[
            Move(16.0, 0.0),
            Line(144.0, 0.0),
            Arc(16.0, 38.0, false, false, 144.0, 76.0),
            Line(16.0, 76.0),
            Arc(16.0, 38.0, false, true, 16.0, 0.0),
            Close,
        ],
        label: centred(14.0, 0.5, 114.0, 75.0),
        pins: &[
            pin(72.0, 0.0, Side::Top),
            pin(128.0, 38.0, Side::Right),
            pin(72.0, 76.0, Side::Bottom),
            pin(0.0, 38.0, Side::Left),
        ],
        ..ShapeDef::DEFAULT
    },
    ShapeDef {
        id: "flow.internal-storage",
        name: "Internal storage",
        words: "memory ram",
        width: 128.0,
        height: 88.0,
        outline: &[
            Move(2.0, 0.0),
            Line(126.0, 0.0),
            Arc(2.0, 2.0, false, true, 128.0, 2.0),
            Line(128.0, 86.0),
            Arc(2.0, 2.0, false, true, 126.0, 88.0),
            Line(2.0, 88.0),
            Arc(2.0, 2.0, false, true, 0.0, 86.0),
            Line(0.0, 2.0),
            Arc(2.0, 2.0, false, true, 2.0, 0.0),
            Close,
        ],
        lines: &[Move(18.0, 0.0), Line(18.0, 88.0), Move(0.0, 18.0), Line(128.0, 18.0)],
        label: centred(18.6, 18.6, 108.8, 68.8),
        pins: &[
            pin(64.0, 0.0, Side::Top),
            pin(128.0, 44.0, Side::Right),
            pin(64.0, 88.0, Side::Bottom),
            pin(0.0, 44.0, Side::Left),
        ],
        ..ShapeDef::DEFAULT
    },
    ShapeDef {
        id: "flow.connector",
        name: "On-page connector",
        words: "jump link circle",
        width: 56.0,
        height: 56.0,
        outline: CIRCLE,
        label: centred(8.3, 8.3, 39.4, 39.4),
        pins: &[
            pin(28.0, 0.0, Side::Top),
            pin(56.0, 28.0, Side::Right),
            pin(28.0, 56.0, Side::Bottom),
            pin(0.0, 28.0, Side::Left),
        ],
        ..ShapeDef::DEFAULT
    },
    ShapeDef {
        id: "flow.off-page",
        name: "Off-page connector",
        words: "page link",
        width: 72.0,
        height: 76.0,
        outline: &[Move(0.0, 0.0), Line(72.0, 0.0), Line(72.0, 46.0), Line(36.0, 76.0), Line(0.0, 46.0), Close],
        label: centred(7.2, 4.0, 57.6, 48.0),
        pins: &[
            pin(36.0, 0.0, Side::Top),
            pin(72.0, 38.0, Side::Right),
            pin(36.0, 76.0, Side::Bottom),
            pin(0.0, 38.0, Side::Left),
        ],
        ..ShapeDef::DEFAULT
    },
    ShapeDef {
        id: "flow.merge",
        name: "Merge",
        words: "combine join triangle",
        width: 96.0,
        height: 80.0,
        outline: &[Move(0.0, 0.0), Line(96.0, 0.0), Line(48.0, 80.0), Close],
        label: centred(24.0, 0.0, 48.0, 40.0),
        pins: &[
            pin(48.0, 0.0, Side::Top),
            pin(72.0, 40.0, Side::Right),
            pin(48.0, 80.0, Side::Bottom),
            pin(24.0, 40.0, Side::Left),
        ],
        ..ShapeDef::DEFAULT
    },
    ShapeDef {
        id: "flow.sort",
        name: "Sort",
        words: "order arrange",
        width: 92.0,
        height: 92.0,
        outline: &[Move(46.0, 0.0), Line(92.0, 46.0), Line(46.0, 92.0), Line(0.0, 46.0), Close],
        lines: &[Move(0.0, 46.0), Line(92.0, 46.0)],
        label: centred(23.0, 23.0, 46.0, 46.0),
        pins: &[
            pin(46.0, 0.0, Side::Top),
            pin(92.0, 46.0, Side::Right),
            pin(46.0, 92.0, Side::Bottom),
            pin(0.0, 46.0, Side::Left),
        ],
        ..ShapeDef::DEFAULT
    },
    ShapeDef {
        id: "flow.collate",
        name: "Collate",
        words: "hourglass arrange",
        width: 76.0,
        height: 88.0,
        outline: &[
            Move(0.0, 0.0),
            Line(76.0, 0.0),
            Line(38.0, 44.0),
            Close,
            Move(38.0, 44.0),
            Line(76.0, 88.0),
            Line(0.0, 88.0),
            Close,
        ],
        label: centred(19.0, 0.0, 38.0, 22.0),
        // The middle point is where the two triangles cross: arrows reach it from either side.
        pins: &[pin(38.0, 0.0, Side::Top), pin(38.0, 44.0, Side::Right), pin(38.0, 88.0, Side::Bottom)],
        ..ShapeDef::DEFAULT
    },
    ShapeDef {
        id: "flow.summing-junction",
        name: "Summing junction",
        words: "and sum cross",
        width: 56.0,
        height: 56.0,
        outline: CIRCLE,
        lines: &[Move(8.2, 8.2), Line(47.8, 47.8), Move(47.8, 8.2), Line(8.2, 47.8)],
        label: centred(8.3, 8.3, 39.4, 39.4),
        pins: &[
            pin(28.0, 0.0, Side::Top),
            pin(56.0, 28.0, Side::Right),
            pin(28.0, 56.0, Side::Bottom),
            pin(0.0, 28.0, Side::Left),
        ],
        ..ShapeDef::DEFAULT
    },
    ShapeDef {
        id: "flow.or",
        name: "Or junction",
        words: "logical plus",
        width: 56.0,
        height: 56.0,
        outline: CIRCLE,
        lines: &[Move(28.0, 0.0), Line(28.0, 56.0), Move(0.0, 28.0), Line(56.0, 28.0)],
        label: centred(8.3, 8.3, 39.4, 39.4),
        pins: &[
            pin(28.0, 0.0, Side::Top),
            pin(56.0, 28.0, Side::Right),
            pin(28.0, 56.0, Side::Bottom),
            pin(0.0, 28.0, Side::Left),
        ],
        ..ShapeDef::DEFAULT
    },
    ShapeDef {
        id: "flow.card",
        name: "Card",
        words: "punched",
        width: 144.0,
        height: 80.0,
        outline: &[Move(24.0, 0.0), Line(144.0, 0.0), Line(144.0, 80.0), Line(0.0, 80.0), Line(0.0, 24.0), Close],
        label: centred(24.0, 0.0, 96.0, 80.0),
        pins: &[
            pin(72.0, 0.0, Side::Top),
            pin(144.0, 40.0, Side::Right),
            pin(72.0, 80.0, Side::Bottom),
            pin(0.0, 40.0, Side::Left),
        ],
        ..ShapeDef::DEFAULT
    },
    ShapeDef {
        id: "flow.note",
        name: "Note",
        words: "comment annotation uml",
        width: 128.0,
        height: 84.0,
        outline: &[
            Move(0.0, 0.0),
            Line(108.0, 0.0),
            Line(128.0, 20.0),
            Line(128.0, 84.0),
            Line(0.0, 84.0),
            Close,
        ],
        lines: &[Move(108.0, 0.0), Line(108.0, 20.0), Line(128.0, 20.0)],
        label: centred(20.0, 0.0, 88.0, 84.0),
        pins: &[
            pin(64.0, 0.0, Side::Top),
            pin(128.0, 42.0, Side::Right),
            pin(64.0, 84.0, Side::Bottom),
            pin(0.0, 42.0, Side::Left),
        ],
        ..ShapeDef::DEFAULT
    },
];
