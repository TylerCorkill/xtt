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

pub mod geom;
pub mod oklab;
pub mod ops;
pub mod shape_text;
pub mod shapes;
pub mod title;
mod stamps;
#[cfg(any(test, feature = "testing"))]
pub mod testing;
pub mod validate;
pub mod zindex;

pub use stamps::{DocumentV2, DocumentV3, FIELD_COUNT, Stamps};
pub use validate::ValidationError;

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;
use uuid::Uuid;

/// Keyed by element id. foldhash rather than std's SipHash: much faster on 16-byte keys, and
/// still randomly seeded per process, since ids are client-chosen (hash flooding).
type ElementMap = HashMap<ElementId, Arc<Element>, foldhash::fast::RandomState>;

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

/// `kind_stamp` of a placeholder element (Sets seen, no Create yet). Below every real
/// stamp (real lamports start at 1), so any Create wins over it.
pub const PLACEHOLDER_STAMP: Stamp = Stamp { lamport: 0, client: u64::MAX };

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

/// Serialized (postcard) by variant index: append new kinds, never reorder, so stored
/// snapshots and op logs keep decoding.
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
    /// Rectangle with corners rounded by [`geom::round_rect_radius`].
    RoundedRectangle,
    /// A catalogue shape, named by [`Element::shape`].
    Shape,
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

/// The decoration at one end of an arrow. Serialized by variant index: append new head
/// styles, never reorder.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Arrowhead {
    #[default]
    None,
    /// Open two-line head.
    Arrow,
    FilledTriangle,
    OpenTriangle,
    FilledDiamond,
    OpenDiamond,
    Circle,
    Bar,
    /// Crow's foot "exactly one": two bars.
    ExactlyOne,
    /// Crow's foot "zero or one": a bar and a circle.
    ZeroOrOne,
    /// Crow's foot "one or many": the foot and a bar.
    OneOrMany,
    /// Crow's foot "zero or many": the foot and a circle.
    ZeroOrMany,
}

impl Arrowhead {
    /// Every head, in variant order.
    pub const ALL: [Arrowhead; 12] = [
        Arrowhead::None,
        Arrowhead::Arrow,
        Arrowhead::FilledTriangle,
        Arrowhead::OpenTriangle,
        Arrowhead::FilledDiamond,
        Arrowhead::OpenDiamond,
        Arrowhead::Circle,
        Arrowhead::Bar,
        Arrowhead::ExactlyOne,
        Arrowhead::ZeroOrOne,
        Arrowhead::OneOrMany,
        Arrowhead::ZeroOrMany,
    ];
}

/// Arrowheads at each end of an arrow. The default, an end head only, is how arrows looked
/// before the field existed, so arrows that never wrote it keep their look.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Arrowheads {
    pub start: Arrowhead,
    pub end: Arrowhead,
}

impl Arrowheads {
    pub const NONE: Arrowheads = Arrowheads { start: Arrowhead::None, end: Arrowhead::None };
    pub const START: Arrowheads = Arrowheads { start: Arrowhead::Arrow, end: Arrowhead::None };
    pub const END: Arrowheads = Arrowheads { start: Arrowhead::None, end: Arrowhead::Arrow };
    pub const BOTH: Arrowheads = Arrowheads { start: Arrowhead::Arrow, end: Arrowhead::Arrow };
}

impl Default for Arrowheads {
    fn default() -> Self {
        Arrowheads::END
    }
}

/// How an arrow's path runs between its ends. Serialized by variant index: append only.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Routing {
    /// The default, so arrows saved before the field existed stay as they were.
    #[default]
    Straight,
    Elbow,
}

/// Where each end of an arrow is pinned on the shape it is bound to: fractions of the shape's
/// unrotated box, (0, 0) top-left and (1, 1) bottom-right. `None`: not pinned.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Anchors {
    pub start: Option<Point>,
    pub end: Option<Point>,
}

/// One LWW-able field and its new value. Serialized (postcard, in ops) by variant index:
/// append new fields, never reorder, so stored op logs keep decoding.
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
    /// Arrow heads (meaningful for `ElementKind::Arrow` only).
    Arrowheads(Arrowheads),
    /// Path style (meaningful for `ElementKind::Arrow` only).
    Routing(Routing),
    /// Bends placed by hand, in order from start to end. Board positions, unlike `Points`,
    /// which are relative to the element. Empty: the path is automatic. Written together with
    /// `Transform` and `Points`, so the later change to a path wins as a whole.
    Waypoints(Vec<Point>),
    /// Pinned ends.
    Anchors(Anchors),
    /// Catalogue id of an `ElementKind::Shape`, such as `uml.class`.
    Shape(String),
}

/// Discriminants index [`Stamps`] and its packed masks: append new tags, never reorder.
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
    Arrowheads,
    Routing,
    Waypoints,
    Anchors,
    Shape,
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
            Field::Arrowheads(_) => FieldTag::Arrowheads,
            Field::Routing(_) => FieldTag::Routing,
            Field::Waypoints(_) => FieldTag::Waypoints,
            Field::Anchors(_) => FieldTag::Anchors,
            Field::Shape(_) => FieldTag::Shape,
        }
    }
}

/// Materialized element state (what the renderer and tools read). Serde: see `stamps.rs`.
#[derive(Clone, Debug, PartialEq)]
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
    pub arrowheads: Arrowheads,
    pub routing: Routing,
    /// See [`Field::Waypoints`].
    pub waypoints: Vec<Point>,
    pub anchors: Anchors,
    /// See [`Field::Shape`]; empty for other kinds.
    pub shape: String,
    pub deleted: bool,
    /// Per-field winning stamp. Fields absent here have never been written.
    pub stamps: Stamps,
    /// Stamp of the Create that decided `kind` (highest wins, so duplicate/conflicting
    /// Creates for one id still converge).
    pub kind_stamp: Stamp,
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
            arrowheads: Arrowheads::default(),
            routing: Routing::default(),
            waypoints: Vec::new(),
            anchors: Anchors::default(),
            shape: String::new(),
            deleted: false,
            stamps: Stamps::default(),
            kind_stamp: Stamp::default(),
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
            FieldTag::Arrowheads => Field::Arrowheads(self.arrowheads),
            FieldTag::Routing => Field::Routing(self.routing),
            FieldTag::Waypoints => Field::Waypoints(self.waypoints.clone()),
            FieldTag::Anchors => Field::Anchors(self.anchors),
            FieldTag::Shape => Field::Shape(self.shape.clone()),
        }
    }

    /// Every field tag, in declaration order.
    pub const ALL_TAGS: [FieldTag; FIELD_COUNT] = [
        FieldTag::Transform,
        FieldTag::Points,
        FieldTag::Text,
        FieldTag::StrokeColor,
        FieldTag::FillColor,
        FieldTag::StrokeWidth,
        FieldTag::StrokeStyle,
        FieldTag::Opacity,
        FieldTag::FontSize,
        FieldTag::Z,
        FieldTag::Locked,
        FieldTag::Bindings,
        FieldTag::Deleted,
        FieldTag::Arrowheads,
        FieldTag::Routing,
        FieldTag::Waypoints,
        FieldTag::Anchors,
        FieldTag::Shape,
    ];

    /// All current field values (e.g. to duplicate an element).
    pub fn fields(&self) -> Vec<Field> {
        Self::ALL_TAGS.iter().map(|t| self.get(*t)).collect()
    }

    /// Only Sets have arrived for this id, no Create yet. Hidden (`deleted` reads true
    /// unless an early `Deleted(false)` Set arrived), excluded from every live query.
    pub fn is_placeholder(&self) -> bool {
        self.kind_stamp == PLACEHOLDER_STAMP
    }

    /// Created and not deleted.
    pub fn is_live(&self) -> bool {
        !self.deleted && !self.is_placeholder()
    }

    pub fn is_filled(&self) -> bool {
        self.fill_color.0[3] > 0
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
            Field::Arrowheads(v) => self.arrowheads = v,
            Field::Routing(v) => self.routing = v,
            Field::Waypoints(v) => self.waypoints = v,
            Field::Anchors(v) => self.anchors = v,
            Field::Shape(v) => self.shape = v,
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

/// Serde: see `stamps.rs`.
///
/// Elements are held behind `Arc` so cloning a `Document` is cheap (one refcount bump per
/// element): the server snapshots a clone off its actor thread. Mutation goes through
/// `Arc::make_mut`, which copies an element only while such a clone still shares it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Document {
    elements: ElementMap,
    /// Highest lamport observed; local stamps are always issued above it.
    clock: u64,
}

impl Document {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn from_elements(elements: Vec<Element>) -> Self {
        Self::from_parts(elements, 0)
    }

    /// Elements plus a saved lamport clock (the clock is at least the highest stamp).
    pub fn from_parts(elements: Vec<Element>, clock: u64) -> Self {
        let mut doc = Self { elements: ElementMap::with_capacity_and_hasher(elements.len(), Default::default()), clock };
        doc.restore(elements);
        doc
    }

    /// Full materialized state (including tombstones), sorted by id so equal
    /// documents produce identical snapshots.
    pub fn snapshot(&self) -> Vec<Element> {
        self.snapshot_refs().into_iter().cloned().collect()
    }

    /// [`Self::snapshot`] without copying: borrowed elements sorted by id. Serializes
    /// exactly like `snapshot()`.
    pub fn snapshot_refs(&self) -> Vec<&Element> {
        let mut v: Vec<&Element> = self.all().collect();
        v.sort_unstable_by_key(|e| e.id);
        v
    }

    /// Replace the state with `elements` (e.g. a server snapshot). The lamport clock
    /// never moves backwards, so stamps issued afterwards still beat earlier local ones.
    pub fn restore(&mut self, elements: Vec<Element>) {
        self.elements.clear();
        self.elements.reserve(elements.len());
        for e in elements {
            self.clock = self.clock.max(e.kind_stamp.lamport);
            for (_, s) in e.stamps.iter() {
                self.clock = self.clock.max(s.lamport);
            }
            self.elements.insert(e.id, Arc::new(e));
        }
    }

    /// Current lamport clock (highest seen).
    pub fn clock(&self) -> u64 {
        self.clock
    }

    /// Issue a fresh stamp for a local edit.
    pub fn next_stamp(&mut self, client: ClientId) -> Stamp {
        self.clock = self.clock.saturating_add(1);
        Stamp { lamport: self.clock, client }
    }

    /// Apply a borrowed op. Field values are cloned only when they win.
    pub fn apply(&mut self, op: &Op) -> Applied {
        match op {
            Op::Create { id, kind, stamp, fields } => self.apply_create(*id, *kind, *stamp, fields.iter()),
            Op::Set { id, stamp, field } => self.apply_set(*id, *stamp, field),
        }
    }

    /// Apply an owned op: winning field values are moved in, never cloned.
    pub fn apply_owned(&mut self, op: Op) -> Applied {
        match op {
            Op::Create { id, kind, stamp, fields } => self.apply_create(id, kind, stamp, fields.into_iter()),
            Op::Set { id, stamp, field } => self.apply_set(id, stamp, field),
        }
    }

    fn apply_create<F: FieldArg>(
        &mut self,
        id: ElementId,
        kind: ElementKind,
        stamp: Stamp,
        fields: impl Iterator<Item = F>,
    ) -> Applied {
        self.clock = self.clock.max(stamp.lamport);
        let mut changed = false;
        let el = self.elements.entry(id).or_insert_with(|| {
            changed = true;
            let mut e = Element::new(id, kind);
            e.kind_stamp = stamp;
            Arc::new(e)
        });
        if el.is_placeholder() {
            // First Create for an id that so far only had early Sets: it becomes
            // live unless a Deleted Set was among them.
            changed = true;
            let el = Arc::make_mut(el);
            if !el.stamps.contains(FieldTag::Deleted) {
                el.deleted = false;
            }
        }
        let kind_wins = stamp > el.kind_stamp || (stamp == el.kind_stamp && (kind as u8) > (el.kind as u8));
        if kind_wins {
            let el = Arc::make_mut(el);
            el.kind_stamp = stamp;
            changed |= el.kind != kind;
            el.kind = kind;
        }
        for f in fields {
            changed |= set_field(el, stamp, f);
        }
        if changed { Applied::Changed(id) } else { Applied::NoOp }
    }

    fn apply_set<F: FieldArg>(&mut self, id: ElementId, stamp: Stamp, field: F) -> Applied {
        self.clock = self.clock.max(stamp.lamport);
        match self.elements.get_mut(&id) {
            None => {
                // Set before its Create: keep it in a hidden placeholder element so it
                // travels in snapshots and merges when the Create arrives (commutative).
                let mut ph = Element::new(id, ElementKind::Rectangle);
                ph.kind_stamp = PLACEHOLDER_STAMP;
                ph.deleted = true;
                let mut ph = Arc::new(ph);
                set_field(&mut ph, stamp, field);
                self.elements.insert(id, ph);
                Applied::UnknownElement(id)
            }
            Some(el) => {
                if set_field(el, stamp, field) {
                    Applied::Changed(id)
                } else {
                    Applied::NoOp
                }
            }
        }
    }

    pub fn get(&self, id: ElementId) -> Option<&Element> {
        self.elements.get(&id).map(|e| &**e)
    }

    /// Live (exists, created, not deleted) element.
    pub fn get_live(&self, id: ElementId) -> Option<&Element> {
        self.get(id).filter(|e| e.is_live())
    }

    /// All elements including tombstones (for snapshots).
    pub fn all(&self) -> impl Iterator<Item = &Element> {
        self.elements.values().map(|e| &**e)
    }

    /// Live (non-deleted) elements in paint order: ascending (z, id).
    pub fn visible_sorted(&self) -> Vec<&Element> {
        let mut v: Vec<&Element> = self.all().filter(|e| e.is_live()).collect();
        v.sort_by(|a, b| paint_cmp(a, b));
        v
    }

    /// Highest z among live elements, for placing new elements on top.
    pub fn top_z(&self) -> Option<&str> {
        self.all()
            .filter(|e| e.is_live())
            .map(|e| e.z.as_str())
            .max()
    }

    /// Lowest valid z among live elements.
    pub fn bottom_z(&self) -> Option<&str> {
        self.all()
            .filter(|e| e.is_live() && zindex::is_valid(&e.z))
            .map(|e| e.z.as_str())
            .min()
    }

    pub fn len(&self) -> usize {
        self.elements.len()
    }

    pub fn is_empty(&self) -> bool {
        self.elements.is_empty()
    }
}

/// Paint order: ascending (z, id).
pub fn paint_cmp(a: &Element, b: &Element) -> std::cmp::Ordering {
    a.z.cmp(&b.z).then(a.id.cmp(&b.id))
}

/// A field value passed either borrowed (cloned only if it wins) or owned (moved in).
trait FieldArg {
    fn field(&self) -> &Field;
    fn into_field(self) -> Field;
}

impl FieldArg for &Field {
    fn field(&self) -> &Field {
        self
    }
    fn into_field(self) -> Field {
        self.clone()
    }
}

impl FieldArg for Field {
    fn field(&self) -> &Field {
        self
    }
    fn into_field(self) -> Field {
        self
    }
}

/// LWW write: the stamp is compared first, so losing and duplicate ops never copy the
/// value (or the element, while a cheap clone of the document still shares it).
fn set_field<F: FieldArg>(el: &mut Arc<Element>, stamp: Stamp, field: F) -> bool {
    let tag = field.field().tag();
    let wins = match el.stamps.get(tag) {
        None => true,
        Some(cur) if *cur < stamp => true,
        // Same stamp but a different value can only come from a misbehaving client
        // reusing a stamp; break the tie on the value so replicas still converge.
        Some(cur) if *cur == stamp => tie_cmp(field.field(), el).is_gt(),
        Some(_) => false,
    };
    if wins {
        let el = Arc::make_mut(el);
        el.stamps.insert(tag, stamp);
        el.write(field.into_field());
    }
    wins
}

/// Arbitrary but deterministic total order over values of the same field tag: `a`
/// against `el`'s current value for that tag (compared in place, without copying it).
fn tie_cmp(a: &Field, el: &Element) -> std::cmp::Ordering {
    fn f(x: f32) -> u32 {
        x.to_bits()
    }
    fn t(x: &Transform) -> [u32; 5] {
        [f(x.x), f(x.y), f(x.w), f(x.h), f(x.rotation)]
    }
    fn bnd(x: &Bindings) -> (Option<ElementId>, Option<ElementId>) {
        (x.start, x.end)
    }
    fn heads(x: &Arrowheads) -> (u8, u8) {
        (x.start as u8, x.end as u8)
    }
    fn pts(x: &[Point]) -> impl Iterator<Item = (u32, u32)> + '_ {
        x.iter().map(|p| (f(p.x), f(p.y)))
    }
    fn anc(p: Option<Point>) -> Option<(u32, u32)> {
        p.map(|p| (f(p.x), f(p.y)))
    }
    match a {
        Field::Transform(x) => t(x).cmp(&t(&el.transform)),
        Field::Points(x) => pts(x).cmp(pts(&el.points)),
        Field::Text(x) => x.cmp(&el.text),
        Field::Z(x) => x.cmp(&el.z),
        Field::StrokeColor(x) => x.0.cmp(&el.stroke_color.0),
        Field::FillColor(x) => x.0.cmp(&el.fill_color.0),
        Field::StrokeWidth(x) => f(*x).cmp(&f(el.stroke_width)),
        Field::Opacity(x) => f(*x).cmp(&f(el.opacity)),
        Field::FontSize(x) => f(*x).cmp(&f(el.font_size)),
        Field::StrokeStyle(x) => (*x as u8).cmp(&(el.stroke_style as u8)),
        Field::Locked(x) => x.cmp(&el.locked),
        Field::Deleted(x) => x.cmp(&el.deleted),
        Field::Bindings(x) => bnd(x).cmp(&bnd(&el.bindings)),
        Field::Arrowheads(x) => heads(x).cmp(&heads(&el.arrowheads)),
        Field::Routing(x) => (*x as u8).cmp(&(el.routing as u8)),
        Field::Waypoints(x) => pts(x).cmp(pts(&el.waypoints)),
        Field::Anchors(x) => (anc(x.start), anc(x.end)).cmp(&(anc(el.anchors.start), anc(el.anchors.end))),
        Field::Shape(x) => x.cmp(&el.shape),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Stored snapshots and op logs hold postcard variant indices: a new kind must not
    /// shift the bytes of an existing one.
    #[test]
    fn element_kind_encoding_is_stable() {
        let kinds = [
            ElementKind::Rectangle,
            ElementKind::Ellipse,
            ElementKind::Diamond,
            ElementKind::Line,
            ElementKind::Arrow,
            ElementKind::Freehand,
            ElementKind::Text,
            ElementKind::Sticky,
            ElementKind::RoundedRectangle,
            ElementKind::Shape,
        ];
        for (i, k) in kinds.into_iter().enumerate() {
            let bytes = postcard::to_allocvec(&k).unwrap();
            assert_eq!(bytes, vec![i as u8], "{k:?}");
            assert_eq!(postcard::from_bytes::<ElementKind>(&bytes).unwrap(), k);
        }
    }

    /// Stored op logs hold postcard variant indices of `Field` and `FieldTag`: new fields are
    /// appended, so existing fields keep their bytes.
    #[test]
    fn field_encoding_is_stable() {
        assert_eq!(postcard::to_allocvec(&Field::Deleted(true)).unwrap(), vec![12, 1]);
        assert_eq!(postcard::to_allocvec(&FieldTag::Deleted).unwrap(), vec![12]);
        assert_eq!(postcard::to_allocvec(&Field::Arrowheads(Arrowheads::BOTH)).unwrap(), vec![13, 1, 1]);
        assert_eq!(postcard::to_allocvec(&Field::Arrowheads(Arrowheads::END)).unwrap(), vec![13, 0, 1]);
        let anchors = Anchors { start: None, end: Some(Point { x: 1.0, y: 0.0 }) };
        for (field, bytes) in [
            (Field::Routing(Routing::Straight), vec![14, 0]),
            (Field::Routing(Routing::Elbow), vec![14, 1]),
            (Field::Waypoints(vec![]), vec![15, 0]),
            (Field::Anchors(anchors), vec![16, 0, 1, 0, 0, 128, 63, 0, 0, 0, 0]),
            (Field::Shape("a".into()), vec![17, 1, b'a']),
        ] {
            assert_eq!(postcard::to_allocvec(&field).unwrap(), bytes, "{field:?}");
            assert_eq!(postcard::to_allocvec(&field.tag()).unwrap(), bytes[..1], "{field:?}");
        }
        assert_eq!(FieldTag::Shape as usize, FIELD_COUNT - 1);
        assert!(Element::ALL_TAGS.iter().enumerate().all(|(i, t)| *t as usize == i));
        // New and old elements read as a straight arrow with an end head and nothing pinned.
        let new = Element::new(ElementId::new(), ElementKind::Arrow);
        assert_eq!(new.arrowheads, Arrowheads::END);
        assert_eq!((new.routing, new.anchors), (Routing::Straight, Anchors::default()));
        assert!(new.waypoints.is_empty() && new.shape.is_empty());
    }

    /// Heads are saved by variant index, in snapshots, op logs and on the wire: the old
    /// bytes must not move and each new head's byte is permanent.
    #[test]
    fn arrowhead_encoding_is_stable() {
        use Arrowhead::*;
        let order = [
            None, Arrow, FilledTriangle, OpenTriangle, FilledDiamond, OpenDiamond, Circle, Bar, ExactlyOne,
            ZeroOrOne, OneOrMany, ZeroOrMany,
        ];
        assert_eq!(Arrowhead::ALL, order);
        for (i, head) in order.into_iter().enumerate() {
            assert_eq!(postcard::to_allocvec(&head).unwrap(), vec![i as u8], "{head:?}");
            let heads = Arrowheads { start: head, end: head };
            let bytes = postcard::to_allocvec(&Field::Arrowheads(heads)).unwrap();
            assert_eq!(bytes, vec![13, i as u8, i as u8], "{head:?}");
            assert_eq!(postcard::from_bytes::<Field>(&bytes).unwrap(), Field::Arrowheads(heads));
            let json = serde_json::to_value(head).unwrap();
            assert_eq!(json, serde_json::json!(format!("{head:?}")));
        }
        assert!(postcard::from_bytes::<Arrowhead>(&[12]).is_err());
    }

    #[test]
    fn arrowheads_are_lww() {
        let id = ElementId::new();
        let create = Op::Create { id, kind: ElementKind::Arrow, stamp: Stamp { lamport: 1, client: 1 }, fields: vec![] };
        let a = Op::Set { id, stamp: Stamp { lamport: 2, client: 1 }, field: Field::Arrowheads(Arrowheads::BOTH) };
        let b = Op::Set { id, stamp: Stamp { lamport: 2, client: 2 }, field: Field::Arrowheads(Arrowheads::NONE) };
        let mut x = Document::new();
        let mut y = Document::new();
        for op in [&create, &a, &b] {
            x.apply(op);
        }
        for op in [&b, &a, &create] {
            y.apply(op);
        }
        assert_eq!(x.get(id), y.get(id));
        assert_eq!(x.get(id).unwrap().arrowheads, Arrowheads::NONE, "higher client wins the tie");
    }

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

    use proptest::prelude::*;

    /// Simulate 3 clients editing their own replicas, occasionally syncing, and
    /// return every op they emitted (in emission order).
    fn simulate(actions: &[(u8, u8, u32, u32)]) -> Vec<Op> {
        let mut replicas: Vec<Document> = (0..3).map(|_| Document::new()).collect();
        let mut log: Vec<Op> = Vec::new();
        let mut seen = [0usize; 3];
        for &(c, act, a, b) in actions {
            let ci = (c % 3) as usize;
            let client = ci as u64 + 1;
            let d = &mut replicas[ci];
            let live: Vec<ElementId> = d.visible_sorted().iter().map(|e| e.id).collect();
            let all: Vec<ElementId> = {
                let mut v: Vec<_> = d.all().map(|e| e.id).collect();
                v.sort();
                v
            };
            let pick = |v: &Vec<ElementId>, n: u32| v.get(n as usize % v.len().max(1)).copied();
            let new_ops: Vec<Op> = match act % 9 {
                0 | 1 => vec![ops::create(d, client, ElementKind::Rectangle, vec![Field::Opacity(a as f32 / 7.0)])],
                2 => pick(&all, a).map(|id| vec![ops::set(d, client, id, Field::Text(format!("{b}")))]).unwrap_or_default(),
                3 => pick(&all, a)
                    .map(|id| vec![ops::set(d, client, id, Field::Transform(Transform { x: b as f32, ..Default::default() }))])
                    .unwrap_or_default(),
                4 => pick(&live, a).map(|id| ops::delete(d, client, &[id])).unwrap_or_default(),
                5 => pick(&all, a).map(|id| ops::restore(d, client, &[id])).unwrap_or_default(),
                6 => pick(&live, a)
                    .map(|id| match b % 4 {
                        0 => ops::bring_forward(d, client, &[id]),
                        1 => ops::send_backward(d, client, &[id]),
                        2 => ops::bring_to_front(d, client, &[id]),
                        _ => ops::send_to_back(d, client, &[id]),
                    })
                    .unwrap_or_default(),
                7 => pick(&live, a).map(|id| ops::duplicate(d, client, &[id], Point { x: 5.0, y: 5.0 }).1).unwrap_or_default(),
                _ => {
                    // sync: pull everything emitted so far
                    for op in &log[seen[ci]..] {
                        d.apply(op);
                    }
                    seen[ci] = log.len();
                    vec![]
                }
            };
            for op in &new_ops {
                replicas[ci].apply(op);
            }
            log.extend(new_ops);
        }
        log
    }

    fn apply_all(ops: &[Op]) -> Document {
        let mut d = Document::new();
        for op in ops {
            d.apply(op);
        }
        d
    }

    fn shuffled(ops: &[Op], keys: &[u32], dup_every: usize) -> Vec<Op> {
        let mut v: Vec<(u32, Op)> = Vec::new();
        for (i, op) in ops.iter().enumerate() {
            v.push((keys.get(i % keys.len().max(1)).copied().unwrap_or(0) ^ (i as u32).wrapping_mul(2654435761), op.clone()));
            if dup_every > 0 && i % dup_every == 0 {
                v.push((keys.get((i + 1) % keys.len().max(1)).copied().unwrap_or(7), op.clone()));
            }
        }
        v.sort_by_key(|(k, _)| *k);
        v.into_iter().map(|(_, o)| o).collect()
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(128))]

        #[test]
        fn three_clients_converge(
            actions in proptest::collection::vec((0u8..3, 0u8..9, any::<u32>(), any::<u32>()), 1..80),
            keys1 in proptest::collection::vec(any::<u32>(), 1..50),
            keys2 in proptest::collection::vec(any::<u32>(), 1..50),
            dup in 0usize..5,
        ) {
            let log = simulate(&actions);
            let base = apply_all(&log);
            let d1 = apply_all(&shuffled(&log, &keys1, dup));
            let d2 = apply_all(&shuffled(&log, &keys2, dup + 1));
            let mut rev = log.clone();
            rev.reverse();
            let d3 = apply_all(&rev);
            prop_assert_eq!(&base, &d1);
            prop_assert_eq!(&base, &d2);
            prop_assert_eq!(&base, &d3);
            prop_assert_eq!(base.snapshot(), d1.snapshot());
            // idempotent: re-applying everything changes nothing
            let mut again = base.clone();
            for op in &log {
                prop_assert!(!matches!(again.apply(op), Applied::Changed(_)));
            }
            prop_assert_eq!(&again, &base);
            // paint keys of live elements are strictly ordered when no concurrent ties occur
            // (ties are allowed; just check order is total and deterministic)
            let o1: Vec<_> = base.visible_sorted().iter().map(|e| e.id).collect();
            let o2: Vec<_> = d1.visible_sorted().iter().map(|e| e.id).collect();
            prop_assert_eq!(o1, o2);
        }

        /// Arbitrary (even adversarial: reused stamps, Set-before-Create, conflicting
        /// Creates) op sets converge in any order.
        #[test]
        fn arbitrary_ops_commute(
            ops in proptest::collection::vec(crate::testing::arb_op(), 1..40),
            keys in proptest::collection::vec(any::<u32>(), 1..40),
        ) {
            // collapse ids to a small pool so ops collide
            let pool: Vec<ElementId> = (0..4u128).map(|n| ElementId(Uuid::from_u128(n + 1))).collect();
            let ops: Vec<Op> = ops
                .into_iter()
                .map(|op| match op {
                    Op::Create { id, kind, stamp, fields } => Op::Create { id: pool[(id.0.as_u128() % 4) as usize], kind, stamp, fields },
                    Op::Set { id, stamp, field } => Op::Set { id: pool[(id.0.as_u128() % 4) as usize], stamp, field },
                })
                .collect();
            let a = apply_all(&ops);
            let b = apply_all(&shuffled(&ops, &keys, 3));
            let mut rev = ops.clone();
            rev.reverse();
            let c = apply_all(&rev);
            prop_assert_eq!(&a, &b);
            prop_assert_eq!(&a, &c);
        }

        /// `apply_owned` is `apply` without the clones: same results, same state. A clone
        /// taken midway (copy-on-write elements) is unaffected by later writes.
        #[test]
        fn apply_owned_matches_apply(
            ops in proptest::collection::vec(crate::testing::arb_op(), 1..40),
        ) {
            let pool: Vec<ElementId> = (0..3u128).map(|n| ElementId(Uuid::from_u128(n + 1))).collect();
            let ops: Vec<Op> = ops
                .into_iter()
                .map(|op| match op {
                    Op::Create { id, kind, stamp, fields } => Op::Create { id: pool[(id.0.as_u128() % 3) as usize], kind, stamp, fields },
                    Op::Set { id, stamp, field } => Op::Set { id: pool[(id.0.as_u128() % 3) as usize], stamp, field },
                })
                .collect();
            let mut a = Document::new();
            let mut b = Document::new();
            let mid = ops.len() / 2;
            let mut frozen = None;
            for (i, op) in ops.iter().enumerate() {
                if i == mid {
                    frozen = Some((b.clone(), b.snapshot()));
                }
                prop_assert_eq!(a.apply(op), b.apply_owned(op.clone()));
            }
            prop_assert_eq!(&a, &b);
            let (frozen, before) = frozen.unwrap();
            prop_assert_eq!(frozen.snapshot(), before);
        }

        #[test]
        fn snapshot_restore_roundtrip(actions in proptest::collection::vec((0u8..3, 0u8..9, any::<u32>(), any::<u32>()), 1..40)) {
            let log = simulate(&actions);
            let d = apply_all(&log);
            let mut r = Document::new();
            r.restore(d.snapshot());
            prop_assert_eq!(&r, &d);
            // ops applied after restore behave the same
            let mut d2 = d.clone();
            let mut r2 = r.clone();
            let op = ops::create(&mut d2, 9, ElementKind::Text, vec![]);
            d2.apply(&op);
            r2.apply(&op);
            prop_assert_eq!(&d2, &r2);
        }
    }

    #[test]
    fn set_before_create_is_kept() {
        let id = ElementId::new();
        let mut d = Document::new();
        let set = Op::Set { id, stamp: Stamp { lamport: 5, client: 2 }, field: Field::Text("hi".into()) };
        assert_eq!(d.apply(&set), Applied::UnknownElement(id));
        let c = Op::Create { id, kind: ElementKind::Text, stamp: Stamp { lamport: 1, client: 1 }, fields: vec![Field::Text("x".into())] };
        assert_eq!(d.apply(&c), Applied::Changed(id));
        assert_eq!(d.get(id).unwrap().text, "hi");
    }

    #[test]
    fn early_set_survives_snapshot_to_late_joiner() {
        let id = ElementId::new();
        let mut server = Document::new();
        let set = Op::Set { id, stamp: Stamp { lamport: 5, client: 2 }, field: Field::Text("hi".into()) };
        server.apply(&set);
        assert!(server.visible_sorted().is_empty() && server.get_live(id).is_none());
        assert!(server.get(id).unwrap().deleted);
        let mut joiner = Document::new();
        joiner.restore(server.snapshot());
        let c = Op::Create { id, kind: ElementKind::Text, stamp: Stamp { lamport: 1, client: 1 }, fields: vec![] };
        assert_eq!(server.apply(&c), Applied::Changed(id));
        assert_eq!(joiner.apply(&c), Applied::Changed(id));
        assert_eq!(server, joiner);
        let e = joiner.get_live(id).unwrap();
        assert_eq!((e.text.as_str(), e.kind, e.deleted), ("hi", ElementKind::Text, false));
    }

    #[test]
    fn restore_keeps_clock() {
        let mut d = Document::new();
        for _ in 0..10 {
            d.next_stamp(1);
        }
        d.restore(vec![]);
        assert_eq!(d.next_stamp(1).lamport, 11);
    }
}
