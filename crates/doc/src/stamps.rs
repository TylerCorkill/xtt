//! Per-field LWW stamps, and the serde encodings of [`Element`] and [`Document`].
//!
//! Binary formats (postcard: the wire and the server's snapshots) pack an element's stamps.
//! After a `Create`, every field carries the Create's stamp (= `kind_stamp`), so one mask bit
//! says so; stamps from later edits by the creator only need their lamport. See [`Packed`].
//!
//! Human-readable formats (JSON: export, clipboard) keep the plain `{ "Transform": {..} }` map.

use crate::{Arrowheads, Bindings, Color, Document, Element, ElementId, ElementKind, FieldTag, Point, Stamp, StrokeStyle, Transform};
use serde::de::{self, SeqAccess, Visitor};
use serde::ser::{SerializeMap, SerializeSeq};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::collections::BTreeMap;
use std::fmt;

/// Number of [`FieldTag`]s; stamps are indexed by `tag as usize`.
pub const FIELD_COUNT: usize = 14;
#[cfg(test)]
const ALL_FIELDS: u16 = (1 << FIELD_COUNT) - 1;

/// Packed-header layout: the first [`LO_BITS`] tags of each mask sit where protocol 2 put
/// them (bits 0, 13 and 26), and tags added since go from bit 39 up, in [`HI_BITS`]-wide
/// groups. Headers written before those tags existed therefore decode unchanged.
const LO_BITS: u32 = 13;
const HI_BITS: u32 = FIELD_COUNT as u32 - LO_BITS;
const LO_MASK: u64 = (1 << LO_BITS) - 1;
const HI_MASK: u64 = (1 << HI_BITS) - 1;
const HI_SHIFT: u32 = 3 * LO_BITS;
const HEADER_BITS: u32 = 3 * FIELD_COUNT as u32;

fn pack_header(masks: [u16; 3]) -> u64 {
    let mut h = 0;
    for (i, m) in masks.into_iter().enumerate() {
        let m = m as u64;
        h |= (m & LO_MASK) << (LO_BITS * i as u32);
        h |= (m >> LO_BITS & HI_MASK) << (HI_SHIFT + HI_BITS * i as u32);
    }
    h
}

/// `[present, same, same_client]`, or `None` if bits beyond the known tags are set.
fn unpack_header(h: u64) -> Option<[u16; 3]> {
    if h >> HEADER_BITS != 0 {
        return None;
    }
    Some(std::array::from_fn(|i| {
        let lo = h >> (LO_BITS * i as u32) & LO_MASK;
        let hi = h >> (HI_SHIFT + HI_BITS * i as u32) & HI_MASK;
        (lo | hi << LO_BITS) as u16
    }))
}

/// The winning stamp of each field. Fields never written have none. A fixed table indexed by
/// tag: no allocation and no hashing per field write.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stamps {
    /// Bit `tag` set ⇔ `stamps[tag]` is meaningful. Unset slots stay `Stamp::default()`, so
    /// the derived equality is exact.
    present: u16,
    stamps: [Stamp; FIELD_COUNT],
}

impl Stamps {
    pub fn get(&self, tag: FieldTag) -> Option<&Stamp> {
        self.contains(tag).then(|| &self.stamps[tag as usize])
    }

    pub fn contains(&self, tag: FieldTag) -> bool {
        self.present & (1 << tag as u16) != 0
    }

    pub fn insert(&mut self, tag: FieldTag, stamp: Stamp) {
        self.present |= 1 << tag as u16;
        self.stamps[tag as usize] = stamp;
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn len(&self) -> usize {
        self.present.count_ones() as usize
    }

    pub fn is_empty(&self) -> bool {
        self.present == 0
    }

    /// Written fields and their stamps, in tag order.
    pub fn iter(&self) -> impl Iterator<Item = (FieldTag, Stamp)> + '_ {
        Element::ALL_TAGS.iter().filter(|t| self.contains(**t)).map(|t| (*t, self.stamps[*t as usize]))
    }
}

impl Serialize for Stamps {
    /// The map form (human-readable formats). Binary formats pack stamps per element instead.
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut m = s.serialize_map(Some(self.len()))?;
        for (tag, stamp) in self.iter() {
            m.serialize_entry(&tag, &stamp)?;
        }
        m.end()
    }
}

impl<'de> Deserialize<'de> for Stamps {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let map = BTreeMap::<FieldTag, Stamp>::deserialize(d)?;
        let mut st = Stamps::default();
        for (tag, stamp) in map {
            st.insert(tag, stamp);
        }
        Ok(st)
    }
}

/// Packed stamps (binary formats): a seq of varints. The first is a header with three
/// masks (see [`pack_header`]): `present`, `same` (fields stamped exactly `kind_stamp`) and
/// `same_client` (fields stamped by `kind_stamp.client`).
/// Then, for each present field in tag order that is not `same`: its lamport, followed by its
/// client unless it is `same_client`.
struct Packed<'a> {
    stamps: &'a Stamps,
    kind: Stamp,
}

impl Packed<'_> {
    fn masks(&self) -> (u16, u16) {
        let (mut same, mut same_client) = (0u16, 0u16);
        for (tag, st) in self.stamps.iter() {
            if st == self.kind {
                same |= 1 << tag as u16;
            } else if st.client == self.kind.client {
                same_client |= 1 << tag as u16;
            }
        }
        (same, same_client)
    }
}

impl Serialize for Packed<'_> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let (same, same_client) = self.masks();
        let present = self.stamps.present;
        let rest = (present & !same).count_ones() as usize;
        let clients = (present & !same & !same_client).count_ones() as usize;
        let mut seq = s.serialize_seq(Some(1 + rest + clients))?;
        seq.serialize_element(&pack_header([present, same, same_client]))?;
        for (tag, st) in self.stamps.iter() {
            let bit = 1 << tag as u16;
            if same & bit == 0 {
                seq.serialize_element(&st.lamport)?;
                if same_client & bit == 0 {
                    seq.serialize_element(&st.client)?;
                }
            }
        }
        seq.end()
    }
}

/// Decoded [`Packed`] stamps. Fields stamped from `kind_stamp` are filled in by [`resolve`],
/// once the element's `kind_stamp` is known.
///
/// [`resolve`]: Unpacked::resolve
struct Unpacked {
    stamps: Stamps,
    same: u16,
    same_client: u16,
}

impl Unpacked {
    fn resolve(mut self, kind: Stamp) -> Stamps {
        for (i, st) in self.stamps.stamps.iter_mut().enumerate() {
            let bit = 1u16 << i;
            if self.same & bit != 0 {
                *st = kind;
            } else if self.same_client & bit != 0 {
                st.client = kind.client;
            }
        }
        self.stamps
    }
}

impl<'de> Deserialize<'de> for Unpacked {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = Unpacked;
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("packed stamps")
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Unpacked, A::Error> {
                let mut next = |what: &'static str| -> Result<u64, A::Error> {
                    seq.next_element::<u64>()?.ok_or_else(|| de::Error::custom(format_args!("packed stamps: missing {what}")))
                };
                let header = next("header")?;
                let Some([present, same, same_client]) = unpack_header(header) else {
                    return Err(de::Error::custom("packed stamps: inconsistent header"));
                };
                if same & !present != 0 || same_client & !present != 0 || same & same_client != 0 {
                    return Err(de::Error::custom("packed stamps: inconsistent header"));
                }
                let mut stamps = Stamps { present, ..Stamps::default() };
                for (i, st) in stamps.stamps.iter_mut().enumerate() {
                    let bit = 1u16 << i;
                    if present & bit == 0 || same & bit != 0 {
                        continue;
                    }
                    st.lamport = next("lamport")?;
                    if same_client & bit == 0 {
                        st.client = next("client")?;
                    }
                }
                if seq.next_element::<u64>()?.is_some() {
                    return Err(de::Error::custom("packed stamps: trailing values"));
                }
                Ok(Unpacked { stamps, same, same_client })
            }
        }
        d.deserialize_seq(V)
    }
}

/// Field-for-field mirror of [`Element`] for serde; `St` is how the stamps are encoded.
/// (Human-readable: same field names and order as the derived format this replaced.)
#[derive(Serialize)]
struct ElementRef<'a, St> {
    id: ElementId,
    kind: ElementKind,
    transform: Transform,
    points: &'a [Point],
    text: &'a str,
    stroke_color: Color,
    fill_color: Color,
    stroke_width: f32,
    stroke_style: StrokeStyle,
    opacity: f32,
    font_size: f32,
    z: &'a str,
    locked: bool,
    bindings: Bindings,
    deleted: bool,
    arrowheads: Arrowheads,
    stamps: St,
    kind_stamp: Stamp,
}

/// `A` is `Arrowheads`, or `()` to read format 2, which had no such field (a unit takes
/// no bytes in postcard).
#[derive(Deserialize)]
struct ElementOwned<St, A = Arrowheads> {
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
    /// Missing from JSON written before arrowheads existed: the end-only default.
    #[serde(default)]
    arrowheads: A,
    stamps: St,
    #[serde(default)]
    kind_stamp: Stamp,
}

impl<'a, St> ElementRef<'a, St> {
    fn new(e: &'a Element, stamps: St) -> Self {
        Self {
            id: e.id,
            kind: e.kind,
            transform: e.transform,
            points: &e.points,
            text: &e.text,
            stroke_color: e.stroke_color,
            fill_color: e.fill_color,
            stroke_width: e.stroke_width,
            stroke_style: e.stroke_style,
            opacity: e.opacity,
            font_size: e.font_size,
            z: &e.z,
            locked: e.locked,
            bindings: e.bindings,
            deleted: e.deleted,
            arrowheads: e.arrowheads,
            stamps,
            kind_stamp: e.kind_stamp,
        }
    }
}

impl<St, A> ElementOwned<St, A> {
    fn into_element(self, stamps: impl FnOnce(St, Stamp) -> Stamps, arrowheads: impl FnOnce(A) -> Arrowheads) -> Element {
        Element {
            id: self.id,
            kind: self.kind,
            transform: self.transform,
            points: self.points,
            text: self.text,
            stroke_color: self.stroke_color,
            fill_color: self.fill_color,
            stroke_width: self.stroke_width,
            stroke_style: self.stroke_style,
            opacity: self.opacity,
            font_size: self.font_size,
            z: self.z,
            locked: self.locked,
            bindings: self.bindings,
            deleted: self.deleted,
            arrowheads: arrowheads(self.arrowheads),
            stamps: stamps(self.stamps, self.kind_stamp),
            kind_stamp: self.kind_stamp,
        }
    }
}

impl Serialize for Element {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        if s.is_human_readable() {
            ElementRef::new(self, &self.stamps).serialize(s)
        } else {
            ElementRef::new(self, Packed { stamps: &self.stamps, kind: self.kind_stamp }).serialize(s)
        }
    }
}

impl<'de> Deserialize<'de> for Element {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        if d.is_human_readable() {
            Ok(ElementOwned::<Stamps>::deserialize(d)?.into_element(|st, _| st, |a| a))
        } else {
            Ok(ElementOwned::<Unpacked>::deserialize(d)?.into_element(Unpacked::resolve, |a| a))
        }
    }
}

/// A document is its lamport clock plus its elements (tombstones and placeholders included).
/// Element ids are not repeated as map keys.
impl Serialize for Document {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        struct Elements<'a>(&'a Document);
        impl Serialize for Elements<'_> {
            fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
                s.collect_seq(self.0.all())
            }
        }
        (self.clock(), Elements(self)).serialize(s)
    }
}

impl<'de> Deserialize<'de> for Document {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let (clock, elements) = <(u64, Vec<Element>)>::deserialize(d)?;
        Ok(Document::from_parts(elements, clock))
    }
}

/// A [`Document`] in the binary encoding of protocol 2 / snapshot format 2: today's, without
/// `Element::arrowheads` (every element gets the end-only default).
pub struct DocumentV2(pub Document);

impl<'de> Deserialize<'de> for DocumentV2 {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct ElementV2(Element);
        impl<'de> Deserialize<'de> for ElementV2 {
            fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                let e = ElementOwned::<Unpacked, ()>::deserialize(d)?;
                Ok(ElementV2(e.into_element(Unpacked::resolve, |()| Arrowheads::default())))
            }
        }
        let (clock, elements) = <(u64, Vec<ElementV2>)>::deserialize(d)?;
        Ok(DocumentV2(Document::from_parts(elements.into_iter().map(|e| e.0).collect(), clock)))
    }
}

/// Encode `d` as protocol 2 / snapshot format 2 did (tests: fixtures for the migration path).
#[cfg(any(test, feature = "testing"))]
pub fn encode_v2(d: &Document) -> Vec<u8> {
    #[derive(Serialize)]
    struct ElementV2Ref<'a> {
        id: ElementId,
        kind: ElementKind,
        transform: Transform,
        points: &'a [Point],
        text: &'a str,
        stroke_color: Color,
        fill_color: Color,
        stroke_width: f32,
        stroke_style: StrokeStyle,
        opacity: f32,
        font_size: f32,
        z: &'a str,
        locked: bool,
        bindings: Bindings,
        deleted: bool,
        stamps: Packed<'a>,
        kind_stamp: Stamp,
    }
    let els: Vec<ElementV2Ref> = d
        .all()
        .map(|e| ElementV2Ref {
            id: e.id,
            kind: e.kind,
            transform: e.transform,
            points: &e.points,
            text: &e.text,
            stroke_color: e.stroke_color,
            fill_color: e.fill_color,
            stroke_width: e.stroke_width,
            stroke_style: e.stroke_style,
            opacity: e.opacity,
            font_size: e.font_size,
            z: &e.z,
            locked: e.locked,
            bindings: e.bindings,
            deleted: e.deleted,
            stamps: Packed { stamps: &e.stamps, kind: e.kind_stamp },
            kind_stamp: e.kind_stamp,
        })
        .collect();
    postcard::to_allocvec(&(d.clock(), els)).expect("encode v2")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::arb_element;
    use crate::{Field, Op, ops};
    use proptest::prelude::*;

    fn stamp(lamport: u64, client: u64) -> Stamp {
        Stamp { lamport, client }
    }

    #[test]
    fn create_then_own_edit_packs_small() {
        let client = 0x19_79B9_7F4A_7C15; // a full-width 53-bit browser id
        let mut d = Document::new();
        let op = ops::create(&mut d, client, ElementKind::Rectangle, vec![
            Field::Transform(Transform { x: 1.0, y: 2.0, w: 3.0, h: 4.0, rotation: 0.0 }),
            Field::StrokeColor(Color::BLACK),
            Field::FillColor(Color::TRANSPARENT),
            Field::StrokeWidth(2.0),
            Field::Opacity(1.0),
        ]);
        d.apply(&op);
        let id = op.id();
        let packed = |d: &Document| {
            let e = d.get(id).unwrap();
            postcard::to_allocvec(&Packed { stamps: &e.stamps, kind: e.kind_stamp }).unwrap().len()
        };
        // seq length + header only: every field shares the Create's stamp.
        assert_eq!(packed(&d), 1 + 4);
        let set = ops::set(&mut d, client, id, Field::Opacity(0.5));
        d.apply(&set);
        // + one lamport for the creator's own later edit.
        assert_eq!(packed(&d), 1 + 5 + 1);
        let other = ops::set(&mut d, 7, id, Field::Opacity(0.25));
        d.apply(&other);
        // Another client's stamp is written in full (7 is a one-byte varint).
        assert_eq!(packed(&d), 1 + 4 + 2);
    }

    #[test]
    fn rejects_bad_headers() {
        let decode = |vals: &[u64]| postcard::from_bytes::<Unpacked>(&postcard::to_allocvec(vals).unwrap());
        assert!(decode(&[1 | 1 << 13]).is_ok_and(|u| u.stamps.present == 1 && u.same == 1));
        // `same` outside `present`
        assert!(decode(&[1 << 13]).is_err());
        // `same` and `same_client` overlap
        assert!(decode(&[1 | 1 << 13 | 1 << 26]).is_err());
        // unknown high bits
        assert!(decode(&[1 << HEADER_BITS]).is_err());
        // tags past the first 13 sit from bit 39 up
        assert!(decode(&[1 << 39 | 1 << 40]).is_ok_and(|u| u.stamps.present == 1 << 13 && u.same == 1 << 13));
        assert!(decode(&[1 << 39 | 1 << 41, 5]).is_ok_and(|u| u.same_client == 1 << 13 && u.stamps.stamps[13].lamport == 5));
        // missing lamport / client, and trailing values
        assert!(decode(&[1]).is_err());
        assert!(decode(&[1, 5]).is_err());
        assert!(decode(&[1 | 1 << 26, 5]).is_ok_and(|u| u.stamps.stamps[0].lamport == 5));
        assert!(decode(&[1, 5, 6]).is_ok_and(|u| u.stamps.stamps[0] == stamp(5, 6)));
        assert!(decode(&[1, 5, 6, 7]).is_err());
    }

    #[test]
    fn json_keeps_the_stamp_map() {
        let id = ElementId(uuid::Uuid::from_u128(1));
        let mut d = Document::new();
        d.apply(&Op::Create { id, kind: ElementKind::Text, stamp: stamp(3, 4), fields: vec![Field::Text("hi".into())] });
        let e = d.get(id).unwrap();
        let v = serde_json::to_value(e).unwrap();
        assert_eq!(v["stamps"], serde_json::json!({ "Text": { "lamport": 3, "client": 4 } }));
        assert_eq!(v["kind_stamp"], serde_json::json!({ "lamport": 3, "client": 4 }));
        let back: Element = serde_json::from_value(v.clone()).unwrap();
        assert_eq!(&back, e);
        // Older JSON without kind_stamp still parses.
        let mut old = v;
        old.as_object_mut().unwrap().remove("kind_stamp");
        let back: Element = serde_json::from_value(old).unwrap();
        assert_eq!(back.kind_stamp, Stamp::default());
    }

    #[test]
    fn header_packs_old_tags_where_protocol_2_did() {
        let (p, s, c) = (0b1_0110_0000_0011u16, 0b0_0100_0000_0001u16, 0b1_0010_0000_0010u16);
        assert_eq!(pack_header([p, s, c]), p as u64 | (s as u64) << 13 | (c as u64) << 26);
        let all = ALL_FIELDS;
        assert_eq!(unpack_header(pack_header([all, 0, all])), Some([all, 0, all]));
        assert_eq!(unpack_header(pack_header([1 << 13, 1 << 13, 0])), Some([1 << 13, 1 << 13, 0]));
    }

    #[test]
    fn v2_documents_decode_with_end_arrowheads() {
        let mut d = Document::new();
        let a = ops::create(&mut d, 3, ElementKind::Arrow, vec![Field::Points(vec![Point::default(), Point { x: 9.0, y: 1.0 }])]);
        d.apply(&a);
        let r = ops::create(&mut d, 4, ElementKind::Rectangle, vec![Field::Opacity(0.5)]);
        d.apply(&r);
        let s = ops::set(&mut d, 5, a.id(), Field::Text("x".into()));
        d.apply(&s);
        let DocumentV2(got) = postcard::from_bytes(&encode_v2(&d)).unwrap();
        assert_eq!(got, d);
        assert_eq!(got.get(a.id()).unwrap().arrowheads, Arrowheads::default());
        // Neither encoding is mistaken for the other.
        assert!(postcard::from_bytes::<Document>(&encode_v2(&d)).is_err());
        assert!(postcard::from_bytes::<DocumentV2>(&postcard::to_allocvec(&d).unwrap()).is_err());
    }

    #[test]
    fn json_without_arrowheads_parses() {
        let id = ElementId(uuid::Uuid::from_u128(1));
        let mut d = Document::new();
        d.apply(&Op::Create { id, kind: ElementKind::Arrow, stamp: stamp(3, 4), fields: vec![Field::Arrowheads(Arrowheads::NONE)] });
        let mut v = serde_json::to_value(d.get(id).unwrap()).unwrap();
        assert_eq!(v["arrowheads"], serde_json::json!({ "start": "None", "end": "None" }));
        v.as_object_mut().unwrap().remove("arrowheads");
        let back: Element = serde_json::from_value(v).unwrap();
        assert_eq!(back.arrowheads, Arrowheads::default());
    }

    proptest! {
        #[test]
        fn element_roundtrips(e in arb_element()) {
            let bytes = postcard::to_allocvec(&e).unwrap();
            prop_assert_eq!(&postcard::from_bytes::<Element>(&bytes).unwrap(), &e);
            let json = serde_json::to_string(&e).unwrap();
            prop_assert_eq!(&serde_json::from_str::<Element>(&json).unwrap(), &e);
        }

        #[test]
        fn document_roundtrips(els in proptest::collection::vec(arb_element(), 0..6), extra in 0u64..5) {
            let mut d = Document::from_elements(els);
            for _ in 0..extra {
                d.next_stamp(1);
            }
            let bytes = postcard::to_allocvec(&d).unwrap();
            prop_assert_eq!(postcard::from_bytes::<Document>(&bytes).unwrap(), d);
        }
    }
}
