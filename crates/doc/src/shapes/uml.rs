//! UML shapes. Sizes and points are the mock's "UML" board.

use super::Seg::{self, Arc, Close, Line, Move};
use super::{Label, Pack, Pin, Rect, Sections, ShapeDef, Side};

pub const PACK: Pack = Pack { id: "uml", name: "UML", shapes: SHAPES };

/// A 160 x 112 box with 2-unit corners: the mock's, made to fit the starting text at 20 px.
const CLASS_BOX: &[Seg] = &[
    Move(2.0, 0.0),
    Line(158.0, 0.0),
    Arc(2.0, 2.0, false, true, 160.0, 2.0),
    Line(160.0, 110.0),
    Arc(2.0, 2.0, false, true, 158.0, 112.0),
    Line(2.0, 112.0),
    Arc(2.0, 2.0, false, true, 0.0, 110.0),
    Line(0.0, 2.0),
    Arc(2.0, 2.0, false, true, 2.0, 0.0),
    Close,
];

const SHAPES: &[ShapeDef] = &[ShapeDef {
    id: "uml.class",
    name: "Class",
    words: "type object oop fields methods",
    width: 160.0,
    height: 112.0,
    outline: CLASS_BOX,
    label: Label::Centred(Rect { x: 0.0, y: 0.0, w: 160.0, h: 112.0 }),
    pins: &[
        Pin { x: 80.0, y: 0.0, side: Side::Top },
        Pin { x: 160.0, y: 56.0, side: Side::Right },
        Pin { x: 80.0, y: 112.0, side: Side::Bottom },
        Pin { x: 0.0, y: 56.0, side: Side::Left },
    ],
    sections: Some(Sections::TITLED),
    starting_text: "ClassName\n---\n+ field: Type\n---\n+ method()",
    ..ShapeDef::DEFAULT
}];
