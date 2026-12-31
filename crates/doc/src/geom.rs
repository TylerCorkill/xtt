//! Element geometry shared by client (hit-testing, culling, tools) and server (export).

use crate::{Element, ElementKind, Point};

/// Extra padding around arrows for the arrowhead (world units, plus a stroke-width multiple).
pub fn arrowhead_pad(stroke_width: f32) -> f32 {
    8.0 + stroke_width * 3.0
}

pub fn rotate(p: Point, c: Point, angle: f32) -> Point {
    if angle == 0.0 {
        return p;
    }
    let (s, co) = angle.sin_cos();
    let (dx, dy) = (p.x - c.x, p.y - c.y);
    Point { x: c.x + dx * co - dy * s, y: c.y + dx * s + dy * co }
}

/// Distance from `p` to segment `a`-`b`.
pub fn dist_to_segment(p: Point, a: Point, b: Point) -> f32 {
    let (vx, vy) = (b.x - a.x, b.y - a.y);
    let len2 = vx * vx + vy * vy;
    let t = if len2 > 0.0 { (((p.x - a.x) * vx + (p.y - a.y) * vy) / len2).clamp(0.0, 1.0) } else { 0.0 };
    let (qx, qy) = (a.x + t * vx, a.y + t * vy);
    ((p.x - qx).powi(2) + (p.y - qy).powi(2)).sqrt()
}

/// Distance from `p` to an open polyline (a single point counts as a dot).
pub fn dist_to_polyline(p: Point, pts: &[Point]) -> f32 {
    match pts {
        [] => f32::INFINITY,
        [a] => ((p.x - a.x).powi(2) + (p.y - a.y).powi(2)).sqrt(),
        _ => pts.windows(2).map(|w| dist_to_segment(p, w[0], w[1])).fold(f32::INFINITY, f32::min),
    }
}

/// Even-odd point-in-polygon.
pub fn point_in_polygon(p: Point, poly: &[Point]) -> bool {
    let mut inside = false;
    let n = poly.len();
    let mut j = n.wrapping_sub(1);
    for i in 0..n {
        let (a, b) = (poly[i], poly[j]);
        if (a.y > p.y) != (b.y > p.y) && p.x < (b.x - a.x) * (p.y - a.y) / (b.y - a.y) + a.x {
            inside = !inside;
        }
        j = i;
    }
    inside
}

/// Approximate distance from `p` to the boundary of the axis-aligned ellipse centred at
/// the origin with semi-axes `a`, `b` (Newton iterations on the parametric angle).
pub fn dist_to_ellipse(p: Point, a: f32, b: f32) -> f32 {
    let (a, b) = (a.abs(), b.abs());
    if a < 1e-4 || b < 1e-4 {
        // degenerate: a line segment
        let (ea, eb) = if a < 1e-4 {
            (Point { x: 0.0, y: -b }, Point { x: 0.0, y: b })
        } else {
            (Point { x: -a, y: 0.0 }, Point { x: a, y: 0.0 })
        };
        return dist_to_segment(p, ea, eb);
    }
    // Work in the first quadrant (symmetry).
    let (px, py) = (p.x.abs(), p.y.abs());
    let starts = [(a * py).atan2(b * px), 0.0, std::f32::consts::FRAC_PI_4, std::f32::consts::FRAC_PI_2];
    starts
        .into_iter()
        .map(|t0| {
            let mut t = t0;
            for _ in 0..8 {
                let (s, c) = t.sin_cos();
                // f(t) = d/dt |(a cos t, b sin t) - p|^2 / 2
                let f = (b * b - a * a) * s * c + a * px * s - b * py * c;
                let df = (b * b - a * a) * (c * c - s * s) + a * px * c + b * py * s;
                if df.abs() < 1e-9 {
                    break;
                }
                t = (t - f / df).clamp(0.0, std::f32::consts::FRAC_PI_2);
            }
            let (s, c) = t.sin_cos();
            ((a * c - px).powi(2) + (b * s - py).powi(2)).sqrt()
        })
        .fold(f32::INFINITY, f32::min)
}

/// Cap on [`round_rect_radius`] (world units).
pub const ROUND_RECT_MAX_RADIUS: f32 = 32.0;

/// Corner radius of a `RoundedRectangle` with size `w`×`h`: a quarter of the short side,
/// capped at [`ROUND_RECT_MAX_RADIUS`]. Shared by the renderer, hit testing and arrow binding.
pub fn round_rect_radius(w: f32, h: f32) -> f32 {
    let short = w.abs().min(h.abs());
    if short.is_finite() { (short * 0.25).min(ROUND_RECT_MAX_RADIUS) } else { 0.0 }
}

/// Signed distance from `p` to the rounded box centred at the origin with half-size `half`
/// and corner radius `r` (negative inside). `r` is clamped to the short half side.
pub fn sd_round_box(p: Point, half: Point, r: f32) -> f32 {
    let (hx, hy) = (half.x.abs(), half.y.abs());
    let r = r.clamp(0.0, hx.min(hy));
    let qx = p.x.abs() - hx + r;
    let qy = p.y.abs() - hy + r;
    let outside = qx.max(0.0).hypot(qy.max(0.0));
    outside + qx.max(qy).min(0.0) - r
}

/// Gap between a shape's outline and its label's box (world units, plus half the stroke).
pub const LABEL_PADDING: f32 = 8.0;

impl ElementKind {
    /// Shapes that can hold a text label (stored in the element's `text` field).
    pub fn has_label(self) -> bool {
        matches!(
            self,
            ElementKind::Rectangle
                | ElementKind::RoundedRectangle
                | ElementKind::Ellipse
                | ElementKind::Diamond
                | ElementKind::Shape
        )
    }
}

/// Fractions of a shape's width and height its label box spans: a rectangle inscribed in the
/// ellipse or diamond, wider than tall (text runs horizontally, and overflows vertically).
fn label_fractions(kind: ElementKind) -> (f32, f32) {
    match kind {
        // On the ellipse: 0.8² + 0.6² = 1.
        ElementKind::Ellipse => (0.8, 0.6),
        // On the diamond's edges: 0.6 + 0.4 = 1.
        ElementKind::Diamond => (0.6, 0.4),
        _ => (1.0, 1.0),
    }
}

/// World-space box a shape's label wraps and centers in: `(top_left, size)`, unrotated and
/// centred on the shape (the label stays upright when the shape rotates). Ellipses and
/// diamonds use a rectangle inscribed in them. `None` for kinds without labels.
pub fn label_box(el: &Element) -> Option<(Point, Point)> {
    if !el.kind.has_label() {
        return None;
    }
    let t = &el.transform;
    let (w, h) = (t.w.abs(), t.h.abs());
    let (fw, fh) = label_fractions(el.kind);
    let inset = 2.0 * LABEL_PADDING + el.stroke_width.max(0.0);
    let size = Point { x: (w * fw - inset).max(1.0), y: (h * fh - inset).max(1.0) };
    let c = el.center();
    Some((Point { x: c.x - size.x / 2.0, y: c.y - size.y / 2.0 }, size))
}

/// Shape height whose [`label_box`] is `label_h` tall (the inverse of its height rule).
pub fn height_for_label(el: &Element, label_h: f32) -> f32 {
    (label_h + 2.0 * LABEL_PADDING + el.stroke_width.max(0.0)) / label_fractions(el.kind).1
}

impl Element {
    /// Centre of the (unrotated) box; rotation is about this point.
    pub fn center(&self) -> Point {
        let t = &self.transform;
        Point { x: t.x + t.w / 2.0, y: t.y + t.h / 2.0 }
    }

    /// World point → element-local point (rotation removed, relative to (x, y)),
    /// i.e. the same space as `points` for Line/Arrow/Freehand.
    pub fn world_to_local(&self, p: Point) -> Point {
        let q = rotate(p, self.center(), -self.transform.rotation);
        Point { x: q.x - self.transform.x, y: q.y - self.transform.y }
    }

    /// Element-local point → world point.
    pub fn local_to_world(&self, p: Point) -> Point {
        let q = Point { x: p.x + self.transform.x, y: p.y + self.transform.y };
        rotate(q, self.center(), self.transform.rotation)
    }

    /// Half the stroke width plus kind-specific decoration (arrowheads).
    pub fn stroke_pad(&self) -> f32 {
        let sw = self.stroke_width.max(0.0);
        match self.kind {
            ElementKind::Arrow => sw / 2.0 + arrowhead_pad(sw),
            ElementKind::Text => 0.0,
            _ => sw / 2.0,
        }
    }

    /// World-space axis-aligned bounding box `(min, max)` including rotation and stroke.
    /// Non-finite geometry yields a degenerate box at the origin.
    pub fn bounds(&self) -> (Point, Point) {
        let t = &self.transform;
        let c = self.center();
        let mut min = Point { x: f32::INFINITY, y: f32::INFINITY };
        let mut max = Point { x: f32::NEG_INFINITY, y: f32::NEG_INFINITY };
        let mut add = |p: Point| {
            min.x = min.x.min(p.x);
            min.y = min.y.min(p.y);
            max.x = max.x.max(p.x);
            max.y = max.y.max(p.y);
        };
        let polyline = matches!(self.kind, ElementKind::Line | ElementKind::Arrow | ElementKind::Freehand);
        if polyline && !self.points.is_empty() {
            for p in &self.points {
                add(self.local_to_world(*p));
            }
        } else if self.kind == ElementKind::Ellipse && t.rotation != 0.0 {
            let (a, b) = (t.w.abs() / 2.0, t.h.abs() / 2.0);
            let (s, co) = t.rotation.sin_cos();
            let ex = ((a * co).powi(2) + (b * s).powi(2)).sqrt();
            let ey = ((a * s).powi(2) + (b * co).powi(2)).sqrt();
            add(Point { x: c.x - ex, y: c.y - ey });
            add(Point { x: c.x + ex, y: c.y + ey });
        } else {
            for (lx, ly) in [(0.0, 0.0), (t.w, 0.0), (0.0, t.h), (t.w, t.h)] {
                add(self.local_to_world(Point { x: lx, y: ly }));
            }
        }
        let pad = self.stroke_pad();
        if !(min.x.is_finite() && min.y.is_finite() && max.x.is_finite() && max.y.is_finite()) {
            return (Point::default(), Point::default());
        }
        (Point { x: min.x - pad, y: min.y - pad }, Point { x: max.x + pad, y: max.y + pad })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ElementId, Transform};

    fn el(kind: ElementKind, t: Transform) -> Element {
        let mut e = Element::new(ElementId::new(), kind);
        e.transform = t;
        e.stroke_width = 2.0;
        e
    }

    #[test]
    fn rect_bounds_rotated() {
        let e = el(ElementKind::Rectangle, Transform { x: 0.0, y: 0.0, w: 10.0, h: 10.0, rotation: 0.0 });
        let (a, b) = e.bounds();
        assert_eq!((a.x, a.y, b.x, b.y), (-1.0, -1.0, 11.0, 11.0));
        let mut r = e.clone();
        r.transform.rotation = std::f32::consts::FRAC_PI_4;
        let (a, b) = r.bounds();
        let half = 50f32.sqrt();
        assert!((a.x - (5.0 - half - 1.0)).abs() < 1e-3 && (b.y - (5.0 + half + 1.0)).abs() < 1e-3);
    }

    #[test]
    fn ellipse_bounds_rotated_90() {
        let mut e = el(ElementKind::Ellipse, Transform { x: 0.0, y: 0.0, w: 20.0, h: 10.0, rotation: 0.0 });
        e.transform.rotation = std::f32::consts::FRAC_PI_2;
        let (a, b) = e.bounds();
        assert!((a.x - 4.0).abs() < 1e-3 && (b.x - 16.0).abs() < 1e-3);
        assert!((a.y - -6.0).abs() < 1e-3 && (b.y - 16.0).abs() < 1e-3);
    }

    #[test]
    fn negative_size_and_points() {
        let e = el(ElementKind::Rectangle, Transform { x: 10.0, y: 10.0, w: -10.0, h: -5.0, rotation: 0.0 });
        let (a, b) = e.bounds();
        assert_eq!((a.x, a.y, b.x, b.y), (-1.0, 4.0, 11.0, 11.0));
        let mut l = el(ElementKind::Line, Transform { x: 100.0, y: 0.0, w: 10.0, h: 10.0, rotation: 0.0 });
        l.points = vec![Point { x: 0.0, y: 0.0 }, Point { x: 10.0, y: 10.0 }];
        let (a, b) = l.bounds();
        assert_eq!((a.x, b.x), (99.0, 111.0));
    }

    #[test]
    fn ellipse_distance() {
        assert!((dist_to_ellipse(Point { x: 0.0, y: 0.0 }, 10.0, 5.0) - 5.0).abs() < 1e-3);
        assert!((dist_to_ellipse(Point { x: 12.0, y: 0.0 }, 10.0, 5.0) - 2.0).abs() < 1e-3);
        assert!((dist_to_ellipse(Point { x: 0.0, y: -7.0 }, 10.0, 5.0) - 2.0).abs() < 1e-3);
        assert!(dist_to_ellipse(Point { x: 7.07, y: 3.535 }, 10.0, 5.0) < 0.05);
    }

    #[test]
    fn round_rect_radius_scales_and_caps() {
        assert_eq!(round_rect_radius(40.0, 100.0), 10.0);
        assert_eq!(round_rect_radius(-40.0, 100.0), 10.0);
        assert_eq!(round_rect_radius(1000.0, 500.0), ROUND_RECT_MAX_RADIUS);
        assert_eq!(round_rect_radius(f32::NAN, f32::NAN), 0.0);
    }

    #[test]
    fn round_box_distance() {
        let half = Point { x: 50.0, y: 30.0 };
        let p = |x, y| Point { x, y };
        // Straight edges behave like a box.
        assert!((sd_round_box(p(0.0, -30.0), half, 10.0)).abs() < 1e-4);
        assert!((sd_round_box(p(60.0, 0.0), half, 10.0) - 10.0).abs() < 1e-4);
        assert!((sd_round_box(p(0.0, 0.0), half, 10.0) + 30.0).abs() < 1e-4);
        // The box corner is outside the rounded corner by r(√2 − 1).
        let d = sd_round_box(p(50.0, 30.0), half, 10.0);
        assert!((d - 10.0 * (2f32.sqrt() - 1.0)).abs() < 1e-3, "{d}");
        // r = 0 is a plain box.
        assert!(sd_round_box(p(50.0, 30.0), half, 0.0).abs() < 1e-4);
    }

    #[test]
    fn polygon() {
        let sq = [
            Point { x: 0.0, y: 0.0 },
            Point { x: 1.0, y: 0.0 },
            Point { x: 1.0, y: 1.0 },
            Point { x: 0.0, y: 1.0 },
        ];
        assert!(point_in_polygon(Point { x: 0.5, y: 0.5 }, &sq));
        assert!(!point_in_polygon(Point { x: 1.5, y: 0.5 }, &sq));
    }

    #[test]
    fn label_box_is_centred_and_inset() {
        // Moved, negative-size and rotated boxes all keep the label on the shape's centre.
        for t in [
            Transform { x: 0.0, y: 0.0, w: 200.0, h: 100.0, rotation: 0.0 },
            Transform { x: 500.0, y: -40.0, w: 200.0, h: 100.0, rotation: 1.2 },
            Transform { x: 200.0, y: 100.0, w: -200.0, h: -100.0, rotation: 0.0 },
        ] {
            let e = el(ElementKind::Rectangle, t);
            let (o, s) = label_box(&e).unwrap();
            let c = e.center();
            assert!((o.x + s.x / 2.0 - c.x).abs() < 1e-3 && (o.y + s.y / 2.0 - c.y).abs() < 1e-3);
            assert_eq!((s.x, s.y), (200.0 - 18.0, 100.0 - 18.0));
        }
        let t = Transform { x: 0.0, y: 0.0, w: 200.0, h: 100.0, rotation: 0.0 };
        let (_, d) = label_box(&el(ElementKind::Diamond, t)).unwrap();
        assert!((d.x - 102.0).abs() < 1e-3 && (d.y - 22.0).abs() < 1e-3, "{d:?}");
        let ell = el(ElementKind::Ellipse, t);
        let (_, s) = label_box(&ell).unwrap();
        assert!((s.x - 142.0).abs() < 1e-3 && (s.y - 42.0).abs() < 1e-3, "{s:?}");
        assert!((height_for_label(&ell, s.y) - 100.0).abs() < 1e-3);
        assert!(label_box(&el(ElementKind::Text, t)).is_none());
        assert!(label_box(&el(ElementKind::Sticky, t)).is_none());
    }
}
