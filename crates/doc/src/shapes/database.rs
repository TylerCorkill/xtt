//! Database shapes: a table, and Chen's entity-relationship shapes. Outlines and points are
//! the mock's "Databases" board; attributes and relationships are larger than there, so that
//! a one-line label fits at 20 px.

use super::Seg::{self, Arc, Close, Line, Move};
use super::{Label, Pack, Pin, Rect, SectionLook, Sections, ShapeDef, Side};

pub const PACK: Pack = Pack { id: "db", name: "Databases", shapes: SHAPES };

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

const TABLE_BOX: &[Seg] = &[Move(2.0, 0.0), Line(174.0, 0.0), Arc(2.0, 2.0, false, true, 176.0, 2.0), Line(176.0, 126.0), Arc(2.0, 2.0, false, true, 174.0, 128.0), Line(2.0, 128.0), Arc(2.0, 2.0, false, true, 0.0, 126.0), Line(0.0, 2.0), Arc(2.0, 2.0, false, true, 2.0, 0.0), Close];

const ENTITY_BOX: &[Seg] = &[Move(2.0, 0.0), Line(134.0, 0.0), Arc(2.0, 2.0, false, true, 136.0, 2.0), Line(136.0, 58.0), Arc(2.0, 2.0, false, true, 134.0, 60.0), Line(2.0, 60.0), Arc(2.0, 2.0, false, true, 0.0, 58.0), Line(0.0, 2.0), Arc(2.0, 2.0, false, true, 2.0, 0.0), Close];

/// 5 units in.
const ENTITY_INNER: &[Seg] = &[Move(5.0, 5.0), Line(131.0, 5.0), Line(131.0, 55.0), Line(5.0, 55.0), Close];

const RELATIONSHIP_BOX: &[Seg] = &[Move(88.0, 0.0), Line(176.0, 56.0), Line(88.0, 112.0), Line(0.0, 56.0), Close];

/// Parallel to the outline, about 6 units in.
const RELATIONSHIP_INNER: &[Seg] = &[Move(88.0, 6.7), Line(165.5, 56.0), Line(88.0, 105.3), Line(10.5, 56.0), Close];

const ATTRIBUTE_OVAL: &[Seg] = &[Move(0.0, 36.0), Arc(62.0, 36.0, false, true, 124.0, 36.0), Arc(62.0, 36.0, false, true, 0.0, 36.0), Close];

/// 5 units in.
const ATTRIBUTE_INNER: &[Seg] = &[Move(5.0, 36.0), Arc(57.0, 31.0, false, true, 119.0, 36.0), Arc(57.0, 31.0, false, true, 5.0, 36.0), Close];

const SHAPES: &[ShapeDef] = &[
    ShapeDef {
        id: "db.table",
        name: "Table",
        words: "schema crow foot columns relation sql rows",
        width: 176.0,
        height: 128.0,
        outline: TABLE_BOX,
        label: Label::Centred(Rect { x: 0.0, y: 0.0, w: 176.0, h: 128.0 }),
        pins: &sides(176.0, 128.0),
        sections: Some(Sections::TITLED),
        section_look: SectionLook::Table,
        starting_text: "table\n---\nPK id\nFK other_id\nname",
        ..ShapeDef::DEFAULT
    },
    ShapeDef {
        id: "db.entity",
        name: "Entity",
        words: "er erd chen crow foot",
        width: 136.0,
        height: 60.0,
        outline: ENTITY_BOX,
        label: Label::Centred(Rect { x: 0.0, y: 0.0, w: 136.0, h: 60.0 }),
        pins: &sides(136.0, 60.0),
        ..ShapeDef::DEFAULT
    },
    ShapeDef {
        id: "db.weak-entity",
        name: "Weak entity",
        words: "er erd chen double",
        width: 136.0,
        height: 60.0,
        lines: ENTITY_INNER,
        fixed_x: &[(0.0, 5.0), (131.0, 136.0)],
        fixed_y: &[(0.0, 5.0), (55.0, 60.0)],
        outline: ENTITY_BOX,
        label: Label::Centred(Rect { x: 0.0, y: 0.0, w: 136.0, h: 60.0 }),
        pins: &sides(136.0, 60.0),
        ..ShapeDef::DEFAULT
    },
    ShapeDef {
        id: "db.relationship",
        name: "Relationship",
        words: "er erd chen diamond",
        width: 176.0,
        height: 112.0,
        outline: RELATIONSHIP_BOX,
        label: Label::Centred(Rect { x: 33.0, y: 34.0, w: 110.0, h: 44.0 }),
        pins: &sides(176.0, 112.0),
        ..ShapeDef::DEFAULT
    },
    ShapeDef {
        id: "db.identifying",
        name: "Identifying relationship",
        words: "er erd chen diamond double weak",
        width: 176.0,
        height: 112.0,
        lines: RELATIONSHIP_INNER,
        outline: RELATIONSHIP_BOX,
        label: Label::Centred(Rect { x: 33.0, y: 34.0, w: 110.0, h: 44.0 }),
        pins: &sides(176.0, 112.0),
        ..ShapeDef::DEFAULT
    },
    ShapeDef {
        id: "db.attribute",
        name: "Attribute",
        words: "er erd chen oval field column",
        width: 124.0,
        height: 72.0,
        outline: ATTRIBUTE_OVAL,
        label: Label::Centred(Rect { x: 7.0, y: 14.0, w: 110.0, h: 44.0 }),
        pins: &sides(124.0, 72.0),
        ..ShapeDef::DEFAULT
    },
    ShapeDef {
        id: "db.key",
        name: "Key attribute",
        words: "er chen primary underline oval",
        width: 124.0,
        height: 72.0,
        underline: true,
        outline: ATTRIBUTE_OVAL,
        label: Label::Centred(Rect { x: 7.0, y: 14.0, w: 110.0, h: 44.0 }),
        pins: &sides(124.0, 72.0),
        ..ShapeDef::DEFAULT
    },
    ShapeDef {
        id: "db.multivalued",
        name: "Multivalued attribute",
        words: "er erd chen double oval",
        width: 124.0,
        height: 72.0,
        lines: ATTRIBUTE_INNER,
        outline: ATTRIBUTE_OVAL,
        label: Label::Centred(Rect { x: 7.0, y: 14.0, w: 110.0, h: 44.0 }),
        pins: &sides(124.0, 72.0),
        ..ShapeDef::DEFAULT
    },
];
