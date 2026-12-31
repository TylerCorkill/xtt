//! A single arrow's end handles (XTT-1).

use super::*;
use crate::render::Overlay;

impl H {
    pub(super) fn handle(&self, at: Point, touch: bool) -> Option<Handle> {
        self.tools.handle_at(&self.store, &self.cam, at, touch).map(|h| h.0)
    }
    pub(super) fn overlay(&self) -> Overlay {
        let mut o = Overlay::default();
        self.tools.fill_overlay(&self.store, &mut o);
        o
    }
    fn context(&mut self, x: f32, y: f32) {
        self.tools.context_select(&self.store, &self.cam, pt(x, y));
    }
    /// An arrow of `kind` through `path`, turned by `rotation`, made by someone else.
    fn path_element(&mut self, kind: ElementKind, routing: Routing, path: &[(f32, f32)], rotation: f32) -> ElementId {
        let abs: Vec<Point> = path.iter().map(|&(x, y)| pt(x, y)).collect();
        let (t, pts) = geom::path_from_abs(&abs, rotation);
        let fields = vec![Field::Transform(t), Field::Points(pts), Field::Routing(routing)];
        let op = xtt_doc::ops::create(&mut self.store.doc, OTHER, kind, fields);
        self.store.apply(&op);
        op.id()
    }
}

fn straight(h: &mut H, path: &[(f32, f32)]) -> ElementId {
    h.path_element(ElementKind::Arrow, Routing::Straight, path, 0.0)
}

#[test]
fn a_single_arrow_has_its_two_ends_and_no_other_handles() {
    let mut h = H::new();
    let plain = straight(&mut h, &[(0.0, 0.0), (200.0, 100.0)]);
    let double = h.arrow(Tool::DoubleArrow, &[(0.0, 300.0), (200.0, 400.0)]);
    let bent = straight(&mut h, &[(0.0, 500.0), (50.0, 600.0), (200.0, 500.0)]);
    let turned = h.path_element(ElementKind::Arrow, Routing::Straight, &[(400.0, 0.0), (600.0, 100.0)], 0.7);
    for arrow in [plain, double, bent, turned] {
        h.click_select(&[arrow]);
        let [a, b] = arrows::path_ends(&h.el(arrow)).unwrap();
        assert_eq!(h.handle(a, false), Some(Handle::Start));
        assert_eq!(h.handle(b, false), Some(Handle::End));
        // Every old position that isn't within reach of an end finds nothing.
        let frame = h.tools.selection_frame(&h.store).unwrap();
        for old in Handle::RESIZE.into_iter().chain([Handle::Rotate]) {
            let p = frame.handle_pos(old, 1.0);
            if dist(p, a) > 7.0 && dist(p, b) > 7.0 {
                assert_eq!(h.handle(p, false), None, "{old:?}");
            }
        }
        assert_eq!(h.overlay().ends, Some([a, b]));
        assert!(h.overlay().selection.is_empty());
        assert_eq!(h.cursor_at(a), Some("move"));
    }
}

#[test]
fn a_finger_reaches_20px_and_a_mouse_7() {
    for zoom in [0.5, 2.0] {
        let mut h = H::new();
        h.cam.zoom = zoom;
        let w = 57.0 / zoom;
        let arrow = straight(&mut h, &[(0.0, 0.0), (w, 0.0)]);
        h.click_select(&[arrow]);
        let off = pt(-19.0 / zoom, 0.0);
        assert_eq!(h.handle(off, true), Some(Handle::Start), "{zoom}");
        assert_eq!(h.handle(off, false), None, "{zoom}");
        assert_eq!(h.handle(pt(w + 19.0 / zoom, 0.0), true), Some(Handle::End), "{zoom}");
        assert_eq!(h.handle(pt(-21.0 / zoom, 0.0), true), None, "{zoom}");
    }
}

#[test]
fn a_short_arrow_keeps_its_middle_and_the_nearer_end_wins() {
    let mut h = H::new();
    let arrow = straight(&mut h, &[(0.0, 0.0), (30.0, 0.0)]);
    h.click_select(&[arrow]);
    for touch in [false, true] {
        assert_eq!(h.handle(pt(15.0, 0.0), touch), None, "{touch}");
    }
    let short = straight(&mut h, &[(0.0, 100.0), (12.0, 100.0)]);
    h.click_select(&[short]);
    for touch in [false, true] {
        assert_eq!(h.handle(pt(5.0, 100.0), touch), Some(Handle::Start), "{touch}");
        assert_eq!(h.handle(pt(7.0, 100.0), touch), Some(Handle::End), "{touch}");
        assert_eq!(h.handle(pt(6.0, 100.0), touch), Some(Handle::End), "{touch}: a tie");
    }
}

#[test]
fn empty_space_inside_a_selected_arrows_bounds_is_empty_board() {
    for locked in [false, true] {
        let mut h = H::new();
        let arrow = straight(&mut h, &[(0.0, 0.0), (200.0, 200.0)]);
        if locked {
            h.remote(arrow, Field::Locked(true));
        }
        h.click_select(&[arrow]);
        h.down(150.0, 50.0, NONE);
        h.mv(160.0, 60.0, NONE);
        assert!(matches!(h.tools.state, State::Marquee { .. }), "{locked}");
        h.up(160.0, 60.0, NONE);
        assert!(h.tools.selection.is_empty());

        // A right-click: on the line or an end it stays selected, in the empty part it doesn't.
        h.click_select(&[arrow]);
        h.context(100.0, 100.0);
        assert_eq!(h.tools.selection, vec![arrow]);
        h.context(150.0, 50.0);
        assert!(h.tools.selection.is_empty());
    }
    let mut h = H::new();
    let arrow = straight(&mut h, &[(0.0, 0.0), (200.0, 200.0)]);
    h.click_select(&[arrow]);
    h.context(-6.9, 0.0);
    assert_eq!(h.tools.selection, vec![arrow], "beyond the line, within reach of the end");
    // A group keeps its frame.
    let other = h.add(400.0, 0.0, 50.0, 50.0);
    h.click_select(&[arrow, other]);
    h.context(150.0, 50.0);
    assert_eq!(h.tools.selection.len(), 2);
}

#[test]
fn other_selections_keep_their_box_and_a_locked_arrow_has_no_handles() {
    let mut h = H::new();
    let rect = h.add(0.0, 0.0, 100.0, 100.0);
    let line = h.path_element(ElementKind::Line, Routing::Straight, &[(200.0, 0.0), (300.0, 100.0)], 0.0);
    let pen = h.path_element(ElementKind::Freehand, Routing::Straight, &[(400.0, 0.0), (500.0, 100.0)], 0.0);
    let arrow = straight(&mut h, &[(600.0, 0.0), (700.0, 100.0)]);
    for ids in [vec![rect], vec![line], vec![pen], vec![arrow, rect]] {
        h.click_select(&ids);
        let corner = h.tools.selection_frame(&h.store).unwrap().handle_pos(Handle::SE, 1.0);
        assert_eq!(h.handle(corner, false), Some(Handle::SE), "{ids:?}");
        let o = h.overlay();
        assert!(o.ends.is_none() && o.selection.iter().any(|s| s.show_handles), "{ids:?}");
    }
    h.remote(arrow, Field::Locked(true));
    h.click_select(&[arrow]);
    assert_eq!(h.handle(pt(600.0, 0.0), false), None);
    let o = h.overlay();
    assert!(o.ends.is_none() && o.selection.len() == 1 && !o.selection[0].show_handles);
}

#[test]
fn handles_are_hidden_while_the_arrow_moves() {
    let mut h = H::new();
    let arrow = straight(&mut h, &[(0.0, 0.0), (200.0, 200.0)]);
    h.click_select(&[arrow]);
    h.down(100.0, 100.0, NONE);
    h.mv(130.0, 100.0, NONE);
    let o = h.overlay();
    assert!(o.ends.is_none() && o.selection.is_empty());
    h.up(130.0, 100.0, NONE);
    assert_eq!(h.path(arrow), [pt(30.0, 0.0), pt(230.0, 200.0)], "the line still moves it");
}

// ───────────────────────── dragging an end (XTT-2) ─────────────────────────

const ROUTINGS: [Routing; 2] = [Routing::Straight, Routing::Elbow];
const ENDS: [usize; 2] = [0, 1];

/// Boxes A (left), B (right) and C (below B), and an arrow of `routing` attached to A at
/// end `1 - end` and to B at end `end`, selected.
pub(super) fn wired(routing: Routing, end: usize) -> (H, [ElementId; 3], ElementId) {
    let mut h = H::new();
    let a = h.add(0.0, 0.0, 100.0, 100.0);
    let b = h.add(400.0, 0.0, 100.0, 100.0);
    let c = h.add(400.0, 300.0, 100.0, 100.0);
    let (from, to) = if end == 1 { ((50.0, 50.0), (450.0, 50.0)) } else { ((450.0, 50.0), (50.0, 50.0)) };
    let arrow = h.arrow(Tool::Arrow, &[from, to]);
    if routing == Routing::Straight {
        h.straighten(arrow);
    }
    h.click_select(&[arrow]);
    h.tools.take_ops();
    (h, [a, b, c], arrow)
}

impl H {
    /// Where end `end` of the arrow is.
    pub(super) fn tip(&self, arrow: ElementId, end: usize) -> Point {
        arrows::path_ends(&self.el(arrow)).unwrap()[end]
    }
    pub(super) fn bound(&self, arrow: ElementId, end: usize) -> Option<ElementId> {
        [self.ends(arrow).0, self.ends(arrow).1][end]
    }
    /// Drag end `end` of the selected arrow to `(x, y)`.
    pub(super) fn drag_end(&mut self, arrow: ElementId, end: usize, x: f32, y: f32) {
        let p = self.tip(arrow, end);
        self.drag((p.x, p.y), (x, y), NONE);
    }
    /// The path, transform, bindings and bends.
    pub(super) fn all(&self, id: ElementId) -> (Transform, Vec<Point>, Vec<Point>, xtt_doc::Bindings) {
        let e = self.el(id);
        (e.transform, e.points, e.waypoints, e.bindings)
    }
    fn nudge_shape(&mut self, arrow: ElementId, shape: ElementId) {
        self.click_select(&[shape]);
        self.cmd(Command::Nudge(0.0, -40.0));
        self.click_select(&[arrow]);
    }
}

#[test]
fn an_end_dragged_to_another_shape_changes_only_that_side() {
    for routing in ROUTINGS {
        for end in ENDS {
            let (mut h, [a, b, c], arrow) = wired(routing, end);
            h.drag_end(arrow, end, 450.0, 350.0);
            assert_eq!((h.bound(arrow, end), h.bound(arrow, 1 - end)), (Some(c), Some(a)), "{routing:?} {end}");
            let path = h.path(arrow);
            h.nudge_shape(arrow, b);
            assert_eq!(h.path(arrow), path, "{routing:?} {end}: B is left");
            h.nudge_shape(arrow, c);
            assert_ne!(h.path(arrow), path, "{routing:?} {end}: C is followed");
        }
    }
}

#[test]
fn an_end_dropped_on_empty_board_is_free() {
    for routing in ROUTINGS {
        for end in ENDS {
            let (mut h, [a, b, _], arrow) = wired(routing, end);
            h.drag_end(arrow, end, 250.0, 250.0);
            assert_eq!((h.bound(arrow, end), h.bound(arrow, 1 - end)), (None, Some(a)), "{routing:?} {end}");
            assert!(dist(h.tip(arrow, end), pt(250.0, 250.0)) < 1e-3);
            let path = h.path(arrow);
            h.nudge_shape(arrow, b);
            assert_eq!(h.path(arrow), path, "{routing:?} {end}");
        }
    }
}

#[test]
fn an_end_attaches_to_text_locked_shapes_and_inside_unfilled_ones() {
    for routing in ROUTINGS {
        for end in ENDS {
            for kind in ["text", "locked", "unfilled"] {
                let (mut h, _, arrow) = wired(routing, end);
                let target = h.add(150.0, 300.0, 100.0, 100.0);
                match kind {
                    "locked" => h.remote(target, Field::Locked(true)),
                    "unfilled" => h.remote(target, Field::FillColor(Color::TRANSPARENT)),
                    _ => {
                        let fields = vec![Field::Transform(h.t_of(target)), Field::Text("hi".into())];
                        h.remote(target, Field::Deleted(true));
                        let op = xtt_doc::ops::create(&mut h.store.doc, OTHER, ElementKind::Text, fields);
                        h.store.apply(&op);
                    }
                }
                h.drag_end(arrow, end, 200.0, 350.0);
                let on = h.bound(arrow, end).map(|id| h.el(id).kind);
                let want = if kind == "text" { ElementKind::Text } else { ElementKind::Rectangle };
                assert_eq!(on, Some(want), "{routing:?} {end} {kind}");
            }
        }
    }
}

#[test]
fn dropping_on_the_other_ends_shape_loops_an_elbow_and_frees_a_straight_end() {
    for end in ENDS {
        let (mut h, [a, ..], arrow) = wired(Routing::Elbow, end);
        h.drag_end(arrow, end, 80.0, 60.0);
        assert_eq!(h.ends(arrow), (Some(a), Some(a)), "{end}");
        h.assert_elbow(arrow);
        let path = h.path(arrow);
        h.nudge_shape(arrow, a);
        assert_eq!(h.path(arrow), path.iter().map(|p| pt(p.x, p.y - 40.0)).collect::<Vec<_>>());

        let (mut h, [a, ..], arrow) = wired(Routing::Straight, end);
        h.drag_end(arrow, end, 80.0, 60.0);
        assert_eq!((h.bound(arrow, end), h.bound(arrow, 1 - end)), (None, Some(a)), "{end}");
        assert!(dist(h.tip(arrow, end), pt(80.0, 60.0)) < 1e-3);
    }
}

/// An elbow arrow from A to B with four saved bends.
pub(super) fn bent_wire() -> (H, [ElementId; 3], ElementId) {
    let (mut h, shapes, arrow) = wired(Routing::Elbow, 1);
    let mid = pt(250.0, 50.0);
    h.drag((mid.x - 60.0, mid.y), (mid.x - 60.0, 200.0), NONE);
    assert!(h.el(arrow).waypoints.len() >= 2, "{:?}", h.path(arrow));
    h.tools.take_ops();
    (h, shapes, arrow)
}

#[test]
fn moving_an_end_keeps_every_bend_and_slides_only_the_nearest() {
    for end in ENDS {
        for to in [(450.0, 350.0), (300.0, 350.0)] {
            let (mut h, _, arrow) = bent_wire();
            let bends = h.el(arrow).waypoints;
            let nearest = if end == 0 { 0 } else { bends.len() - 1 };
            h.drag_end(arrow, end, to.0, to.1);
            let now = h.el(arrow).waypoints;
            assert_eq!(now.len(), bends.len(), "{end} {to:?}");
            for (i, (was, is)) in bends.iter().zip(&now).enumerate() {
                assert!(i == nearest || was == is, "{end} {to:?}: bend {i} moved");
            }
            let path = h.path(arrow);
            assert!(path.windows(2).all(|w| approx(w[0].x, w[1].x) || approx(w[0].y, w[1].y)), "{path:?}");
        }
    }
}

#[test]
fn what_the_drag_shows_is_what_the_release_leaves_and_one_undo_restores() {
    for (routing, end) in ROUTINGS.into_iter().flat_map(|r| ENDS.map(|e| (r, e))) {
        let (mut h, _, arrow) = wired(routing, end);
        let before = h.all(arrow);
        let p = h.tip(arrow, end);
        h.down(p.x, p.y, NONE);
        h.mv(450.0, 350.0, NONE);
        let shown = h.all(arrow);
        assert_ne!(shown, before);
        assert!(!h.tools.take_ops().is_empty(), "peers see the drag");
        assert!(h.overlay().ends.is_some(), "handles stay during the drag");
        h.up(450.0, 350.0, NONE);
        assert_eq!(h.all(arrow), shown, "{routing:?} {end}");
        h.cmd(Command::Undo);
        assert_eq!(h.all(arrow), before, "{routing:?} {end}");
        h.cmd(Command::Redo);
        assert_eq!(h.all(arrow), shown, "{routing:?} {end}");
    }
}

#[test]
fn escape_or_a_second_finger_puts_the_arrow_back_with_nothing_to_undo() {
    for bent in [false, true] {
        for finger in [false, true] {
            for end in ENDS {
                let (mut h, _, arrow) = if bent { bent_wire() } else { wired(Routing::Straight, end) };
                let (before, undo) = (h.all(arrow), h.tools.editor.can_undo());
                let p = h.tip(arrow, end);
                let at = |h: &mut H, p: Point, id| {
                    let i = h.info(p.x, p.y, NONE);
                    PointerInfo { is_touch: finger, pointer_id: id, ..i }
                };
                let down = at(&mut h, p, 1);
                h.ev(InputEvent::PointerDown(down));
                let to = at(&mut h, pt(450.0, 350.0), 1);
                h.ev(InputEvent::PointerMove(to));
                assert_ne!(h.all(arrow), before);
                if finger {
                    let second = at(&mut h, pt(700.0, 700.0), 2);
                    h.ev(InputEvent::PointerDown(second));
                } else {
                    h.escape();
                }
                assert_eq!(h.all(arrow), before, "{bent} {finger} {end}");
                assert_eq!(h.tools.editor.can_undo(), undo);
                // Nothing new to undo: the step before is still the next one.
                h.ev(InputEvent::Blur);
                h.cmd(Command::Undo);
                if bent {
                    assert!(h.el(arrow).waypoints.is_empty());
                } else {
                    assert!(h.store.doc.get_live(arrow).is_none());
                }
            }
        }
    }
}

#[test]
fn losing_focus_keeps_the_drag_as_one_step() {
    for cancel in [false, true] {
        let (mut h, [_, _, c], arrow) = wired(Routing::Elbow, 1);
        let before = h.all(arrow);
        let p = h.tip(arrow, 1);
        h.down(p.x, p.y, NONE);
        h.mv(450.0, 350.0, NONE);
        let i = h.info(450.0, 350.0, NONE);
        h.ev(if cancel { InputEvent::PointerCancel(i) } else { InputEvent::Blur });
        assert_eq!(h.bound(arrow, 1), Some(c));
        h.cmd(Command::Undo);
        assert_eq!(h.all(arrow), before);
    }
}

#[test]
fn a_click_a_tiny_drop_and_a_remote_delete_add_no_step() {
    for routing in [Routing::Elbow, Routing::Straight] {
        // A click on a handle.
        let mut h = H::new();
        let arrow = h.arrow(Tool::Arrow, &[(100.0, 100.0), (300.0, 100.0)]);
        if routing == Routing::Straight {
            h.straighten(arrow);
        }
        h.click_select(&[arrow]);
        let before = h.all(arrow);
        h.down(300.0, 100.0, NONE);
        h.mv(301.0, 101.0, NONE);
        h.up(301.0, 101.0, NONE);
        assert_eq!(h.all(arrow), before);
        // Dropped on the other end.
        h.drag_end(arrow, 1, 101.0, 100.0);
        assert_eq!(h.all(arrow), before, "{routing:?}");
        h.cmd(Command::Undo);
        assert!(h.store.doc.get_live(arrow).is_none(), "{routing:?}: an extra undo step");
        h.cmd(Command::Redo);
        h.click_select(&[arrow]);
        // Deleted by someone else mid-drag.
        h.down(300.0, 100.0, NONE);
        h.mv(300.0, 200.0, NONE);
        h.remote(arrow, Field::Deleted(true));
        h.tools.prune(&h.store);
        h.tools.take_ops();
        h.mv(300.0, 300.0, NONE);
        h.up(300.0, 300.0, NONE);
        assert!(h.tools.take_ops().is_empty(), "stops writing");
        h.remote(arrow, Field::Deleted(false));
        // A step from the drag would put the old path back.
        let left = h.all(arrow);
        assert_ne!(left, before);
        h.cmd(Command::Undo);
        assert_eq!(h.all(arrow), left, "{routing:?}");
    }
}

#[test]
fn shift_snaps_a_straight_end_to_15_degrees_and_leaves_an_elbow_alone() {
    for routing in ROUTINGS {
        for end in ENDS {
            let mut h = H::new();
            let arrow = h.arrow(Tool::Arrow, &[(100.0, 100.0), (300.0, 100.0)]);
            if routing == Routing::Straight {
                h.straighten(arrow);
            }
            h.click_select(&[arrow]);
            let (p, other) = (h.tip(arrow, end), h.tip(arrow, 1 - end));
            h.drag((p.x, p.y), (333.0, 191.0), SHIFT);
            let got = h.tip(arrow, end);
            if routing == Routing::Elbow {
                assert!(dist(got, pt(333.0, 191.0)) < 1e-3, "{got:?}");
                continue;
            }
            let v = geom::sub(got, other);
            let steps = v.y.atan2(v.x) / (std::f32::consts::PI / 12.0);
            assert!((steps - steps.round()).abs() < 1e-3, "{end} {got:?}");
        }
    }
}

#[test]
fn a_turned_arrow_is_dragged_from_where_it_is_drawn() {
    let mut h = H::new();
    let arrow = h.path_element(ElementKind::Arrow, Routing::Straight, &[(100.0, 100.0), (300.0, 100.0)], 1.0);
    h.click_select(&[arrow]);
    let start = h.tip(arrow, 0);
    h.drag_end(arrow, 1, 500.0, 500.0);
    assert_eq!(h.el(arrow).transform.rotation, 0.0);
    assert!(dist(h.tip(arrow, 0), start) < 1e-3 && dist(h.tip(arrow, 1), pt(500.0, 500.0)) < 1e-3);
}

#[test]
fn undo_routes_to_a_shape_someone_else_has_moved_since() {
    let (mut h, [_, b, _], arrow) = wired(Routing::Elbow, 1);
    h.drag_end(arrow, 1, 250.0, 250.0);
    let t = h.t_of(b);
    h.remote(b, Field::Transform(Transform { y: -200.0, ..t }));
    h.cmd(Command::Undo);
    assert_eq!(h.bound(arrow, 1), Some(b));
    h.assert_elbow(arrow);
}
