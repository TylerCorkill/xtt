//! Hand-placed paths follow their shapes and keep their bends (XTT-8).

use super::avoid::crosses;
use super::segment_drag::Geometry;
use super::*;
use crate::tools::segments::orientation;

/// How far `p` is from the outline of a (turned) rectangle.
pub(super) fn off_outline(t: Transform, p: Point) -> f32 {
    let c = geom::center(&t);
    let q = geom::sub(geom::rotate_about(p, c, -t.rotation), c);
    let (dx, dy) = (q.x.abs() - t.w.abs() / 2.0, q.y.abs() - t.h.abs() / 2.0);
    if dx > 0.0 || dy > 0.0 { dx.max(0.0).hypot(dy.max(0.0)) } else { dx.max(dy).abs() }
}

/// Two boxes and an arrow with four saved bends between them, nothing selected:
/// (100,50) (116,50) (116,130) (250,130) (250,110) (400,110).
fn placed() -> (H, ElementId, ElementId, ElementId) {
    let mut h = H::new();
    let a = h.add(0.0, 0.0, 100.0, 100.0);
    let b = h.add(400.0, 60.0, 100.0, 100.0);
    let arrow = h.arrow(Tool::Arrow, &[(50.0, 50.0), (450.0, 110.0)]);
    h.click_select(&[arrow]);
    h.drag_segment(arrow, 0, 80.0);
    assert_eq!(h.el(arrow).waypoints, [pt(116.0, 50.0), pt(116.0, 130.0), pt(250.0, 130.0), pt(250.0, 110.0)]);
    h.click_select(&[]);
    h.tools.take_ops();
    (h, a, b, arrow)
}

impl H {
    /// Square, both ends on their shapes' outlines.
    #[track_caller]
    fn assert_attached(&self, arrow: ElementId, a: ElementId, b: ElementId) {
        self.assert_square(arrow);
        let path = self.path(arrow);
        for (end, shape) in [(path[0], a), (path[path.len() - 1], b)] {
            assert!(off_outline(self.t_of(shape), end) <= 0.05, "{end:?} off {:?}: {path:?}", self.t_of(shape));
        }
    }
}

/// The gestures that change `b`, each as the pointer's way there.
fn gestures(h: &H, b: ElementId) -> Vec<(&'static str, Point, Point)> {
    let t = h.t_of(b);
    let frame = Frame { c: geom::center(&t), w: t.w, h: t.h, rot: t.rotation };
    let corner = frame.handle_pos(Handle::SE, h.cam.zoom);
    let turn = frame.handle_pos(Handle::Rotate, h.cam.zoom);
    vec![
        ("move", pt(t.x + 70.0, t.y), pt(t.x + 100.0, t.y + 40.0)),
        ("resize", corner, pt(corner.x + 40.0, corner.y + 80.0)),
        ("rotate", turn, pt(turn.x + 25.0, turn.y + 6.0)),
    ]
}

fn select_for(h: &mut H, b: ElementId, what: &str) {
    h.click_select(if what == "move" { &[] } else { std::slice::from_ref(&b) });
}

#[test]
fn the_followed_end_stays_on_its_shape_and_only_the_next_bend_slides() {
    for i in 0..3 {
        let (mut h, a, b, arrow) = placed();
        let bends = h.el(arrow).waypoints;
        let (what, from, to) = gestures(&h, b)[i];
        select_for(&mut h, b, what);
        let shape = h.t_of(b);
        h.down(from.x, from.y, NONE);
        for step in 1..=4 {
            let f = step as f32 / 4.0;
            h.mv(from.x + (to.x - from.x) * f, from.y + (to.y - from.y) * f, NONE);
            h.assert_attached(arrow, a, b);
            assert_eq!(h.el(arrow).waypoints[..3], bends[..3], "{what}");
        }
        h.up(to.x, to.y, NONE);
        assert_ne!(h.t_of(b), shape, "{what}");
        h.assert_attached(arrow, a, b);
        assert_eq!(h.el(arrow).waypoints[..3], bends[..3], "{what}");
    }
    let (mut h, a, b, arrow) = placed();
    let bends = h.el(arrow).waypoints;
    h.click_select(&[b]);
    h.cmd(Command::Nudge(0.0, 10.0));
    h.assert_attached(arrow, a, b);
    assert_eq!(h.el(arrow).waypoints[..3], bends[..3]);
    assert_eq!(h.el(arrow).waypoints[3], pt(250.0, 120.0));
    assert_eq!(h.path(arrow).last(), Some(&pt(400.0, 120.0)));
}

#[test]
fn moving_past_the_nearest_bend_goes_round_and_moving_back_restores() {
    let (mut h, a, b, arrow) = placed();
    let before = h.whole(arrow);
    for to in [(160.0, 60.0), (-300.0, 60.0), (160.0, 300.0), (200.0, -250.0)] {
        let t = h.t_of(b);
        h.drag((t.x + 70.0, t.y), (to.0 + 70.0, to.1), NONE);
        h.assert_attached(arrow, a, b);
        assert!(!crosses(&h.path(arrow), h.t_of(b)), "{to:?}: {:?}", h.path(arrow));
        let t = h.t_of(b);
        h.drag((t.x + 70.0, t.y), (470.0, 60.0), NONE);
        assert_eq!((h.el(arrow).points, h.el(arrow).waypoints), (before.1.clone(), before.2.clone()), "{to:?}");
    }
}

#[test]
fn both_shapes_moving_alike_take_the_whole_path() {
    let (mut h, a, b, arrow) = placed();
    let (path, bends) = (h.path(arrow), h.el(arrow).waypoints);
    h.click_select(&[a, b]);
    h.drag((30.0, 0.0), (100.0, 40.0), NONE);
    let shifted = |ps: &[Point]| ps.iter().map(|p| pt(p.x + 70.0, p.y + 40.0)).collect::<Vec<_>>();
    assert_eq!(h.path(arrow), shifted(&path));
    assert_eq!(h.el(arrow).waypoints, shifted(&bends));
}

#[test]
fn a_self_loop_follows_at_both_ends() {
    let mut h = H::new();
    let a = h.add(0.0, 0.0, 200.0, 100.0);
    let arrow = h.arrow(Tool::Arrow, &[(100.0, 50.0), (400.0, 50.0), (100.0, 50.0)]);
    h.click_select(&[arrow]);
    h.drag_segment(arrow, 1, -20.0);
    assert!(!h.el(arrow).waypoints.is_empty());
    let (path, bends) = (h.path(arrow), h.el(arrow).waypoints);
    h.click_select(&[a]);
    h.drag((30.0, 0.0), (80.0, 30.0), NONE);
    let shifted = |ps: &[Point]| ps.iter().map(|p| pt(p.x + 50.0, p.y + 30.0)).collect::<Vec<_>>();
    assert_eq!((h.path(arrow), h.el(arrow).waypoints), (shifted(&path), shifted(&bends)));
    h.drag_handle(Handle::SE, 100.0, 60.0);
    h.assert_attached(arrow, a, a);
}

#[test]
fn text_growing_a_shape_keeps_the_end_on_it() {
    for sticky in [false, true] {
        let (mut h, a, b, arrow) = placed();
        let target = if sticky {
            let t = h.t_of(b);
            h.remote(b, Field::Deleted(true));
            let fields = vec![Field::Transform(t)];
            let op = xtt_doc::ops::create(&mut h.store.doc, OTHER, ElementKind::Sticky, fields);
            h.store.apply(&op);
            h.remote(arrow, Field::Bindings(xtt_doc::Bindings { start: Some(a), end: Some(op.id()) }));
            op.id()
        } else {
            b
        };
        let shape = h.t_of(target);
        h.tools.edit_element(&h.store, target);
        let mut ctx = Ctx { store: &mut h.store, camera: &mut h.cam };
        h.tools.commit_text(&mut ctx, "a\nb\nc", Some(pt(80.0, 400.0)));
        assert!(h.t_of(target).h > shape.h, "sticky: {sticky}");
        h.assert_attached(arrow, a, target);
    }
}

#[test]
fn undo_and_redo_restore_exactly_and_escape_too() {
    for i in 0..3 {
        let (mut h, _, b, arrow) = placed();
        let (what, from, to) = gestures(&h, b)[i];
        select_for(&mut h, b, what);
        let before = (h.t_of(b), h.whole(arrow));
        h.drag((from.x, from.y), (to.x, to.y), NONE);
        let after = (h.t_of(b), h.whole(arrow));
        h.cmd(Command::Undo);
        assert_eq!((h.t_of(b), h.whole(arrow)), before, "{what}");
        h.cmd(Command::Redo);
        assert_eq!((h.t_of(b), h.whole(arrow)), after, "{what}");
        h.cmd(Command::Undo);
        for finger in [false, true] {
            let (what, from, to) = gestures(&h, b)[i];
            select_for(&mut h, b, what);
            let at = |h: &mut H, p: Point, id| {
                let i = h.info(p.x, p.y, NONE);
                PointerInfo { is_touch: finger, pointer_id: id, ..i }
            };
            let p = at(&mut h, from, 1);
            h.ev(InputEvent::PointerDown(p));
            let p = at(&mut h, to, 1);
            h.ev(InputEvent::PointerMove(p));
            assert_ne!(h.whole(arrow), before.1, "{what}");
            if finger {
                let p = at(&mut h, pt(700.0, 700.0), 2);
                h.ev(InputEvent::PointerDown(p));
                h.ev(InputEvent::Blur);
            } else {
                h.escape();
            }
            assert_eq!((h.t_of(b), h.whole(arrow)), before, "{what}, finger: {finger}");
        }
    }
}

#[test]
fn undo_after_someone_else_moved_a_shape_follows_it() {
    let (mut h, a, b, arrow) = placed();
    h.click_select(&[arrow]);
    h.drag_segment(arrow, 2, 40.0);
    let t = h.t_of(b);
    h.remote(b, Field::Transform(Transform { y: t.y + 100.0, ..t }));
    h.cmd(Command::Undo);
    assert_eq!(h.el(arrow).waypoints[..3], [pt(116.0, 50.0), pt(116.0, 130.0), pt(250.0, 130.0)]);
    assert_eq!(h.el(arrow).waypoints[3], pt(250.0, 210.0));
    h.assert_attached(arrow, a, b);
}

#[test]
fn deleting_a_shape_leaves_the_arrow_and_undo_keeps_it_attached() {
    let (mut h, a, b, arrow) = placed();
    let before = h.whole(arrow);
    h.click_select(&[b]);
    h.cmd(Command::Delete);
    assert_eq!(h.whole(arrow), before);
    assert!(h.tools.take_ops().iter().all(|o| o.id() != arrow));
    h.cmd(Command::Undo);
    assert_eq!(h.whole(arrow), before);
    assert_eq!(h.ends(arrow), (Some(a), Some(b)));
}

#[test]
fn a_shape_dropped_on_the_path_and_unchanged_shapes_write_nothing() {
    let (mut h, _, b, arrow) = placed();
    let c = h.add(600.0, 0.0, 60.0, 60.0);
    h.click_select(&[]);
    h.drag((600.0, 10.0), (160.0, 110.0), NONE);
    assert!(crosses(&h.path(arrow), h.t_of(c)));
    assert!(h.tools.take_ops().iter().all(|o| o.id() != arrow));
    // Out and back within one drag: the path as it was.
    let before = h.whole(arrow);
    h.down(470.0, 60.0, NONE);
    h.mv(470.0, 200.0, NONE);
    h.mv(470.0, 60.0, NONE);
    h.up(470.0, 60.0, NONE);
    assert_eq!(h.whole(arrow), before);
    // A change that leaves the path alone: the far side of the end shape moves.
    h.tools.take_ops();
    h.click_select(&[b]);
    h.drag_handle(Handle::E, 40.0, 0.0);
    assert!(h.tools.take_ops().iter().all(|o| o.id() != arrow));
}

fn triple(d: &xtt_doc::Document, id: ElementId) -> Geometry {
    let e = d.get(id).unwrap();
    (e.transform, e.points.clone(), e.waypoints.clone())
}

/// The same board on two clients.
fn two() -> (H, H, ElementId, ElementId, ElementId) {
    let mut one = H::new();
    let a = one.add(0.0, 0.0, 100.0, 100.0);
    let b = one.add(400.0, 60.0, 100.0, 100.0);
    let arrow = one.arrow(Tool::Arrow, &[(50.0, 50.0), (450.0, 110.0)]);
    let mut other = H::new();
    other.tools = Tools::new(3);
    let mut ops: Vec<Op> = [a, b]
        .iter()
        .map(|&id| Op::Create {
            id,
            kind: ElementKind::Rectangle,
            stamp: Stamp { lamport: 1, client: OTHER },
            fields: vec![Field::Transform(one.t_of(id))],
        })
        .collect();
    ops.extend(one.tools.take_ops());
    for op in &ops {
        other.store.apply(op);
    }
    // A first bend on both, so a shape move has bends to keep.
    one.click_select(&[arrow]);
    one.drag_segment(arrow, 1, -30.0);
    for op in one.tools.take_ops() {
        other.store.apply(&op);
    }
    one.click_select(&[]);
    other.click_select(&[]);
    assert_eq!(triple(&one.store.doc, arrow), triple(&other.store.doc, arrow));
    (one, other, a, b, arrow)
}

#[test]
fn a_segment_drag_and_a_shape_move_end_as_one_writers_path() {
    // What each side does last: the gesture, its undo, or its redo.
    for steps in [0, 1, 2] {
        for first in [false, true] {
            let (mut one, mut other, _, b, arrow) = two();
            let base = triple(&one.store.doc, arrow);
            one.click_select(&[arrow]);
            one.drag_segment(arrow, 1, 80.0);
            other.click_select(&[]);
            other.drag((470.0, 60.0), (470.0, 200.0), NONE);
            for h in [&mut one, &mut other] {
                if steps >= 1 {
                    h.cmd(Command::Undo);
                }
                if steps == 2 {
                    h.cmd(Command::Redo);
                }
            }
            let (mine, theirs) = (one.tools.take_ops(), other.tools.take_ops());
            let writers = [triple(&one.store.doc, arrow), triple(&other.store.doc, arrow)];
            for op in &theirs {
                one.store.apply(op);
            }
            for op in &mine {
                other.store.apply(op);
            }
            let got = triple(&one.store.doc, arrow);
            assert_eq!(got, triple(&other.store.doc, arrow), "{steps}");
            assert!(writers.contains(&got), "{steps} {first}: {got:?} {writers:?} {base:?} {:?}", one.t_of(b));
            let path = one.path(arrow);
            assert_eq!(got.2, path[1..path.len() - 1]);
            assert!(path.windows(2).all(|w| orientation(w[0], w[1]).is_some()));
            // Applying their ops wrote nothing.
            assert!(one.tools.take_ops().is_empty() && other.tools.take_ops().is_empty());
        }
    }
}

#[test]
fn a_shape_moved_by_someone_during_a_segment_drag_takes_the_end_along() {
    for release_without_moving in [false, true] {
        let (mut h, a, b, arrow) = placed();
        h.click_select(&[arrow]);
        h.down(180.0, 130.0, NONE);
        h.mv(180.0, 170.0, NONE);
        let t = h.t_of(b);
        h.remote(b, Field::Transform(Transform { y: t.y + 80.0, ..t }));
        if !release_without_moving {
            h.mv(180.0, 180.0, NONE);
        }
        h.up(180.0, 180.0, NONE);
        h.assert_attached(arrow, a, b);
        assert_eq!(h.path(arrow).last(), Some(&pt(400.0, 190.0)));
    }
}

#[test]
fn their_segment_drag_during_your_shape_drag_survives() {
    for escape in [false, true] {
        let (mut one, mut other, _, _, arrow) = two();
        one.down(470.0, 60.0, NONE);
        one.mv(470.0, 100.0, NONE);
        for op in one.tools.take_ops() {
            other.store.apply(&op);
        }
        other.click_select(&[arrow]);
        other.drag_segment(arrow, 1, 100.0);
        let bends = other.el(arrow).waypoints;
        let xs: Vec<f32> = bends.iter().map(|p| p.x).collect();
        for op in other.tools.take_ops() {
            one.store.apply(&op);
        }
        one.mv(470.0, 140.0, NONE);
        assert_eq!(one.el(arrow).waypoints.iter().map(|p| p.x).collect::<Vec<_>>(), xs);
        if escape {
            one.escape();
        } else {
            one.up(470.0, 140.0, NONE);
            one.cmd(Command::Undo);
        }
        assert_eq!(one.el(arrow).waypoints.iter().map(|p| p.x).collect::<Vec<_>>(), xs, "escape: {escape}");
        one.assert_square(arrow);
        // The end has followed the shape back.
        assert_eq!(one.path(arrow).last().map(|p| p.x), Some(400.0));
        assert!(off_outline(one.t_of(one.ends(arrow).1.unwrap()), *one.path(arrow).last().unwrap()) <= 0.05);
    }
}

#[test]
fn round_shapes_keep_the_end_on_their_outline() {
    for kind in [ElementKind::Ellipse, ElementKind::Diamond, ElementKind::RoundedRectangle] {
        let mut h = H::new();
        let mut add = |x: f32, y: f32| {
            let t = Transform { x, y, w: 100.0, h: 100.0, rotation: 0.0 };
            let op = xtt_doc::ops::create(&mut h.store.doc, OTHER, kind, vec![Field::Transform(t)]);
            h.store.apply(&op);
            op.id()
        };
        let (a, b) = (add(0.0, 0.0), add(400.0, 60.0));
        let arrow = h.arrow(Tool::Arrow, &[(50.0, 50.0), (450.0, 110.0)]);
        h.click_select(&[arrow]);
        h.drag_segment(arrow, 1, 20.0);
        for what in ["move", "resize", "rotate"] {
            select_for(&mut h, b, what);
            let (_, from, to) = *gestures(&h, b).iter().find(|g| g.0 == what).unwrap();
            h.drag((from.x, from.y), (to.x, to.y), NONE);
            h.assert_square(arrow);
            let path = h.path(arrow);
            for (end, shape) in [(path[0], a), (path[path.len() - 1], b)] {
                let e = h.el(shape);
                let c = geom::center(&e.transform);
                let d = geom::sub(c, end);
                let inward = pt(end.x + d.x / d.x.hypot(d.y) * 0.3, end.y + d.y / d.x.hypot(d.y) * 0.3);
                let outward = pt(end.x - d.x / d.x.hypot(d.y) * 0.3, end.y - d.y / d.x.hypot(d.y) * 0.3);
                assert!(geom::hit_element(&e, inward, 0.0), "{kind:?} {what}: {end:?} {path:?}");
                assert!(!geom::hit_element(&e, outward, 0.0), "{kind:?} {what}: {end:?} {path:?}");
            }
        }
    }
}
