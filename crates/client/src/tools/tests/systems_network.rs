//! The systems and networks packs on the board (XTT-42, XTT-44): arrows from all four sides,
//! the LAN and the trust boundary among them, and how frames start.

use super::avoid::crosses;
use super::*;
use xtt_doc::shapes::{self, ShapeDef};

fn def(id: &str) -> &'static ShapeDef {
    shapes::get(id).unwrap()
}

fn pack() -> impl Iterator<Item = &'static ShapeDef> {
    shapes::all().filter(|d| d.id.starts_with("sys.") || d.id.starts_with("net."))
}

impl H {
    /// `d` placed from the panel with its centre at `at`.
    fn placed_at(&mut self, d: &'static ShapeDef, at: Point) -> ElementId {
        let mut ctx = Ctx { store: &mut self.store, camera: &mut self.cam };
        self.tools.place_shape(d, Some(at), true, &mut ctx);
        self.tools.selection[0]
    }
}

#[test]
fn elbow_arrows_from_all_four_sides_end_on_an_attachment_point() {
    let centre = pt(500.0, 400.0);
    for d in pack() {
        for from in [pt(500.0, 40.0), pt(940.0, 400.0), pt(500.0, 760.0), pt(60.0, 400.0)] {
            let mut h = H::new();
            let id = h.placed_at(d, centre);
            // Onto the shape's first point, whichever side the arrow comes from.
            let pin = geom::attachment_points(&h.el(id))[0].0;
            // A frame takes arrows only by its outline; others anywhere inside.
            let arrow = h.arrow(Tool::Arrow, &[(from.x, from.y), (pin.x, pin.y)]);
            assert_eq!(h.ends(arrow).1, Some(id), "{} from {from:?}", d.id);
            let tip = *h.path(arrow).last().unwrap();
            let points = geom::attachment_points(&h.el(id));
            assert!(points.iter().any(|p| dist(p.0, tip) < 1e-2), "{} from {from:?}: {tip:?}", d.id);
        }
    }
}

/// Two shapes level with each other, `between` half way, joined by an arrow.
fn joined_past(between: &'static ShapeDef) -> (H, Vec<Point>, Transform) {
    let mut h = H::new();
    let a = h.add(0.0, 350.0, 100.0, 100.0);
    let b = h.add(900.0, 350.0, 100.0, 100.0);
    let mid = h.placed_at(between, pt(500.0, 400.0));
    h.tools.select(vec![]);
    let arrow = h.arrow(Tool::Arrow, &[(50.0, 400.0), (950.0, 400.0)]);
    assert_eq!(h.ends(arrow), (Some(a), Some(b)), "{}", between.id);
    let (path, t) = (h.path(arrow), h.t_of(mid));
    (h, path, t)
}

#[test]
fn an_elbow_arrow_goes_round_the_lan_and_straight_through_a_boundary() {
    let (_, path, lan) = joined_past(def("net.lan"));
    assert!(path.len() > 2 && !crosses(&path, lan), "{path:?}");
    for id in ["net.trust-boundary", "sys.region"] {
        let (_, path, _) = joined_past(def(id));
        assert_eq!(path, [pt(100.0, 400.0), pt(900.0, 400.0)], "{id}");
    }
}

#[test]
fn the_frames_start_unfilled_and_dashed() {
    for id in ["sys.region", "net.trust-boundary"] {
        let mut h = H::new();
        let e = h.placed_at(def(id), pt(500.0, 400.0));
        let e = h.el(e);
        assert_eq!(e.fill_color, Color::TRANSPARENT, "{id}");
        assert_eq!(e.stroke_style, xtt_doc::StrokeStyle::Dashed, "{id}");
    }
}

#[test]
fn a_firewalls_bricks_are_not_somewhere_to_attach() {
    let mut h = H::new();
    let a = h.add(0.0, 350.0, 100.0, 100.0);
    let wall = h.placed_at(def("net.firewall"), pt(500.0, 400.0));
    h.tools.select(vec![]);
    // Dropped in the middle, on a course of bricks: no pin, so the arrow runs straight to
    // the side it comes from.
    let arrow = h.arrow(Tool::Arrow, &[(50.0, 400.0), (500.0, 400.0)]);
    assert_eq!(h.ends(arrow), (Some(a), Some(wall)));
    assert_eq!(h.path(arrow), [pt(100.0, 400.0), pt(456.0, 400.0)]);
}

#[test]
fn a_junctions_and_a_sorts_lines_take_arrow_ends_and_a_firewalls_bricks_do_not() {
    // Just off an inner line, well inside the outline, and the nearest point an end takes.
    for (id, near, on) in [
        ("flow.or", pt(502.0, 390.0), pt(500.0, 390.0)),
        ("flow.or", pt(490.0, 402.0), pt(490.0, 400.0)),
        ("flow.sort", pt(490.0, 402.0), pt(490.0, 400.0)),
        ("net.firewall", pt(480.0, 402.0), pt(456.0, 402.0)),
    ] {
        let mut h = H::new();
        let e = h.placed_at(def(id), pt(500.0, 400.0));
        let got = geom::nearest_outline_point(&h.el(e), near);
        assert!(dist(got, on) < 0.1, "{id} from {near:?}: {got:?}");
    }
}

#[test]
fn an_arrow_dropped_in_the_middle_of_any_of_them_attaches() {
    let mut missed = Vec::new();
    for d in pack().filter(|d| !d.frame) {
        let mut h = H::new();
        let id = h.placed_at(d, pt(500.0, 400.0));
        h.tools.select(vec![]);
        let arrow = h.arrow(Tool::Arrow, &[(60.0, 400.0), (500.0, 400.0)]);
        if h.ends(arrow).1 != Some(id) {
            missed.push(d.id);
        }
    }
    assert_eq!(missed, Vec::<&str>::new());
}
