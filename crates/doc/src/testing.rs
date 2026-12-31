//! proptest strategies for doc types (feature `testing`). Finite floats only, so
//! `PartialEq` comparisons are meaningful.

use crate::*;
use proptest::prelude::*;

pub fn arb_f32() -> impl Strategy<Value = f32> {
    -1000.0f32..1000.0
}

pub fn arb_point() -> impl Strategy<Value = Point> {
    (arb_f32(), arb_f32()).prop_map(|(x, y)| Point { x, y })
}

pub fn arb_color() -> impl Strategy<Value = Color> {
    any::<[u8; 4]>().prop_map(Color)
}

pub fn arb_kind() -> impl Strategy<Value = ElementKind> {
    prop_oneof![
        Just(ElementKind::Rectangle),
        Just(ElementKind::Ellipse),
        Just(ElementKind::Diamond),
        Just(ElementKind::Line),
        Just(ElementKind::Arrow),
        Just(ElementKind::Freehand),
        Just(ElementKind::Text),
        Just(ElementKind::Sticky),
        Just(ElementKind::RoundedRectangle),
        Just(ElementKind::Shape),
    ]
}

pub fn arb_zkey() -> impl Strategy<Value = String> {
    "[0-9A-Za-z]{0,4}[1-9A-Za-z]"
}

pub fn arb_transform() -> impl Strategy<Value = Transform> {
    (arb_f32(), arb_f32(), arb_f32(), arb_f32(), -6.3f32..6.3)
        .prop_map(|(x, y, w, h, rotation)| Transform { x, y, w, h, rotation })
}

pub fn arb_id_from(pool: Vec<ElementId>) -> impl Strategy<Value = ElementId> {
    proptest::sample::select(pool)
}

pub fn arb_element_id() -> impl Strategy<Value = ElementId> {
    any::<u128>().prop_map(|n| ElementId(uuid::Uuid::from_u128(n)))
}

pub fn arb_field() -> impl Strategy<Value = Field> {
    prop_oneof![
        arb_transform().prop_map(Field::Transform),
        proptest::collection::vec(arb_point(), 0..5).prop_map(Field::Points),
        "[a-z ]{0,8}".prop_map(Field::Text),
        arb_color().prop_map(Field::StrokeColor),
        arb_color().prop_map(Field::FillColor),
        (0.0f32..50.0).prop_map(Field::StrokeWidth),
        prop_oneof![Just(StrokeStyle::Solid), Just(StrokeStyle::Dashed), Just(StrokeStyle::Dotted)]
            .prop_map(Field::StrokeStyle),
        (0.0f32..1.0).prop_map(Field::Opacity),
        (1.0f32..100.0).prop_map(Field::FontSize),
        arb_zkey().prop_map(Field::Z),
        any::<bool>().prop_map(Field::Locked),
        (proptest::option::of(arb_element_id()), proptest::option::of(arb_element_id()))
            .prop_map(|(start, end)| Field::Bindings(Bindings { start, end })),
        any::<bool>().prop_map(Field::Deleted),
        (arb_arrowhead(), arb_arrowhead()).prop_map(|(start, end)| Field::Arrowheads(Arrowheads { start, end })),
        prop_oneof![Just(Routing::Straight), Just(Routing::Elbow)].prop_map(Field::Routing),
        proptest::collection::vec(arb_point(), 0..5).prop_map(Field::Waypoints),
        (proptest::option::of(arb_anchor()), proptest::option::of(arb_anchor()))
            .prop_map(|(start, end)| Field::Anchors(Anchors { start, end })),
        "[a-z0-9._-]{0,12}".prop_map(Field::Shape),
    ]
}

/// A point with both coordinates in 0..=1.
pub fn arb_anchor() -> impl Strategy<Value = Point> {
    (0.0f32..=1.0, 0.0f32..=1.0).prop_map(|(x, y)| Point { x, y })
}

pub fn arb_arrowhead() -> impl Strategy<Value = Arrowhead> {
    prop_oneof![Just(Arrowhead::None), Just(Arrowhead::Arrow)]
}

pub fn arb_stamp() -> impl Strategy<Value = Stamp> {
    (1u64..1000, 1u64..10).prop_map(|(lamport, client)| Stamp { lamport, client })
}

pub fn arb_op() -> impl Strategy<Value = Op> {
    prop_oneof![
        (arb_element_id(), arb_kind(), arb_stamp(), proptest::collection::vec(arb_field(), 0..4))
            .prop_map(|(id, kind, stamp, fields)| Op::Create { id, kind, stamp, fields }),
        (arb_element_id(), arb_stamp(), arb_field()).prop_map(|(id, stamp, field)| Op::Set { id, stamp, field }),
    ]
}

/// An element built by applying random fields with random stamps.
pub fn arb_element() -> impl Strategy<Value = Element> {
    (arb_element_id(), arb_kind(), arb_stamp(), proptest::collection::vec((arb_stamp(), arb_field()), 0..10))
        .prop_map(|(id, kind, ks, fields)| {
            let mut d = Document::new();
            d.apply(&Op::Create { id, kind, stamp: ks, fields: vec![] });
            for (stamp, field) in fields {
                d.apply(&Op::Set { id, stamp, field });
            }
            d.get(id).cloned().unwrap_or_else(|| Element::new(id, kind))
        })
}

