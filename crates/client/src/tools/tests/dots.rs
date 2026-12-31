//! The outline and attachment points shown near a shape (XTT-14).

use super::*;
use crate::render::AttachHint;

impl H {
    fn hint(&self) -> Option<AttachHint> {
        self.overlay().attach
    }
    fn hover(&mut self, x: f32, y: f32) {
        self.mv(x, y, NONE);
    }
    fn finger(&mut self, x: f32, y: f32) -> PointerInfo {
        PointerInfo { is_touch: true, ..self.info(x, y, NONE) }
    }
    /// A box of 100 by 100 at the origin, and the arrow tool.
    fn one_box() -> (H, ElementId) {
        let mut h = H::new();
        let a = h.add(0.0, 0.0, 100.0, 100.0);
        h.tool(Tool::Arrow);
        (h, a)
    }
}

fn hint(id: ElementId, snap: Option<usize>) -> Option<AttachHint> {
    Some(AttachHint { id, dots: true, snap })
}

#[test]
fn hover_drawing_and_an_end_drag_show_the_points_and_other_tools_dont() {
    for tool in ARROW_TOOLS {
        let (mut h, a) = H::one_box();
        h.tool(tool);
        h.hover(50.0, 50.0);
        assert_eq!(h.hint(), hint(a, None));
        h.hover(300.0, 300.0);
        assert_eq!(h.hint(), None, "leaving the shape");

        h.down(300.0, 50.0, NONE);
        h.mv(70.0, 50.0, NONE);
        assert_eq!(h.hint(), hint(a, None), "drawing");
        h.up(70.0, 50.0, NONE);
        assert_eq!(h.tools.tool, Tool::Select);
        assert_eq!(h.hint(), None, "release");

        // Dragging the start of that arrow.
        let arrow = h.tools.selection[0];
        let from = h.tip(arrow, 0);
        h.down(from.x, from.y, NONE);
        h.mv(150.0, 200.0, NONE);
        h.mv(50.0, 50.0, NONE);
        assert_eq!(h.hint(), hint(a, None), "an end drag");
        h.up(50.0, 50.0, NONE);
        assert_eq!(h.hint(), None, "release");
    }
    for tool in [Tool::Line, Tool::Select] {
        let (mut h, _) = H::one_box();
        h.tool(tool);
        h.hover(50.0, 50.0);
        assert_eq!(h.hint(), None, "{tool:?}");
        h.down(300.0, 300.0, NONE);
        h.mv(100.0, 50.0, NONE);
        assert_eq!(h.hint(), None, "{tool:?}");
    }
}

#[test]
fn escape_and_touch_leave_none() {
    let (mut h, a) = H::one_box();
    h.down(300.0, 50.0, NONE);
    h.mv(50.0, 50.0, NONE);
    h.key("Escape", NONE, false);
    // The tool is still the arrow's, so a mouse still hovers.
    assert_eq!(h.hint(), hint(a, None));
    h.key("Escape", NONE, false);
    assert_eq!((h.tools.tool, h.hint()), (Tool::Select, None));

    let (mut h, a) = H::one_box();
    let i = h.finger(300.0, 50.0);
    h.ev(InputEvent::PointerDown(i));
    let i = h.finger(50.0, 50.0);
    h.ev(InputEvent::PointerMove(i));
    assert_eq!(h.hint(), hint(a, None));
    let i = h.finger(50.0, 50.0);
    h.ev(InputEvent::PointerUp(i));
    assert_eq!(h.hint(), None);
}

#[test]
fn an_end_dropped_near_a_point_pins_exactly_there_at_both_ends_with_shift_too() {
    let right = pt(1.0, 0.5);
    for mods in [NONE, SHIFT] {
        // Drawn: from near one box's right point to near the other's.
        let mut h = H::new();
        let a = h.add(0.0, 0.0, 100.0, 100.0);
        let b = h.add(300.0, 0.0, 100.0, 100.0);
        h.tool(Tool::Arrow);
        h.drag((95.0, 53.0), (405.0, 46.0), mods);
        let arrow = h.tools.selection[0];
        assert_eq!(h.ends(arrow), (Some(a), Some(b)));
        assert_eq!(h.el(arrow).anchors, Anchors { start: Some(right), end: Some(right) });
        assert_eq!(h.tip(arrow, 0), pt(100.0, 50.0));
        assert_eq!(h.tip(arrow, 1), pt(400.0, 50.0));

        // Dragged, on a straight arrow, whose Shift snaps the angle.
        for end in [0, 1] {
            let c = h.add(0.0, 300.0, 100.0, 100.0);
            h.straighten(arrow);
            h.click_select(&[arrow]);
            let from = h.tip(arrow, end);
            h.drag((from.x, from.y), (104.0, 355.0), mods);
            assert_eq!(h.bound(arrow, end), Some(c));
            assert_eq!([h.el(arrow).anchors.start, h.el(arrow).anchors.end][end], Some(right), "{end}");
            h.cmd(Command::Undo);
            h.remote(c, Field::Deleted(true));
        }
    }
}

#[test]
fn a_mouse_snaps_at_8px_a_finger_at_20_and_never_past_a_quarter_side() {
    for zoom in [1.0, 2.0] {
        let (mut h, a) = H::one_box();
        h.cam.zoom = zoom;
        let at = |p: f32| p * zoom;
        // Inside the box, off the right point.
        for (off, snap) in [(7.9, Some(1)), (8.1, None)] {
            h.hover(at(100.0 - off / zoom), at(50.0));
            assert_eq!(h.hint(), hint(a, snap), "{zoom} {off}");
        }
        for (off, snap) in [(19.9, Some(1)), (20.1, None)] {
            let i = h.finger(at(300.0), at(300.0));
            h.ev(InputEvent::PointerDown(i));
            let i = h.finger(at(100.0 - off / zoom), at(50.0));
            h.ev(InputEvent::PointerMove(i));
            assert_eq!(h.hint(), hint(a, snap), "{zoom} {off}");
            h.key("Escape", NONE, false);
            h.ev(InputEvent::PointerUp(i));
            h.tool(Tool::Arrow);
        }
        // More than 8 px outside, a finger doesn't attach at all.
        let i = h.finger(at(300.0), at(300.0));
        h.ev(InputEvent::PointerDown(i));
        let i = h.finger(at(100.0 + 9.0 / zoom), at(50.0));
        h.ev(InputEvent::PointerMove(i));
        assert_eq!(h.hint(), None);
    }
    // 36 px on its shorter side: a quarter is 9, under the finger's 20.
    let mut h = H::new();
    let small = h.add(0.0, 0.0, 100.0, 36.0);
    h.tool(Tool::Arrow);
    for (off, snap) in [(8.9, Some(1)), (9.1, None)] {
        let i = h.finger(300.0, 300.0);
        h.ev(InputEvent::PointerDown(i));
        let i = h.finger(100.0 - off, 18.0);
        h.ev(InputEvent::PointerMove(i));
        assert_eq!(h.hint(), hint(small, snap), "{off}");
        h.key("Escape", NONE, false);
        h.ev(InputEvent::PointerUp(i));
        h.tool(Tool::Arrow);
    }
}

#[test]
fn only_the_topmost_of_two_overlapping_shapes_shows_points() {
    let (mut h, _) = H::one_box();
    let top = h.add(50.0, 0.0, 100.0, 100.0);
    h.hover(50.0, 50.0);
    assert_eq!(h.hint(), hint(top, Some(3)));
}

#[test]
fn an_elbow_arrow_shows_its_other_ends_shape_and_a_straight_one_nothing() {
    for (routing, shows) in [(Routing::Straight, false), (Routing::Elbow, true)] {
        let mut h = H::new();
        let a = h.add(0.0, 0.0, 100.0, 100.0);
        h.add(300.0, 0.0, 100.0, 100.0);
        let arrow = h.arrow(Tool::Arrow, &[(50.0, 50.0), (350.0, 50.0)]);
        if routing == Routing::Straight {
            h.straighten(arrow);
        }
        let from = h.tip(arrow, 1);
        h.down(from.x, from.y, NONE);
        h.mv(200.0, 200.0, NONE);
        h.mv(50.0, 50.0, NONE);
        assert_eq!(h.hint().map(|x| x.id), shows.then_some(a), "{routing:?}");
    }
}

#[test]
fn hover_points_follow_the_board_under_a_still_pointer() {
    let (mut h, a) = H::one_box();
    h.hover(150.0, 50.0);
    assert_eq!(h.hint(), None);
    // A wheel pan brings the box under the pointer.
    h.ev(InputEvent::Wheel { screen: pt(150.0, 50.0), dx: -100.0, dy: 0.0, mods: NONE });
    assert_eq!(h.hint().map(|x| x.id), Some(a));
    h.ev(InputEvent::Wheel { screen: pt(0.0, 0.0), dx: 0.0, dy: -100.0, mods: Modifiers { ctrl: true, ..NONE } });
    assert_eq!(h.hint(), None, "zoomed away");
    h.cam = Camera { width: 1000.0, height: 800.0, ..Default::default() };
    // Someone else moves it there, and away.
    for (x, shows) in [(100.0, true), (400.0, false)] {
        h.remote(a, Field::Transform(Transform { x, ..h.t_of(a) }));
        h.tools.refresh_hint(&h.store, &h.cam);
        assert_eq!(h.hint().is_some(), shows, "{x}");
    }
}

#[test]
fn hovering_changes_the_version_only_when_the_shape_or_point_changes() {
    let (mut h, _) = H::one_box();
    h.hover(30.0, 40.0);
    let v = h.tools.version;
    for x in [35.0, 40.0, 60.0] {
        h.hover(x, 40.0);
    }
    assert_eq!(h.tools.version, v);
    h.hover(99.0, 50.0);
    assert!(h.tools.version > v);
    let v = h.tools.version;
    h.hover(300.0, 50.0);
    assert!(h.tools.version > v);
}
