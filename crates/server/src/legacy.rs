//! Decoders for older snapshot storage formats (the `format` column of `snapshots`).
//!
//! * 1 — protocol 1: postcard of the derived `Document` serde, i.e. a map of
//!   id → element whose `stamps` is a `HashMap<FieldTag, Stamp>`, then the clock.
//! * 2 — protocol 2–3: packed stamps with 13 fields (before `arrowheads`), decoded by
//!   `xtt_doc::DocumentV2`; arrows read as an end head only, which is how they looked.
//! * 3 — protocol 4: packed stamps with 14 fields (before `routing`, `waypoints`, `anchors` and
//!   `shape`), decoded by `xtt_doc::DocumentV3`; those read as their defaults.
//! * 4 — current (protocol 5): `xtt_doc::Document`'s own serde (packed stamps, 18 fields). See
//!   [`SNAPSHOT_FORMAT`].
//!
//! Op batches are unaffected: `Op` encodes the same in every protocol (new fields are
//! appended variants). A board loaded from an older snapshot immediately writes a current one
//! (`board.rs`), so this module can go once every stored board has been opened since the upgrade.

use serde::Deserialize;
use std::collections::HashMap;
use xtt_doc::{
    Arrowheads, Bindings, Color, Document, Element, ElementId, ElementKind, FieldTag, Point, Stamp, Stamps,
    StrokeStyle, Transform,
};

/// Storage format written by this build.
pub const SNAPSHOT_FORMAT: i64 = 4;

#[derive(Deserialize)]
#[cfg_attr(test, derive(serde::Serialize))]
struct ElementV1 {
    id: ElementId,
    kind: ElementKind,
    transform: Transform,
    points: Vec<Point>,
    text: String,
    stroke_color: Color,
    fill_color: Color,
    stroke_width: f32,
    stroke_style: StrokeStyle,
    opacity: f32,
    font_size: f32,
    z: String,
    locked: bool,
    bindings: Bindings,
    deleted: bool,
    stamps: HashMap<FieldTag, Stamp>,
    kind_stamp: Stamp,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(serde::Serialize))]
struct DocumentV1 {
    elements: HashMap<ElementId, ElementV1>,
    clock: u64,
}

impl From<ElementV1> for Element {
    fn from(e: ElementV1) -> Self {
        let mut stamps = Stamps::default();
        for (tag, st) in e.stamps {
            stamps.insert(tag, st);
        }
        Element {
            id: e.id,
            kind: e.kind,
            transform: e.transform,
            points: e.points,
            text: e.text,
            stroke_color: e.stroke_color,
            fill_color: e.fill_color,
            stroke_width: e.stroke_width,
            stroke_style: e.stroke_style,
            opacity: e.opacity,
            font_size: e.font_size,
            z: e.z,
            locked: e.locked,
            bindings: e.bindings,
            arrowheads: Arrowheads::default(),
            routing: Default::default(),
            waypoints: Vec::new(),
            anchors: Default::default(),
            shape: String::new(),
            deleted: e.deleted,
            stamps,
            kind_stamp: e.kind_stamp,
        }
    }
}

/// Decode a stored snapshot of the given format.
pub fn decode_snapshot(format: i64, bytes: &[u8]) -> anyhow::Result<Document> {
    match format {
        1 => {
            let d: DocumentV1 = postcard::from_bytes(bytes)?;
            Ok(Document::from_parts(
                d.elements.into_values().map(Element::from).collect(),
                d.clock,
            ))
        }
        2 => Ok(postcard::from_bytes::<xtt_doc::DocumentV2>(bytes)?.0),
        3 => Ok(postcard::from_bytes::<xtt_doc::DocumentV3>(bytes)?.0),
        SNAPSHOT_FORMAT => Ok(postcard::from_bytes(bytes)?),
        other => anyhow::bail!("unknown snapshot format {other}"),
    }
}

/// Encode `doc` in format 1 (tests: fixtures for the migration path).
#[cfg(test)]
pub fn encode_v1(doc: &Document) -> Vec<u8> {
    let v1 = DocumentV1 {
        clock: doc.clock(),
        elements: doc
            .all()
            .map(|e| {
                let v = ElementV1 {
                    id: e.id,
                    kind: e.kind,
                    transform: e.transform,
                    points: e.points.clone(),
                    text: e.text.clone(),
                    stroke_color: e.stroke_color,
                    fill_color: e.fill_color,
                    stroke_width: e.stroke_width,
                    stroke_style: e.stroke_style,
                    opacity: e.opacity,
                    font_size: e.font_size,
                    z: e.z.clone(),
                    locked: e.locked,
                    bindings: e.bindings,
                    deleted: e.deleted,
                    stamps: e.stamps.iter().collect(),
                    kind_stamp: e.kind_stamp,
                };
                (e.id, v)
            })
            .collect(),
    };
    postcard::to_allocvec(&v1).unwrap()
}

#[cfg(test)]
pub fn sample_doc() -> Document {
    use xtt_doc::{Field, ops};
    let mut d = Document::new();
    let a = ops::create(&mut d, 0x19_79B9_7F4A_7C15, ElementKind::Freehand, vec![
        Field::Points(vec![Point { x: 1.0, y: 2.0 }, Point { x: 3.0, y: 4.0 }]),
        Field::Transform(Transform { x: 5.0, y: 6.0, w: 2.0, h: 2.0, rotation: 0.5 }),
    ]);
    d.apply(&a);
    let b = ops::create(&mut d, 3, ElementKind::Text, vec![Field::Text("hi".into())]);
    d.apply(&b);
    for op in ops::delete(&mut d, 4, &[a.id()]) {
        d.apply(&op);
    }
    let s = ops::set(&mut d, 3, b.id(), Field::Opacity(0.5));
    d.apply(&s);
    // A placeholder (Set before its Create) must survive too.
    let orphan = xtt_doc::Op::Set {
        id: ElementId::new(),
        stamp: Stamp { lamport: 40, client: 9 },
        field: Field::Text("early".into()),
    };
    d.apply(&orphan);
    d
}

/// The document held by `tests/fixtures/snapshot-v3.bin`: every element kind and field of
/// protocol 4, straight and bound arrows, a deleted element, a placeholder and a second
/// client's edits. Fixed ids and stamps, so it can be compared with the decoded bytes.
#[cfg(test)]
pub fn v3_fixture_doc() -> Document {
    use xtt_doc::{Arrowhead, Field, Op};
    let id = |n: u128| ElementId(uuid::Uuid::from_u128(n));
    let mut d = Document::new();
    let (me, other) = (0x19_79B9_7F4A_7C15u64, 7u64);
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
        ElementKind::Arrow,
    ];
    for (i, kind) in kinds.into_iter().enumerate() {
        let n = i as f32;
        let stamp = d.next_stamp(me);
        d.apply(&Op::Create {
            id: id(i as u128 + 1),
            kind,
            stamp,
            fields: vec![
                Field::Transform(Transform { x: 10.0 * n, y: -5.0 * n, w: 100.0 + n, h: 50.0 + n, rotation: 0.25 * n }),
                Field::Points(vec![Point { x: 0.0, y: 0.0 }, Point { x: 100.0 + n, y: 50.0 + n }]),
                Field::Text(format!("element {i} \u{e9}")),
                Field::StrokeColor(Color([10, 20, 30, 255])),
                Field::FillColor(Color([40, 50, 60, i as u8 * 20])),
                Field::StrokeWidth(1.0 + n),
                Field::StrokeStyle([StrokeStyle::Solid, StrokeStyle::Dashed, StrokeStyle::Dotted][i % 3]),
                Field::Opacity(1.0 / (1.0 + n)),
                Field::FontSize(12.0 + n),
                Field::Z(format!("a{}", i + 1)),
                Field::Locked(i == 2),
                Field::Bindings(Bindings::default()),
                Field::Deleted(false),
                Field::Arrowheads(Arrowheads::default()),
            ],
        });
    }
    let set = |d: &mut Document, client, n, field| {
        let stamp = d.next_stamp(client);
        d.apply(&Op::Set { id: id(n), stamp, field });
    };
    // The second arrow is bound at both ends and has a head at each.
    set(&mut d, other, 10, Field::Bindings(Bindings { start: Some(id(1)), end: Some(id(2)) }));
    set(&mut d, other, 10, Field::Arrowheads(Arrowheads { start: Arrowhead::Arrow, end: Arrowhead::Arrow }));
    set(&mut d, other, 7, Field::Text("edited by another client".into()));
    set(&mut d, me, 2, Field::Opacity(0.75));
    set(&mut d, other, 3, Field::Deleted(true));
    // Set before its Create: a placeholder.
    set(&mut d, other, 99, Field::Text("early".into()));
    d
}

/// The document held by `tests/fixtures/snapshot-v4-heads.bin`: four arrows, one for each
/// way of putting `None` or `Arrow` at the two ends. Fixed ids and stamps.
#[cfg(test)]
pub fn v4_heads_fixture_doc() -> Document {
    use xtt_doc::{Field, Op};
    let mut d = Document::new();
    let me = 0x19_79B9_7F4A_7C15u64;
    let heads = [Arrowheads::NONE, Arrowheads::START, Arrowheads::END, Arrowheads::BOTH];
    for (i, heads) in heads.into_iter().enumerate() {
        let stamp = d.next_stamp(me);
        d.apply(&Op::Create {
            id: ElementId(uuid::Uuid::from_u128(i as u128 + 1)),
            kind: ElementKind::Arrow,
            stamp,
            fields: vec![
                Field::Points(vec![Point { x: 0.0, y: 0.0 }, Point { x: 100.0, y: 10.0 * i as f32 }]),
                Field::Z(format!("a{}", i + 1)),
                Field::Arrowheads(heads),
            ],
        });
    }
    d
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Bytes written by the protocol 5 code, before the ten new arrowheads: they are only
    /// appended variants, so the snapshot format stays 4.
    #[test]
    fn v4_snapshot_with_the_old_heads_decodes_unchanged() {
        let bytes = include_bytes!("../tests/fixtures/snapshot-v4-heads.bin");
        assert_eq!(SNAPSHOT_FORMAT, 4);
        let got = decode_snapshot(4, bytes).unwrap();
        let want = v4_heads_fixture_doc();
        assert_eq!(got.snapshot(), want.snapshot());
        assert_eq!(got.clock(), want.clock());
        assert_eq!(got.len(), 4);
        // Every element equal. (Documents serialize in hash order, so the bytes of a
        // re-encoding aren't comparable.)
        for e in want.all() {
            assert_eq!(got.get(e.id), Some(e));
        }
    }

    #[test]
    fn v1_snapshot_decodes_to_the_same_document() {
        let d = sample_doc();
        let got = decode_snapshot(1, &encode_v1(&d)).unwrap();
        assert_eq!(got, d);
        assert_eq!(got.clock(), d.clock());
        let now = postcard::to_allocvec(&d).unwrap();
        assert_eq!(decode_snapshot(SNAPSHOT_FORMAT, &now).unwrap(), d);
        assert!(now.len() < encode_v1(&d).len());
        assert!(decode_snapshot(5, &now).is_err());
    }

    /// Bytes written by the protocol 4 code, before the four new fields.
    #[test]
    fn v3_snapshot_decodes_with_the_new_fields_at_their_defaults() {
        use xtt_doc::{Anchors, Routing};
        let bytes = include_bytes!("../tests/fixtures/snapshot-v3.bin");
        let got = decode_snapshot(3, bytes).unwrap();
        let want = v3_fixture_doc();
        assert_eq!(got.snapshot(), want.snapshot());
        assert_eq!(got.clock(), want.clock());
        assert_eq!(got.len(), 11);
        for e in got.all() {
            assert_eq!((e.routing, e.anchors), (Routing::Straight, Anchors::default()), "{e:?}");
            assert!(e.waypoints.is_empty() && e.shape.is_empty());
        }
        assert_eq!(got.all().filter(|e| e.kind == ElementKind::Arrow && e.bindings.end.is_some()).count(), 1);
        assert_eq!(got.all().filter(|e| e.is_placeholder()).count(), 1);
        // The formats differ: a format 3 snapshot is not readable as the current one.
        assert!(decode_snapshot(SNAPSHOT_FORMAT, bytes).is_err());
    }

    #[test]
    fn v2_snapshot_decodes_with_end_arrowheads() {
        use xtt_doc::{Field, ops};
        let mut d = sample_doc();
        let arrow = ops::create(&mut d, 5, ElementKind::Arrow, vec![Field::StrokeWidth(3.0)]);
        d.apply(&arrow);
        let v2 = postcard::to_allocvec(&xtt_doc::DocumentV2(d.clone())).unwrap();
        let got = decode_snapshot(2, &v2).unwrap();
        assert_eq!(got, d);
        assert_eq!(got.get(arrow.id()).unwrap().arrowheads, Arrowheads::END);
        assert!(decode_snapshot(SNAPSHOT_FORMAT, &v2).is_err());
    }
}
