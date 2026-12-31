//! Local document replica + spatial index. OWNER: Eng 2.
//!
//! * Every change goes through [`Store::apply`] / [`Store::replace_with_snapshot`], which
//!   keep an `rstar` R-tree of live elements in sync incrementally. The tree holds the
//!   renderer's box ([`crate::render::frame::element_aabb`]: stroke, shadow, text overflow,
//!   arrowheads), so render culling is one query; selection queries filter candidates by the
//!   exact `Element::bounds()`. Arrow routing's queries (`obstacles.rs`) use each shape's
//!   upright box instead, and don't sort by paint order.
//! * `store.doc` is public for reads and for the `xtt_doc::ops` builders (which only
//!   bump the clock); never call `store.doc.apply` / `restore` directly or the index
//!   goes stale (if you must, call [`Store::rebuild_index`]).
//! * Cache invalidation for the renderer: `version` (any visible change) and
//!   [`Store::element_version`] (per element).
//! * Paint order: each element has an integer rank (ascending = painted later), so sorting a
//!   query result doesn't compare z strings. Bringing an element to the front (or creating one
//!   on top) assigns the next rank in O(1); other z changes renumber lazily on the next query.

pub mod hit;
mod obstacles;

use std::cell::RefCell;
use crate::idmap::{IdMap, IdSet};

use crate::render::Visible;
use crate::render::frame::element_aabb as render_box;
use rstar::{AABB, Envelope, RTree, RTreeObject};
use xtt_doc::geom::label_box;
use xtt_doc::{Applied, Bindings, Document, Element, ElementId, ElementKind, Field, Op, Point, paint_cmp};
use xtt_protocol::Rect;

pub use hit::{hit_element, hit_segment};
#[cfg(test)]
mod library_tests;
pub use obstacles::{obstacle_box, obstacle_for};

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

/// Integer paint ranks (see module docs).
#[derive(Default)]
struct Ranks {
    rank: IdMap<ElementId, u64>,
    /// Topmost element in paint order and the next free rank above it.
    top: Option<(String, ElementId)>,
    next: u64,
    stale: bool,
}

impl Ranks {
    fn rebuild(&mut self, doc: &Document) {
        let mut all: Vec<&Element> = doc.all().collect();
        all.sort_by(|a, b| paint_cmp(a, b));
        self.rank = all.iter().enumerate().map(|(i, e)| (e.id, i as u64)).collect();
        self.top = all.last().map(|e| (e.z.clone(), e.id));
        self.next = all.len() as u64;
        self.stale = false;
    }

    /// `e` was created or its z changed.
    fn moved(&mut self, e: &Element) {
        if self.stale {
            return;
        }
        let above_top = match &self.top {
            None => true,
            Some((z, id)) => (e.z.as_str(), e.id) > (z.as_str(), *id),
        };
        if above_top {
            self.rank.insert(e.id, self.next);
            self.next += 1;
            self.top = Some((e.z.clone(), e.id));
        } else {
            self.stale = true;
        }
    }
}

#[derive(Default)]
pub struct Store {
    pub doc: Document,
    /// Bumped whenever the document changes (renderer/ui dirty flag).
    pub version: u64,
    tree: RTree<Entry>,
    boxes: IdMap<ElementId, AABB<[f32; 2]>>,
    elem_versions: IdMap<ElementId, u64>,
    ranks: RefCell<Ranks>,
    /// Bound element → live arrows bound to it (start or end).
    arrows_by_target: IdMap<ElementId, IdSet<ElementId>>,
    /// Live arrow → its bindings as indexed in `arrows_by_target`.
    arrow_bindings: IdMap<ElementId, Bindings>,
}

/// Normalized AABB of a (possibly negative-size) rect.
fn rect_aabb(r: Rect) -> AABB<[f32; 2]> {
    AABB::from_corners([r.x, r.y], [r.x + r.w, r.y + r.h])
}

fn element_aabb(e: &Element) -> AABB<[f32; 2]> {
    let r = render_box(e);
    if [r.x, r.y, r.w, r.h].iter().all(|v| v.is_finite()) {
        rect_aabb(r)
    } else {
        bounds_aabb(e) // degenerate box at the origin for non-finite geometry
    }
}

impl Store {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn apply(&mut self, op: &Op) -> Applied {
        let z_may_change = z_may_change(op);
        let r = self.doc.apply(op);
        self.applied(r, z_may_change);
        r
    }

    /// [`Self::apply`] for an op we own (e.g. from the network): no field clones.
    pub fn apply_owned(&mut self, op: Op) -> Applied {
        let z_may_change = z_may_change(&op);
        let r = self.doc.apply_owned(op);
        self.applied(r, z_may_change);
        r
    }

    fn applied(&mut self, r: Applied, z_may_change: bool) {
        if let Applied::Changed(id) = r {
            self.version += 1;
            self.reindex(id);
            self.reindex_arrow(id);
            self.elem_versions.insert(id, self.version);
            if z_may_change && let Some(e) = self.doc.get(id) {
                self.ranks.get_mut().moved(e);
            }
        }
    }

    /// Apply ops in order; returns how many changed something.
    pub fn apply_all(&mut self, ops: &[Op]) -> usize {
        ops.iter().filter(|op| matches!(self.apply(op), Applied::Changed(_))).count()
    }

    /// [`Self::apply_all`] for owned ops (remote batches).
    pub fn apply_all_owned(&mut self, ops: Vec<Op>) -> usize {
        ops.into_iter().map(|op| self.apply_owned(op)).filter(|r| matches!(r, Applied::Changed(_))).count()
    }

    /// Replace the whole document (server snapshot). Re-apply pending local ops afterwards
    /// (the net layer emits them as a `RemoteOps` event right after the snapshot).
    pub fn replace_with_snapshot(&mut self, elements: Vec<Element>) {
        self.doc.restore(elements);
        self.version += 1;
        self.rebuild_index();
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
        self.ranks.get_mut().stale = true;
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
        let new = self.doc.get_live(id).map(element_aabb);
        let old = self.boxes.get(&id).copied();
        if new == old {
            return; // e.g. a color change: the box didn't move
        }
        if let Some(old) = old {
            self.boxes.remove(&id);
            self.tree.remove(&Entry { id, aabb: old });
        }
        if let Some(aabb) = new {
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

    /// Sort `v` into paint order using cached integer ranks.
    fn sort_paint<'s, T>(&self, v: &mut Vec<T>, el: impl Fn(&T) -> &'s Element) {
        let mut ranks = self.ranks.borrow_mut();
        if ranks.stale {
            ranks.rebuild(&self.doc);
        }
        let mut keyed: Vec<(u64, T)> = v.drain(..).map(|t| (ranks.rank.get(&el(&t).id).copied().unwrap_or(u64::MAX), t)).collect();
        keyed.sort_unstable_by(|a, b| a.0.cmp(&b.0).then_with(|| paint_cmp(el(&a.1), el(&b.1))));
        v.extend(keyed.into_iter().map(|(_, t)| t));
    }

    /// Live elements whose index box meets `r` (unsorted).
    fn candidates(&self, r: Rect) -> Vec<&Element> {
        self.tree.locate_in_envelope_intersecting(rect_aabb(r)).filter_map(|en| self.doc.get_live(en.id)).collect()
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
        self.sort_paint(&mut hits, |e| e);
        hits.into_iter().rev().map(|e| e.id).collect()
    }

    /// Topmost live shape that can hold a label and whose outline contains `p`, filled or not.
    pub fn shape_at(&self, p: Point) -> Option<ElementId> {
        let env = AABB::from_point([p.x, p.y]);
        let mut hits: Vec<&Element> = self
            .tree
            .locate_in_envelope_intersecting(env)
            .filter_map(|en| self.doc.get_live(en.id))
            .filter(|e| hit::inside_shape(e, p))
            .collect();
        self.sort_paint(&mut hits, |e| e);
        hits.last().map(|e| e.id)
    }

    /// The element whose text a double-click or the text tool at `p` edits, if any: the
    /// topmost one hit there, else the topmost shape `p` is inside, passing over shapes whose
    /// title band is elsewhere (see [`hit::edits_text_at`]).
    pub fn text_target(&self, p: Point, tolerance: f32) -> Option<ElementId> {
        let takes = |id: &ElementId| self.doc.get_live(*id).is_some_and(|e| hit::edits_text_at(e, p));
        self.hit_test_all(p, tolerance).into_iter().find(takes).or_else(|| self.shape_at(p).filter(takes))
    }

    /// Live elements whose bounds intersect `r`, in paint order ("touch" marquee).
    pub fn query(&self, r: Rect) -> Vec<&Element> {
        self.query_intersecting(r)
    }

    pub fn query_intersecting(&self, r: Rect) -> Vec<&Element> {
        let q = rect_aabb(r);
        let mut v = self.candidates(r);
        v.retain(|e| q.intersects(&bounds_aabb(e)));
        self.sort_paint(&mut v, |e| e);
        v
    }

    /// Live elements whose bounds lie fully inside `r`, in paint order (marquee selection).
    pub fn query_contained(&self, r: Rect) -> Vec<&Element> {
        let q = rect_aabb(r);
        let mut v = self.candidates(r);
        v.retain(|e| q.contains_envelope(&bounds_aabb(e)));
        self.sort_paint(&mut v, |e| e);
        v
    }

    /// Live elements whose render box meets `r`, in paint order, with that box and their
    /// version (render culling; the box comes from the index, not recomputed).
    pub fn query_visible(&self, r: Rect) -> Vec<Visible<'_>> {
        let mut v: Vec<Visible> = self
            .tree
            .locate_in_envelope_intersecting(rect_aabb(r))
            .filter_map(|en| {
                let el = self.doc.get_live(en.id)?;
                let ([x0, y0], [x1, y1]) = (en.aabb.lower(), en.aabb.upper());
                Some(Visible { el, aabb: Rect { x: x0, y: y0, w: x1 - x0, h: y1 - y0 }, version: self.element_version(en.id) })
            })
            .collect();
        self.sort_paint(&mut v, |v| v.el);
        v
    }

    /// Union of the bounds and labels of the given live elements.
    pub fn bounds_of(&self, ids: &[ElementId]) -> Option<Rect> {
        let mut acc: Option<(Point, Point)> = None;
        for id in ids {
            let Some(e) = self.doc.get_live(*id) else { continue };
            let (mut a, mut b) = e.bounds();
            // A label below its shape, or too big for it, is outside the element's own box.
            // A turned title is inside: its label box is only where it is edited.
            if !e.text.trim().is_empty()
                && xtt_doc::shape_text::turned_title(e).is_none()
                && let Some((o, s)) = label_box(e)
                && (o.x + s.x).is_finite()
                && (o.y + s.y).is_finite()
            {
                a = Point { x: a.x.min(o.x), y: a.y.min(o.y) };
                b = Point { x: b.x.max(o.x + s.x), y: b.y.max(o.y + s.y) };
            }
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

fn bounds_aabb(e: &Element) -> AABB<[f32; 2]> {
    let (a, b) = e.bounds();
    AABB::from_corners([a.x, a.y], [b.x, b.y])
}

impl crate::render::SceneSource for Store {
    fn query(&self, r: Rect) -> Vec<Visible<'_>> {
        self.query_visible(r)
    }
    fn get(&self, id: ElementId) -> Option<&Element> {
        self.doc.get_live(id)
    }
    fn content_version(&self) -> Option<u64> {
        Some(self.version)
    }
}

/// A Create or a Z Set can move an element in paint order.
fn z_may_change(op: &Op) -> bool {
    matches!(op, Op::Create { .. } | Op::Set { field: Field::Z(_), .. })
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
    fn versions() {
        let mut s = Store::new();
        let a = rect(&mut s, 0.0, 0.0, 1.0, 1.0);
        let v1 = s.element_version(a);
        assert!(v1 > 0);
        let snap = s.doc.snapshot();
        s.replace_with_snapshot(snap);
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

    fn ids(v: Vec<&Element>) -> Vec<ElementId> {
        v.into_iter().map(|e| e.id).collect()
    }

    #[test]
    fn paint_ranks_follow_z_changes() {
        let mut s = Store::new();
        let a = rect(&mut s, 0.0, 0.0, 50.0, 50.0);
        let b = rect(&mut s, 10.0, 10.0, 50.0, 50.0);
        let c = rect(&mut s, 20.0, 20.0, 50.0, 50.0);
        let all = r(-10.0, -10.0, 100.0, 100.0);
        assert_eq!(ids(s.query(all)), vec![a, b, c]);
        // bring a to front: O(1) path
        let top = xtt_doc::zindex::between(Some(&s.doc.get(c).unwrap().z), None);
        let op = ops::set(&mut s.doc, 1, a, Field::Z(top));
        s.apply(&op);
        assert!(!s.ranks.borrow().stale);
        assert_eq!(ids(s.query(all)), vec![b, c, a]);
        // send c to back: lazy renumber
        let bottom = xtt_doc::zindex::between(None, Some(&s.doc.get(b).unwrap().z));
        let op = ops::set(&mut s.doc, 1, c, Field::Z(bottom));
        s.apply(&op);
        assert!(s.ranks.borrow().stale);
        assert_eq!(ids(s.query(all)), vec![c, b, a]);
        assert_eq!(s.hit_test_all(Point { x: 30.0, y: 30.0 }, 0.0), vec![a, b, c]);
        let want: Vec<ElementId> = s.doc.visible_sorted().iter().map(|e| e.id).collect();
        let vis = s.query_visible(all);
        assert_eq!(vis.iter().map(|v| v.el.id).collect::<Vec<_>>(), want);
        assert!(vis.iter().all(|v| v.version == s.element_version(v.el.id) && v.aabb.w > 50.0));
    }

    #[test]
    fn visible_query_uses_render_box() {
        let mut s = Store::new();
        let op = ops::create(
            &mut s.doc,
            1,
            ElementKind::Sticky,
            vec![Field::Transform(Transform { x: 0.0, y: 0.0, w: 100.0, h: 100.0, rotation: 0.0 })],
        );
        s.apply(&op);
        // just right of the sticky: only its shadow reaches here
        let q = r(105.0, 50.0, 5.0, 5.0);
        assert!(s.query(q).is_empty(), "selection semantics use exact bounds");
        assert_eq!(s.query_visible(q).len(), 1, "culling keeps the shadow");
        // a color change doesn't touch the index; a move does
        let before = s.boxes.clone();
        let op = ops::set(&mut s.doc, 1, op.id(), Field::FillColor(Color([1, 2, 3, 255])));
        s.apply(&op);
        assert_eq!(s.boxes, before);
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
