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

// Replaced when dragging an end moves that end alone (XTT-2).
#[test]
fn a_drag_from_an_end_moves_the_arrow() {
    for routing in [Routing::Straight, Routing::Elbow] {
        let mut h = H::new();
        let arrow = h.path_element(ElementKind::Arrow, routing, &[(0.0, 0.0), (100.0, 0.0), (100.0, 80.0)], 0.0);
        h.click_select(&[arrow]);
        let path = h.path(arrow);
        h.drag((-5.0, 0.0), (15.0, 10.0), NONE);
        let want: Vec<Point> = path.iter().map(|p| pt(p.x + 20.0, p.y + 10.0)).collect();
        assert_eq!(h.path(arrow), want, "{routing:?}");
        // Shift-press on an end leaves it selected.
        h.down(20.0, 10.0, SHIFT);
        h.up(20.0, 10.0, SHIFT);
        assert_eq!(h.tools.selection, vec![arrow]);
    }
}
