//! Local document replica + spatial index. OWNER: Eng 2.
//!
//! * Every change goes through [`Store::apply`] / [`Store::replace_with_snapshot`], which
//!   keep an `rstar` R-tree of live element bounds in sync incrementally.
//! * `store.doc` is public for reads and for the `xtt_doc::ops` builders (which only
//!   bump the clock); never call `store.doc.apply` / `restore` directly or the index
//!   goes stale (if you must, call [`Store::rebuild_index`]).
//! * Cache invalidation for the renderer: `version` (any visible change),
//!   [`Store::element_version`] (per element) and [`Store::take_dirty`].

pub mod hit;

use std::collections::{HashMap, HashSet};

use rstar::{AABB, RTree, RTreeObject};
use xtt_doc::{Applied, Bindings, Document, Element, ElementId, ElementKind, Op, Point, paint_cmp};
use xtt_protocol::Rect;

pub use hit::hit_element;

#[derive(Clone, Debug, PartialEq)]
struct Entry {
    id: ElementId,
    aabb: AABB<[f32; 2]>,
}

impl RTreeObject for Entry {
    type Envelope = AABB<[f32; 2]>;
    fn envelope(&self) -> Self::Envelope {
        self.aabb
    }
}

/// Elements changed since the last [`Store::take_dirty`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Dirty {
    /// Everything may have changed (snapshot replaced the document).
    pub all: bool,
    /// Ids whose element changed (created, edited, deleted, restored).
    pub ids: HashSet<ElementId>,
}

impl Dirty {
    pub fn is_empty(&self) -> bool {
        !self.all && self.ids.is_empty()
    }
}

#[derive(Default)]
pub struct Store {
    pub doc: Document,
    /// Bumped whenever the document changes (renderer/ui dirty flag).
    pub version: u64,
    tree: RTree<Entry>,
    boxes: HashMap<ElementId, AABB<[f32; 2]>>,
    elem_versions: HashMap<ElementId, u64>,
    dirty: Dirty,
    /// Bound element → live arrows bound to it (start or end).
    arrows_by_target: HashMap<ElementId, HashSet<ElementId>>,
    /// Live arrow → its bindings as indexed in `arrows_by_target`.
    arrow_bindings: HashMap<ElementId, Bindings>,
}

fn rect_aabb(r: Rect) -> AABB<[f32; 2]> {
    AABB::from_corners([r.x, r.y], [r.x + r.w, r.y + r.h])
}

fn element_aabb(e: &Element) -> AABB<[f32; 2]> {
    let (a, b) = e.bounds();
    AABB::from_corners([a.x, a.y], [b.x, b.y])
}

impl Store {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn apply(&mut self, op: &Op) -> Applied {
        let r = self.doc.apply(op);
        if let Applied::Changed(id) = r {
            self.version += 1;
            self.reindex(id);
            self.reindex_arrow(id);
            self.dirty.ids.insert(id);
            self.elem_versions.insert(id, self.version);
        }
        r
    }

    /// Apply ops in order; returns how many changed something.
    pub fn apply_all(&mut self, ops: &[Op]) -> usize {
        ops.iter().filter(|op| matches!(self.apply(op), Applied::Changed(_))).count()
    }

    /// Replace the whole document (server snapshot). Re-apply pending local ops afterwards
    /// (the net layer emits them as a `RemoteOps` event right after the snapshot).
    pub fn replace_with_snapshot(&mut self, elements: Vec<Element>) {
        self.doc.restore(elements);
        self.version += 1;
        self.rebuild_index();
        self.dirty.all = true;
        self.dirty.ids.clear();
        let v = self.version;
        self.elem_versions = self.doc.all().map(|e| (e.id, v)).collect();
    }

    /// Rebuild the spatial index from scratch (bulk load).
    pub fn rebuild_index(&mut self) {
        let entries: Vec<Entry> = self
            .doc
            .all()
            .filter(|e| e.is_live())
            .map(|e| Entry { id: e.id, aabb: element_aabb(e) })
            .collect();
        self.boxes = entries.iter().map(|e| (e.id, e.aabb)).collect();
        self.tree = RTree::bulk_load(entries);
        self.arrows_by_target.clear();
        self.arrow_bindings.clear();
        let arrows: Vec<ElementId> = self.doc.all().filter(|e| e.kind == ElementKind::Arrow).map(|e| e.id).collect();
        for id in arrows {
            self.reindex_arrow(id);
        }
    }

    /// Keep the arrow-binding reverse index in sync with element `id` (any kind: its kind,
    /// liveness or bindings may have changed).
    fn reindex_arrow(&mut self, id: ElementId) {
        let now = self
            .doc
            .get_live(id)
            .filter(|e| e.kind == ElementKind::Arrow)
            .map(|e| e.bindings)
            .filter(|b| b.start.is_some() || b.end.is_some());
        let old = self.arrow_bindings.get(&id).copied();
        if old == now {
            return;
        }
        if let Some(b) = old {
            self.arrow_bindings.remove(&id);
            for t in [b.start, b.end].into_iter().flatten() {
                if let Some(set) = self.arrows_by_target.get_mut(&t) {
                    set.remove(&id);
                    if set.is_empty() {
                        self.arrows_by_target.remove(&t);
                    }
                }
            }
        }
        if let Some(b) = now {
            self.arrow_bindings.insert(id, b);
            for t in [b.start, b.end].into_iter().flatten() {
                self.arrows_by_target.entry(t).or_default().insert(id);
            }
        }
    }

    /// Live arrows bound (at either end) to `target`.
    pub fn arrows_bound_to(&self, target: ElementId) -> impl Iterator<Item = ElementId> + '_ {
        self.arrows_by_target.get(&target).into_iter().flatten().copied()
    }

    fn reindex(&mut self, id: ElementId) {
        if let Some(old) = self.boxes.remove(&id) {
            self.tree.remove(&Entry { id, aabb: old });
        }
        if let Some(e) = self.doc.get_live(id) {
            let aabb = element_aabb(e);
            self.boxes.insert(id, aabb);
            self.tree.insert(Entry { id, aabb });
        }
    }

    pub fn get(&self, id: ElementId) -> Option<&Element> {
        self.doc.get(id)
    }

    /// Version at which `id` last changed (0 = never seen). Cache key for renderers.
    pub fn element_version(&self, id: ElementId) -> u64 {
        self.elem_versions.get(&id).copied().unwrap_or(0)
    }

    /// Changes since the last call (single consumer — normally the app hands it to the renderer).
    pub fn take_dirty(&mut self) -> Dirty {
        std::mem::take(&mut self.dirty)
    }

    /// Topmost live element under `p` (world), with `tolerance` in world units.
    pub fn hit_test(&self, p: Point, tolerance: f32) -> Option<ElementId> {
        self.hit_test_all(p, tolerance).into_iter().next()
    }

    /// Every live element under `p`, topmost first.
    pub fn hit_test_all(&self, p: Point, tolerance: f32) -> Vec<ElementId> {
        let t = tolerance.max(0.0);
        let env = AABB::from_corners([p.x - t, p.y - t], [p.x + t, p.y + t]);
        let mut hits: Vec<&Element> = self
            .tree
            .locate_in_envelope_intersecting(env)
            .filter_map(|en| self.doc.get_live(en.id))
            .filter(|e| hit_element(e, p, t))
            .collect();
        hits.sort_by(|a, b| paint_cmp(b, a));
        hits.into_iter().map(|e| e.id).collect()
    }

    /// Live elements whose bounds intersect `r`, in paint order (culling, "touch" marquee).
    pub fn query(&self, r: Rect) -> Vec<&Element> {
        self.query_intersecting(r)
    }

    pub fn query_intersecting(&self, r: Rect) -> Vec<&Element> {
        let mut v: Vec<&Element> = self
            .tree
            .locate_in_envelope_intersecting(rect_aabb(r))
            .filter_map(|en| self.doc.get_live(en.id))
            .collect();
        v.sort_by(|a, b| paint_cmp(a, b));
        v
    }

    /// Live elements whose bounds lie fully inside `r`, in paint order (marquee selection).
    pub fn query_contained(&self, r: Rect) -> Vec<&Element> {
        let mut v: Vec<&Element> = self
            .tree
            .locate_in_envelope(rect_aabb(r))
            .filter_map(|en| self.doc.get_live(en.id))
            .collect();
        v.sort_by(|a, b| paint_cmp(a, b));
        v
    }

    /// Union of the bounds of the given live elements.
    pub fn bounds_of(&self, ids: &[ElementId]) -> Option<Rect> {
        let mut acc: Option<(Point, Point)> = None;
        for id in ids {
            let Some(e) = self.doc.get_live(*id) else { continue };
            let (a, b) = e.bounds();
            acc = Some(match acc {
                None => (a, b),
                Some((lo, hi)) => (
                    Point { x: lo.x.min(a.x), y: lo.y.min(a.y) },
                    Point { x: hi.x.max(b.x), y: hi.y.max(b.y) },
                ),
            });
        }
        acc.map(|(a, b)| Rect { x: a.x, y: a.y, w: b.x - a.x, h: b.y - a.y })
    }

    /// Number of live elements in the index.
    pub fn live_count(&self) -> usize {
        self.tree.size()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use xtt_doc::{Color, ElementKind, Field, Transform, ops};

    fn rect(store: &mut Store, x: f32, y: f32, w: f32, h: f32) -> ElementId {
        let op = ops::create(
            &mut store.doc,
            1,
            ElementKind::Rectangle,
            vec![Field::Transform(Transform { x, y, w, h, rotation: 0.0 }), Field::FillColor(Color([9, 9, 9, 255]))],
        );
        store.apply(&op);
        op.id()
    }

    fn r(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect { x, y, w, h }
    }

    #[test]
    fn index_tracks_edits() {
        let mut s = Store::new();
        let a = rect(&mut s, 0.0, 0.0, 10.0, 10.0);
        let b = rect(&mut s, 100.0, 100.0, 10.0, 10.0);
        assert_eq!(s.query(r(-5.0, -5.0, 20.0, 20.0)).len(), 1);
        let mv = ops::set(&mut s.doc, 1, a, Field::Transform(Transform { x: 200.0, y: 0.0, w: 10.0, h: 10.0, rotation: 0.0 }));
        s.apply(&mv);
        assert!(s.query(r(-5.0, -5.0, 20.0, 20.0)).is_empty());
        assert_eq!(s.hit_test(Point { x: 205.0, y: 5.0 }, 0.0), Some(a));
        let del = ops::delete(&mut s.doc, 1, &[b]);
        s.apply_all(&del);
        assert!(s.query(r(90.0, 90.0, 30.0, 30.0)).is_empty());
        assert_eq!(s.live_count(), 1);
        let res = ops::restore(&mut s.doc, 1, &[b]);
        s.apply_all(&res);
        assert_eq!(s.query(r(90.0, 90.0, 30.0, 30.0)).len(), 1);
    }

    #[test]
    fn hit_order_and_marquee() {
        let mut s = Store::new();
        let a = rect(&mut s, 0.0, 0.0, 50.0, 50.0);
        let b = rect(&mut s, 25.0, 25.0, 50.0, 50.0);
        assert_eq!(s.hit_test_all(Point { x: 30.0, y: 30.0 }, 1.0), vec![b, a]);
        let contained: Vec<_> = s.query_contained(r(-5.0, -5.0, 60.0, 60.0)).iter().map(|e| e.id).collect();
        assert_eq!(contained, vec![a]);
        let inter: Vec<_> = s.query_intersecting(r(-5.0, -5.0, 60.0, 60.0)).iter().map(|e| e.id).collect();
        assert_eq!(inter, vec![a, b]);
        // negative-size rect (dragging up-left) works too
        assert_eq!(s.query_contained(r(55.0, 55.0, -60.0, -60.0)).len(), 1);
        let bb = s.bounds_of(&[a, b]).unwrap();
        assert_eq!((bb.x, bb.y, bb.w, bb.h), (-1.0, -1.0, 77.0, 77.0));
    }

    #[test]
    fn dirty_and_versions() {
        let mut s = Store::new();
        let a = rect(&mut s, 0.0, 0.0, 1.0, 1.0);
        let v1 = s.element_version(a);
        assert!(v1 > 0);
        let d = s.take_dirty();
        assert!(d.ids.contains(&a) && !d.all);
        assert!(s.take_dirty().is_empty());
        let snap = s.doc.snapshot();
        s.replace_with_snapshot(snap);
        assert!(s.take_dirty().all);
        assert!(s.element_version(a) > v1);
        assert_eq!(s.live_count(), 1);
        // duplicate op: no version bump
        let v = s.version;
        let op = ops::set(&mut s.doc, 1, a, Field::Opacity(0.5));
        s.apply(&op);
        s.apply(&op);
        assert_eq!(s.version, v + 1);
    }

    #[test]
    fn arrow_index_tracks_bindings_and_deletes() {
        let mut s = Store::new();
        let a = rect(&mut s, 0.0, 0.0, 10.0, 10.0);
        let b = rect(&mut s, 50.0, 0.0, 10.0, 10.0);
        let op = ops::create(&mut s.doc, 1, ElementKind::Arrow, vec![Field::Bindings(Bindings { start: Some(a), end: Some(b) })]);
        s.apply(&op);
        let arrow = op.id();
        let bound = |s: &Store, t| s.arrows_bound_to(t).collect::<Vec<_>>();
        assert_eq!(bound(&s, a), vec![arrow]);
        assert_eq!(bound(&s, b), vec![arrow]);
        let rebind = ops::set(&mut s.doc, 1, arrow, Field::Bindings(Bindings { start: Some(a), end: None }));
        s.apply(&rebind);
        assert!(bound(&s, b).is_empty());
        let del = ops::delete(&mut s.doc, 1, &[arrow]);
        s.apply_all(&del);
        assert!(bound(&s, a).is_empty(), "deleted arrows are not indexed");
        let res = ops::restore(&mut s.doc, 1, &[arrow]);
        s.apply_all(&res);
        assert_eq!(bound(&s, a), vec![arrow]);
        let snap = s.doc.snapshot();
        s.replace_with_snapshot(snap);
        assert_eq!(bound(&s, a), vec![arrow], "rebuilt from a snapshot");
    }

    proptest! {
        /// The R-tree always agrees with a linear scan over element bounds.
        #[test]
        fn index_matches_linear_scan(
            steps in proptest::collection::vec((0u8..4, 0usize..16, -200f32..200.0, -200f32..200.0, 0f32..80.0), 1..60),
            q in (-250f32..250.0, -250f32..250.0, 0f32..300.0, 0f32..300.0),
        ) {
            let mut s = Store::new();
            let mut ids: Vec<ElementId> = vec![];
            for (k, i, x, y, w) in steps {
                match k {
                    0 => ids.push(rect(&mut s, x, y, w, w / 2.0)),
                    1 if !ids.is_empty() => {
                        let id = ids[i % ids.len()];
                        let op = ops::set(&mut s.doc, 1, id, Field::Transform(Transform { x, y, w, h: w, rotation: x / 50.0 }));
                        s.apply(&op);
                    }
                    2 if !ids.is_empty() => {
                        let o = ops::delete(&mut s.doc, 1, &[ids[i % ids.len()]]);
                        s.apply_all(&o);
                    }
                    3 if !ids.is_empty() => {
                        let o = ops::restore(&mut s.doc, 1, &[ids[i % ids.len()]]);
                        s.apply_all(&o);
                    }
                    _ => {}
                }
            }
            let qr = r(q.0, q.1, q.2, q.3);
            let got: Vec<ElementId> = s.query(qr).iter().map(|e| e.id).collect();
            let want: Vec<ElementId> = s
                .doc
                .visible_sorted()
                .into_iter()
                .filter(|e| {
                    let (a, b) = e.bounds();
                    a.x <= qr.x + qr.w && b.x >= qr.x && a.y <= qr.y + qr.h && b.y >= qr.y
                })
                .map(|e| e.id)
                .collect();
            prop_assert_eq!(got, want);
        }
    }
}
