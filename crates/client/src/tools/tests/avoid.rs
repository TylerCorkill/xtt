//! Elbow arrows going around shapes (XTT-25).

use super::*;
use crate::tools::router::{End, route};

impl H {
    /// A shape someone else put on the board.
    pub(super) fn add(&mut self, x: f32, y: f32, w: f32, h: f32) -> ElementId {
        let t = Transform { x, y, w, h, rotation: 0.0 };
        let op = xtt_doc::ops::create(&mut self.store.doc, OTHER, ElementKind::Rectangle, vec![Field::Transform(t)]);
        self.store.apply(&op);
        op.id()
    }
    /// Someone else's write.
    pub(super) fn remote(&mut self, id: ElementId, field: Field) {
        let op = xtt_doc::ops::set(&mut self.store.doc, OTHER, id, field);
        self.store.apply(&op);
    }
    pub(super) fn geometry(&self, id: ElementId) -> (Transform, Vec<Point>) {
        let e = self.el(id);
        (e.transform, e.points)
    }
    pub(super) fn escape(&mut self) {
        self.ev(InputEvent::KeyDown { key: "Escape".into(), code: "Escape".into(), mods: NONE, repeat: false });
    }
    /// The plain elbow, as if the board were empty.
    pub(super) fn plain(&self, arrow: ElementId) -> Vec<Point> {
        let e = self.el(arrow);
        let [start, end] = self.store.arrow_ends(&e).unwrap();
        route(start, end, false)
    }
    #[track_caller]
    pub(super) fn assert_plain(&self, arrow: ElementId) {
        let (path, plain) = (self.path(arrow), self.plain(arrow));
        assert!(self.el(arrow).is_live());
        assert_eq!(path.len(), plain.len(), "{path:?} != {plain:?}");
        assert!(path.iter().zip(&plain).all(|(a, b)| dist(*a, *b) < 1e-2), "{path:?} != {plain:?}");
    }
    /// Every segment is horizontal or vertical and none crosses `shape`.
    #[track_caller]
    pub(super) fn assert_around(&self, arrow: ElementId, shape: ElementId) {
        let path = self.path(arrow);
        assert!(path.windows(2).all(|w| approx(w[0].x, w[1].x) || approx(w[0].y, w[1].y)), "{path:?}");
        assert!(!crosses(&path, self.t_of(shape)), "{path:?} crosses {:?}", self.t_of(shape));
    }
}

pub(super) fn crosses(path: &[Point], t: Transform) -> bool {
    path.windows(2).any(|w| {
        w[0].x.min(w[1].x) < t.x + t.w - 0.01
            && w[0].x.max(w[1].x) > t.x + 0.01
            && w[0].y.min(w[1].y) < t.y + t.h - 0.01
            && w[0].y.max(w[1].y) > t.y + 0.01
    })
}

/// `a` and `b` side by side with an arrow between their centres.
fn pair() -> (H, ElementId, ElementId, ElementId) {
    let mut h = H::new();
    let a = h.rect(0.0, 0.0, 100.0, 100.0);
    let b = h.rect(400.0, 0.0, 100.0, 100.0);
    let arrow = h.arrow(Tool::Arrow, &[(50.0, 50.0), (450.0, 50.0)]);
    h.tools.take_ops();
    (h, a, b, arrow)
}

/// Many tiny shapes just above `a`: obstacles from the first round, in nobody's way.
fn crowd(h: &mut H, n: usize) {
    for i in 0..n {
        h.add(i as f32 * 100.0 / n as f32, -20.0, 0.2, 0.2);
    }
}

#[test]
fn drawing_an_arrow_goes_around_a_shape_in_between() {
    let mut h = H::new();
    h.rect(0.0, 0.0, 100.0, 100.0);
    h.rect(400.0, 0.0, 100.0, 100.0);
    let c = h.add(220.0, 0.0, 60.0, 100.0);
    h.tool(Tool::Arrow);
    h.down(50.0, 50.0, NONE);
    h.mv(450.0, 50.0, NONE);
    let arrow = h.live().into_iter().find(|e| e.kind == ElementKind::Arrow).unwrap().id;
    h.assert_around(arrow, c);
    h.up(450.0, 50.0, NONE);
    h.assert_around(arrow, c);
}

#[test]
fn an_arrow_with_one_attached_end_goes_around() {
    let mut h = H::new();
    h.rect(0.0, 0.0, 100.0, 100.0);
    let c = h.add(220.0, 0.0, 60.0, 100.0);
    let arrow = h.arrow(Tool::Arrow, &[(50.0, 50.0), (450.0, 50.0)]);
    assert_eq!(h.ends(arrow).1, None);
    h.assert_around(arrow, c);
}

#[test]
fn moving_resizing_and_rotating_an_attached_shape_go_around() {
    type Gesture = fn(&mut H, ElementId, ElementId) -> ((f32, f32), (f32, f32));
    let moving: Gesture = |h, b, _| {
        h.click_select(&[b]);
        ((470.0, 30.0), (470.0, 330.0))
    };
    let resizing: Gesture = |h, b, _| {
        h.click_select(&[b]);
        let p = h.tools.selection_frame(&h.store).unwrap().handle_pos(Handle::N, 1.0);
        ((p.x, p.y), (p.x, p.y + 700.0))
    };
    let rotating: Gesture = |h, b, d| {
        h.click_select(&[b, d]);
        let f = h.tools.selection_frame(&h.store).unwrap();
        let p = f.handle_pos(Handle::Rotate, 1.0);
        ((p.x, p.y), (f.c.x, 2.0 * f.c.y - p.y))
    };
    for (gesture, at) in [(moving, 320.0), (resizing, 20.0), (rotating, 620.0)] {
        let (mut h, _, b, arrow) = pair();
        let d = h.add(400.0, 600.0, 100.0, 100.0);
        let c = h.add(220.0, at, 60.0, 60.0);
        let (from, to) = gesture(&mut h, b, d);
        h.down(from.0, from.1, NONE);
        h.mv(to.0, to.1, NONE);
        assert!(crosses(&h.plain(arrow), h.t_of(c)), "nothing in the way of {:?}", h.plain(arrow));
        h.assert_around(arrow, c);
        h.up(to.0, to.1, NONE);
        h.assert_around(arrow, c);
    }
}

#[test]
fn past_the_drag_limit_the_elbow_is_plain_until_release() {
    let (mut h, _, b, arrow) = pair();
    let c = h.add(220.0, 0.0, 60.0, 100.0);
    crowd(&mut h, 70);
    h.click_select(&[b]);
    h.down(470.0, 30.0, NONE);
    h.mv(470.0, 40.0, NONE);
    h.assert_plain(arrow);
    assert!(crosses(&h.path(arrow), h.t_of(c)));
    h.up(470.0, 40.0, NONE);
    h.assert_around(arrow, c);
}

#[test]
fn a_nudge_uses_the_release_limit() {
    let (mut h, _, b, arrow) = pair();
    let c = h.add(220.0, 0.0, 60.0, 100.0);
    crowd(&mut h, 70);
    h.click_select(&[b]);
    h.cmd(Command::Nudge(0.0, 1.0));
    h.assert_around(arrow, c);
}

#[test]
fn past_the_release_limit_or_with_no_way_the_arrow_is_a_plain_elbow() {
    let (mut h, _, b, arrow) = pair();
    h.add(220.0, 0.0, 60.0, 100.0);
    crowd(&mut h, 260);
    h.click_select(&[b]);
    h.drag((470.0, 30.0), (470.0, 40.0), NONE);
    h.assert_plain(arrow);

    // Walls all round `a`, none surrounding it.
    let (mut h, _, b, arrow) = pair();
    for (x, y, w, hh) in [(-60.0, -60.0, 220.0, 20.0), (-60.0, 140.0, 220.0, 20.0), (-60.0, -40.0, 20.0, 180.0), (140.0, -40.0, 20.0, 180.0)] {
        h.add(x, y, w, hh);
    }
    h.click_select(&[b]);
    h.drag((470.0, 30.0), (470.0, 40.0), NONE);
    h.assert_plain(arrow);
}

#[test]
fn undo_redo_and_escape_put_the_path_back_exactly() {
    let (mut h, _, b, arrow) = pair();
    h.add(220.0, 320.0, 60.0, 60.0);
    let (shape, before) = (h.t_of(b), h.geometry(arrow));
    h.click_select(&[b]);
    h.down(470.0, 30.0, NONE);
    h.mv(470.0, 330.0, NONE);
    assert_ne!(h.geometry(arrow), before);
    h.escape();
    assert_eq!((h.t_of(b), h.geometry(arrow)), (shape, before.clone()));

    h.drag((470.0, 30.0), (470.0, 330.0), NONE);
    let (moved, after) = (h.t_of(b), h.geometry(arrow));
    // A shape now lies across the old path: it comes back all the same.
    h.add(220.0, 20.0, 60.0, 60.0);
    h.cmd(Command::Undo);
    assert_eq!((h.t_of(b), h.geometry(arrow)), (shape, before.clone()));
    h.cmd(Command::Redo);
    assert_eq!((h.t_of(b), h.geometry(arrow)), (moved, after));
}

#[test]
fn escape_keeps_another_users_change_to_the_arrow() {
    for more_moves in [false, true] {
        let (mut h, _, b, arrow) = pair();
        h.click_select(&[b]);
        h.down(470.0, 30.0, NONE);
        h.mv(470.0, 330.0, NONE);
        let theirs = (Transform { x: 7.0, y: 8.0, w: 30.0, h: 40.0, rotation: 0.0 }, vec![pt(0.0, 0.0), pt(30.0, 40.0)]);
        h.remote(arrow, Field::Transform(theirs.0));
        h.remote(arrow, Field::Points(theirs.1.clone()));
        if more_moves {
            h.mv(470.0, 340.0, NONE);
        }
        h.escape();
        assert_eq!(h.geometry(arrow), theirs, "more moves: {more_moves}");
    }
}

#[test]
fn undo_leaves_another_users_arrow_edit_and_the_arrow_follows() {
    let (mut h, _, b, arrow) = pair();
    h.click_select(&[b]);
    h.drag((470.0, 30.0), (470.0, 330.0), NONE);
    h.remote(arrow, Field::Transform(Transform { x: 7.0, y: 8.0, w: 30.0, h: 40.0, rotation: 0.0 }));
    h.remote(arrow, Field::Points(vec![pt(0.0, 0.0), pt(30.0, 40.0)]));
    h.cmd(Command::Undo);
    assert_eq!(h.t_of(b).y, 0.0);
    h.assert_elbow(arrow);
    assert_eq!(h.path(arrow), vec![pt(100.0, 50.0), pt(400.0, 50.0)]);
}

#[test]
fn a_route_changing_only_points_still_sends_both() {
    let (mut h, _, b, arrow) = pair();
    h.remote(arrow, Field::Points(vec![pt(0.0, 0.0), pt(10.0, 0.0), pt(300.0, 0.0)]));
    let t = h.t_of(arrow);
    h.click_select(&[b]);
    h.drag_handle(Handle::E, 50.0, 0.0);
    assert_eq!(h.t_of(arrow), t);
    let ops = h.tools.take_ops();
    let sent = |tag| ops.iter().any(|o| matches!(o, Op::Set { id, field, .. } if *id == arrow && field.tag() == tag));
    assert!(sent(xtt_doc::FieldTag::Transform) && sent(xtt_doc::FieldTag::Points), "{ops:?}");
}

#[test]
fn undo_after_another_user_moved_an_attached_shape_follows_it() {
    let (mut h, a, b, arrow) = pair();
    h.click_select(&[b]);
    h.drag((470.0, 30.0), (470.0, 330.0), NONE);
    h.remote(a, Field::Transform(Transform { y: -200.0, ..h.t_of(a) }));
    h.cmd(Command::Undo);
    h.assert_elbow(arrow);
    // The bottom of `a`, where it is now.
    assert_eq!(h.path(arrow)[0], pt(50.0, -100.0));
}

#[test]
fn straight_and_hand_placed_arrows_are_never_routed_around() {
    for hand_placed in [false, true] {
        let (mut h, _, b, arrow) = pair();
        if hand_placed {
            h.remote(arrow, Field::Waypoints(vec![pt(250.0, 50.0)]));
        } else {
            h.straighten(arrow);
        }
        let c = h.add(220.0, 0.0, 60.0, 400.0);
        let before = h.geometry(arrow);
        h.click_select(&[b]);
        h.down(470.0, 30.0, NONE);
        h.mv(470.0, 70.0, NONE);
        assert!(crosses(&h.path(arrow), h.t_of(c)));
        h.up(470.0, 70.0, NONE);
        assert!(crosses(&h.path(arrow), h.t_of(c)));
        assert_ne!(h.geometry(arrow), before, "it still follows");
        if !hand_placed {
            assert_eq!(h.path(arrow).len(), 2);
        } else {
            h.assert_plain(arrow);
        }
        h.cmd(Command::Undo);
        assert_eq!(h.geometry(arrow), before);
    }
}

#[test]
fn an_arrow_dragged_alone_across_a_shape_keeps_its_points() {
    let (mut h, _, _, arrow) = pair();
    let c = h.add(220.0, 200.0, 60.0, 100.0);
    let points = h.el(arrow).points;
    h.click_select(&[arrow]);
    h.drag((200.0, 50.0), (200.0, 250.0), NONE);
    assert_eq!(h.el(arrow).points, points);
    assert!(crosses(&h.path(arrow), h.t_of(c)));
}

#[test]
fn another_users_shape_move_writes_no_arrow() {
    let (mut h, _, b, _) = pair();
    h.remote(b, Field::Transform(Transform { y: 300.0, ..h.t_of(b) }));
    h.mv(10.0, 10.0, NONE);
    assert!(h.tools.take_ops().is_empty());
}

#[test]
fn random_boards_cross_nothing_unless_plain() {
    let mut seed = 0x2545_f491_4f6c_dd1du64;
    let mut rand = move |n: u32| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % u64::from(n)) as f32
    };
    let (mut around, mut plain) = (0, 0);
    for board in 0..1000 {
        let mut h = H::new();
        let mut shape = |h: &mut H| h.add(rand(1000), rand(800), 20.0 + rand(120), 20.0 + rand(120));
        let ends = [shape(&mut h), shape(&mut h)];
        for _ in 0..(board % 25) {
            shape(&mut h);
        }
        let mut arrow = Element::new(ElementId::new(), ElementKind::Arrow);
        arrow.routing = Routing::Elbow;
        let centre = ends.map(|id| geom::center(&h.t_of(id)));
        (arrow.transform, arrow.points) = geom::path_from_abs(&centre, 0.0);
        arrow.bindings = xtt_doc::Bindings { start: Some(ends[0]), end: (board % 4 != 0).then_some(ends[1]) };
        let (t, pts) = arrows::elbow(&h.store, &arrow, arrows::RELEASE_OBSTACLE_LIMIT).unwrap();
        (arrow.transform, arrow.points) = (t, pts);
        let path = geom::abs_points(&arrow);
        let route_ends = h.store.arrow_ends(&arrow).unwrap();
        let own = [arrow.bindings.start, arrow.bindings.end];
        if h.store.obstacles_crossed(&path, 0.0, own, &route_ends).is_empty() {
            around += 1;
            continue;
        }
        // It may cross something only as the plain elbow.
        let [from, to] = route_ends;
        let free = |e: End, p: Point| if let End::Free(_) = e { End::Free(p) } else { e };
        let want = route(free(from, centre[0]), free(to, centre[1]), false);
        assert_eq!(path.len(), want.len(), "board {board}: {path:?} != {want:?}");
        assert!(path.iter().zip(&want).all(|(a, b)| dist(*a, *b) < 1e-2), "board {board}: {path:?} != {want:?}");
        plain += 1;
    }
    assert!(around > 500, "only {around} clear paths, {plain} plain");
}
