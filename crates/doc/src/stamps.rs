//! Per-field LWW stamps, and the serde encodings of [`Element`] and [`Document`].
//!
//! Binary formats (postcard: the wire and the server's snapshots) pack an element's stamps.
//! After a `Create`, every field carries the Create's stamp (= `kind_stamp`), so one mask bit
//! says so; stamps from later edits by the creator only need their lamport. See [`Packed`].
//!
//! Human-readable formats (JSON: export, clipboard) keep the plain `{ "Transform": {..} }` map.

use crate::{Bindings, Color, Document, Element, ElementId, ElementKind, FieldTag, Point, Stamp, StrokeStyle, Transform};
use serde::de::{self, SeqAccess, Visitor};
use serde::ser::{SerializeMap, SerializeSeq};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::collections::BTreeMap;
use std::fmt;

/// Number of [`FieldTag`]s; stamps are indexed by `tag as usize`.
pub const FIELD_COUNT: usize = 13;
const ALL_FIELDS: u16 = (1 << FIELD_COUNT) - 1;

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
/// 13-bit masks: `present | same << 13 | same_client << 26`, where `same` marks fields
/// stamped exactly `kind_stamp` and `same_client` fields stamped by `kind_stamp.client`.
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
        seq.serialize_element(&(present as u64 | (same as u64) << 13 | (same_client as u64) << 26))?;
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
                let present = (header & ALL_FIELDS as u64) as u16;
                let same = (header >> 13 & ALL_FIELDS as u64) as u16;
                let same_client = (header >> 26 & ALL_FIELDS as u64) as u16;
                if header >> 39 != 0 || same & !present != 0 || same_client & !present != 0 || same & same_client != 0 {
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
    stamps: St,
    kind_stamp: Stamp,
}

#[derive(Deserialize)]
struct ElementOwned<St> {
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
            stamps,
            kind_stamp: e.kind_stamp,
        }
    }
}

impl<St> ElementOwned<St> {
    fn into_element(self, stamps: impl FnOnce(St, Stamp) -> Stamps) -> Element {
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
            Ok(ElementOwned::<Stamps>::deserialize(d)?.into_element(|st, _| st))
        } else {
            Ok(ElementOwned::<Unpacked>::deserialize(d)?.into_element(Unpacked::resolve))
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
        assert!(decode(&[1 << 39]).is_err());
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
