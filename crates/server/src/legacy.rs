//! Decoders for older snapshot storage formats (the `format` column of `snapshots`).
//!
//! * 1 — protocol 1: postcard of the derived `Document` serde, i.e. a map of
//!   id → element whose `stamps` is a `HashMap<FieldTag, Stamp>`, then the clock.
//! * 2 — protocol 2/3: `xtt_doc::Document`'s serde (packed stamps), before
//!   `Element::arrowheads` existed. Decoded by `xtt_doc::legacy::DocumentV2`.
//! * 3 — current (protocol 4): `xtt_doc::Document`'s own serde. See [`SNAPSHOT_FORMAT`].
//!
//! Op batches are unaffected: `Op` encodes the same in every protocol (new `Field` variants
//! are appended, so old logs decode unchanged).
//! A board loaded from an older snapshot immediately writes a current one (`board.rs`), so
//! these decoders can go once every stored board has been opened since the upgrade.

use serde::Deserialize;
use std::collections::HashMap;
use xtt_doc::{
    Bindings, Color, Document, Element, ElementId, ElementKind, FieldTag, Point, Stamp, Stamps,
    StrokeStyle, Transform,
};

/// Storage format written by this build.
pub const SNAPSHOT_FORMAT: i64 = 3;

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
            deleted: e.deleted,
            arrowheads: Default::default(),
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
        2 => Ok(postcard::from_bytes::<xtt_doc::legacy::DocumentV2>(bytes)?.0),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn v1_snapshot_decodes_to_the_same_document() {
        let d = sample_doc();
        let got = decode_snapshot(1, &encode_v1(&d)).unwrap();
        assert_eq!(got, d);
        assert_eq!(got.clock(), d.clock());
        let v2 = xtt_doc::legacy::encode_v2(&d);
        assert_eq!(decode_snapshot(2, &v2).unwrap(), d);
        assert!(v2.len() < encode_v1(&d).len());
        let v3 = postcard::to_allocvec(&d).unwrap();
        assert_eq!(decode_snapshot(SNAPSHOT_FORMAT, &v3).unwrap(), d);
        assert!(decode_snapshot(SNAPSHOT_FORMAT, &v2).is_err());
        assert!(decode_snapshot(4, &v3).is_err());
    }

    #[test]
    fn v2_arrows_keep_their_end_head() {
        use xtt_doc::{Arrowheads, Field, ops};
        let mut d = Document::new();
        let a = ops::create(&mut d, 7, ElementKind::Arrow, vec![Field::Points(vec![Point::default(), Point { x: 5.0, y: 0.0 }])]);
        d.apply(&a);
        let got = decode_snapshot(2, &xtt_doc::legacy::encode_v2(&d)).unwrap();
        assert_eq!(got.get(a.id()).unwrap().arrowheads, Arrowheads::default());
        assert_eq!(got, d);
    }
}
