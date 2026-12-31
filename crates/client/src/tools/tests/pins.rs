//! Pinning an arrow end dropped on an outline (XTT-3).

use super::ends::{bent_wire, wired};
use super::*;
use crate::tools::pins::{anchor_at, direction, normal, point};

const ROUTINGS: [Routing; 2] = [Routing::Straight, Routing::Elbow];
const PINNABLE: [ElementKind; 5] = [
    ElementKind::Rectangle,
    ElementKind::RoundedRectangle,
    ElementKind::Ellipse,
    ElementKind::Diamond,
    ElementKind::Sticky,
];

fn t(x: f32, y: f32, w: f32, h: f32, rotation: f32) -> Transform {
    Transform { x, y, w, h, rotation }
}

impl H {
    fn anchor(&self, arrow: ElementId, end: usize) -> Option<Point> {
        let a = self.el(arrow).anchors;
        [a.start, a.end][end]
    }
    fn nudge(&mut self, ids: &[ElementId], dx: f32, dy: f32) {
        self.click_select(ids);
        self.cmd(Command::Nudge(dx, dy));
    }
}

fn is_at(got: Option<Point>, x: f32, y: f32) {
    assert!(got.is_some_and(|p| dist(p, pt(x, y)) < 1e-3), "{got:?} != ({x}, {y})");
}

#[test]
fn a_pinned_end_keeps_its_spot_and_an_unpinned_one_changes_side() {
    for routing in ROUTINGS {
        for end in [0, 1] {
            // B is to the right of A; drop the end a quarter down B's right side.
            let (mut h, [a, ..], arrow) = wired(routing, end);
            h.drag_end(arrow, end, 500.0, 25.0);
            is_at(h.anchor(arrow, end), 1.0, 0.25);
            assert_eq!(h.anchor(arrow, 1 - end), None);
            let spot = if routing == Routing::Elbow { pt(500.0, 25.0) } else { pt(504.0, 25.0) };
            assert!(dist(h.tip(arrow, end), spot) < 1e-3, "{routing:?} {:?}", h.tip(arrow, end));
            h.nudge(&[a], 900.0, 0.0);
            assert!(dist(h.tip(arrow, end), spot) < 1e-3, "{routing:?} {:?}", h.path(arrow));

            // Dropped in the middle it takes whichever side faces the other shape.
            let (mut h, [a, ..], arrow) = wired(routing, end);
            h.drag_end(arrow, end, 450.0, 50.0);
            assert_eq!(h.anchor(arrow, end), None);
            assert!(h.tip(arrow, end).x < 450.0);
            h.nudge(&[a], 900.0, 0.0);
            assert!(h.tip(arrow, end).x > 450.0, "{routing:?} {:?}", h.path(arrow));
        }
    }
}

#[test]
fn drawing_pins_the_start_where_the_pointer_went_down_and_the_end_where_it_stopped() {
    let mut h = H::new();
    let a = h.add(0.0, 0.0, 100.0, 100.0);
    let b = h.add(400.0, 0.0, 100.0, 100.0);
    let arrow = h.arrow(Tool::Arrow, &[(98.0, 25.0), (398.0, 75.0)]);
    assert_eq!(h.ends(arrow), (Some(a), Some(b)));
    is_at(h.anchor(arrow, 0), 1.0, 0.25);
    is_at(h.anchor(arrow, 1), 0.0, 0.75);
    assert_eq!((h.tip(arrow, 0), h.tip(arrow, 1)), (pt(100.0, 25.0), pt(400.0, 75.0)));
    h.cmd(Command::Undo);
    assert!(h.store.doc.get_live(arrow).is_none());
}

#[test]
fn the_pin_zone_is_8px_inside_and_out_but_no_deeper_than_a_quarter() {
    for zoom in [1.0, 2.0] {
        let big = t(0.0, 0.0, 100.0, 100.0, 0.0);
        let pins = |p: Point| anchor_at(ElementKind::Rectangle, &big, p, zoom).is_some();
        assert!(pins(pt(100.0 - 7.9 / zoom, 50.0)) && !pins(pt(100.0 - 8.1 / zoom, 50.0)), "{zoom}");
        // Outside, whatever attaches pins.
        let mut h = H::new();
        h.add(0.0, 0.0, 100.0, 100.0);
        h.cam.zoom = zoom;
        for (off, attached) in [(7.9, true), (9.5, false)] {
            // Pointer events are in screen pixels.
            let at = |h: &H, x: f32, y: f32| {
                let p = h.cam.world_to_screen(pt(x, y));
                (p.x, p.y)
            };
            let ends = [at(&h, 400.0, 50.0), at(&h, 100.0 + off / zoom, 50.0)];
            let arrow = h.arrow(Tool::Arrow, &ends);
            assert_eq!(h.ends(arrow).1.is_some(), attached, "{zoom} {off}");
            assert_eq!(h.anchor(arrow, 1).is_some(), attached, "{zoom} {off}");
        }
    }
    let small = t(0.0, 0.0, 40.0, 20.0, 0.0);
    let pins = |y: f32| anchor_at(ElementKind::Rectangle, &small, pt(20.0, y), 1.0).is_some();
    assert!(pins(4.9) && !pins(5.1));
}

#[test]
fn a_pin_is_on_the_outline_and_in_range_for_every_kind() {
    for kind in PINNABLE {
        for rotation in [0.0, 0.6] {
            let t = t(50.0, 20.0, 160.0, 90.0, rotation);
            for i in 0..24 {
                let angle = i as f32 * std::f32::consts::TAU / 24.0;
                let c = geom::center(&t);
                let toward = pt(c.x + angle.cos() * 500.0, c.y + angle.sin() * 500.0);
                let near = geom::outline_point(kind, &t, toward, 2.0);
                let a = anchor_at(kind, &t, near, 1.0).unwrap();
                assert!((0.0..=1.0).contains(&a.x) && (0.0..=1.0).contains(&a.y), "{kind:?} {a:?}");
                let p = point(&t, a);
                assert!(dist(p, geom::outline_point(kind, &t, p, 0.0)) < 0.05, "{kind:?} {rotation} {p:?}");
                assert!(dist(p, near) <= 2.01, "{kind:?} {rotation}: not the nearest spot");
                let n = normal(kind, &t, a);
                assert!((n.x.hypot(n.y) - 1.0).abs() < 1e-3 && (p.x - c.x) * n.x + (p.y - c.y) * n.y > 0.0);
            }
        }
    }
}

#[test]
fn the_way_out_of_a_pin() {
    let box_ = t(0.0, 0.0, 200.0, 100.0, 0.0);
    let way = |kind, x, y| direction(kind, &box_, pt(x, y));
    let (up, down, right) = (pt(0.0, -1.0), pt(0.0, 1.0), pt(1.0, 0.0));
    assert_eq!(way(ElementKind::Rectangle, 1.0, 0.0), up);
    assert_eq!(way(ElementKind::Rectangle, 1.0, 1.0), down);
    assert_eq!(way(ElementKind::Rectangle, 1.0, 0.25), right);
    assert_eq!(way(ElementKind::Diamond, 1.0, 0.5), right);
    assert_eq!(way(ElementKind::Diamond, 0.75, 0.25), up);
    // Rotation counts.
    let turned = Transform { rotation: std::f32::consts::FRAC_PI_2, ..box_ };
    assert_eq!(direction(ElementKind::Rectangle, &turned, pt(1.0, 0.5)), down);
}

#[test]
fn text_is_attached_to_without_a_pin() {
    let mut h = H::new();
    let fields = vec![Field::Transform(t(400.0, 0.0, 100.0, 40.0, 0.0)), Field::Text("hi".into())];
    let op = xtt_doc::ops::create(&mut h.store.doc, OTHER, ElementKind::Text, fields);
    h.store.apply(&op);
    let arrow = h.arrow(Tool::Arrow, &[(100.0, 20.0), (400.0, 20.0)]);
    assert_eq!((h.ends(arrow).1, h.anchor(arrow, 1)), (Some(op.id()), None));
}

#[test]
fn a_drop_deeper_inside_or_on_empty_board_unpins_and_an_outline_saves_a_new_pin() {
    for routing in ROUTINGS {
        for to in [(450.0, 50.0), (250.0, 300.0), (450.0, 350.0)] {
            let (mut h, _, arrow) = wired(routing, 1);
            h.drag_end(arrow, 1, 500.0, 25.0);
            let pinned = h.all(arrow);
            h.drag_end(arrow, 1, to.0, to.1);
            assert_eq!(h.anchor(arrow, 1), None, "{routing:?} {to:?}");
            h.cmd(Command::Undo);
            assert_eq!(h.all(arrow), pinned);
            is_at(h.anchor(arrow, 1), 1.0, 0.25);
        }
        let (mut h, [_, _, c], arrow) = wired(routing, 1);
        h.drag_end(arrow, 1, 500.0, 25.0);
        h.drag_end(arrow, 1, 450.0, 300.0);
        assert_eq!(h.bound(arrow, 1), Some(c));
        is_at(h.anchor(arrow, 1), 0.5, 0.0);
    }
}

#[test]
fn an_arrow_moved_without_its_shapes_loses_its_pins_and_with_them_keeps_them() {
    for routing in ROUTINGS {
        for drag in [false, true] {
            let (mut h, [a, b, _], arrow) = wired(routing, 1);
            h.drag_end(arrow, 1, 500.0, 25.0);
            h.nudge(&[a, b, arrow], 0.0, 10.0);
            is_at(h.anchor(arrow, 1), 1.0, 0.25);
            h.click_select(&[arrow]);
            if drag {
                // Unselected, so that the line moves the arrow rather than one segment.
                h.click_select(&[]);
                let p = h.path(arrow);
                let mid = pt((p[0].x + p[1].x) / 2.0, (p[0].y + p[1].y) / 2.0);
                h.drag((mid.x, mid.y), (mid.x, mid.y + 100.0), NONE);
            } else {
                h.cmd(Command::Nudge(0.0, 100.0));
            }
            assert_eq!((h.ends(arrow), h.anchor(arrow, 1)), ((None, None), None), "{routing:?} {drag}");
            h.cmd(Command::Undo);
            is_at(h.anchor(arrow, 1), 1.0, 0.25);
        }
    }
}

#[test]
fn pinned_ends_on_one_side_keep_their_own_spots() {
    let mut h = H::new();
    let a = h.add(0.0, 0.0, 100.0, 200.0);
    h.add(400.0, 0.0, 100.0, 200.0);
    let one = h.arrow(Tool::Arrow, &[(100.0, 50.0), (400.0, 50.0)]);
    let two = h.arrow(Tool::Arrow, &[(100.0, 150.0), (400.0, 150.0)]);
    assert_eq!((h.tip(one, 0), h.tip(two, 0)), (pt(100.0, 50.0), pt(100.0, 150.0)));
    // Out of the shape and back onto the same side: a loop between the two spots.
    h.click_select(&[]);
    h.tool(Tool::Arrow);
    h.down(100.0, 30.0, NONE);
    h.mv(250.0, 30.0, NONE);
    h.mv(100.0, 170.0, NONE);
    h.up(100.0, 170.0, NONE);
    let looped = h.tools.selection[0];
    assert_eq!(h.ends(looped), (Some(a), Some(a)));
    assert_eq!((h.tip(looped, 0), h.tip(looped, 1)), (pt(100.0, 30.0), pt(100.0, 170.0)));
    let path = h.path(looped);
    assert!(path.len() == 4 && path[1].x > 100.0 && path[2].x > 100.0, "{path:?}");
    h.assert_elbow(looped);
}

#[test]
fn a_drawing_that_never_leaves_its_start_shape_pins_nothing_to_it() {
    let mut h = H::new();
    h.add(0.0, 0.0, 100.0, 100.0);
    let arrow = h.arrow(Tool::Arrow, &[(100.0, 20.0), (100.0, 80.0)]);
    assert_eq!((h.ends(arrow), h.el(arrow).anchors), ((None, None), Default::default()));
}

#[test]
fn a_straight_arrow_cannot_be_pinned_at_both_ends_of_one_shape() {
    for end in [0, 1] {
        let (mut h, [a, ..], arrow) = wired(Routing::Straight, end);
        h.drag_end(arrow, end, 50.0, 0.0);
        assert_eq!((h.bound(arrow, end), h.anchor(arrow, end)), (None, None), "{end}");
        assert_eq!(h.bound(arrow, 1 - end), Some(a));
    }
}

#[test]
fn bends_are_kept_and_the_path_leaves_on_the_pinned_side() {
    for end in [0, 1] {
        for (to, out) in [((450.0, 0.0), (0.0, -1.0)), ((500.0, 80.0), (1.0, 0.0)), ((450.0, 400.0), (0.0, 1.0))] {
            let (mut h, _, arrow) = bent_wire();
            let bends = h.el(arrow).waypoints.len();
            h.drag_end(arrow, end, to.0, to.1);
            assert!(h.anchor(arrow, end).is_some());
            assert_eq!(h.el(arrow).waypoints.len(), bends, "{end} {to:?}");
            let mut path = h.path(arrow);
            if end == 1 {
                path.reverse();
            }
            assert!(dist(path[0], pt(to.0, to.1)) < 1e-3, "{end} {path:?}");
            let step = geom::sub(path[1], path[0]);
            assert!(step.x * out.0 + step.y * out.1 > 0.0, "{end} {to:?} {path:?}");
            assert!(approx(step.x * out.1, step.y * out.0), "{end} {to:?} {path:?}");
            assert!(path.windows(2).all(|w| approx(w[0].x, w[1].x) || approx(w[0].y, w[1].y)), "{path:?}");
        }
    }
}

#[test]
fn a_deleted_shape_leaves_the_pin_stored() {
    let (mut h, [_, b, _], arrow) = wired(Routing::Elbow, 1);
    h.drag_end(arrow, 1, 500.0, 25.0);
    h.click_select(&[b]);
    h.cmd(Command::Delete);
    assert_eq!(h.bound(arrow, 1), Some(b));
    is_at(h.anchor(arrow, 1), 1.0, 0.25);
}
