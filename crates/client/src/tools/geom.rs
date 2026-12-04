//! Pure geometry helpers used by the tools (no web-sys).

use xtt_doc::geom::round_rect_radius;
use xtt_doc::{Element, ElementKind, Point, Transform};
use xtt_protocol::Rect;

pub fn pt(x: f32, y: f32) -> Point {
    Point { x, y }
}

pub fn add(a: Point, b: Point) -> Point {
    pt(a.x + b.x, a.y + b.y)
}

pub fn sub(a: Point, b: Point) -> Point {
    pt(a.x - b.x, a.y - b.y)
}

pub fn dist(a: Point, b: Point) -> f32 {
    (a.x - b.x).hypot(a.y - b.y)
}

pub fn rotate(p: Point, angle: f32) -> Point {
    let (s, c) = angle.sin_cos();
    pt(p.x * c - p.y * s, p.x * s + p.y * c)
}

/// Rotate `p` about `center` by `angle` radians.
pub fn rotate_about(p: Point, center: Point, angle: f32) -> Point {
    if angle == 0.0 {
        return p;
    }
    add(center, rotate(sub(p, center), angle))
}

pub fn center(t: &Transform) -> Point {
    pt(t.x + t.w / 2.0, t.y + t.h / 2.0)
}

/// Normalized rect spanning two points.
pub fn rect_from_points(a: Point, b: Point) -> Rect {
    Rect { x: a.x.min(b.x), y: a.y.min(b.y), w: (a.x - b.x).abs(), h: (a.y - b.y).abs() }
}

pub fn rect_union(a: Rect, b: Rect) -> Rect {
    let x0 = a.x.min(b.x);
    let y0 = a.y.min(b.y);
    let x1 = (a.x + a.w).max(b.x + b.w);
    let y1 = (a.y + a.h).max(b.y + b.h);
    Rect { x: x0, y: y0, w: x1 - x0, h: y1 - y0 }
}

pub fn rect_contains_point(r: Rect, p: Point, tol: f32) -> bool {
    p.x >= r.x - tol && p.x <= r.x + r.w + tol && p.y >= r.y - tol && p.y <= r.y + r.h + tol
}

/// Axis-aligned bounds of an element including its rotation.
pub fn element_aabb(e: &Element) -> Rect {
    let t = &e.transform;
    if t.rotation == 0.0 {
        return Rect { x: t.x, y: t.y, w: t.w, h: t.h };
    }
    let c = center(t);
    let corners = [pt(t.x, t.y), pt(t.x + t.w, t.y), pt(t.x + t.w, t.y + t.h), pt(t.x, t.y + t.h)];
    corners
        .map(|k| rotate_about(k, c, t.rotation))
        .map(|p| Rect { x: p.x, y: p.y, w: 0.0, h: 0.0 })
        .into_iter()
        .reduce(rect_union)
        .unwrap_or_default()
}

pub fn bounds_of<'a>(els: impl IntoIterator<Item = &'a Element>) -> Option<Rect> {
    els.into_iter().map(element_aabb).reduce(rect_union)
}

pub fn is_path_kind(k: ElementKind) -> bool {
    matches!(k, ElementKind::Line | ElementKind::Arrow | ElementKind::Freehand)
}

/// Absolute (world, unrotated) points of a path element.
pub fn abs_points(e: &Element) -> Vec<Point> {
    e.points.iter().map(|p| pt(e.transform.x + p.x, e.transform.y + p.y)).collect()
}

/// Build (transform, relative points) from absolute points; rotation is kept.
pub fn path_from_abs(abs: &[Point], rotation: f32) -> (Transform, Vec<Point>) {
    let mut x0 = f32::INFINITY;
    let mut y0 = f32::INFINITY;
    let mut x1 = f32::NEG_INFINITY;
    let mut y1 = f32::NEG_INFINITY;
    for p in abs {
        x0 = x0.min(p.x);
        y0 = y0.min(p.y);
        x1 = x1.max(p.x);
        y1 = y1.max(p.y);
    }
    if abs.is_empty() {
        return (Transform::default(), Vec::new());
    }
    let rel = abs.iter().map(|p| pt(p.x - x0, p.y - y0)).collect();
    (Transform { x: x0, y: y0, w: x1 - x0, h: y1 - y0, rotation }, rel)
}

pub fn dist_to_segment(p: Point, a: Point, b: Point) -> f32 {
    let ab = sub(b, a);
    let len2 = ab.x * ab.x + ab.y * ab.y;
    if len2 <= f32::EPSILON {
        return dist(p, a);
    }
    let t = (((p.x - a.x) * ab.x + (p.y - a.y) * ab.y) / len2).clamp(0.0, 1.0);
    dist(p, pt(a.x + ab.x * t, a.y + ab.y * t))
}

/// Interior hit test of a box shape (solid regardless of fill), for arrow binding. Paths
/// aren't bindable (`arrows::bind_target` skips them) and would test as their box here.
/// Selection/eraser use the store's precise outline-aware `hit_element`.
pub fn hit_element(e: &Element, p: Point, tol: f32) -> bool {
    let t = &e.transform;
    let c = center(t);
    // Into the element's unrotated frame.
    let q = rotate_about(p, c, -t.rotation);
    match e.kind {
        ElementKind::Ellipse => {
            let rx = t.w / 2.0 + tol;
            let ry = t.h / 2.0 + tol;
            if rx <= 0.0 || ry <= 0.0 {
                return false;
            }
            let dx = (q.x - c.x) / rx;
            let dy = (q.y - c.y) / ry;
            dx * dx + dy * dy <= 1.0
        }
        ElementKind::RoundedRectangle => {
            let half = Point { x: t.w.abs() / 2.0, y: t.h.abs() / 2.0 };
            let q = sub(q, c);
            xtt_doc::geom::sd_round_box(q, half, round_rect_radius(t.w, t.h)) <= tol
        }
        ElementKind::Diamond => {
            let rx = t.w / 2.0 + tol;
            let ry = t.h / 2.0 + tol;
            if rx <= 0.0 || ry <= 0.0 {
                return false;
            }
            (q.x - c.x).abs() / rx + (q.y - c.y).abs() / ry <= 1.0
        }
        _ => rect_contains_point(Rect { x: t.x, y: t.y, w: t.w, h: t.h }, q, tol),
    }
}

/// Ramer–Douglas–Peucker polyline simplification.
pub fn simplify(points: &[Point], epsilon: f32) -> Vec<Point> {
    if points.len() < 3 {
        return points.to_vec();
    }
    let mut keep = vec![false; points.len()];
    keep[0] = true;
    keep[points.len() - 1] = true;
    let mut stack = vec![(0usize, points.len() - 1)];
    while let Some((s, e)) = stack.pop() {
        let mut max_d = 0.0;
        let mut idx = s;
        for (i, p) in points.iter().enumerate().take(e).skip(s + 1) {
            let d = dist_to_segment(*p, points[s], points[e]);
            if d > max_d {
                max_d = d;
                idx = i;
            }
        }
        if max_d > epsilon {
            keep[idx] = true;
            stack.push((s, idx));
            stack.push((idx, e));
        }
    }
    points.iter().zip(keep).filter(|(_, k)| *k).map(|(p, _)| *p).collect()
}

/// Snap the vector `v` to the nearest multiple of `step` radians, keeping its length.
pub fn snap_angle(v: Point, step: f32) -> Point {
    let len = v.x.hypot(v.y);
    if len == 0.0 {
        return v;
    }
    let a = (v.y.atan2(v.x) / step).round() * step;
    pt(a.cos() * len, a.sin() * len)
}

/// Distance from the centre of a rounded box (half-size `a`×`b`, corner radius `r`) to its
/// outline along the unit direction `u`. Starts from the sharp box's hit and walks back
/// with bisection when the ray leaves through a rounded corner.
fn ray_to_round_rect(u: Point, a: f32, b: f32, r: f32) -> f32 {
    let rx = if u.x.abs() > 1e-6 { a / u.x.abs() } else { f32::INFINITY };
    let ry = if u.y.abs() > 1e-6 { b / u.y.abs() } else { f32::INFINITY };
    let hi = rx.min(ry);
    let half = pt(a, b);
    let sd = |s: f32| xtt_doc::geom::sd_round_box(pt(u.x * s, u.y * s), half, r);
    if r <= 0.0 || sd(hi) <= 1e-4 {
        return hi;
    }
    // sd(0) < 0 < sd(hi): the outline crosses in between.
    let (mut lo, mut hi) = (0.0f32, hi);
    for _ in 0..24 {
        let mid = (lo + hi) * 0.5;
        if sd(mid) > 0.0 { hi = mid } else { lo = mid }
    }
    (lo + hi) * 0.5
}

/// Point on the outline of a (possibly rotated) shape in direction of `toward`
/// from the shape's center, pushed out by `gap`. Used to attach arrow endpoints.
pub fn boundary_point(e: &Element, toward: Point, gap: f32) -> Point {
    let t = &e.transform;
    let c = center(t);
    let dir_world = sub(toward, c);
    if dir_world.x == 0.0 && dir_world.y == 0.0 {
        return c;
    }
    let d = rotate(dir_world, -t.rotation);
    let len = d.x.hypot(d.y);
    let u = pt(d.x / len, d.y / len);
    let a = (t.w / 2.0).max(0.01);
    let b = (t.h / 2.0).max(0.01);
    // Distance r along u from center to boundary.
    let r = match e.kind {
        ElementKind::Ellipse => 1.0 / ((u.x / a).powi(2) + (u.y / b).powi(2)).sqrt(),
        ElementKind::Diamond => 1.0 / (u.x.abs() / a + u.y.abs() / b),
        ElementKind::RoundedRectangle => ray_to_round_rect(u, a, b, round_rect_radius(t.w, t.h)),
        _ => {
            let rx = if u.x.abs() > 1e-6 { a / u.x.abs() } else { f32::INFINITY };
            let ry = if u.y.abs() > 1e-6 { b / u.y.abs() } else { f32::INFINITY };
            rx.min(ry)
        }
    };
    let r = r + gap;
    add(c, rotate(pt(u.x * r, u.y * r), t.rotation))
}

#[cfg(test)]
mod tests {
    use super::*;
    use xtt_doc::ElementId;

    #[test]
    fn simplify_straight_line() {
        let pts: Vec<Point> = (0..20).map(|i| pt(i as f32, 0.0)).collect();
        assert_eq!(simplify(&pts, 0.5).len(), 2);
    }

    #[test]
    fn boundary_rect() {
        let mut e = Element::new(ElementId::new(), ElementKind::Rectangle);
        e.transform = Transform { x: 0.0, y: 0.0, w: 100.0, h: 50.0, rotation: 0.0 };
        let p = boundary_point(&e, pt(500.0, 25.0), 0.0);
        assert!((p.x - 100.0).abs() < 1e-3 && (p.y - 25.0).abs() < 1e-3);
    }

    #[test]
    fn boundary_round_rect() {
        let mut e = Element::new(ElementId::new(), ElementKind::RoundedRectangle);
        e.transform = Transform { x: 0.0, y: 0.0, w: 100.0, h: 100.0, rotation: 0.0 };
        // Straight edge: same as a rectangle.
        let p = boundary_point(&e, pt(500.0, 50.0), 0.0);
        assert!((p.x - 100.0).abs() < 1e-3 && (p.y - 50.0).abs() < 1e-3);
        // Diagonal: lands on the 25-radius arc, inside the box corner.
        let p = boundary_point(&e, pt(500.0, 500.0), 0.0);
        let want = 75.0 + 25.0 * std::f32::consts::FRAC_1_SQRT_2;
        assert!((p.x - want).abs() < 1e-2 && (p.y - want).abs() < 1e-2, "{p:?}");
        // Arrow binding hit test follows the corner too.
        assert!(hit_element(&e, pt(50.0, 50.0), 0.0));
        assert!(!hit_element(&e, pt(2.0, 2.0), 0.0));
    }

    #[test]
    fn hit_ellipse_corner_misses() {
        let mut e = Element::new(ElementId::new(), ElementKind::Ellipse);
        e.transform = Transform { x: 0.0, y: 0.0, w: 100.0, h: 100.0, rotation: 0.0 };
        assert!(hit_element(&e, pt(50.0, 50.0), 0.0));
        assert!(!hit_element(&e, pt(2.0, 2.0), 0.0));
    }

    fn el(kind: ElementKind, x: f32, y: f32, w: f32, h: f32, rotation: f32) -> Element {
        let mut e = Element::new(ElementId::new(), kind);
        e.transform = Transform { x, y, w, h, rotation };
        e
    }

    #[test]
    fn degenerate_inputs() {
        assert_eq!(path_from_abs(&[], 0.3), (Transform::default(), Vec::new()));
        assert_eq!(dist_to_segment(pt(3.0, 4.0), pt(0.0, 0.0), pt(0.0, 0.0)), 5.0);
        assert_eq!(snap_angle(pt(0.0, 0.0), 0.5), pt(0.0, 0.0));
        assert_eq!(rotate_about(pt(1.0, 2.0), pt(9.0, 9.0), 0.0), pt(1.0, 2.0));
        assert_eq!(simplify(&[pt(0.0, 0.0), pt(1.0, 1.0)], 5.0).len(), 2, "too short to simplify");
        let e = el(ElementKind::Rectangle, 0.0, 0.0, 10.0, 10.0, 0.0);
        assert_eq!(boundary_point(&e, pt(5.0, 5.0), 4.0), pt(5.0, 5.0), "aimed at its own centre");
        // Mirrored (negative-size) ellipses and diamonds from peers never hit.
        for kind in [ElementKind::Ellipse, ElementKind::Diamond] {
            let e = el(kind, 0.0, 0.0, -40.0, 20.0, 0.0);
            assert!(!hit_element(&e, pt(-20.0, 10.0), 1.0), "{kind:?}");
        }
    }

    #[test]
    fn rotated_aabb_and_shape_outlines() {
        let r = element_aabb(&el(ElementKind::Rectangle, 0.0, 0.0, 100.0, 50.0, std::f32::consts::FRAC_PI_2));
        let near = |a: f32, b: f32| (a - b).abs() < 1e-3;
        assert!(near(r.x, 25.0) && near(r.y, -25.0) && near(r.w, 50.0) && near(r.h, 100.0), "{r:?}");
        let d = el(ElementKind::Diamond, 0.0, 0.0, 100.0, 50.0, 0.0);
        assert!(hit_element(&d, pt(50.0, 25.0), 0.0) && !hit_element(&d, pt(5.0, 5.0), 0.0));
        let p = boundary_point(&d, pt(500.0, 25.0), 2.0);
        assert!((p.x - 102.0).abs() < 1e-3 && (p.y - 25.0).abs() < 1e-3, "{p:?}");
        let o = el(ElementKind::Ellipse, 0.0, 0.0, 100.0, 50.0, 0.0);
        let p = boundary_point(&o, pt(50.0, -500.0), 0.0);
        assert!((p.x - 50.0).abs() < 1e-3 && p.y.abs() < 1e-3, "{p:?}");
        assert!(hit_element(&el(ElementKind::Sticky, 0.0, 0.0, 10.0, 10.0, 0.0), pt(11.0, 5.0), 1.5));
    }

    fn kind() -> impl Strategy<Value = ElementKind> {
        prop_oneof![
            Just(ElementKind::Rectangle),
            Just(ElementKind::RoundedRectangle),
            Just(ElementKind::Ellipse),
            Just(ElementKind::Diamond),
            Just(ElementKind::Sticky),
        ]
    }

    fn point() -> impl Strategy<Value = Point> {
        (-500f32..500.0, -500f32..500.0).prop_map(|(x, y)| pt(x, y))
    }

    use proptest::prelude::*;

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(64))]

        #[test]
        fn rotate_about_round_trips(p in point(), c in point(), a in -7f32..7.0) {
            let q = rotate_about(rotate_about(p, c, a), c, -a);
            prop_assert!(dist(p, q) < 1e-2, "{p:?} → {q:?}");
            prop_assert!((dist(rotate_about(p, c, a), c) - dist(p, c)).abs() < 1e-2);
        }

        #[test]
        fn rects_from_points_and_unions_contain_their_inputs(a in point(), b in point(), c in point(), d in point()) {
            let r = rect_from_points(a, b);
            prop_assert!(r.w >= 0.0 && r.h >= 0.0);
            prop_assert!(rect_contains_point(r, a, 1e-3) && rect_contains_point(r, b, 1e-3));
            let u = rect_union(r, rect_from_points(c, d));
            for p in [a, b, c, d] {
                prop_assert!(rect_contains_point(u, p, 1e-3));
            }
        }

        #[test]
        fn path_from_abs_round_trips(pts in proptest::collection::vec(point(), 1..20), rot in -3f32..3.0) {
            let (t, rel) = path_from_abs(&pts, rot);
            prop_assert_eq!(t.rotation, rot);
            prop_assert!(rel.iter().all(|p| p.x >= 0.0 && p.y >= 0.0 && p.x <= t.w && p.y <= t.h));
            let mut e = Element::new(ElementId::new(), ElementKind::Freehand);
            e.transform = t;
            e.points = rel;
            for (p, q) in pts.iter().zip(abs_points(&e)) {
                prop_assert!(dist(*p, q) < 1e-3);
            }
        }

        /// RDP keeps both ends, only drops points, and stays within `eps` of every input point.
        #[test]
        fn simplify_stays_within_epsilon(pts in proptest::collection::vec(point(), 0..40), eps in 0.1f32..50.0) {
            let s = simplify(&pts, eps);
            prop_assert!(s.len() <= pts.len());
            if pts.len() >= 2 {
                prop_assert_eq!((s[0], s[s.len() - 1]), (pts[0], pts[pts.len() - 1]));
            }
            prop_assert!(s.iter().all(|p| pts.contains(p)));
            if s.len() >= 2 {
                for p in &pts {
                    let d = s.windows(2).map(|w| dist_to_segment(*p, w[0], w[1])).fold(f32::INFINITY, f32::min);
                    prop_assert!(d <= eps + 1e-2, "{p:?} is {d} from the simplified line");
                }
            }
        }

        #[test]
        fn snap_angle_keeps_length_and_lands_on_a_step(v in point(), k in 1u32..24) {
            let step = std::f32::consts::TAU / k as f32;
            let s = snap_angle(v, step);
            let len = v.x.hypot(v.y);
            prop_assert!((s.x.hypot(s.y) - len).abs() < 1e-2);
            if len > 1.0 {
                let steps = s.y.atan2(s.x) / step;
                prop_assert!((steps - steps.round()).abs() < 1e-3, "{steps}");
            }
        }

        /// The aabb of a rotated element holds all four rotated corners.
        #[test]
        fn aabb_holds_rotated_corners(x in -100f32..100.0, y in -100f32..100.0, w in 0f32..200.0, h in 0f32..200.0, rot in -4f32..4.0) {
            let e = el(ElementKind::Rectangle, x, y, w, h, rot);
            let r = element_aabb(&e);
            let c = center(&e.transform);
            for k in [pt(x, y), pt(x + w, y), pt(x + w, y + h), pt(x, y + h)] {
                prop_assert!(rect_contains_point(r, rotate_about(k, c, rot), 1e-2));
            }
        }

        /// Arrow endpoints land on the outline: inside it (with slack), and out of it past the gap.
        #[test]
        fn boundary_points_sit_on_the_outline(
            k in kind(), x in -100f32..100.0, y in -100f32..100.0, w in 10f32..300.0, h in 10f32..300.0,
            rot in -3.2f32..3.2, toward in point(),
        ) {
            let e = el(k, x, y, w, h, rot);
            prop_assume!(dist(toward, center(&e.transform)) > 1.0);
            let on = boundary_point(&e, toward, 0.0);
            prop_assert!(hit_element(&e, on, 0.05), "{k:?} {on:?}");
            let out = boundary_point(&e, toward, 1.0);
            prop_assert!(!hit_element(&e, out, 0.0), "{k:?} {out:?}");
        }
    }
}
