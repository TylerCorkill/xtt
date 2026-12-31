//! UML shapes. Sizes and points are the mock's "UML" board, larger where starting text or
//! a one-line label needs it at 20 px.

use super::Seg::{self, Arc, Close, Line, Move};
use super::{Label, Pack, Pin, Rect, SectionLook, Sections, ShapeDef, Side};
use crate::geom::LabelAlign;

pub const PACK: Pack = Pack { id: "uml", name: "UML", shapes: SHAPES };

const fn pin(x: f32, y: f32, side: Side) -> Pin {
    Pin { x, y, side }
}

/// The middles of the four sides of a `w` by `h` box, clockwise from the top.
const fn sides(w: f32, h: f32) -> [Pin; 4] {
    [
        pin(w / 2.0, 0.0, Side::Top),
        pin(w, h / 2.0, Side::Right),
        pin(w / 2.0, h, Side::Bottom),
        pin(0.0, h / 2.0, Side::Left),
    ]
}

/// A 160 x 112 box with 2-unit corners: the mock's, made to fit the starting text at 20 px.
const CLASS_BOX: &[Seg] = &[Move(2.0, 0.0), Line(158.0, 0.0), Arc(2.0, 2.0, false, true, 160.0, 2.0), Line(160.0, 110.0), Arc(2.0, 2.0, false, true, 158.0, 112.0), Line(2.0, 112.0), Arc(2.0, 2.0, false, true, 0.0, 110.0), Line(0.0, 2.0), Arc(2.0, 2.0, false, true, 2.0, 0.0), Close];

/// The interface's box.
const SECTION_BOX: &[Seg] = &[Move(2.0, 0.0), Line(146.0, 0.0), Arc(2.0, 2.0, false, true, 148.0, 2.0), Line(148.0, 102.0), Arc(2.0, 2.0, false, true, 146.0, 104.0), Line(2.0, 104.0), Arc(2.0, 2.0, false, true, 0.0, 102.0), Line(0.0, 2.0), Arc(2.0, 2.0, false, true, 2.0, 0.0), Close];
/// Wider, for `«enumeration»` at 20 px.
const ENUMERATION_BOX: &[Seg] = &[Move(2.0, 0.0), Line(162.0, 0.0), Arc(2.0, 2.0, false, true, 164.0, 2.0), Line(164.0, 102.0), Arc(2.0, 2.0, false, true, 162.0, 104.0), Line(2.0, 104.0), Arc(2.0, 2.0, false, true, 0.0, 102.0), Line(0.0, 2.0), Arc(2.0, 2.0, false, true, 2.0, 0.0), Close];

const OBJECT_BOX: &[Seg] = &[Move(2.0, 0.0), Line(142.0, 0.0), Arc(2.0, 2.0, false, true, 144.0, 2.0), Line(144.0, 74.0), Arc(2.0, 2.0, false, true, 142.0, 76.0), Line(2.0, 76.0), Arc(2.0, 2.0, false, true, 0.0, 74.0), Line(0.0, 2.0), Arc(2.0, 2.0, false, true, 2.0, 0.0), Close];

/// A box under a tab 58 x 18.
const PACKAGE: &[Seg] = &[Move(0.0, 0.0), Line(58.0, 0.0), Line(58.0, 18.0), Line(144.0, 18.0), Line(144.0, 92.0), Line(0.0, 92.0), Close];

const COMPONENT_BOX: &[Seg] = &[Move(2.0, 0.0), Line(142.0, 0.0), Arc(2.0, 2.0, false, true, 144.0, 2.0), Line(144.0, 74.0), Arc(2.0, 2.0, false, true, 142.0, 76.0), Line(2.0, 76.0), Arc(2.0, 2.0, false, true, 0.0, 74.0), Line(0.0, 2.0), Arc(2.0, 2.0, false, true, 2.0, 0.0), Close];

const COMPONENT_ICON: &[Seg] = &[Move(118.0, 9.0), Line(134.0, 9.0), Line(134.0, 27.0), Line(118.0, 27.0), Close];

const COMPONENT_LUGS: &[Seg] = &[Move(113.0, 12.0), Line(122.0, 12.0), Line(122.0, 16.0), Line(113.0, 16.0), Close, Move(113.0, 20.0), Line(122.0, 20.0), Line(122.0, 24.0), Line(113.0, 24.0), Close];

/// The front, top and side of a box 16 deep.
const NODE: &[Seg] = &[Move(0.0, 16.0), Line(16.0, 0.0), Line(144.0, 0.0), Line(144.0, 76.0), Line(128.0, 92.0), Line(0.0, 92.0), Close];

const NODE_EDGES: &[Seg] = &[Move(0.0, 16.0), Line(128.0, 16.0), Line(128.0, 92.0), Move(128.0, 16.0), Line(144.0, 0.0)];

const ARTIFACT_BOX: &[Seg] = &[Move(2.0, 0.0), Line(142.0, 0.0), Arc(2.0, 2.0, false, true, 144.0, 2.0), Line(144.0, 70.0), Arc(2.0, 2.0, false, true, 142.0, 72.0), Line(2.0, 72.0), Arc(2.0, 2.0, false, true, 0.0, 70.0), Line(0.0, 2.0), Arc(2.0, 2.0, false, true, 2.0, 0.0), Close];

const ARTIFACT_ICON: &[Seg] = &[Move(120.0, 9.0), Line(128.0, 9.0), Line(134.0, 15.0), Line(134.0, 28.0), Line(120.0, 28.0), Close, Move(128.0, 9.0), Line(128.0, 15.0), Line(134.0, 15.0)];

const ACTOR_HEAD: &[Seg] = &[Move(13.0, 12.0), Arc(11.0, 11.0, false, true, 35.0, 12.0), Arc(11.0, 11.0, false, true, 13.0, 12.0), Close];

const ACTOR_BODY: &[Seg] = &[Move(24.0, 23.0), Line(24.0, 54.0), Move(2.0, 34.0), Line(46.0, 34.0), Move(4.0, 84.0), Line(24.0, 54.0), Line(44.0, 84.0)];

const USE_CASE: &[Seg] = &[Move(0.0, 38.0), Arc(72.0, 38.0, false, true, 144.0, 38.0), Arc(72.0, 38.0, false, true, 0.0, 38.0), Close];

const BOUNDARY: &[Seg] = &[Move(2.0, 0.0), Line(318.0, 0.0), Arc(2.0, 2.0, false, true, 320.0, 2.0), Line(320.0, 398.0), Arc(2.0, 2.0, false, true, 318.0, 400.0), Line(2.0, 400.0), Arc(2.0, 2.0, false, true, 0.0, 398.0), Line(0.0, 2.0), Arc(2.0, 2.0, false, true, 2.0, 0.0), Close];

/// A head 44 tall, and the line to the bottom. [`super::lifeline`] makes the taller ones.
const LIFELINE_HEAD_BOX: &[Seg] = &[Move(2.0, 0.0), Line(158.0, 0.0), Arc(2.0, 2.0, false, true, 160.0, 2.0), Line(160.0, 42.0), Arc(2.0, 2.0, false, true, 158.0, 44.0), Line(2.0, 44.0), Arc(2.0, 2.0, false, true, 0.0, 42.0), Line(0.0, 2.0), Arc(2.0, 2.0, false, true, 2.0, 0.0), Close];

const LIFELINE_LINE: &[Seg] = &[Move(80.0, 44.0), Line(80.0, 320.0)];

const ACTIVATION: &[Seg] = &[Move(0.0, 0.0), Line(16.0, 0.0), Line(16.0, 92.0), Line(0.0, 92.0), Close];

const FRAGMENT: &[Seg] = &[Move(2.0, 0.0), Line(318.0, 0.0), Arc(2.0, 2.0, false, true, 320.0, 2.0), Line(320.0, 238.0), Arc(2.0, 2.0, false, true, 318.0, 240.0), Line(2.0, 240.0), Arc(2.0, 2.0, false, true, 0.0, 238.0), Line(0.0, 2.0), Arc(2.0, 2.0, false, true, 2.0, 0.0), Close];

const STATE: &[Seg] = &[Move(18.0, 0.0), Line(118.0, 0.0), Arc(18.0, 18.0, false, true, 136.0, 18.0), Line(136.0, 42.0), Arc(18.0, 18.0, false, true, 118.0, 60.0), Line(18.0, 60.0), Arc(18.0, 18.0, false, true, 0.0, 42.0), Line(0.0, 18.0), Arc(18.0, 18.0, false, true, 18.0, 0.0), Close];

const COMPOSITE: &[Seg] = &[Move(16.0, 0.0), Line(304.0, 0.0), Arc(16.0, 16.0, false, true, 320.0, 16.0), Line(320.0, 224.0), Arc(16.0, 16.0, false, true, 304.0, 240.0), Line(16.0, 240.0), Arc(16.0, 16.0, false, true, 0.0, 224.0), Line(0.0, 16.0), Arc(16.0, 16.0, false, true, 16.0, 0.0), Close];

const START: &[Seg] = &[Move(0.0, 14.0), Arc(14.0, 14.0, false, true, 28.0, 14.0), Arc(14.0, 14.0, false, true, 0.0, 14.0), Close];

const END_RING: &[Seg] = &[Move(1.0, 16.0), Arc(15.0, 15.0, false, true, 31.0, 16.0), Arc(15.0, 15.0, false, true, 1.0, 16.0), Close];

const END_DOT: &[Seg] = &[Move(7.0, 16.0), Arc(9.0, 9.0, false, true, 25.0, 16.0), Arc(9.0, 9.0, false, true, 7.0, 16.0), Close];

const FORK: &[Seg] = &[Move(2.0, 0.0), Line(126.0, 0.0), Arc(2.0, 2.0, false, true, 128.0, 2.0), Line(128.0, 6.0), Arc(2.0, 2.0, false, true, 126.0, 8.0), Line(2.0, 8.0), Arc(2.0, 2.0, false, true, 0.0, 6.0), Line(0.0, 2.0), Arc(2.0, 2.0, false, true, 2.0, 0.0), Close];

const CHOICE: &[Seg] = &[Move(24.0, 0.0), Line(48.0, 24.0), Line(24.0, 48.0), Line(0.0, 24.0), Close];

const HISTORY: &[Seg] = &[Move(0.0, 20.0), Arc(20.0, 20.0, false, true, 40.0, 20.0), Arc(20.0, 20.0, false, true, 0.0, 20.0), Close];

/// The H, drawn as lines.
const HISTORY_H: &[Seg] = &[Move(15.0, 12.0), Line(15.0, 28.0), Move(25.0, 12.0), Line(25.0, 28.0), Move(15.0, 20.0), Line(25.0, 20.0)];

const DESTROY: &[Seg] = &[Move(2.0, 2.0), Line(30.0, 30.0), Move(30.0, 2.0), Line(2.0, 30.0)];

const PROVIDED_BALL: &[Seg] = &[Move(49.0, 12.0), Arc(11.0, 11.0, false, true, 71.0, 12.0), Arc(11.0, 11.0, false, true, 49.0, 12.0), Close];

const PROVIDED_STICK: &[Seg] = &[Move(0.0, 12.0), Line(49.0, 12.0)];

const REQUIRED: &[Seg] = &[Move(0.0, 16.0), Line(48.5, 16.0), Move(64.0, 0.5), Arc(15.5, 15.5, false, false, 64.0, 31.5)];

const SHAPES: &[ShapeDef] = &[
    ShapeDef {
        id: "uml.class",
        name: "Class",
        words: "type object oop fields methods",
        width: 160.0,
        height: 112.0,
        outline: CLASS_BOX,
        label: Label::Centred(Rect { x: 0.0, y: 0.0, w: 160.0, h: 112.0 }),
        pins: &sides(160.0, 112.0),
        sections: Some(Sections::TITLED),
        starting_text: "ClassName\n---\n+ field: Type\n---\n+ method()",
        ..ShapeDef::DEFAULT
    },
    ShapeDef {
        id: "uml.interface",
        name: "Interface",
        words: "protocol contract trait api",
        width: 148.0,
        height: 104.0,
        outline: SECTION_BOX,
        label: Label::Centred(Rect { x: 0.0, y: 0.0, w: 148.0, h: 104.0 }),
        pins: &sides(148.0, 104.0),
        sections: Some(Sections::TITLED),
        starting_text: "«interface»\nName\n---\n+ method()",
        ..ShapeDef::DEFAULT
    },
    ShapeDef {
        id: "uml.enumeration",
        name: "Enumeration",
        words: "enum values constants literals",
        width: 164.0,
        height: 104.0,
        outline: ENUMERATION_BOX,
        label: Label::Centred(Rect { x: 0.0, y: 0.0, w: 164.0, h: 104.0 }),
        pins: &sides(164.0, 104.0),
        sections: Some(Sections::TITLED),
        starting_text: "«enumeration»\nName\n---\nVALUE",
        ..ShapeDef::DEFAULT
    },
    ShapeDef {
        id: "uml.object",
        name: "Object",
        words: "instance value snapshot",
        width: 144.0,
        height: 76.0,
        outline: OBJECT_BOX,
        label: Label::Centred(Rect { x: 0.0, y: 0.0, w: 144.0, h: 76.0 }),
        pins: &sides(144.0, 76.0),
        sections: Some(Sections::TITLED),
        starting_text: "name: Class\n---\nfield = value",
        underline: true,
        ..ShapeDef::DEFAULT
    },
    ShapeDef {
        id: "uml.package",
        name: "Package",
        words: "folder namespace module group",
        width: 144.0,
        height: 92.0,
        outline: PACKAGE,
        lines: &[Move(0.0, 18.0), Line(58.0, 18.0)],
        label: Label::Centred(Rect { x: 0.0, y: 18.0, w: 144.0, h: 74.0 }),
        label_top: true,
        fixed_x: &[(0.0, 58.0)],
        fixed_y: &[(0.0, 18.0)],
        pins: &[pin(101.0, 18.0, Side::Top), pin(144.0, 55.0, Side::Right), pin(72.0, 92.0, Side::Bottom), pin(0.0, 55.0, Side::Left)],
        frame: true,
        ..ShapeDef::DEFAULT
    },
    ShapeDef {
        id: "uml.component",
        name: "Component",
        words: "module service library part",
        width: 144.0,
        height: 76.0,
        outline: COMPONENT_BOX,
        lines: COMPONENT_ICON,
        details: COMPONENT_LUGS,
        label: Label::Centred(Rect { x: 0.0, y: 0.0, w: 128.0, h: 76.0 }),
        fixed_x: &[(113.0, 144.0)],
        fixed_y: &[(0.0, 27.0)],
        pins: &sides(144.0, 76.0),
        ..ShapeDef::DEFAULT
    },
    ShapeDef {
        id: "uml.node",
        name: "Node",
        words: "server device machine host deployment hardware",
        width: 144.0,
        height: 92.0,
        outline: NODE,
        lines: NODE_EDGES,
        label: Label::Centred(Rect { x: 0.0, y: 16.0, w: 128.0, h: 76.0 }),
        fixed_x: &[(128.0, 144.0)],
        fixed_y: &[(0.0, 16.0)],
        pins: &[pin(72.0, 0.0, Side::Top), pin(144.0, 46.0, Side::Right), pin(72.0, 92.0, Side::Bottom), pin(0.0, 46.0, Side::Left)],
        ..ShapeDef::DEFAULT
    },
    ShapeDef {
        id: "uml.artifact",
        name: "Artifact",
        words: "file document binary deployment build output",
        width: 144.0,
        height: 72.0,
        outline: ARTIFACT_BOX,
        lines: ARTIFACT_ICON,
        label: Label::Centred(Rect { x: 0.0, y: 0.0, w: 124.0, h: 72.0 }),
        fixed_x: &[(120.0, 144.0)],
        fixed_y: &[(0.0, 28.0)],
        pins: &sides(144.0, 72.0),
        ..ShapeDef::DEFAULT
    },
    ShapeDef {
        id: "uml.actor",
        name: "Actor",
        words: "use case user person stick figure role",
        width: 48.0,
        height: 84.0,
        outline: ACTOR_HEAD,
        lines: ACTOR_BODY,
        label: Label::Below,
        pins: &[pin(24.0, 1.0, Side::Top), pin(46.0, 34.0, Side::Right), pin(2.0, 34.0, Side::Left)],
        pins_only: true,
        attach_box: true,
        ..ShapeDef::DEFAULT
    },
    ShapeDef {
        id: "uml.use-case",
        name: "Use case",
        words: "oval ellipse goal scenario",
        width: 144.0,
        height: 76.0,
        outline: USE_CASE,
        label: Label::Centred(Rect { x: 21.0, y: 11.0, w: 102.0, h: 54.0 }),
        pins: &sides(144.0, 76.0),
        ..ShapeDef::DEFAULT
    },
    ShapeDef {
        id: "uml.system-boundary",
        name: "System boundary",
        words: "use case subject scope container frame",
        width: 320.0,
        height: 400.0,
        outline: BOUNDARY,
        label: Label::Centred(Rect { x: 0.0, y: 0.0, w: 320.0, h: 400.0 }),
        label_top: true,
        pins: &sides(320.0, 400.0),
        no_fill: true,
        frame: true,
        ..ShapeDef::DEFAULT
    },
    ShapeDef {
        id: "uml.lifeline",
        name: "Lifeline",
        words: "sequence participant actor message",
        width: 160.0,
        height: 320.0,
        outline: LIFELINE_HEAD_BOX,
        lines: LIFELINE_LINE,
        label: Label::Centred(Rect { x: 0.0, y: 0.0, w: 160.0, h: 44.0 }),
        fixed_y: &[(0.0, 44.0)],
        pins: &[pin(80.0, 0.0, Side::Top), pin(160.0, 22.0, Side::Right), pin(80.0, 182.0, Side::Right), pin(0.0, 22.0, Side::Left)],
        own_label_sizing: true,
        dashed_lines: true,
        crossable: true,
        level_pins: true,
        lifeline: true,
        ..ShapeDef::DEFAULT
    },
    ShapeDef {
        id: "uml.activation",
        name: "Activation bar",
        words: "sequence execution bar call",
        width: 16.0,
        height: 92.0,
        outline: ACTIVATION,
        pins: &sides(16.0, 92.0),
        crossable: true,
        level_pins: true,
        ..ShapeDef::DEFAULT
    },
    ShapeDef {
        id: "uml.fragment",
        name: "Fragment",
        words: "sequence combined alt opt loop par frame",
        width: 320.0,
        height: 240.0,
        outline: FRAGMENT,
        label: Label::Centred(Rect { x: 0.0, y: 0.0, w: 320.0, h: 240.0 }),
        pins: &sides(320.0, 240.0),
        sections: Some(Sections::LEFT),
        section_look: SectionLook::Fragment,
        starting_text: "alt\n[condition]\n\n\n---\n[else]",
        no_fill: true,
        frame: true,
        ..ShapeDef::DEFAULT
    },
    ShapeDef {
        id: "uml.state",
        name: "State",
        words: "state machine activity action status",
        width: 136.0,
        height: 60.0,
        outline: STATE,
        label: Label::Centred(Rect { x: 0.0, y: 0.0, w: 136.0, h: 60.0 }),
        fixed_x: &[(0.0, 18.0), (118.0, 136.0)],
        fixed_y: &[(0.0, 18.0), (42.0, 60.0)],
        pins: &sides(136.0, 60.0),
        ..ShapeDef::DEFAULT
    },
    ShapeDef {
        id: "uml.composite-state",
        name: "Composite state",
        words: "state machine nested region superstate frame",
        width: 320.0,
        height: 240.0,
        outline: COMPOSITE,
        label: Label::Centred(Rect { x: 0.0, y: 0.0, w: 320.0, h: 240.0 }),
        fixed_x: &[(0.0, 16.0), (304.0, 320.0)],
        fixed_y: &[(0.0, 16.0), (224.0, 240.0)],
        pins: &sides(320.0, 240.0),
        sections: Some(Sections { first: LabelAlign::Middle, rest: LabelAlign::Start }),
        section_look: SectionLook::Banded,
        no_fill: true,
        frame: true,
        ..ShapeDef::DEFAULT
    },
    ShapeDef {
        id: "uml.start",
        name: "Start",
        words: "state activity initial begin dot",
        width: 28.0,
        height: 28.0,
        outline: START,
        details: START,
        pins: &sides(28.0, 28.0),
        ..ShapeDef::DEFAULT
    },
    ShapeDef {
        id: "uml.end",
        name: "End",
        words: "state activity final stop",
        width: 32.0,
        height: 32.0,
        outline: END_RING,
        details: END_DOT,
        pins: &[pin(16.0, 1.0, Side::Top), pin(31.0, 16.0, Side::Right), pin(16.0, 31.0, Side::Bottom), pin(1.0, 16.0, Side::Left)],
        ..ShapeDef::DEFAULT
    },
    ShapeDef {
        id: "uml.fork",
        name: "Fork / join",
        words: "activity fork join bar synchronise parallel",
        width: 128.0,
        height: 8.0,
        outline: FORK,
        details: FORK,
        pins: &[pin(24.0, 0.0, Side::Top), pin(104.0, 0.0, Side::Top), pin(24.0, 8.0, Side::Bottom), pin(104.0, 8.0, Side::Bottom)],
        ..ShapeDef::DEFAULT
    },
    ShapeDef {
        id: "uml.choice",
        name: "Choice",
        words: "state activity decision branch diamond merge",
        width: 48.0,
        height: 48.0,
        outline: CHOICE,
        pins: &sides(48.0, 48.0),
        ..ShapeDef::DEFAULT
    },
    ShapeDef {
        id: "uml.history",
        name: "History",
        words: "state machine h resume",
        width: 40.0,
        height: 40.0,
        outline: HISTORY,
        lines: HISTORY_H,
        pins: &sides(40.0, 40.0),
        ..ShapeDef::DEFAULT
    },
    ShapeDef {
        id: "uml.destroy",
        name: "Destroy",
        words: "sequence delete destruction cross x",
        width: 32.0,
        height: 32.0,
        heavy: DESTROY,
        pins: &[pin(16.0, 16.0, Side::Top)],
        pins_only: true,
        crossable: true,
        ..ShapeDef::DEFAULT
    },
    ShapeDef {
        id: "uml.provided",
        name: "Provided interface",
        words: "component lollipop ball",
        width: 72.0,
        height: 24.0,
        outline: PROVIDED_BALL,
        lines: PROVIDED_STICK,
        label: Label::Below,
        fixed_x: &[(49.0, 72.0)],
        fixed_y: &[(1.0, 23.0)],
        pins: &[pin(0.0, 12.0, Side::Left), pin(71.0, 12.0, Side::Right)],
        pins_only: true,
        ..ShapeDef::DEFAULT
    },
    ShapeDef {
        id: "uml.required",
        name: "Required interface",
        words: "component socket",
        width: 64.0,
        height: 32.0,
        lines: REQUIRED,
        label: Label::Below,
        fixed_x: &[(48.0, 64.0)],
        fixed_y: &[(0.5, 31.5)],
        pins: &[pin(0.0, 16.0, Side::Left), pin(48.5, 16.0, Side::Right)],
        pins_only: true,
        ..ShapeDef::DEFAULT
    },
];
