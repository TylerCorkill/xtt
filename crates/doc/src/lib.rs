//! xtt-doc — the shared, I/O-free whiteboard document model.
//!
//! Compiled into BOTH the server (native) and the client (wasm32), so every
//! participant computes byte-identical state from the same ops.
//!
//! Consistency model: each element field is a last-writer-wins register stamped
//! with a [`Stamp`] (lamport clock, client id). Applying ops is commutative,
//! associative and idempotent, so any delivery order converges.
//!
//! OWNER: Eng 2 (sync & doc model). Public API changes must be announced to the team.

pub mod zindex;

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use uuid::Uuid;

/// Randomly chosen per browser session (persisted in sessionStorage); 0 is reserved for the server.
pub type ClientId = u64;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ElementId(pub Uuid);

impl ElementId {
    pub fn new() -> Self {
        Self(Uuid::now_v7())
    }
}

impl Default for ElementId {
    fn default() -> Self {
        Self::new()
    }
}

/// Total order used for LWW conflict resolution: higher lamport wins, ties broken by client id.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Stamp {
    pub lamport: u64,
    pub client: ClientId,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

/// RGBA, 0-255. Alpha 0 = transparent (e.g. no fill).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Color(pub [u8; 4]);

impl Color {
    pub const TRANSPARENT: Color = Color([0, 0, 0, 0]);
    pub const BLACK: Color = Color([30, 30, 30, 255]);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ElementKind {
    Rectangle,
    Ellipse,
    Diamond,
    Line,
    Arrow,
    Freehand,
    Text,
    Sticky,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum StrokeStyle {
    #[default]
    Solid,
    Dashed,
    Dotted,
}

/// World-space placement. (x, y) is the top-left of the unrotated bounding box;
/// rotation (radians) is about the box center. For Line/Arrow/Freehand, `points`
/// are relative to (x, y) and w/h is their bounding box.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Transform {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub rotation: f32,
}

/// Arrow endpoints optionally attached to other elements.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bindings {
    pub start: Option<ElementId>,
    pub end: Option<ElementId>,
}

/// One LWW-able field and its new value.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Field {
    Transform(Transform),
    Points(Vec<Point>),
    Text(String),
    StrokeColor(Color),
    FillColor(Color),
    StrokeWidth(f32),
    StrokeStyle(StrokeStyle),
    Opacity(f32),
    FontSize(f32),
    /// Fractional index string; elements are drawn in ascending (z, id) order.
    Z(String),
    Locked(bool),
    Bindings(Bindings),
    /// Tombstone. Deleted elements are kept so late ops still converge.
    Deleted(bool),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum FieldTag {
    Transform,
    Points,
    Text,
    StrokeColor,
    FillColor,
    StrokeWidth,
    StrokeStyle,
    Opacity,
    FontSize,
    Z,
    Locked,
    Bindings,
    Deleted,
}

impl Field {
    pub fn tag(&self) -> FieldTag {
        match self {
            Field::Transform(_) => FieldTag::Transform,
            Field::Points(_) => FieldTag::Points,
            Field::Text(_) => FieldTag::Text,
            Field::StrokeColor(_) => FieldTag::StrokeColor,
            Field::FillColor(_) => FieldTag::FillColor,
            Field::StrokeWidth(_) => FieldTag::StrokeWidth,
            Field::StrokeStyle(_) => FieldTag::StrokeStyle,
            Field::Opacity(_) => FieldTag::Opacity,
            Field::FontSize(_) => FieldTag::FontSize,
            Field::Z(_) => FieldTag::Z,
            Field::Locked(_) => FieldTag::Locked,
            Field::Bindings(_) => FieldTag::Bindings,
            Field::Deleted(_) => FieldTag::Deleted,
        }
    }
}

/// Materialized element state (what the renderer and tools read).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Element {
    pub id: ElementId,
    pub kind: ElementKind,
    pub transform: Transform,
    pub points: Vec<Point>,
    pub text: String,
    pub stroke_color: Color,
    pub fill_color: Color,
    pub stroke_width: f32,
    pub stroke_style: StrokeStyle,
    pub opacity: f32,
    pub font_size: f32,
    pub z: String,
    pub locked: bool,
    pub bindings: Bindings,
    pub deleted: bool,
    /// Per-field winning stamp. Fields absent here have never been written.
    pub stamps: HashMap<FieldTag, Stamp>,
}

impl Element {
    pub fn new(id: ElementId, kind: ElementKind) -> Self {
        Self {
            id,
            kind,
            transform: Transform::default(),
            points: Vec::new(),
            text: String::new(),
            stroke_color: Color::BLACK,
            fill_color: Color::TRANSPARENT,
            stroke_width: 2.0,
            stroke_style: StrokeStyle::Solid,
            opacity: 1.0,
            font_size: 20.0,
            z: String::new(),
            locked: false,
            bindings: Bindings::default(),
            deleted: false,
            stamps: HashMap::new(),
        }
    }

    /// Current value of a field, for building inverse ops (undo).
    pub fn get(&self, tag: FieldTag) -> Field {
        match tag {
            FieldTag::Transform => Field::Transform(self.transform),
            FieldTag::Points => Field::Points(self.points.clone()),
            FieldTag::Text => Field::Text(self.text.clone()),
            FieldTag::StrokeColor => Field::StrokeColor(self.stroke_color),
            FieldTag::FillColor => Field::FillColor(self.fill_color),
            FieldTag::StrokeWidth => Field::StrokeWidth(self.stroke_width),
            FieldTag::StrokeStyle => Field::StrokeStyle(self.stroke_style),
            FieldTag::Opacity => Field::Opacity(self.opacity),
            FieldTag::FontSize => Field::FontSize(self.font_size),
            FieldTag::Z => Field::Z(self.z.clone()),
            FieldTag::Locked => Field::Locked(self.locked),
            FieldTag::Bindings => Field::Bindings(self.bindings),
            FieldTag::Deleted => Field::Deleted(self.deleted),
        }
    }

    fn write(&mut self, field: Field) {
        match field {
            Field::Transform(v) => self.transform = v,
            Field::Points(v) => self.points = v,
            Field::Text(v) => self.text = v,
            Field::StrokeColor(v) => self.stroke_color = v,
            Field::FillColor(v) => self.fill_color = v,
            Field::StrokeWidth(v) => self.stroke_width = v,
            Field::StrokeStyle(v) => self.stroke_style = v,
            Field::Opacity(v) => self.opacity = v,
            Field::FontSize(v) => self.font_size = v,
            Field::Z(v) => self.z = v,
            Field::Locked(v) => self.locked = v,
            Field::Bindings(v) => self.bindings = v,
            Field::Deleted(v) => self.deleted = v,
        }
    }
}

/// The unit of change sent over the wire and stored in the op log.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Op {
    /// Create an element with initial fields (all stamped with `stamp`).
    /// Re-applying a Create for an existing id merges field-by-field.
    Create {
        id: ElementId,
        kind: ElementKind,
        stamp: Stamp,
        fields: Vec<Field>,
    },
    /// Set one field (LWW).
    Set {
        id: ElementId,
        stamp: Stamp,
        field: Field,
    },
}

impl Op {
    pub fn id(&self) -> ElementId {
        match self {
            Op::Create { id, .. } | Op::Set { id, .. } => *id,
        }
    }
    pub fn stamp(&self) -> Stamp {
        match self {
            Op::Create { stamp, .. } | Op::Set { stamp, .. } => *stamp,
        }
    }
}

/// Result of applying an op, so callers (spatial index, renderer) can react.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Applied {
    /// At least one field changed.
    Changed(ElementId),
    /// Op lost every LWW comparison or was a duplicate.
    NoOp,
    /// Set for an unknown element id (should not happen with server ordering).
    UnknownElement(ElementId),
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Document {
    elements: HashMap<ElementId, Element>,
    /// Highest lamport observed; local stamps are always issued above it.
    clock: u64,
}

impl Document {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn from_elements(elements: Vec<Element>) -> Self {
        let mut doc = Self::new();
        for e in elements {
            for s in e.stamps.values() {
                doc.clock = doc.clock.max(s.lamport);
            }
            doc.elements.insert(e.id, e);
        }
        doc
    }

    /// Issue a fresh stamp for a local edit.
    pub fn next_stamp(&mut self, client: ClientId) -> Stamp {
        self.clock += 1;
        Stamp { lamport: self.clock, client }
    }

    pub fn apply(&mut self, op: &Op) -> Applied {
        let stamp = op.stamp();
        self.clock = self.clock.max(stamp.lamport);
        match op {
            Op::Create { id, kind, fields, .. } => {
                let el = self
                    .elements
                    .entry(*id)
                    .or_insert_with(|| Element::new(*id, *kind));
                let mut changed = false;
                for f in fields {
                    changed |= set_field(el, stamp, f.clone());
                }
                if changed { Applied::Changed(*id) } else { Applied::NoOp }
            }
            Op::Set { id, field, .. } => match self.elements.get_mut(id) {
                None => Applied::UnknownElement(*id),
                Some(el) => {
                    if set_field(el, stamp, field.clone()) {
                        Applied::Changed(*id)
                    } else {
                        Applied::NoOp
                    }
                }
            },
        }
    }

    pub fn get(&self, id: ElementId) -> Option<&Element> {
        self.elements.get(&id)
    }

    /// All elements including tombstones (for snapshots).
    pub fn all(&self) -> impl Iterator<Item = &Element> {
        self.elements.values()
    }

    /// Live (non-deleted) elements in paint order: ascending (z, id).
    pub fn visible_sorted(&self) -> Vec<&Element> {
        let mut v: Vec<&Element> = self.elements.values().filter(|e| !e.deleted).collect();
        v.sort_by(|a, b| a.z.cmp(&b.z).then(a.id.cmp(&b.id)));
        v
    }

    /// Highest z among live elements, for placing new elements on top.
    pub fn top_z(&self) -> Option<&str> {
        self.elements
            .values()
            .filter(|e| !e.deleted)
            .map(|e| e.z.as_str())
            .max()
    }

    pub fn len(&self) -> usize {
        self.elements.len()
    }

    pub fn is_empty(&self) -> bool {
        self.elements.is_empty()
    }
}

fn set_field(el: &mut Element, stamp: Stamp, field: Field) -> bool {
    let tag = field.tag();
    match el.stamps.get(&tag) {
        Some(cur) if *cur >= stamp => false,
        _ => {
            el.stamps.insert(tag, stamp);
            el.write(field);
            true
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lww_converges_regardless_of_order() {
        let id = ElementId::new();
        let create = Op::Create {
            id,
            kind: ElementKind::Rectangle,
            stamp: Stamp { lamport: 1, client: 1 },
            fields: vec![Field::Opacity(1.0)],
        };
        let a = Op::Set { id, stamp: Stamp { lamport: 2, client: 1 }, field: Field::Opacity(0.5) };
        let b = Op::Set { id, stamp: Stamp { lamport: 2, client: 2 }, field: Field::Opacity(0.2) };

        let mut d1 = Document::new();
        for op in [&create, &a, &b] {
            d1.apply(op);
        }
        let mut d2 = Document::new();
        for op in [&create, &b, &a] {
            d2.apply(op);
        }
        assert_eq!(d1.get(id).unwrap().opacity, 0.2);
        assert_eq!(d1.get(id), d2.get(id));
    }
}
