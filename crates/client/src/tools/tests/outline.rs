//! Arrows attached to library shapes (XTT-53): their outline and attachment points.

use super::*;
use crate::tools::pins;
use crate::tools::router::{End, route};
use xtt_doc::geom::{dist_to_polyline, point_in_polygon};
use xtt_doc::shapes::{self, Rect as Box_, ShapeDef, Side};

const TURNS: [f32; 4] = [0.0, 0.5, std::f32::consts::FRAC_PI_4, 2.4];

fn t(x: f32, y: f32, w: f32, h: f32, rotation: f32) -> Transform {
    Transform { x, y, w, h, rotation }
}

fn def(id: &str) -> &'static ShapeDef {
    shapes::get(id).unwrap()
}

fn shape_el(id: &str, at: Transform) -> Element {
    let mut e = Element::new(ElementId::new(), ElementKind::Shape);
    e.shape = id.into();
    e.transform = at;
    e
}

/// Eight directions, a little off the axes and diagonals.
fn around() -> impl Iterator<Item = Point> {
    (0..8).map(|i| {
        let a = i as f32 * std::f32::consts::FRAC_PI_4 + 0.01 * (i % 2) as f32;
        pt(a.cos(), a.sin())
    })
}

/// The outline contours of `e`, and the extra lines an attachment point is on, closed up,
/// in the shape's unturned box: worked out here from the catalogue alone.
fn solid(e: &Element) -> (Vec<Vec<Point>>, Vec<Vec<Point>>) {
    let d = def(&e.shape);
    let g = d.geometry(Box_::from(&e.transform), 0.1).unwrap();
    let pins = d.attachments(Box_::from(&e.transform));
    let close = |points: &[Point], closed: bool| {
        let mut v = points.to_vec();
        v.extend(closed.then(|| points[0]));
        v
    };
    let lines = g.lines.iter().map(|l| close(&l.points, l.closed));
    let lines = lines.filter(|l| pins.iter().any(|p| dist_to_polyline(p.point, l) <= 0.25)).collect();
    (g.outline.iter().map(|c| close(&c.points, c.closed)).collect(), lines)
}

/// Where a straight arrow from `shape` to the free point `to` starts.
fn straight_tip(shape: &Element, to: Point) -> Point {
    let mut store = Store::default();
    let mut add = |kind, fields| {
        let op = xtt_doc::ops::create(&mut store.doc, OTHER, kind, fields);
        store.apply(&op);
        op.id()
    };
    let s = add(
        ElementKind::Shape,
        vec![Field::Transform(shape.transform), Field::Shape(shape.shape.clone()), Field::Text(shape.text.clone())],
    );
    let (at, rel) = geom::path_from_abs(&[geom::center(&shape.transform), to], 0.0);
    let bindings = xtt_doc::Bindings { start: Some(s), end: None };
    let a = add(ElementKind::Arrow, vec![Field::Transform(at), Field::Points(rel), Field::Bindings(bindings)]);
    let arrow = store.doc.get(a).unwrap();
    let (at, points) = arrows::routed(&store, arrow, arrows::RELEASE_OBSTACLE_LIMIT).unwrap();
    pt(at.x + points[0].x, at.y + points[0].y)
}

/// The tip is 4 units beyond the farthest crossing of the ray from the centre towards `u`.
#[track_caller]
fn assert_outside_farthest_crossing(e: &Element, u: Point) {
    let c = geom::center(&e.transform);
    let tip = straight_tip(e, pt(c.x + u.x * 900.0, c.y + u.y * 900.0));
    let d = dist(c, tip) - arrows::BIND_GAP;
    let what = format!("{} turned {} towards {u:?}: {tip:?}", e.shape, e.transform.rotation);
    assert!(dist(tip, pt(c.x + u.x * (d + 4.0), c.y + u.y * (d + 4.0))) < 1e-2, "off the ray: {what}");
    let (contours, lines) = solid(e);
    let local = |s: f32| geom::rotate_about(pt(c.x + u.x * s, c.y + u.y * s), c, -e.transform.rotation);
    let off = contours.iter().chain(&lines).map(|p| dist_to_polyline(local(d), p)).fold(f32::INFINITY, f32::min);
    assert!(off < 0.05, "{off} from the outline: {what}");
    // A line the ray all but runs along, such as a LAN's, is near it without being crossed.
    let along = |p: &Vec<Point>| {
        let (ray, seg) = (geom::sub(local(1.0), local(0.0)), geom::sub(p[1], p[0]));
        p.len() == 2 && (ray.x * seg.y - ray.y * seg.x).abs() < 0.05 * seg.x.hypot(seg.y)
    };
    // Past the crossing by enough to clear a line met at a shallow angle.
    let mut s = d + 0.5;
    while s < 250.0 {
        assert!(!contours.iter().any(|p| point_in_polygon(local(s), p)), "inside again at {s}: {what}");
        assert!(lines.iter().filter(|p| !along(p)).all(|p| dist_to_polyline(local(s), p) > 0.05), "a line at {s}: {what}");
        s += 0.2;
    }
}

#[test]
fn a_straight_arrow_stops_4_units_outside_every_shape() {
    // The hash table's outline, its bucket column, is off its middle: rays that miss it stop
    // at the box. A lifeline's centre is on its line, which rays near it graze.
    let centred = |d: &&shapes::ShapeDef| !d.pins_only && !d.outline.is_empty() && !d.lifeline && d.id != "th.hash-table";
    for d in shapes::all().filter(centred) {
        for rotation in TURNS {
            let e = shape_el(d.id, t(20.0, 40.0, d.width, d.height, rotation));
            for u in around() {
                assert_outside_farthest_crossing(&e, u);
            }
        }
    }
}

/// Every end of `path` on `of` is one of its points, and every segment is square.
#[track_caller]
fn assert_on_a_point(path: &[Point], end: usize, of: &Element) {
    let tip = path[if end == 0 { 0 } else { path.len() - 1 }];
    let points = geom::attachment_points(of);
    assert!(points.iter().any(|p| dist(p.0, tip) < 1e-2), "{} {tip:?} not in {points:?}", of.shape);
    let square = |w: &[Point]| (w[0].x - w[1].x).abs() < 1e-3 || (w[0].y - w[1].y).abs() < 1e-3;
    assert!(path.windows(2).all(square), "{}: {path:?}", of.shape);
}

#[test]
fn an_elbow_arrow_ends_on_an_attachment_point_of_every_shape() {
    for d in shapes::all() {
        for rotation in TURNS {
            let e = shape_el(d.id, t(0.0, 0.0, d.width, d.height, rotation));
            let c = geom::center(&e.transform);
            let end = pins::end_of(&e, None);
            for u in around() {
                let free = End::Free(pt(c.x + u.x * 500.0, c.y + u.y * 500.0));
                assert_on_a_point(&route(end, free, false), 0, &e);
                assert_on_a_point(&route(free, end, false), 1, &e);
                // Another shape of the same entry, apart, touching and overlapping.
                for away in [500.0, d.width, 40.0] {
                    let mut other = e.clone();
                    other.transform.x += u.x * away;
                    other.transform.y += u.y * away;
                    let path = route(end, pins::end_of(&other, None), false);
                    assert_on_a_point(&path, 0, &e);
                    assert_on_a_point(&path, 1, &other);
                }
            }
            // A loop back to itself.
            let path = route(end, end, true);
            assert_on_a_point(&path, 0, &e);
            assert_on_a_point(&path, 1, &e);
            // With one point, such as Ground, a loop has nowhere else to come back to.
            if d.pins.len() != 1 {
                assert_ne!(path[0], path[path.len() - 1], "{}", d.id);
            }
        }
    }
}

#[test]
fn an_extra_line_holding_points_takes_arrows_and_others_dont() {
    // 800 by 600: the box ends at y = 400, the held line is at y = 500, and a line holding
    // no point joins them at x = 400. The label is below all of it.
    for rotation in [0.0, 1.1] {
        let mut e = shape_el("test.below", t(0.0, 0.0, 800.0, 600.0, rotation));
        e.text = "a label below".into();
        let c = geom::center(&e.transform);
        let turned = |x: f32, y: f32| geom::rotate_about(pt(x, y), c, rotation);
        assert!(geom::hit_element(&e, turned(100.0, 505.0), 8.0), "on the held line");
        assert!(!geom::hit_element(&e, turned(408.5, 450.0), 8.0), "on the other line");
        assert!(!geom::hit_element(&e, turned(400.0, 620.0), 8.0), "on the label");
        let near = geom::nearest_outline_point(&e, turned(100.0, 700.0));
        assert!(dist(near, turned(100.0, 500.0)) < 1e-2, "{near:?}");
        let near = geom::nearest_outline_point(&e, turned(408.0, 430.0));
        assert!(dist(near, turned(408.0, 400.0)) < 1e-2, "{near:?}");

        // Straight down the shape, and aslant onto the held line.
        for to in [(400.0, 1000.0), (250.0, 900.0)] {
            let to = turned(to.0, to.1);
            let u = geom::sub(to, c);
            assert_outside_farthest_crossing(&e, pt(u.x / u.x.hypot(u.y), u.y / u.x.hypot(u.y)));
        }
        let tip = straight_tip(&e, turned(400.0, 1000.0));
        assert!(dist(tip, turned(400.0, 504.0)) < 1e-2, "{tip:?}");

        for u in around() {
            let free = End::Free(pt(c.x + u.x * 900.0, c.y + u.y * 900.0));
            assert_on_a_point(&route(pins::end_of(&e, None), free, false), 0, &e);
        }
        // A free end far below takes a point on the held line when unturned.
        if rotation == 0.0 {
            let path = route(pins::end_of(&e, None), End::Free(pt(-400.0, 500.0)), false);
            assert_eq!(path[0], pt(0.0, 500.0));
        }
    }
}

#[test]
fn both_shared_functions_cover_built_ins_sticky_notes_and_library_shapes() {
    use ElementKind::*;
    for rotation in [0.0, std::f32::consts::FRAC_PI_2] {
        for kind in [Rectangle, RoundedRectangle, Ellipse, Diamond, Sticky] {
            let mut e = Element::new(ElementId::new(), kind);
            e.transform = t(0.0, 0.0, 200.0, 100.0, rotation);
            let points = geom::attachment_points(&e);
            assert_eq!(points.len(), 4, "{kind:?}");
            for (p, side) in points {
                assert!(dist(geom::nearest_outline_point(&e, p), p) < 1e-2, "{kind:?}");
                // Each faces away from the centre.
                let out = geom::sub(p, geom::center(&e.transform));
                let way = match side {
                    Side::Top => -out.y,
                    Side::Right => out.x,
                    Side::Bottom => out.y,
                    Side::Left => -out.x,
                };
                assert!(way > 0.0, "{kind:?} {side:?} {p:?}");
            }
        }
        for d in shapes::all() {
            let e = shape_el(d.id, t(0.0, 0.0, d.width, d.height, rotation));
            let points = geom::attachment_points(&e);
            assert_eq!(points.len(), d.pins.len());
            for ((p, _), a) in points.into_iter().zip(d.attachments(Box_::from(&e.transform))) {
                let want = geom::rotate_about(a.point, geom::center(&e.transform), rotation);
                assert!(dist(p, want) < 1e-2, "{}", d.id);
                assert!(dist(geom::nearest_outline_point(&e, p), p) < 0.15, "{}", d.id);
            }
        }
    }
    let text = Element::new(ElementId::new(), Text);
    assert!(geom::attachment_points(&text).is_empty());
}

#[test]
fn arrows_attach_to_the_outline_of_merge_collate_and_summing_junction() {
    // Each a point of the box that is well off the outline.
    let cases = [("flow.merge", (0.0, 80.0)), ("flow.collate", (0.0, 44.0)), ("flow.summing-junction", (0.0, 0.0))];
    for (id, (x, y)) in cases {
        let off = pt(x, y);
        let d = def(id);
        let e = shape_el(id, t(0.0, 0.0, d.width, d.height, 0.0));
        assert!(dist(geom::nearest_outline_point(&e, off), off) > 10.0, "{id}");
    }
    // Sideways, Collate's outline is only its middle crossing: straight and elbow arrows end there.
    let d = def("flow.collate");
    let e = shape_el(d.id, t(0.0, 0.0, d.width, d.height, 0.0));
    for (way, from) in [(-1.0, pt(-500.0, 44.0)), (1.0, pt(576.0, 44.0))] {
        let tip = straight_tip(&e, from);
        assert!(dist(tip, pt(38.0 + way * arrows::BIND_GAP, 44.0)) < 1e-2, "{tip:?}");
        let path = route(pins::end_of(&e, None), End::Free(from), false);
        assert!(dist(path[0], pt(38.0, 44.0)) < 1e-2 && path.len() == 2, "{path:?}");
    }
}

#[test]
fn unknown_and_empty_ids_are_rectangles() {
    let mut rect = Element::new(ElementId::new(), ElementKind::Rectangle);
    rect.transform = t(0.0, 0.0, 200.0, 100.0, 0.3);
    for id in ["test.unknown", ""] {
        let e = shape_el(id, rect.transform);
        assert_eq!(geom::attachment_points(&e), geom::attachment_points(&rect));
        for u in around() {
            let toward = pt(u.x * 700.0, u.y * 700.0);
            assert_eq!(geom::boundary_point(&e, toward, 4.0), geom::boundary_point(&rect, toward, 4.0));
            let free = End::Free(toward);
            assert_eq!(route(pins::end_of(&e, None), free, false), route(pins::end_of(&rect, None), free, false));
        }
    }
}

impl H {
    fn library(&mut self, id: &str, x: f32, y: f32) -> ElementId {
        let d = def(id);
        let fields = vec![
            Field::Transform(t(x, y, d.width, d.height, 0.0)),
            Field::Shape(id.into()),
            Field::FillColor(Color::TRANSPARENT),
        ];
        let op = xtt_doc::ops::create(&mut self.store.doc, OTHER, ElementKind::Shape, fields);
        self.store.apply(&op);
        op.id()
    }
}

#[test]
fn an_empty_corner_doesnt_attach_and_the_unfilled_inside_does() {
    let mut h = H::new();
    // A diamond 144 by 96: its box corner is about 40 units from the outline.
    let a = h.library("flow.decision", 0.0, 0.0);
    let corner = h.arrow(Tool::Arrow, &[(400.0, 300.0), (138.0, 92.0)]);
    assert_eq!(h.ends(corner), (None, None));
    let inside = h.arrow(Tool::Arrow, &[(400.0, 300.0), (90.0, 55.0)]);
    assert_eq!(h.ends(inside), (None, Some(a)));
    // 7 units off the slanted side attaches.
    let near = h.arrow(Tool::Arrow, &[(400.0, -300.0), (112.0, 18.0)]);
    assert_eq!(h.ends(near).1, Some(a));
}

#[test]
fn a_drag_that_stays_by_the_outline_it_started_in_attaches_neither_end() {
    let mut h = H::new();
    h.library("flow.decision", 0.0, 0.0);
    // Out past the slanted side, but within 8 of it, and back inside.
    let arrow = h.arrow(Tool::Arrow, &[(72.0, 48.0), (111.0, 18.0), (80.0, 60.0)]);
    assert_eq!(h.ends(arrow), (None, None));
    // Well into the empty corner is leaving it, though still inside the box.
    let left = h.arrow(Tool::Arrow, &[(72.0, 48.0), (138.0, 6.0)]);
    assert!(h.ends(left).0.is_some());
}

#[test]
fn a_library_shape_keeps_its_arrow_through_move_resize_and_turn() {
    for routing in [Routing::Straight, Routing::Elbow] {
        let mut h = H::new();
        let a = h.library("flow.manual-input", 0.0, 0.0);
        let b = h.library("flow.document", 400.0, 200.0);
        let arrow = h.arrow(Tool::Arrow, &[(72.0, 50.0), (472.0, 230.0)]);
        if routing == Routing::Straight {
            h.straighten(arrow);
        }
        let attached = |h: &H| {
            assert_eq!(h.ends(arrow), (Some(a), Some(b)));
            let path: Vec<Point> = h.path(arrow);
            if routing == Routing::Elbow {
                assert_on_a_point(&path, 0, &h.el(a));
                assert_on_a_point(&path, 1, &h.el(b));
            } else {
                let start = geom::boundary_point(&h.el(a), geom::center(&h.t_of(b)), arrows::BIND_GAP);
                assert!(dist(path[0], start) < 1e-2, "{path:?} {start:?}");
            }
        };
        attached(&h);
        for change in 0..3 {
            let before = (h.t_of(a), h.path(arrow));
            h.click_select(&[a]);
            match change {
                0 => h.cmd(Command::Nudge(0.0, 60.0)),
                1 => h.drag_handle(Handle::SE, 60.0, 30.0),
                _ => h.drag_handle(Handle::Rotate, 60.0, 30.0),
            }
            assert_ne!(h.t_of(a), before.0);
            assert_ne!(h.path(arrow), before.1, "{routing:?} {change}");
            attached(&h);
            let after = (h.t_of(a), h.path(arrow));
            h.cmd(Command::Undo);
            assert_eq!((h.t_of(a), h.path(arrow)), before, "{routing:?} {change}");
            h.cmd(Command::Redo);
            assert_eq!((h.t_of(a), h.path(arrow)), after, "{routing:?} {change}");
        }
    }
}

#[test]
fn drawn_self_loops_and_overlapping_shapes_end_on_catalogue_points() {
    let mut h = H::new();
    let a = h.library("flow.database", 0.0, 0.0);
    let looped = h.arrow(Tool::Arrow, &[(50.0, 60.0), (300.0, 60.0), (60.0, 70.0)]);
    assert_eq!(h.ends(looped), (Some(a), Some(a)));
    assert_on_a_point(&h.path(looped), 0, &h.el(a));
    assert_on_a_point(&h.path(looped), 1, &h.el(a));

    let mut h = H::new();
    let a = h.library("flow.process", 0.0, 0.0);
    let b = h.library("flow.terminator", 100.0, 40.0);
    let arrow = h.arrow(Tool::Arrow, &[(20.0, 20.0), (220.0, 80.0)]);
    assert_eq!(h.ends(arrow), (Some(a), Some(b)));
    assert_on_a_point(&h.path(arrow), 0, &h.el(a));
    assert_on_a_point(&h.path(arrow), 1, &h.el(b));
}

#[test]
fn dots_and_pins_use_the_catalogue_points_and_outline() {
    let mut h = H::new();
    let a = h.library("flow.decision", 0.0, 0.0);
    let e = h.el(a);
    let dots = pins::dots(&e, &e.transform, 1.0).unwrap();
    assert_eq!(dots, vec![pt(72.0, 0.0), pt(144.0, 48.0), pt(72.0, 96.0), pt(0.0, 48.0)]);
    // Near a dot snaps to it.
    let dotted = h.arrow(Tool::Arrow, &[(400.0, 48.0), (149.0, 50.0)]);
    assert_eq!(h.el(dotted).anchors.end, Some(pt(1.0, 0.5)));
    assert_eq!(h.path(dotted).last(), Some(&pt(144.0, 48.0)));
    // On the slanted side pins there, on the outline, and stays on it through a resize.
    let pinned = h.arrow(Tool::Arrow, &[(400.0, -200.0), (110.0, 26.0)]);
    let anchor = h.el(pinned).anchors.end.unwrap();
    let tip = *h.path(pinned).last().unwrap();
    assert!(dist(tip, geom::nearest_outline_point(&e, tip)) < 1e-2 && dist(tip, pt(110.0, 26.0)) < 6.0, "{tip:?}");
    h.click_select(&[a]);
    h.drag_handle(Handle::SE, 100.0, 100.0);
    assert_eq!(h.el(pinned).anchors.end, Some(anchor));
    let e = h.el(a);
    let tip = *h.path(pinned).last().unwrap();
    assert!(dist(tip, pins::point(&e.transform, anchor)) < 1e-2);
    assert!(dist(tip, geom::nearest_outline_point(&e, tip)) < 0.2, "{tip:?}");
}
