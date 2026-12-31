//! Precise per-kind hit-testing in element-local space (rotation removed).

use xtt_doc::geom::drawn_points;
use xtt_doc::geom::{
    Head, arrow_heads, arrowhead_pad, dist_to_ellipse, dist_to_polyline, label_box, on_title_band,
    outside_label_area, point_in_polygon, round_rect_radius, sd_round_box,
};
use xtt_doc::shapes::{self, Geometry, Path, Rect, ShapeDef};
use xtt_doc::title::{on_title, title_area};
use std::borrow::Cow;
use std::cell::OnceCell;
use xtt_doc::{Arrowhead, Element, ElementKind, Point, Routing};

fn span(a: f32, len: f32) -> (f32, f32) {
    if len < 0.0 { (a + len, a) } else { (a, a + len) }
}

/// Distance from `p` to the outline of the box [x0,x1]×[y0,y1] (0 on the outline).
fn dist_to_box_outline(p: Point, x0: f32, x1: f32, y0: f32, y1: f32) -> f32 {
    let inside = p.x >= x0 && p.x <= x1 && p.y >= y0 && p.y <= y1;
    if inside {
        (p.x - x0).min(x1 - p.x).min(p.y - y0).min(y1 - p.y)
    } else {
        let dx = (x0 - p.x).max(0.0).max(p.x - x1);
        let dy = (y0 - p.y).max(0.0).max(p.y - y1);
        (dx * dx + dy * dy).sqrt()
    }
}

/// Whether world point `p` hits `e`, with `tolerance` in world units.
///
/// * Rectangle / RoundedRectangle / Ellipse / Diamond: filled shapes hit anywhere inside; unfilled shapes
///   only within `tolerance + stroke_width/2` of the outline.
/// * Line / Arrow / Freehand: distance to the polyline (arrowheads get a little extra reach).
/// * Library shapes: filled ones anywhere inside the outline's contours, and everyone within
///   reach of the outline or the extra lines (see [`hit_shape`]).
/// * Text / Sticky: anywhere inside the box (expanded by `tolerance`).
/// * A shape's or arrow's label: anywhere inside its [`label_box`], filled or not. A frame's
///   instead: anywhere inside its [`title_area`], empty or not.
/// * A title band, and a label area outside the outline: anywhere on it, filled or not, with
///   or without text.
pub fn hit_element(e: &Element, p: Point, tolerance: f32) -> bool {
    !e.deleted && HitTest::new(e, tolerance).hit(p)
}

/// Does the segment a→b pass within `tolerance` of `e`? Sampled about every `tolerance`
/// along it, at most 256 times, with the element's geometry built once.
pub fn hit_segment(e: &Element, a: Point, b: Point, tolerance: f32) -> bool {
    if e.deleted {
        return false;
    }
    let steps = (((b.x - a.x).hypot(b.y - a.y) / tolerance.max(0.5)).ceil() as usize).clamp(1, 256);
    let test = HitTest::new(e, tolerance);
    // Every hit is in the label or near the bounds. The reach pads a rotated box's corners,
    // so it can be up to √2 of itself past them.
    let (lo, hi) = e.bounds();
    let pad = 1.5 * (tolerance.max(0.0) + e.stroke_width.max(0.0) / 2.0) + 1.0;
    (0..=steps).any(|i| {
        let f = i as f32 / steps as f32;
        let p = Point { x: a.x + (b.x - a.x) * f, y: a.y + (b.y - a.y) * f };
        let near_box = p.x >= lo.x - pad && p.x <= hi.x + pad && p.y >= lo.y - pad && p.y <= hi.y + pad;
        (near_box || test.in_label(p) || test.in_area(p)) && test.hit(p)
    })
}

fn in_rect((o, s): (Point, Point), p: Point) -> bool {
    (o.x..=o.x + s.x).contains(&p.x) && (o.y..=o.y + s.y).contains(&p.y)
}

/// Whether a double-click or the text tool at `p`, having hit `e`, edits its text: anywhere,
/// but on a frame or a shape with a title band only on its title ([`on_title`]).
pub fn edits_text_at(e: &Element, p: Point) -> bool {
    on_title(e, p).unwrap_or(true)
}

/// Whether world point `p` lies inside a labelable shape, filled or not (double-clicking
/// inside an empty rectangle edits its label). Never a frame, whose inside is empty board.
pub fn inside_shape(e: &Element, p: Point) -> bool {
    e.kind.has_label() && !e.deleted && !shapes::is_frame(e) && HitTest::new(e, 0.0).hit_body(p, true)
}

/// One element's hit test, keeping what it builds for the next point.
struct HitTest<'a> {
    e: &'a Element,
    tolerance: f32,
    label: OnceCell<Option<(Point, Point)>>,
    /// A label area that is hit even when empty, outside the outline.
    area: OnceCell<Option<(Point, Point)>>,
    /// A library shape's paths.
    geometry: OnceCell<Option<Geometry>>,
    /// A line's points as drawn.
    path: OnceCell<Cow<'a, [Point]>>,
    heads: OnceCell<[Option<Head>; 2]>,
}

impl<'a> HitTest<'a> {
    fn new(e: &'a Element, tolerance: f32) -> Self {
        Self { e, tolerance, label: OnceCell::new(), area: OnceCell::new(), geometry: OnceCell::new(), path: OnceCell::new(), heads: OnceCell::new() }
    }

    fn hit(&self, p: Point) -> bool {
        let part = shapes::has_sections(self.e) && shapes::is_frame(self.e) && on_title(self.e, p) == Some(true);
        part || self.in_label(p) || self.in_area(p) || self.hit_body(p, self.e.is_filled())
    }

    fn in_area(&self, p: Point) -> bool {
        let area = self.area.get_or_init(|| outside_label_area(self.e));
        area.is_some_and(|a| in_rect(a, p)) || on_title_band(self.e, p)
    }

    fn in_label(&self, p: Point) -> bool {
        let e = self.e;
        let label = self.label.get_or_init(|| {
            if shapes::is_frame(e) {
                // The text of a fragment's parts counts as well as its tab.
                if shapes::has_sections(e) {
                    return None;
                }
                return title_area(e);
            }
            // A shape with cells is hit by what it draws, not by where its text is edited.
            let shown = !e.text.is_empty()
                && (e.kind != ElementKind::Arrow || !e.text.trim().is_empty())
                && shapes::of(e).is_none_or(|d| d.cells.is_none());
            if shown { label_box(e) } else { None }
        });
        label.is_some_and(|b| in_rect(b, p))
    }

    fn hit_body(&self, p: Point, filled: bool) -> bool {
        let (e, tolerance) = (self.e, self.tolerance);
        let l = e.world_to_local(p);
        let t = &e.transform;
        let (x0, x1) = span(0.0, t.w);
        let (y0, y1) = span(0.0, t.h);
        let reach = tolerance.max(0.0) + e.stroke_width.max(0.0) / 2.0;
        let in_box = |pad: f32| l.x >= x0 - pad && l.x <= x1 + pad && l.y >= y0 - pad && l.y <= y1 + pad;
        if let Some(def) = shapes::of(e) {
            // A heavy line reaches half a stroke further.
            let heavy = if def.heavy.is_empty() { 0.0 } else { e.stroke_width.max(0.0) / 2.0 };
            // A shape with no outline, or one that isn't drawn, is its box.
            if def.outline.is_empty() || def.unseen_outline {
                return in_box(reach);
            }
            if !in_box(reach + heavy) {
                return false;
            }
            let geometry = self.geometry.get_or_init(|| shape_geometry(def, e, tolerance));
            return geometry.as_ref().is_some_and(|g| hit_shape(g, l, reach, filled) || near(&g.heavy, l, reach + heavy));
        }
        match e.kind {
            ElementKind::Rectangle | ElementKind::Shape => {
                (filled && in_box(0.0)) || dist_to_box_outline(l, x0, x1, y0, y1) <= reach
            }
            ElementKind::RoundedRectangle => {
                let half = Point { x: (x1 - x0) / 2.0, y: (y1 - y0) / 2.0 };
                let q = Point { x: l.x - (x0 + half.x), y: l.y - (y0 + half.y) };
                let d = sd_round_box(q, half, round_rect_radius(t.w, t.h));
                (filled && d <= 0.0) || d.abs() <= reach
            }
            ElementKind::Ellipse => {
                let (a, b) = ((x1 - x0) / 2.0, (y1 - y0) / 2.0);
                let q = Point { x: l.x - (x0 + a), y: l.y - (y0 + b) };
                let inside = a > 0.0 && b > 0.0 && (q.x / a).powi(2) + (q.y / b).powi(2) <= 1.0;
                (filled && inside) || dist_to_ellipse(q, a, b) <= reach
            }
            ElementKind::Diamond => {
                let (mx, my) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
                let poly = [
                    Point { x: mx, y: y0 },
                    Point { x: x1, y: my },
                    Point { x: mx, y: y1 },
                    Point { x: x0, y: my },
                    Point { x: mx, y: y0 },
                ];
                (filled && point_in_polygon(l, &poly[..4])) || dist_to_polyline(l, &poly) <= reach
            }
            ElementKind::Line | ElementKind::Arrow | ElementKind::Freehand => {
                if e.points.is_empty() {
                    return in_box(reach);
                }
                // Elbow arrows are hit along the rounded line they're drawn with.
                if dist_to_polyline(l, self.path.get_or_init(|| drawn_points(e, &e.points, 0.1))) <= reach {
                    return true;
                }
                if e.kind == ElementKind::Arrow {
                    let near = |tip: &Point| {
                        ((l.x - tip.x).powi(2) + (l.y - tip.y).powi(2)).sqrt() <= tolerance + arrowhead_pad(e.stroke_width) * 0.6
                    };
                    let ends = [(e.arrowheads.start, e.points.first()), (e.arrowheads.end, e.points.last())];
                    if ends.into_iter().any(|(head, tip)| head == Arrowhead::Arrow && tip.is_some_and(near)) {
                        return true;
                    }
                    let heads = self.heads.get_or_init(|| {
                        arrow_heads(&e.points, e.routing == Routing::Elbow, e.arrowheads, e.stroke_width.max(0.1))
                    });
                    return heads.iter().flatten().filter(|h| h.is_new()).any(|h| hit_head(h, l, reach));
                }
                false
            }
            ElementKind::Text | ElementKind::Sticky => in_box(tolerance.max(0.0)),
        }
    }
}

/// Is `p` within `reach` of one of `paths`?
fn near(paths: &[Path], p: Point, reach: f32) -> bool {
    paths.iter().any(|path| {
        let closing = match (path.closed, path.points.first(), path.points.last()) {
            (true, Some(&a), Some(&b)) => xtt_doc::geom::dist_to_segment(p, b, a),
            _ => f32::INFINITY,
        };
        dist_to_polyline(p, &path.points).min(closing) <= reach
    })
}

/// The paths of the library shape `def` as `e` is sized, curves flattened no coarser than 0.25
/// world units or a quarter of the tolerance.
fn shape_geometry(def: &ShapeDef, e: &Element, tolerance: f32) -> Option<Geometry> {
    let flat = if tolerance > 0.0 { (tolerance / 4.0).min(0.25) } else { 0.25 };
    def.geometry_with(Rect { x: 0.0, y: 0.0, w: e.transform.w, h: e.transform.h }, flat, &e.text)
}

/// Is the local point `l` on the library shape with paths `g`? Several contours are hit as their union,
/// and the edges between them count as outline. Details are filled in the stroke colour, so
/// they are hit like a filled shape whether or not the shape is filled.
fn hit_shape(g: &Geometry, l: Point, reach: f32, filled: bool) -> bool {
    let inside = |paths: &[Path]| paths.iter().any(|c| point_in_polygon(l, &c.points));
    (filled && (inside(&g.outline) || inside(&g.boxes)))
        || inside(&g.details)
        || near(&g.boxes, l, reach)
        || near(&g.outline, l, reach)
        || near(&g.lines, l, reach)
        || near(&g.details, l, reach)
}

/// Inside a new head's outline, or within `reach` of its strokes.
fn hit_head(head: &Head, p: Point, reach: f32) -> bool {
    let circle = head.circle.is_some_and(|(c, r)| (p.x - c.x).hypot(p.y - c.y) <= r + reach);
    let outline = !head.outline.is_empty()
        && (point_in_polygon(p, &head.outline)
            || dist_to_polyline(p, &head.outline) <= reach
            || dist_to_polyline(p, &[head.outline[0], head.outline[head.outline.len() - 1]]) <= reach);
    circle || outline || head.lines.iter().any(|l| dist_to_polyline(p, l) <= reach)
}

#[cfg(test)]
mod tests {
    use super::*;
    use xtt_doc::{Color, ElementId, Transform};

    fn el(kind: ElementKind, w: f32, h: f32) -> Element {
        let mut e = Element::new(ElementId::new(), kind);
        e.transform = Transform { x: 0.0, y: 0.0, w, h, rotation: 0.0 };
        e.stroke_width = 2.0;
        e
    }
    fn p(x: f32, y: f32) -> Point {
        Point { x, y }
    }

    #[test]
    fn a_segment_hits_what_its_samples_hit() {
        let mut els = Vec::new();
        for kind in [
            ElementKind::Rectangle,
            ElementKind::RoundedRectangle,
            ElementKind::Ellipse,
            ElementKind::Diamond,
            ElementKind::Text,
            ElementKind::Shape,
        ] {
            let mut e = el(kind, 80.0, 40.0);
            e.shape = "flow.decision".into();
            e.transform.rotation = 0.7;
            e.text = "a label".into();
            els.push(e);
        }
        let mut arrow = el(ElementKind::Arrow, 100.0, 40.0);
        arrow.points = vec![p(0.0, 0.0), p(100.0, 40.0)];
        arrow.arrowheads.start = Arrowhead::ZeroOrMany;
        arrow.stroke_width = 8.0;
        arrow.text = "label".into();
        els.push(arrow);

        for (i, e) in els.iter().enumerate() {
            let mut hits = 0;
            for tol in [0.5, 6.0, 40.0] {
                for row in -30..=30 {
                    let (a, b) = (p(-100.0, row as f32 * 5.0), p(200.0, row as f32 * 5.0 + 17.0));
                    let steps = (((b.x - a.x).hypot(b.y - a.y) / f32::max(tol, 0.5)).ceil() as usize).clamp(1, 256);
                    let want = (0..=steps).any(|s| {
                        let f = s as f32 / steps as f32;
                        hit_element(e, p(a.x + (b.x - a.x) * f, a.y + (b.y - a.y) * f), tol)
                    });
                    assert_eq!(hit_segment(e, a, b, tol), want, "element {i}, tolerance {tol}, row {row}");
                    hits += usize::from(want);
                }
            }
            assert!(hits > 0, "element {i} is never hit");
        }
    }

    #[test]
    fn rect_fill_vs_outline() {
        let mut r = el(ElementKind::Rectangle, 100.0, 50.0);
        assert!(!hit_element(&r, p(50.0, 25.0), 3.0));
        assert!(hit_element(&r, p(1.0, 25.0), 3.0));
        assert!(hit_element(&r, p(-3.0, 25.0), 3.0));
        assert!(!hit_element(&r, p(-6.0, 25.0), 3.0));
        r.fill_color = Color([255, 0, 0, 255]);
        assert!(hit_element(&r, p(50.0, 25.0), 3.0));
    }

    #[test]
    fn rotated_rect() {
        let mut r = el(ElementKind::Rectangle, 100.0, 10.0);
        r.fill_color = Color([1, 1, 1, 255]);
        r.transform.rotation = std::f32::consts::FRAC_PI_2;
        // centre (50,5); rotated 90° it spans x 45..55, y -45..55
        assert!(hit_element(&r, p(50.0, -40.0), 0.0));
        assert!(!hit_element(&r, p(90.0, 5.0), 0.0));
    }

    #[test]
    fn ellipse_and_diamond() {
        let mut e = el(ElementKind::Ellipse, 100.0, 50.0);
        assert!(!hit_element(&e, p(50.0, 25.0), 2.0));
        assert!(hit_element(&e, p(0.5, 25.0), 2.0));
        assert!(!hit_element(&e, p(2.0, 2.0), 2.0)); // bbox corner, outside ellipse
        e.fill_color = Color([1, 1, 1, 255]);
        assert!(hit_element(&e, p(50.0, 25.0), 2.0));
        let mut d = el(ElementKind::Diamond, 100.0, 100.0);
        assert!(hit_element(&d, p(25.0, 25.0), 2.0)); // on the edge
        assert!(!hit_element(&d, p(5.0, 5.0), 2.0));
        assert!(!hit_element(&d, p(50.0, 50.0), 2.0));
        d.fill_color = Color([1, 1, 1, 255]);
        assert!(hit_element(&d, p(50.0, 50.0), 2.0));
    }

    #[test]
    fn rounded_rect_corners() {
        // 100×60: radius 15, so the box corner is outside the outline.
        let mut r = el(ElementKind::RoundedRectangle, 100.0, 60.0);
        assert!(hit_element(&r, p(50.0, 0.5), 2.0)); // straight edge
        assert!(!hit_element(&r, p(50.0, 30.0), 2.0)); // unfilled interior
        assert!(!hit_element(&r, p(1.0, 1.0), 2.0)); // cut-off corner
        // On the arc: centre (15,15), 45° out.
        let k = 15.0 - 15.0 * std::f32::consts::FRAC_1_SQRT_2;
        assert!(hit_element(&r, p(k, k), 1.0));
        r.fill_color = Color([1, 1, 1, 255]);
        assert!(hit_element(&r, p(50.0, 30.0), 0.0));
        assert!(!hit_element(&r, p(1.0, 1.0), 0.0));
        // A plain rectangle still hits its box corner.
        assert!(hit_element(&el(ElementKind::Rectangle, 100.0, 60.0), p(1.0, 1.0), 2.0));
    }

    #[test]
    fn new_heads_are_hit_inside_their_outlines_and_near_their_strokes() {
        use xtt_doc::Arrowheads;
        for width in [1.0, 4.0] {
            let k = (4.0 * width + 8.0) / 16.0;
            let mut a = el(ElementKind::Arrow, 200.0, 0.0);
            a.stroke_width = width;
            a.points = vec![p(0.0, 0.0), p(200.0, 0.0)];
            let mut hit = |head, x: f32, y: f32| {
                a.arrowheads = Arrowheads { start: Arrowhead::None, end: head };
                let q = p(200.0 + x * k, y * k);
                // Within the bounds too, so the store's query finds it.
                let (min, max) = a.bounds();
                hit_element(&a, q, 0.0) && q.x >= min.x && q.x <= max.x && q.y >= min.y && q.y <= max.y
            };
            // The longest head: its foot's tips, its circle, and not beyond them.
            assert!(hit(Arrowhead::ZeroOrMany, 0.0, -9.0), "{width}");
            assert!(hit(Arrowhead::ZeroOrMany, -20.0, 6.0), "{width}");
            assert!(!hit(Arrowhead::ZeroOrMany, -20.0, 10.0), "{width}");
            assert!(!hit(Arrowhead::Arrow, -20.0, 6.0), "{width}");
            // Inside an open head, away from every stroke.
            assert!(hit(Arrowhead::OpenTriangle, -11.0, 3.5), "{width}");
            assert!(hit(Arrowhead::OpenDiamond, -13.0, 3.5), "{width}");
            assert!(!hit(Arrowhead::OpenDiamond, -20.0, 7.0), "{width}");
        }
    }

    #[test]
    fn polyline_and_text() {
        let mut l = el(ElementKind::Line, 100.0, 100.0);
        l.points = vec![p(0.0, 0.0), p(100.0, 100.0)];
        assert!(hit_element(&l, p(50.0, 52.0), 2.0));
        assert!(!hit_element(&l, p(50.0, 60.0), 2.0));
        let mut a = l.clone();
        a.kind = ElementKind::Arrow;
        assert!(hit_element(&a, p(104.0, 100.0), 1.0));
        // The extra reach follows the heads: past the start only with a start head.
        assert!(!hit_element(&a, p(-4.0, 0.0), 1.0));
        a.arrowheads = xtt_doc::Arrowheads::BOTH;
        assert!(hit_element(&a, p(-4.0, 0.0), 1.0));
        a.arrowheads = xtt_doc::Arrowheads::NONE;
        assert!(!hit_element(&a, p(104.0, 100.0), 1.0));
        let t = el(ElementKind::Text, 80.0, 20.0);
        assert!(hit_element(&t, p(40.0, 10.0), 0.0));
        assert!(!hit_element(&t, p(85.0, 10.0), 2.0));
    }
}
