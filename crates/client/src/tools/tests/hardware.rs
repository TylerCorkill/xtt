//! The hardware pack on the board (XTT-51, XTT-60): wires at pins, turned and resized gates,
//! loops, and shapes with no outline.

use super::*;
use crate::tools::pins;
use crate::tools::router::{End, route};
use xtt_doc::geom::{dist_to_polyline, point_in_polygon};
use xtt_doc::shapes::{self, Rect as Box_, ShapeDef};

/// Where each placed shape's top left goes.
const AT: f32 = 200.0;

fn def(id: &str) -> &'static ShapeDef {
    shapes::get(id).unwrap()
}

/// The hardware shapes that take arrows only at their pins.
fn pinned() -> impl Iterator<Item = &'static ShapeDef> {
    shapes::all().filter(|d| d.id.starts_with("hw.") && d.pins_only)
}

/// A board with `d` placed with its top left at (`AT`, `AT`).
fn placed(d: &'static ShapeDef) -> (H, ElementId) {
    let mut h = H::new();
    let mut ctx = Ctx { store: &mut h.store, camera: &mut h.cam };
    h.tools.place_shape(d, Some(pt(AT + d.width / 2.0, AT + d.height / 2.0)), true, &mut ctx);
    let id = h.tools.selection[0];
    (h, id)
}

/// Pin `i` of `d` as placed, on the board and as an anchor.
fn pin_of(d: &ShapeDef, i: usize) -> (Point, Point) {
    let p = d.pins[i];
    (pt(AT + p.x, AT + p.y), pt(p.x / d.width, p.y / d.height))
}

/// An arrow from a free point to `to`.
fn wire(h: &mut H, to: Point) -> ElementId {
    h.arrow(Tool::Arrow, &[(600.0, 500.0), (to.x, to.y)])
}

#[test]
fn an_end_dropped_near_a_pin_is_pinned_to_exactly_it() {
    for d in pinned() {
        for i in 0..d.pins.len() {
            let (spot, anchor) = pin_of(d, i);
            let (mut h, shape) = placed(d);
            let arrow = wire(&mut h, pt(spot.x + 3.0, spot.y - 2.0));
            let what = format!("{} pin {i}", d.id);
            assert_eq!(h.ends(arrow).1, Some(shape), "{what}");
            assert_eq!(h.el(arrow).anchors.end, Some(anchor), "{what}");
            let tip = arrows::path_ends(&h.el(arrow)).unwrap()[1];
            assert!(dist(tip, spot) < 1e-2, "{what}: elbow {tip:?} != {spot:?}");
            h.straighten(arrow);
            let tip = arrows::path_ends(&h.el(arrow)).unwrap()[1];
            assert!((dist(tip, spot) - arrows::BIND_GAP).abs() < 1e-2, "{what}: straight {tip:?}");
            assert_eq!(h.el(arrow).anchors.end, Some(anchor), "{what}");
        }
    }
}

#[test]
fn an_end_dropped_inside_or_on_the_outline_takes_the_nearest_pin() {
    for d in pinned() {
        let bx = Box_ { x: AT, y: AT, w: d.width, h: d.height };
        let g = d.geometry(bx, 0.1).unwrap();
        let mut drops = vec![pt(AT + d.width / 2.0, AT + d.height / 2.0)];
        // Around the outline, or for a shape with none, towards its corners.
        for c in &g.outline {
            drops.extend(c.points.iter().step_by(c.points.len().div_ceil(6)));
        }
        if g.outline.is_empty() {
            drops.extend([pt(AT + 4.0, AT + 4.0), pt(AT + d.width - 4.0, AT + d.height - 4.0)]);
        }
        for q in drops {
            let (mut h, shape) = placed(d);
            let arrow = wire(&mut h, q);
            let what = format!("{} dropped at {q:?}", d.id);
            assert_eq!(h.ends(arrow).1, Some(shape), "{what}");
            let away = |i: &usize| dist(pin_of(d, *i).0, q);
            let nearest = (0..d.pins.len()).min_by(|a, b| away(a).total_cmp(&away(b))).unwrap();
            let got = h.el(arrow).anchors.end.unwrap_or_else(|| panic!("{what}: no pin"));
            let got = pins::point(&h.t_of(shape), got);
            assert!((dist(got, q) - away(&nearest)).abs() < 1e-2, "{what}: {got:?}");
        }
    }
}

/// The end of `arrow` is pinned to `anchor` of `shape`, and its tip is there.
#[track_caller]
fn assert_still_on(h: &H, arrow: ElementId, shape: ElementId, anchor: Point, what: &str) {
    assert_eq!(h.ends(arrow).1, Some(shape), "{what}");
    assert_eq!(h.el(arrow).anchors.end, Some(anchor), "{what}");
    let tip = arrows::path_ends(&h.el(arrow)).unwrap()[1];
    let spot = pins::point(&h.t_of(shape), anchor);
    assert!(dist(tip, spot) < 1e-2, "{what}: {tip:?} != {spot:?}");
}

#[test]
fn a_wire_stays_on_its_pin_through_move_resize_turn_and_copies() {
    for d in pinned() {
        for i in 0..d.pins.len() {
            let (spot, anchor) = pin_of(d, i);
            let (mut h, shape) = placed(d);
            let arrow = wire(&mut h, spot);
            let what = format!("{} pin {i}", d.id);

            h.click_select(&[shape]);
            h.cmd(Command::Nudge(-30.0, 40.0));
            assert_still_on(&h, arrow, shape, anchor, &format!("{what} moved"));

            h.drag_handle(Handle::SE, 70.0, 10.0);
            let t = h.t_of(shape);
            assert!((t.w - d.width - 70.0).abs() < 1.0 && (t.h - d.height - 10.0).abs() < 1.0, "{what}: {t:?}");
            assert_still_on(&h, arrow, shape, anchor, &format!("{what} resized"));

            let frame = h.tools.selection_frame(&h.store).unwrap();
            let from = frame.handle_pos(Handle::Rotate, 1.0);
            let c = frame.c;
            let to = pt(c.x - (from.y - c.y), c.y + (from.x - c.x));
            h.drag((from.x, from.y), (to.x, to.y), SHIFT);
            assert!((h.t_of(shape).rotation - std::f32::consts::FRAC_PI_2).abs() < 1e-3, "{what}");
            assert_still_on(&h, arrow, shape, anchor, &format!("{what} turned"));

            h.click_select(&[shape, arrow]);
            h.cmd(Command::Duplicate);
            let duplicate = h.tools.selection.clone();
            let json = h.tools.copy_selection(&h.store).unwrap();
            let mut ctx = Ctx { store: &mut h.store, camera: &mut h.cam };
            h.tools.paste(&mut ctx, &json);
            for (copy, how) in [(duplicate, "duplicated"), (h.tools.selection.clone(), "pasted")] {
                let of = |kind| *copy.iter().find(|id| h.el(**id).kind == kind).unwrap();
                let (s, a) = (of(ElementKind::Shape), of(ElementKind::Arrow));
                assert_ne!(s, shape);
                assert_still_on(&h, a, s, anchor, &format!("{what} {how}"));
            }
        }
    }
}

/// No part of `path` is inside `e`'s outline.
#[track_caller]
fn assert_clear_of(path: &[Point], e: &Element, what: &str) {
    let g = shapes::of(e).unwrap().geometry(Box_::from(&e.transform), 0.05).unwrap();
    let c = geom::center(&e.transform);
    for w in path.windows(2) {
        for i in 0..=200 {
            let f = i as f32 / 200.0;
            let q = pt(w[0].x + (w[1].x - w[0].x) * f, w[0].y + (w[1].y - w[0].y) * f);
            let q = geom::rotate_about(q, c, -e.transform.rotation);
            for o in &g.outline {
                let edge = dist_to_polyline(q, &o.points).min(geom::dist_to_segment(
                    q,
                    o.points[o.points.len() - 1],
                    o.points[0],
                ));
                assert!(edge < 0.1 || !point_in_polygon(q, &o.points), "{what}: {q:?} in {path:?}");
            }
        }
    }
}

fn turned(d: &ShapeDef, x: f32, y: f32, quarter: u8) -> Element {
    let mut e = Element::new(ElementId::new(), ElementKind::Shape);
    e.shape = d.id.into();
    let rotation = f32::from(quarter) * std::f32::consts::FRAC_PI_2;
    e.transform = Transform { x, y, w: d.width, h: d.height, rotation };
    e
}

#[test]
fn wires_leave_each_pin_the_way_it_faces_and_never_cross_their_shape() {
    for d in pinned() {
        for quarter in 0..4 {
            let e = turned(d, 0.0, 0.0, quarter);
            let c = geom::center(&e.transform);
            for i in 0..d.pins.len() {
                let anchor = pt(d.pins[i].x / d.width, d.pins[i].y / d.height);
                let tip = pins::point(&e.transform, anchor);
                let out = pins::direction(&e, &e.transform, anchor);
                // Turned a quarter at a time, the pin's own side turns with it.
                let mut want = match d.pins[i].side {
                    shapes::Side::Top => pt(0.0, -1.0),
                    shapes::Side::Right => pt(1.0, 0.0),
                    shapes::Side::Bottom => pt(0.0, 1.0),
                    shapes::Side::Left => pt(-1.0, 0.0),
                };
                for _ in 0..quarter {
                    want = pt(-want.y, want.x);
                }
                assert!(dist(out, want) < 1e-3, "{} pin {i} turned {quarter}: {out:?}", d.id);
                let end = pins::end_of(&e, Some(anchor));
                for k in 0..8 {
                    let a = k as f32 * std::f32::consts::FRAC_PI_4;
                    let far = End::Free(pt(c.x + 400.0 * a.cos(), c.y + 400.0 * a.sin()));
                    let path = route(end, far, false);
                    let what = format!("{} pin {i} turned {quarter} towards {k}", d.id);
                    assert!(dist(path[0], tip) < 1e-2, "{what}: {path:?}");
                    let step = pt(path[1].x - path[0].x, path[1].y - path[0].y);
                    assert!(step.x * out.x + step.y * out.y > 1.0, "{what}: {path:?}");
                    assert_clear_of(&path, &e, &what);
                }
                // To the same pin of another of its kind, beside and below.
                for (dx, dy) in [(300.0, 40.0), (-300.0, 40.0), (40.0, 300.0), (40.0, -300.0)] {
                    let other = turned(d, dx, dy, quarter);
                    let path = route(end, pins::end_of(&other, Some(anchor)), false);
                    let what = format!("{} pin {i} turned {quarter} to another at {dx},{dy}", d.id);
                    assert_clear_of(&path, &e, &what);
                    assert_clear_of(&path, &other, &what);
                }
            }
        }
    }
}

#[test]
fn an_output_wired_to_its_own_input_goes_round_the_gate() {
    for d in pinned().filter(|d| d.width == 96.0 && d.label == shapes::Label::None) {
        let output = d.pins.len() - 1;
        for input in 0..output {
            let (mut h, shape) = placed(d);
            let (out, out_anchor) = pin_of(d, output);
            let (into, in_anchor) = pin_of(d, input);
            let arrow = h.arrow(Tool::Arrow, &[(out.x, out.y), (600.0, 500.0), (into.x, into.y)]);
            let what = format!("{} input {input}", d.id);
            assert_eq!(h.ends(arrow), (Some(shape), Some(shape)), "{what}");
            let anchors = h.el(arrow).anchors;
            assert_eq!((anchors.start, anchors.end), (Some(out_anchor), Some(in_anchor)), "{what}");
            let path = h.path(arrow);
            assert!(dist(path[0], out) < 1e-2 && dist(path[path.len() - 1], into) < 1e-2, "{what}: {path:?}");
            assert!(path.len() >= 4, "{what}: {path:?}");
            assert_clear_of(&path, &h.el(shape), &what);
        }
    }
}

#[test]
fn a_shape_with_no_outline_is_selected_anywhere_in_its_box() {
    for id in ["hw.ground", "hw.power"] {
        let (mut h, shape) = placed(def(id));
        h.tools.select(vec![]);
        h.tool(Tool::Select);
        h.down(AT + 3.0, AT + 3.0, NONE);
        h.up(AT + 3.0, AT + 3.0, NONE);
        assert_eq!(h.tools.selection, vec![shape], "{id}");
    }
}

#[test]
fn the_bus_is_attached_to_like_any_shape() {
    let d = def("hw.bus");
    let (mut h, shape) = placed(d);
    // On the shaft, away from its points.
    let q = pt(AT + 40.0, AT + 30.0);
    let arrow = wire(&mut h, q);
    assert_eq!(h.ends(arrow).1, Some(shape));
    let got = pins::point(&h.t_of(shape), h.el(arrow).anchors.end.expect("a pin on the outline"));
    assert!(dist(got, q) < 1e-2, "{got:?}");
    // Deep inside a big bus takes no pin.
    let (mut h, shape) = placed(d);
    h.drag_handle(Handle::SE, 300.0, 200.0);
    let t = h.t_of(shape);
    let arrow = wire(&mut h, geom::center(&t));
    assert_eq!((h.ends(arrow).1, h.el(arrow).anchors.end), (Some(shape), None));
}

#[test]
fn double_clicking_a_shape_without_a_label_opens_no_editor() {
    for d in shapes::all().filter(|d| d.id.starts_with("hw.") && d.label == shapes::Label::None) {
        let (mut h, shape) = placed(d);
        h.tools.select(vec![]);
        h.tool(Tool::Select);
        h.dbl(AT + d.width / 2.0, AT + d.height / 2.0);
        assert!(h.tools.editing.is_none(), "{}", d.id);
        assert!(!Tools::is_editable_text(&h.store, shape), "{}", d.id);
        assert!(crate::ui::format::labelless([h.store.doc.get(shape).unwrap()]), "{}", d.id);
    }
    let (mut h, gate) = placed(def("hw.and"));
    let other = h.rect(500.0, 100.0, 80.0, 60.0);
    let both = [h.store.doc.get(gate).unwrap(), h.store.doc.get(other).unwrap()];
    assert!(!crate::ui::format::labelless(both));
    assert!(!crate::ui::format::labelless([]));
}

#[test]
fn tight_labels_are_one_line_and_clickable_outside_the_outline() {
    // The clock's label is under its square and the power symbol's above its bar.
    for (id, x, y) in [("hw.clock", 4.0, 90.0), ("hw.power", 4.0, 6.0)] {
        let (mut h, shape) = placed(def(id));
        h.tools.select(vec![]);
        h.tool(Tool::Select);
        h.down(AT + x, AT + y, NONE);
        h.up(AT + x, AT + y, NONE);
        assert_eq!(h.tools.selection, vec![shape], "{id}");
        h.tools.select(vec![]);
        h.dbl(AT + x, AT + y);
        let edit = h.tools.editing.clone().expect(id);
        assert_eq!((edit.id, edit.is_new, edit.one_line), (shape, false, true), "{id}");
        let before = h.t_of(shape);
        h.commit("a long name\nover two lines", Some(pt(300.0, 80.0)));
        assert_eq!(h.t_of(shape), before, "{id}");
    }
}

#[test]
fn search_finds_the_exact_name_first() {
    for (query, id) in [
        ("NAND", "hw.nand"),
        ("AND", "hw.and"),
        ("OR", "hw.or"),
        ("inverter", "hw.not"),
        ("mux", "hw.multiplexer"),
        ("dff", "hw.flip-flop"),
        ("gnd", "hw.ground"),
    ] {
        assert_eq!(shapes::search(query)[0].id, id, "{query}");
    }
}
