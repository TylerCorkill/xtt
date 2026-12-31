//! Per-field LWW stamps, and the serde encodings of [`Element`] and [`Document`].
//!
//! Binary formats (postcard: the wire and the server's snapshots) pack an element's stamps.
//! After a `Create`, every field carries the Create's stamp (= `kind_stamp`), so one mask bit
//! says so; stamps from later edits by the creator only need their lamport. See [`Packed`].
//!
//! Human-readable formats (JSON: export, clipboard) keep the plain `{ "Transform": {..} }` map.
//!
//! Binary versions (the server's `snapshots.format`, protocol versions in `xtt_protocol`):
//! * format 2 / protocol 2–3: 13 fields (no `arrowheads`), 13-bit masks. Decoded by [`DocumentV2`].
//! * format 3 / protocol 4: 14 fields (no `routing`, `waypoints`, `anchors`, `shape`), 14-bit
//!   masks. Decoded by [`DocumentV3`].
//! * format 4 / protocol 5: current, 18 fields with [`FIELD_COUNT`]-bit masks.

use crate::{
    Anchors, Arrowheads, Bindings, Color, Document, Element, ElementId, ElementKind, FieldTag, Point, Routing, Stamp,
    StrokeStyle, Transform,
};
use serde::de::{self, SeqAccess, Visitor};
use serde::ser::{SerializeMap, SerializeSeq};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::collections::BTreeMap;
use std::fmt;

/// Number of [`FieldTag`]s; stamps are indexed by `tag as usize`.
pub const FIELD_COUNT: usize = 18;
/// Mask width of the current packed header.
const WIDTH: u32 = FIELD_COUNT as u32;
/// Mask width of format 3 (before `Routing`).
const WIDTH_V3: u32 = 14;
/// Mask width of format 2 (before `Arrowheads`).
const WIDTH_V2: u32 = 13;

/// The winning stamp of each field. Fields never written have none. A fixed table indexed by
/// tag: no allocation and no hashing per field write.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stamps {
    /// Bit `tag` set ⇔ `stamps[tag]` is meaningful. Unset slots stay `Stamp::default()`, so
    /// the derived equality is exact.
    present: u32,
    stamps: [Stamp; FIELD_COUNT],
}

impl Stamps {
    pub fn get(&self, tag: FieldTag) -> Option<&Stamp> {
        self.contains(tag).then(|| &self.stamps[tag as usize])
    }

    pub fn contains(&self, tag: FieldTag) -> bool {
        self.present & (1 << tag as u32) != 0
    }

    pub fn insert(&mut self, tag: FieldTag, stamp: Stamp) {
        self.present |= 1 << tag as u32;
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
/// [`FIELD_COUNT`]-bit masks: `present | same << W | same_client << 2W`, where `same` marks fields
/// stamped exactly `kind_stamp` and `same_client` fields stamped by `kind_stamp.client`.
/// Then, for each present field in tag order that is not `same`: its lamport, followed by its
/// client unless it is `same_client`. `W` is the mask width: fields from tag `W` on are left
/// out (format 2 has `W` = 13, format 3 has `W` = 14).
struct Packed<'a, const W: u32 = WIDTH> {
    stamps: &'a Stamps,
    kind: Stamp,
}

impl<const W: u32> Packed<'_, W> {
    fn iter(&self) -> impl Iterator<Item = (FieldTag, Stamp)> + '_ {
        self.stamps.iter().filter(|(tag, _)| (*tag as u32) < W)
    }

    fn masks(&self) -> (u32, u32) {
        let (mut same, mut same_client) = (0u32, 0u32);
        for (tag, st) in self.iter() {
            if st == self.kind {
                same |= 1 << tag as u32;
            } else if st.client == self.kind.client {
                same_client |= 1 << tag as u32;
            }
        }
        (same, same_client)
    }
}

impl<const W: u32> Serialize for Packed<'_, W> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let (same, same_client) = self.masks();
        let present = self.stamps.present & ((1u32 << W) - 1);
        let rest = (present & !same).count_ones() as usize;
        let clients = (present & !same & !same_client).count_ones() as usize;
        let mut seq = s.serialize_seq(Some(1 + rest + clients))?;
        seq.serialize_element(&(present as u64 | (same as u64) << W | (same_client as u64) << (2 * W)))?;
        for (tag, st) in self.iter() {
            let bit = 1 << tag as u32;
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

/// Decoded [`Packed`] stamps with `W`-bit header masks. Fields stamped from `kind_stamp` are
/// filled in by [`resolve`], once the element's `kind_stamp` is known.
///
/// [`resolve`]: Unpacked::resolve
struct Unpacked<const W: u32 = WIDTH> {
    stamps: Stamps,
    same: u32,
    same_client: u32,
}

impl<const W: u32> Unpacked<W> {
    fn resolve(mut self, kind: Stamp) -> Stamps {
        for (i, st) in self.stamps.stamps.iter_mut().enumerate() {
            let bit = 1u32 << i;
            if self.same & bit != 0 {
                *st = kind;
            } else if self.same_client & bit != 0 {
                st.client = kind.client;
            }
        }
        self.stamps
    }
}

impl<'de, const W: u32> Deserialize<'de> for Unpacked<W> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V<const W: u32>;
        impl<'de, const W: u32> Visitor<'de> for V<W> {
            type Value = Unpacked<W>;
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("packed stamps")
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Unpacked<W>, A::Error> {
                let mut next = |what: &'static str| -> Result<u64, A::Error> {
                    seq.next_element::<u64>()?.ok_or_else(|| de::Error::custom(format_args!("packed stamps: missing {what}")))
                };
                let header = next("header")?;
                let all = (1u64 << W) - 1;
                let present = (header & all) as u32;
                let same = (header >> W & all) as u32;
                let same_client = (header >> (2 * W) & all) as u32;
                if header >> (3 * W) != 0 || same & !present != 0 || same_client & !present != 0 || same & same_client != 0 {
                    return Err(de::Error::custom("packed stamps: inconsistent header"));
                }
                let mut stamps = Stamps { present, ..Stamps::default() };
                for (i, st) in stamps.stamps.iter_mut().enumerate() {
                    let bit = 1u32 << i;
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
        d.deserialize_seq(V::<W>)
    }
}

/// Field-for-field mirror of [`Element`] for serde; `St` is how the stamps are encoded. The
/// other parameters are [`Absent`] for fields an old format didn't have.
/// (Human-readable: same field names and order as the derived format this replaced.)
#[derive(Serialize)]
struct ElementRef<'a, St, Ah = Arrowheads, Rt = Routing, Wp = &'a [Point], An = Anchors, Sh = &'a str> {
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
    arrowheads: Ah,
    routing: Rt,
    waypoints: Wp,
    anchors: An,
    shape: Sh,
    deleted: bool,
    stamps: St,
    kind_stamp: Stamp,
}

/// A field that an old binary format didn't write: no bytes, and reads as the default.
#[derive(Clone, Copy, Default, Serialize, Deserialize)]
struct Absent;

macro_rules! absent_is_default {
    ($($t:ty),*) => {$(
        impl From<Absent> for $t {
            fn from(_: Absent) -> Self {
                Default::default()
            }
        }
    )*};
}
absent_is_default!(Arrowheads, Routing, Vec<Point>, Anchors, String);

/// The type parameters are how the later fields are read: the field's type, or [`Absent`].
/// Their defaults are for JSON written before the field existed.
#[derive(Deserialize)]
struct ElementOwned<St, Ah = Arrowheads, Rt = Routing, Wp = Vec<Point>, An = Anchors, Sh = String>
where
    Ah: Default,
    Rt: Default,
    Wp: Default,
    An: Default,
    Sh: Default,
{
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
    #[serde(default)]
    arrowheads: Ah,
    #[serde(default)]
    routing: Rt,
    #[serde(default)]
    waypoints: Wp,
    #[serde(default)]
    anchors: An,
    #[serde(default)]
    shape: Sh,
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
            arrowheads: e.arrowheads,
            routing: e.routing,
            waypoints: &e.waypoints,
            anchors: e.anchors,
            shape: &e.shape,
            deleted: e.deleted,
            stamps,
            kind_stamp: e.kind_stamp,
        }
    }
}

impl<St, Ah, Rt, Wp, An, Sh> ElementOwned<St, Ah, Rt, Wp, An, Sh>
where
    Ah: Default + Into<Arrowheads>,
    Rt: Default + Into<Routing>,
    Wp: Default + Into<Vec<Point>>,
    An: Default + Into<Anchors>,
    Sh: Default + Into<String>,
{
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
            arrowheads: self.arrowheads.into(),
            routing: self.routing.into(),
            waypoints: self.waypoints.into(),
            anchors: self.anchors.into(),
            shape: self.shape.into(),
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
            ElementRef::new(self, Packed::<WIDTH> { stamps: &self.stamps, kind: self.kind_stamp }).serialize(s)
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

/// A [`Document`] in the format-2 binary encoding (protocol 2–3, server snapshot format 2):
/// 13 fields, 13-bit stamp masks, no `arrowheads` or anything later. Binary formats only.
/// Decoding reads the missing fields as their defaults; encoding (test fixtures) drops them.
pub struct DocumentV2(pub Document);

/// A [`Document`] in the format-3 binary encoding (protocol 4, server snapshot format 3):
/// 14 fields, 14-bit stamp masks, no `routing`, `waypoints`, `anchors` or `shape`, which read
/// as their defaults. Binary formats only, decode only.
pub struct DocumentV3(pub Document);

type ElementV2 = ElementOwned<Unpacked<WIDTH_V2>, Absent, Absent, Absent, Absent, Absent>;
type ElementV3 = ElementOwned<Unpacked<WIDTH_V3>, Arrowheads, Absent, Absent, Absent, Absent>;

impl Serialize for DocumentV2 {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        struct Old<'a>(&'a Element);
        impl Serialize for Old<'_> {
            fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
                let e = self.0;
                let now = ElementRef::new(e, Packed::<WIDTH_V2> { stamps: &e.stamps, kind: e.kind_stamp });
                ElementRef {
                    id: now.id,
                    kind: now.kind,
                    transform: now.transform,
                    points: now.points,
                    text: now.text,
                    stroke_color: now.stroke_color,
                    fill_color: now.fill_color,
                    stroke_width: now.stroke_width,
                    stroke_style: now.stroke_style,
                    opacity: now.opacity,
                    font_size: now.font_size,
                    z: now.z,
                    locked: now.locked,
                    bindings: now.bindings,
                    arrowheads: Absent,
                    routing: Absent,
                    waypoints: Absent,
                    anchors: Absent,
                    shape: Absent,
                    deleted: now.deleted,
                    stamps: now.stamps,
                    kind_stamp: now.kind_stamp,
                }
                .serialize(s)
            }
        }
        struct Elements<'a>(&'a Document);
        impl Serialize for Elements<'_> {
            fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
                s.collect_seq(self.0.all().map(Old))
            }
        }
        (self.0.clock(), Elements(&self.0)).serialize(s)
    }
}

impl<'de> Deserialize<'de> for DocumentV2 {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let (clock, elements) = <(u64, Vec<ElementV2>)>::deserialize(d)?;
        let elements = elements.into_iter().map(|e| e.into_element(Unpacked::resolve)).collect();
        Ok(DocumentV2(Document::from_parts(elements, clock)))
    }
}

impl<'de> Deserialize<'de> for DocumentV3 {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let (clock, elements) = <(u64, Vec<ElementV3>)>::deserialize(d)?;
        let elements = elements.into_iter().map(|e| e.into_element(Unpacked::resolve)).collect();
        Ok(DocumentV3(Document::from_parts(elements, clock)))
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
            postcard::to_allocvec(&Packed::<WIDTH> { stamps: &e.stamps, kind: e.kind_stamp }).unwrap().len()
        };
        // seq length + header only: every field shares the Create's stamp.
        assert_eq!(packed(&d), 1 + 4);
        let set = ops::set(&mut d, client, id, Field::Opacity(0.5));
        d.apply(&set);
        // + one lamport for the creator's own later edit (the `same_client` bit of Opacity,
        // bit 2·18 + 7, takes the header to 7 bytes).
        assert_eq!(packed(&d), 1 + 7 + 1);
        let other = ops::set(&mut d, 7, id, Field::Opacity(0.25));
        d.apply(&other);
        // Another client's stamp is written in full (7 is a one-byte varint).
        assert_eq!(packed(&d), 1 + 4 + 2);
    }

    #[test]
    fn rejects_bad_headers() {
        let decode = |vals: &[u64]| postcard::from_bytes::<Unpacked>(&postcard::to_allocvec(vals).unwrap());
        assert!(decode(&[1 | 1 << 18]).is_ok_and(|u| u.stamps.present == 1 && u.same == 1));
        // The last field (Shape, tag 17) fits each mask.
        assert!(decode(&[1 << 17 | 1 << 35]).is_ok_and(|u| u.stamps.contains(FieldTag::Shape)));
        assert!(decode(&[1 << 17 | 1 << 53]).is_err(), "needs a lamport");
        assert!(decode(&[1 << 17 | 1 << 53, 5]).is_ok_and(|u| u.stamps.contains(FieldTag::Shape)));
        // `same` outside `present`
        assert!(decode(&[1 << 18]).is_err());
        // `same` and `same_client` overlap
        assert!(decode(&[1 | 1 << 18 | 1 << 36]).is_err());
        // unknown high bits
        assert!(decode(&[1 << 54]).is_err());
        // missing lamport / client, and trailing values
        assert!(decode(&[1]).is_err());
        assert!(decode(&[1, 5]).is_err());
        assert!(decode(&[1 | 1 << 36, 5]).is_ok_and(|u| u.stamps.stamps[0].lamport == 5));
        assert!(decode(&[1, 5, 6]).is_ok_and(|u| u.stamps.stamps[0] == stamp(5, 6)));
        assert!(decode(&[1, 5, 6, 7]).is_err());
    }

    /// All 18 fields pack into the 32-bit masks: every one `same`, `same_client` or written out.
    #[test]
    fn all_fields_pack() {
        for kind in [stamp(1, 1), stamp(2, 1), stamp(3, 9)] {
            let mut stamps = Stamps::default();
            for tag in Element::ALL_TAGS {
                stamps.insert(tag, stamp(2, 1));
            }
            assert_eq!((stamps.len(), stamps.present), (FIELD_COUNT, (1 << FIELD_COUNT) - 1));
            let bytes = postcard::to_allocvec(&Packed::<WIDTH> { stamps: &stamps, kind }).unwrap();
            assert_eq!(postcard::from_bytes::<Unpacked>(&bytes).unwrap().resolve(kind), stamps);
        }
    }

    /// Format 2 (13 fields, 13-bit masks) still decodes: arrows read as an end head only.
    #[test]
    fn format_2_documents_decode() {
        let decode_v2 = |vals: &[u64]| postcard::from_bytes::<Unpacked<WIDTH_V2>>(&postcard::to_allocvec(vals).unwrap());
        assert!(decode_v2(&[1 | 1 << 13 | 1 << 26]).is_err(), "13-bit overlap");
        assert!(decode_v2(&[1 << 39]).is_err());
        assert!(decode_v2(&[1 << 12 | 1 << 25]).is_ok_and(|u| u.stamps.contains(FieldTag::Deleted)));
        // Format 3 had 14-bit masks.
        let decode_v3 = |vals: &[u64]| postcard::from_bytes::<Unpacked<WIDTH_V3>>(&postcard::to_allocvec(vals).unwrap());
        assert!(decode_v3(&[1 << 13 | 1 << 27]).is_ok_and(|u| u.stamps.contains(FieldTag::Arrowheads)));
        assert!(decode_v3(&[1 << 42]).is_err());

        let mut d = Document::new();
        let arrow = ops::create(&mut d, 3, ElementKind::Arrow, vec![Field::StrokeWidth(4.0)]);
        d.apply(&arrow);
        let rect = ops::create(&mut d, 3, ElementKind::Rectangle, vec![Field::Text("r".into())]);
        d.apply(&rect);
        let edit = ops::set(&mut d, 9, rect.id(), Field::Opacity(0.5));
        d.apply(&edit);
        let old = postcard::to_allocvec(&DocumentV2(d.clone())).unwrap();
        let back = postcard::from_bytes::<DocumentV2>(&old).unwrap().0;
        assert_eq!(back, d);
        assert_eq!(back.get(arrow.id()).unwrap().arrowheads, Arrowheads::END);
        // The two formats differ: one can't be read as the other.
        assert!(postcard::from_bytes::<Document>(&old).is_err());

        // Heads written since are dropped by the old encoding (a fixture-only path).
        let both = ops::set(&mut d, 3, arrow.id(), Field::Arrowheads(Arrowheads::BOTH));
        d.apply(&both);
        let back = postcard::from_bytes::<DocumentV2>(&postcard::to_allocvec(&DocumentV2(d.clone())).unwrap()).unwrap().0;
        let a = back.get(arrow.id()).unwrap();
        assert_eq!(a.arrowheads, Arrowheads::END);
        assert!(!a.stamps.contains(FieldTag::Arrowheads));
        let cur = postcard::from_bytes::<Document>(&postcard::to_allocvec(&d).unwrap()).unwrap();
        assert_eq!(cur.get(arrow.id()).unwrap().arrowheads, Arrowheads::BOTH);
        assert_eq!(cur, d);
    }

    #[test]
    fn json_without_arrowheads_reads_the_default() {
        let id = ElementId(uuid::Uuid::from_u128(2));
        let mut d = Document::new();
        d.apply(&Op::Create {
            id,
            kind: ElementKind::Arrow,
            stamp: stamp(1, 1),
            fields: vec![Field::Arrowheads(Arrowheads::START)],
        });
        let mut v = serde_json::to_value(d.get(id).unwrap()).unwrap();
        assert_eq!(v["arrowheads"], serde_json::json!({ "start": "Arrow", "end": "None" }));
        v.as_object_mut().unwrap().remove("arrowheads");
        let back: Element = serde_json::from_value(v).unwrap();
        assert_eq!(back.arrowheads, Arrowheads::END);
    }

    #[test]
    fn json_without_the_phase_1_fields_reads_defaults() {
        let mut d = Document::new();
        let op = ops::create(&mut d, 1, ElementKind::Arrow, vec![
            Field::Routing(Routing::Elbow),
            Field::Waypoints(vec![Point { x: 1.0, y: 2.0 }]),
            Field::Anchors(Anchors { start: Some(Point { x: 0.0, y: 0.5 }), end: None }),
            Field::Shape("uml.class".into()),
        ]);
        d.apply(&op);
        let e = d.get(op.id()).unwrap();
        let mut v = serde_json::to_value(e).unwrap();
        assert_eq!(v["routing"], "Elbow");
        assert_eq!(v["waypoints"], serde_json::json!([{ "x": 1.0, "y": 2.0 }]));
        assert_eq!(v["anchors"], serde_json::json!({ "start": { "x": 0.0, "y": 0.5 }, "end": null }));
        assert_eq!(v["shape"], "uml.class");
        for key in ["routing", "waypoints", "anchors", "shape"] {
            v.as_object_mut().unwrap().remove(key);
        }
        let back: Element = serde_json::from_value(v).unwrap();
        assert_eq!((back.routing, back.anchors), (Routing::Straight, Anchors::default()));
        assert!(back.waypoints.is_empty() && back.shape.is_empty());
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
