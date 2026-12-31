//! What an elbow arrow has to go around, found through the spatial index.
//!
//! Obstacles are shapes and sticky notes, by their upright box (rotation counted, stroke and
//! shadow not), except a frame, a shape arrows cross (a lifeline, say) and a shape that surrounds one of the arrow's ends. A path crosses a box
//! only by going more than [`TOLERANCE`] inside it: touching or running along an edge doesn't
//! count. Neither query sorts by paint order; both answer in element id order.

use super::{Store, rect_aabb};
use crate::tools::geom::{element_aabb, transform_aabb};
use crate::tools::pins;
use crate::tools::router::End;
use xtt_doc::{Element, ElementId, ElementKind, Point, Routing, shapes};
use xtt_protocol::Rect;

/// Slack for "inside" and "contains", so that rounding doesn't turn a shared edge into either
/// a crossing or a gap (world units).
const TOLERANCE: f64 = 0.01;

/// The box of `e` if it is something arrows go around: a live shape or sticky note with
/// finite geometry, and not a frame. Sizes are never negative. This is the rule before looking at any
/// particular arrow; [`obstacle_for`] adds the arrow's ends.
pub fn obstacle_box(e: &Element) -> Option<Rect> {
    let solid = matches!(
        e.kind,
        ElementKind::Rectangle
            | ElementKind::RoundedRectangle
            | ElementKind::Ellipse
            | ElementKind::Diamond
            | ElementKind::Sticky
            | ElementKind::Shape
    );
    let t = &e.transform;
    let crossed = shapes::of(e).is_some_and(|d| d.crossable);
    if !solid || crossed || shapes::is_frame(e) || !e.is_live() || ![t.x, t.y, t.w, t.h, t.rotation].iter().all(|v| v.is_finite()) {
        return None;
    }
    let r = upright(element_aabb(e));
    [r.x, r.y, r.w, r.h, r.x + r.w, r.y + r.h].iter().all(|v| v.is_finite()).then_some(r)
}

/// [`obstacle_box`] of `e` for an arrow with these ends: `None` also when `e` surrounds one of
/// them, that is, contains the whole box of the end's shape, or the point of a free end. An
/// end's own shape surrounds it, so it is never an obstacle to its arrow.
pub fn obstacle_for(e: &Element, ends: &[End; 2]) -> Option<Rect> {
    obstacle_box(e).filter(|r| !surrounds_an_end(*r, ends))
}

/// `r` with non-negative sizes.
fn upright(r: Rect) -> Rect {
    Rect { x: r.x.min(r.x + r.w), y: r.y.min(r.y + r.h), w: r.w.abs(), h: r.h.abs() }
}

/// Edges of `r` as `[x0, y0, x1, y1]`, in f64 so that adding sizes doesn't round.
fn edges(r: Rect) -> [f64; 4] {
    let (x, y) = (f64::from(r.x), f64::from(r.y));
    [x, y, x + f64::from(r.w), y + f64::from(r.h)]
}

fn surrounds_an_end(outer: Rect, ends: &[End; 2]) -> bool {
    let o = edges(outer);
    ends.iter().any(|end| {
        let inner = match *end {
            End::Free(p) => Rect { x: p.x, y: p.y, w: 0.0, h: 0.0 },
            End::Shape { transform: t, .. } => upright(transform_aabb(&t)),
        };
        let i = edges(inner);
        i[0] >= o[0] - TOLERANCE && i[1] >= o[1] - TOLERANCE && i[2] <= o[2] + TOLERANCE && i[3] <= o[3] + TOLERANCE
    })
}

/// Whether the segment `a`–`b`, in any direction, goes inside `r` grown by `margin`.
fn crosses(a: Point, b: Point, r: Rect, margin: f32) -> bool {
    let [x0, y0, x1, y1] = edges(r);
    let inset = TOLERANCE - f64::from(margin);
    // The part of the segment (as fractions of it) inside the box on both axes.
    let (mut from, mut to) = (0.0f64, 1.0f64);
    for (p, q, lo, hi) in [(a.x, b.x, x0 + inset, x1 - inset), (a.y, b.y, y0 + inset, y1 - inset)] {
        let (p, d) = (f64::from(p), f64::from(q) - f64::from(p));
        if lo >= hi {
            return false;
        }
        if d == 0.0 {
            if p <= lo || p >= hi {
                return false;
            }
        } else {
            let (s, t) = ((lo - p) / d, (hi - p) / d);
            from = from.max(s.min(t));
            to = to.min(s.max(t));
        }
    }
    from < to
}

fn finite(p: Point) -> bool {
    p.x.is_finite() && p.y.is_finite()
}

impl Store {
    /// The two ends of `arrow` as it is stored: the shape it is bound to, or, for an end that
    /// is unbound (or bound to something no longer live), its point in world space. `None` for
    /// a path with fewer than two points.
    pub fn arrow_ends(&self, arrow: &Element) -> Option<[End; 2]> {
        let (first, last) = match arrow.points.as_slice() {
            [first, .., last] => (*first, *last),
            _ => return None,
        };
        let end = |target: Option<ElementId>, anchor: Option<Point>, p: Point| match target.and_then(|id| self.doc.get_live(id)) {
            Some(s) => pins::end_of(s, anchor),
            None => End::Free(arrow.local_to_world(p)),
        };
        let (b, a) = (arrow.bindings, arrow.anchors);
        let mut ends = [end(b.start, a.start, first), end(b.end, a.end, last)];
        crate::tools::lifelines::orient(&mut ends);
        Some(ends)
    }

    /// The obstacles whose box touches `area`, with their boxes. `own` and `ends` are as for
    /// [`Store::obstacles_crossed`]. In no particular order.
    pub fn obstacles_near(&self, area: Rect, own: [Option<ElementId>; 2], ends: &[End; 2]) -> Vec<(ElementId, Rect)> {
        let near = |r: &Rect| {
            let ([a0, b0, a1, b1], [x0, y0, x1, y1]) = (edges(area), edges(*r));
            x0 <= a1 && x1 >= a0 && y0 <= b1 && y1 >= b0
        };
        self.tree
            .locate_in_envelope_intersecting(rect_aabb(area))
            .filter(|entry| !own.contains(&Some(entry.id)))
            .filter_map(|entry| Some((entry.id, obstacle_for(self.doc.get_live(entry.id)?, ends)?)))
            .filter(|(_, r)| near(r))
            .collect()
    }

    /// The obstacles that `path` (world points, any directions) crosses when each box is grown
    /// by `margin`, with their boxes *without* the margin. `own` are the shapes the arrow is
    /// bound to, which are left out, as is any shape surrounding one of `ends`. In id order,
    /// each once.
    pub fn obstacles_crossed(
        &self,
        path: &[Point],
        margin: f32,
        own: [Option<ElementId>; 2],
        ends: &[End; 2],
    ) -> Vec<(ElementId, Rect)> {
        let margin = margin.max(0.0);
        let mut found: Vec<(ElementId, Rect)> = Vec::new();
        for w in path.windows(2) {
            let (a, b) = (w[0], w[1]);
            if !finite(a) || !finite(b) {
                continue;
            }
            let reach = Rect {
                x: a.x.min(b.x) - margin,
                y: a.y.min(b.y) - margin,
                w: (a.x - b.x).abs() + 2.0 * margin,
                h: (a.y - b.y).abs() + 2.0 * margin,
            };
            // The index box of a shape contains its own box, so this misses nothing.
            for entry in self.tree.locate_in_envelope_intersecting(rect_aabb(reach)) {
                if own.contains(&Some(entry.id)) {
                    continue;
                }
                let Some(r) = self.doc.get_live(entry.id).and_then(|e| obstacle_for(e, ends)) else { continue };
                if crosses(a, b, r, margin) {
                    found.push((entry.id, r));
                }
            }
        }
        found.sort_unstable_by_key(|(id, _)| *id);
        found.dedup_by_key(|(id, _)| *id);
        found
    }

    /// The elbow arrows whose stored path crosses the box of `shape` (no margin), in id order.
    /// Leaves out arrows bound to `shape`, arrows with waypoints and arrows with an end that
    /// `shape` surrounds. Locked arrows are included. Empty when `shape` is not an obstacle.
    pub fn elbow_arrows_crossing(&self, shape: ElementId) -> Vec<ElementId> {
        let Some(r) = self.doc.get_live(shape).and_then(obstacle_box) else { return Vec::new() };
        let crossed = |arrow: &Element| {
            if arrow.kind != ElementKind::Arrow
                || arrow.routing != Routing::Elbow
                || !arrow.waypoints.is_empty()
                || [arrow.bindings.start, arrow.bindings.end].contains(&Some(shape))
                || self.arrow_ends(arrow).is_none_or(|ends| surrounds_an_end(r, &ends))
            {
                return false;
            }
            arrow.points.windows(2).any(|w| crosses(arrow.local_to_world(w[0]), arrow.local_to_world(w[1]), r, 0.0))
        };
        let mut found: Vec<ElementId> = self
            .tree
            .locate_in_envelope_intersecting(rect_aabb(r))
            .filter(|entry| self.doc.get_live(entry.id).is_some_and(crossed))
            .map(|entry| entry.id)
            .collect();
        found.sort_unstable();
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use xtt_doc::{Bindings, Color, Field, Transform, ops};

    const SOLID: [ElementKind; 6] = [
        ElementKind::Rectangle,
        ElementKind::RoundedRectangle,
        ElementKind::Ellipse,
        ElementKind::Diamond,
        ElementKind::Sticky,
        ElementKind::Shape,
    ];
    const OTHER: [ElementKind; 4] = [ElementKind::Text, ElementKind::Line, ElementKind::Arrow, ElementKind::Freehand];

    fn pt(x: f32, y: f32) -> Point {
        Point { x, y }
    }

    fn tf(x: f32, y: f32, w: f32, h: f32) -> Transform {
        Transform { x, y, w, h, rotation: 0.0 }
    }

    fn add(s: &mut Store, kind: ElementKind, fields: Vec<Field>) -> ElementId {
        let op = ops::create(&mut s.doc, 1, kind, fields);
        s.apply(&op);
        op.id()
    }

    fn set(s: &mut Store, id: ElementId, field: Field) {
        let op = ops::set(&mut s.doc, 1, id, field);
        s.apply(&op);
    }

    fn shape(s: &mut Store, kind: ElementKind, x: f32, y: f32, w: f32, h: f32) -> ElementId {
        let mut fields = vec![Field::Transform(tf(x, y, w, h))];
        if kind == ElementKind::Shape {
            fields.push(Field::Shape("uml.class".into()));
        }
        add(s, kind, fields)
    }

    fn rect(s: &mut Store, x: f32, y: f32, w: f32, h: f32) -> ElementId {
        shape(s, ElementKind::Rectangle, x, y, w, h)
    }

    /// An arrow through `pts` (world).
    fn arrow(s: &mut Store, routing: Routing, pts: &[Point], bindings: Bindings) -> ElementId {
        let (t, rel) = crate::tools::geom::path_from_abs(pts, 0.0);
        add(
            s,
            ElementKind::Arrow,
            vec![Field::Transform(t), Field::Points(rel), Field::Routing(routing), Field::Bindings(bindings)],
        )
    }

    fn free(a: Point, b: Point) -> [End; 2] {
        [End::Free(a), End::Free(b)]
    }

    fn end_of(s: &Store, id: ElementId) -> End {
        let e = s.doc.get(id).unwrap();
        End::Shape { form: e.into(), transform: e.transform, pin: None }
    }

    /// The path query for an arrow whose ends are inside nothing.
    fn crossed(s: &Store, path: &[Point], margin: f32) -> Vec<ElementId> {
        let ends = free(pt(-9000.0, 0.0), pt(-9000.0, 0.0));
        s.obstacles_crossed(path, margin, [None; 2], &ends).into_iter().map(|(id, _)| id).collect()
    }

    fn sorted(mut v: Vec<ElementId>) -> Vec<ElementId> {
        v.sort();
        v
    }

    const LINE: [Point; 2] = [Point { x: -100.0, y: 50.0 }, Point { x: 300.0, y: 50.0 }];

    #[test]
    fn shapes_and_stickies_are_obstacles_and_nothing_else_is() {
        for kind in SOLID {
            let mut s = Store::new();
            let id = shape(&mut s, kind, 0.0, 0.0, 100.0, 100.0);
            assert_eq!(crossed(&s, &LINE, 0.0), vec![id], "{kind:?}");
            let a = arrow(&mut s, Routing::Elbow, &LINE, Bindings::default());
            assert_eq!(s.elbow_arrows_crossing(id), vec![a], "{kind:?}");
        }
        for kind in OTHER {
            let mut s = Store::new();
            let id = add(
                &mut s,
                kind,
                vec![
                    Field::Transform(tf(0.0, 0.0, 100.0, 100.0)),
                    Field::Points(vec![pt(0.0, 0.0), pt(100.0, 100.0)]),
                    Field::Text("hello".into()),
                ],
            );
            assert!(crossed(&s, &LINE, 16.0).is_empty(), "{kind:?}");
            arrow(&mut s, Routing::Elbow, &LINE, Bindings::default());
            assert!(s.elbow_arrows_crossing(id).is_empty(), "{kind:?}");
        }
    }

    #[test]
    fn rotated_locked_and_unfilled_shapes_count_by_their_upright_box() {
        let mut s = Store::new();
        let id = rect(&mut s, 0.0, 0.0, 100.0, 10.0);
        set(&mut s, id, Field::FillColor(Color::TRANSPARENT));
        set(&mut s, id, Field::Locked(true));
        assert!(crossed(&s, &LINE, 0.0).is_empty());
        set(&mut s, id, Field::Transform(Transform { rotation: std::f32::consts::FRAC_PI_2, ..tf(0.0, 0.0, 100.0, 10.0) }));
        // Now 10 wide and 100 tall about (50, 5): y from -45 to 55.
        assert_eq!(crossed(&s, &LINE, 0.0), vec![id]);
        let r = s.obstacles_crossed(&LINE, 0.0, [None; 2], &free(LINE[0], LINE[1]))[0].1;
        assert!((r.x - 45.0).abs() < 1e-3 && (r.w - 10.0).abs() < 1e-3 && (r.h - 100.0).abs() < 1e-3, "{r:?}");
    }

    #[test]
    fn deleted_and_non_finite_shapes_never_count_and_negative_sizes_do() {
        let mut s = Store::new();
        let id = rect(&mut s, 100.0, 100.0, -100.0, -100.0);
        let a = arrow(&mut s, Routing::Elbow, &LINE, Bindings::default());
        let ends = free(LINE[0], LINE[1]);
        assert_eq!(s.obstacles_crossed(&LINE, 0.0, [None; 2], &ends), vec![(id, Rect { x: 0.0, y: 0.0, w: 100.0, h: 100.0 })]);
        assert_eq!(s.elbow_arrows_crossing(id), vec![a]);

        let del = ops::delete(&mut s.doc, 1, &[id]);
        s.apply_all(&del);
        assert!(crossed(&s, &LINE, 0.0).is_empty());
        assert!(s.elbow_arrows_crossing(id).is_empty());

        for bad in [
            tf(f32::NAN, 0.0, 100.0, 100.0),
            tf(0.0, 0.0, f32::INFINITY, 100.0),
            Transform { rotation: f32::NAN, ..tf(0.0, 0.0, 100.0, 100.0) },
        ] {
            let mut s = Store::new();
            let id = add(&mut s, ElementKind::Rectangle, vec![Field::Transform(bad)]);
            arrow(&mut s, Routing::Elbow, &LINE, Bindings::default());
            assert!(obstacle_box(s.doc.get(id).unwrap()).is_none(), "{bad:?}");
            assert!(crossed(&s, &LINE, 16.0).is_empty(), "{bad:?}");
            assert!(s.elbow_arrows_crossing(id).is_empty(), "{bad:?}");
        }
    }

    #[test]
    fn a_zero_size_shape_follows_the_normal_rule() {
        let mut s = Store::new();
        let id = rect(&mut s, 50.0, 50.0, 0.0, 0.0);
        assert!(crossed(&s, &LINE, 0.0).is_empty(), "no inside to enter");
        assert_eq!(crossed(&s, &LINE, 16.0), vec![id]);
    }

    #[test]
    fn a_shape_around_an_end_is_not_an_obstacle() {
        let mut s = Store::new();
        let a = rect(&mut s, 0.0, 0.0, 40.0, 40.0);
        let b = rect(&mut s, 200.0, 0.0, 40.0, 40.0);
        let path = [pt(40.0, 20.0), pt(200.0, 20.0)];
        let ends = [end_of(&s, a), end_of(&s, b)];
        let query = |s: &Store, ends: &[End; 2]| -> Vec<ElementId> {
            s.obstacles_crossed(&path, 0.0, [Some(a), Some(b)], ends).into_iter().map(|(id, _)| id).collect()
        };
        // Around the start's shape, sharing its left and top edges.
        let one = rect(&mut s, 0.0, 0.0, 100.0, 100.0);
        // Around both.
        let both = rect(&mut s, -10.0, -10.0, 300.0, 100.0);
        // Overlaps the start's shape only partly.
        let partly = rect(&mut s, 20.0, 0.0, 100.0, 100.0);
        assert_eq!(query(&s, &ends), vec![partly]);
        for around in [one, both] {
            assert!(obstacle_for(s.doc.get(around).unwrap(), &ends).is_none());
            assert!(obstacle_box(s.doc.get(around).unwrap()).is_some());
        }
        assert!(obstacle_for(s.doc.get(a).unwrap(), &ends).is_none(), "a shape surrounds its own end");

        // A free end: `one` holds it on its edge, `both` and `partly` inside.
        let ends = free(pt(100.0, 20.0), pt(500.0, 20.0));
        let through = [pt(-50.0, 20.0), pt(250.0, 20.0)];
        let got: Vec<ElementId> =
            s.obstacles_crossed(&through, 0.0, [None; 2], &ends).into_iter().map(|(id, _)| id).collect();
        assert_eq!(got, sorted(vec![a, b]));

        let arrow = arrow(&mut s, Routing::Elbow, &path, Bindings { start: Some(a), end: Some(b) });
        assert_eq!(s.elbow_arrows_crossing(partly), vec![arrow]);
        assert!(s.elbow_arrows_crossing(one).is_empty());
        assert!(s.elbow_arrows_crossing(both).is_empty());
    }

    #[test]
    fn a_sticky_shadow_is_not_part_of_its_box() {
        let mut s = Store::new();
        let id = shape(&mut s, ElementKind::Sticky, 0.0, 55.0, 100.0, 100.0);
        let under_shadow = s.tree.locate_in_envelope_intersecting(rect_aabb(Rect { x: 0.0, y: 50.0, w: 100.0, h: 0.0 }));
        assert_eq!(under_shadow.count(), 1, "the index box reaches the path");
        assert!(crossed(&s, &LINE, 0.0).is_empty());
        arrow(&mut s, Routing::Elbow, &LINE, Bindings::default());
        assert!(s.elbow_arrows_crossing(id).is_empty());
    }

    #[test]
    fn edges_do_not_count_and_the_margin_does() {
        let mut s = Store::new();
        let id = rect(&mut s, 0.0, 0.0, 100.0, 100.0);
        for y in [0.0, 100.0, 0.005] {
            assert!(crossed(&s, &[pt(-50.0, y), pt(150.0, y)], 0.0).is_empty(), "along y = {y}");
        }
        assert!(crossed(&s, &[pt(100.0, -50.0), pt(100.0, 150.0)], 0.0).is_empty());
        assert!(crossed(&s, &[pt(-50.0, 50.0), pt(0.0, 50.0)], 0.0).is_empty(), "stops at the edge");
        assert_eq!(crossed(&s, &[pt(-50.0, 50.0), pt(1.0, 50.0)], 0.0), vec![id]);

        let near = [pt(-50.0, 110.0), pt(150.0, 110.0)];
        assert!(crossed(&s, &near, 0.0).is_empty());
        assert_eq!(crossed(&s, &near, 16.0), vec![id]);
        assert!(crossed(&s, &[pt(-50.0, 116.0), pt(150.0, 116.0)], 16.0).is_empty(), "exactly the margin away");

        // Any direction, tested exactly: the segment's own box overlapping is not enough.
        assert!(crossed(&s, &[pt(60.0, 160.0), pt(160.0, 60.0)], 0.0).is_empty());
        assert_eq!(crossed(&s, &[pt(40.0, 140.0), pt(140.0, 40.0)], 0.0), vec![id]);
    }

    #[test]
    fn the_path_query_leaves_out_the_arrows_own_shapes_and_lists_each_once() {
        let mut s = Store::new();
        let a = rect(&mut s, 0.0, 0.0, 100.0, 100.0);
        let b = rect(&mut s, 200.0, 0.0, 100.0, 100.0);
        let c = rect(&mut s, 120.0, 0.0, 40.0, 100.0);
        // Runs through all three, and through `c` twice.
        let path = [pt(50.0, 20.0), pt(250.0, 20.0), pt(250.0, 80.0), pt(50.0, 80.0)];
        // Free ends inside nothing, so only `own` can be what leaves `a` and `b` out.
        let ends = free(pt(-500.0, 0.0), pt(-500.0, 0.0));
        let query = |own| -> Vec<ElementId> { s.obstacles_crossed(&path, 0.0, own, &ends).into_iter().map(|(id, _)| id).collect() };
        assert_eq!(query([None, None]), sorted(vec![a, b, c]));
        assert_eq!(query([Some(a), Some(b)]), vec![c]);
    }

    #[test]
    fn the_reverse_query_returns_only_elbow_arrows_it_could_reroute() {
        let mut s = Store::new();
        let id = rect(&mut s, 0.0, 0.0, 100.0, 100.0);
        arrow(&mut s, Routing::Straight, &LINE, Bindings::default());
        add(&mut s, ElementKind::Arrow, vec![Field::Transform(tf(-100.0, 50.0, 400.0, 0.0)), Field::Points(vec![pt(0.0, 0.0), pt(400.0, 0.0)])]);
        let bent = arrow(&mut s, Routing::Elbow, &LINE, Bindings::default());
        set(&mut s, bent, Field::Waypoints(vec![pt(50.0, 50.0)]));
        arrow(&mut s, Routing::Elbow, &LINE, Bindings { start: Some(id), end: None });
        arrow(&mut s, Routing::Elbow, &LINE, Bindings { start: None, end: Some(id) });
        let locked = arrow(&mut s, Routing::Elbow, &LINE, Bindings::default());
        set(&mut s, locked, Field::Locked(true));
        assert_eq!(s.elbow_arrows_crossing(id), vec![locked]);
    }

    #[test]
    fn the_reverse_query_counts_the_arrows_rotation() {
        let mut s = Store::new();
        let id = rect(&mut s, 40.0, 100.0, 20.0, 20.0);
        let a = arrow(&mut s, Routing::Elbow, &[pt(-100.0, 50.0), pt(200.0, 50.0)], Bindings::default());
        assert!(s.elbow_arrows_crossing(id).is_empty());
        let t = s.doc.get(a).unwrap().transform;
        set(&mut s, a, Field::Transform(Transform { rotation: std::f32::consts::FRAC_PI_2, ..t }));
        assert_eq!(s.elbow_arrows_crossing(id), vec![a]);
    }

    #[test]
    fn queries_leave_paint_ranks_alone() {
        let mut s = Store::new();
        let a = rect(&mut s, 0.0, 0.0, 100.0, 100.0);
        let b = rect(&mut s, 0.0, 0.0, 100.0, 100.0);
        let arrow = arrow(&mut s, Routing::Elbow, &LINE, Bindings::default());
        let bottom = xtt_doc::zindex::between(None, Some(&s.doc.get(a).unwrap().z));
        set(&mut s, b, Field::Z(bottom));
        assert!(s.ranks.borrow().stale);
        assert_eq!(crossed(&s, &LINE, 0.0), sorted(vec![a, b]));
        assert_eq!(s.elbow_arrows_crossing(a), vec![arrow]);
        assert!(s.ranks.borrow().stale);
    }

    /// Coordinates on a coarse grid, so shared edges and exact touches come up often.
    fn coord() -> impl Strategy<Value = f32> {
        (-20i32..=20).prop_map(|v| v as f32 * 10.0)
    }

    /// (action, index, x, y, w, h)
    fn steps() -> impl Strategy<Value = Vec<(u8, usize, f32, f32, f32, f32)>> {
        proptest::collection::vec((0u8..7, 0usize..64, coord(), coord(), coord(), coord()), 1..60)
    }

    fn random_board(steps: Vec<(u8, usize, f32, f32, f32, f32)>) -> (Store, Vec<ElementId>) {
        let mut s = Store::new();
        let mut ids: Vec<ElementId> = vec![];
        for (k, i, x, y, w, h) in steps {
            let pick = |n: usize| (!ids.is_empty()).then(|| ids[(i + n) % ids.len()]);
            let turn = if i % 3 == 0 { x / 70.0 } else { 0.0 };
            match k {
                0 | 1 => {
                    let kinds = [&SOLID[..], &OTHER[..]].concat();
                    let id = shape(&mut s, kinds[i % kinds.len()], x, y, w / 2.0, h / 2.0);
                    set(&mut s, id, Field::Transform(Transform { rotation: turn, ..tf(x, y, w / 2.0, h / 2.0) }));
                    ids.push(id);
                }
                2 | 3 => {
                    let routing = if i % 4 == 0 { Routing::Straight } else { Routing::Elbow };
                    let bindings = Bindings {
                        start: if i % 5 == 0 { pick(0) } else { None },
                        end: if i % 7 == 0 { pick(1) } else { None },
                    };
                    let path = [pt(x, y), pt(w, y), pt(w, h), pt(h, x)];
                    ids.push(arrow(&mut s, routing, &path[..2 + i % 3], bindings));
                }
                4 => {
                    if let Some(id) = pick(0) {
                        set(&mut s, id, Field::Transform(Transform { rotation: turn, ..tf(x, y, w, h) }));
                    }
                }
                5 => {
                    if let Some(id) = pick(0) {
                        let o = ops::delete(&mut s.doc, 1, &[id]);
                        s.apply_all(&o);
                    }
                }
                _ => {
                    if let Some(id) = pick(0) {
                        let o = ops::restore(&mut s.doc, 1, &[id]);
                        s.apply_all(&o);
                    }
                }
            }
        }
        (s, ids)
    }

    proptest! {
        #[test]
        fn path_query_matches_linear_scan(
            steps in steps(),
            path in proptest::collection::vec((coord(), coord()), 2..6),
            own in (0usize..64, 0usize..64),
        ) {
            let (s, ids) = random_board(steps);
            let path: Vec<Point> = path.into_iter().map(|(x, y)| pt(x, y)).collect();
            // Sometimes the arrow is bound to shapes on the board, sometimes free.
            let own = [own.0, own.1].map(|i| ids.get(i).copied().filter(|id| s.doc.get_live(*id).is_some()));
            let ends = [(own[0], path[0]), (own[1], path[path.len() - 1])]
                .map(|(id, p)| id.map_or(End::Free(p), |id| end_of(&s, id)));
            for margin in [0.0, 16.0] {
                let mut want: Vec<(ElementId, Rect)> = s
                    .doc
                    .all()
                    .filter(|e| !own.contains(&Some(e.id)))
                    .filter_map(|e| Some((e.id, obstacle_for(e, &ends)?)))
                    .filter(|(_, r)| path.windows(2).any(|w| crosses(w[0], w[1], *r, margin)))
                    .collect();
                want.sort_by_key(|(id, _)| *id);
                prop_assert_eq!(s.obstacles_crossed(&path, margin, own, &ends), want);
            }
        }

        #[test]
        fn reverse_query_matches_linear_scan(steps in steps()) {
            let (s, ids) = random_board(steps);
            for id in ids {
                let mut want: Vec<ElementId> = vec![];
                if let Some(r) = s.doc.get(id).and_then(obstacle_box) {
                    want = s
                        .doc
                        .all()
                        .filter(|a| a.is_live() && a.kind == ElementKind::Arrow && a.routing == Routing::Elbow)
                        .filter(|a| a.waypoints.is_empty() && a.bindings.start != Some(id) && a.bindings.end != Some(id))
                        .filter(|a| s.arrow_ends(a).is_some_and(|ends| !surrounds_an_end(r, &ends)))
                        .filter(|a| {
                            a.points.windows(2).any(|w| crosses(a.local_to_world(w[0]), a.local_to_world(w[1]), r, 0.0))
                        })
                        .map(|a| a.id)
                        .collect();
                    want.sort();
                }
                prop_assert_eq!(s.elbow_arrows_crossing(id), want);
            }
        }
    }

    #[test]
    fn a_frame_is_never_in_the_way() {
        let mut s = Store::default();
        let library = |s: &mut Store, id: &str, extra: Vec<Field>| {
            let mut fields = vec![Field::Transform(tf(100.0, 100.0, 200.0, 100.0)), Field::Shape(id.into())];
            fields.extend(extra);
            add(s, ElementKind::Shape, fields)
        };
        let frames = [
            library(&mut s, "test.frame", vec![]),
            library(&mut s, "test.frame", vec![Field::FillColor(Color([1, 2, 3, 255]))]),
            library(&mut s, "test.frame", vec![Field::Locked(true)]),
            library(&mut s, "test.frame", vec![Field::Transform(Transform { rotation: 0.6, ..tf(100.0, 100.0, 200.0, 100.0) })]),
        ];
        let solid = library(&mut s, "flow.process", vec![]);
        let path = [pt(0.0, 150.0), pt(500.0, 150.0)];
        let ends = free(path[0], path[1]);
        for margin in [0.0, 16.0] {
            let found: Vec<ElementId> =
                s.obstacles_crossed(&path, margin, [None, None], &ends).into_iter().map(|f| f.0).collect();
            assert_eq!(found, [solid], "{margin}");
        }
        let a = arrow(&mut s, Routing::Elbow, &path, Bindings::default());
        assert_eq!(s.elbow_arrows_crossing(solid), [a]);
        for frame in frames {
            assert_eq!(s.elbow_arrows_crossing(frame), []);
        }
    }
}
