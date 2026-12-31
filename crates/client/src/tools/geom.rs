//! Pure geometry helpers used by the tools (no web-sys).

use xtt_doc::geom::{LABEL_PADDING, SECTION_LINE_HEIGHT};
use super::{outline, pins};
use xtt_doc::geom::round_rect_radius;
use xtt_doc::shapes::{self, ShapeDef, Side};
use xtt_doc::{Element, ElementId, ElementKind, Point, Transform};
use xtt_protocol::Rect;

/// What an outline depends on besides the box it is in: the kind, and for a library shape
/// with a known id its catalogue entry (`None` behaves as a rectangle).
#[derive(Clone, Copy, Debug)]
pub struct Form {
    pub kind: ElementKind,
    pub def: Option<&'static ShapeDef>,
}

impl Form {
    /// A filled element of this form in the box `t`, for asking about its outline.
    pub(crate) fn probe(self, t: Transform) -> Element {
        let mut e = Element::new(ElementId(Default::default()), self.kind);
        e.transform = t;
        if let Some(def) = self.def {
            e.shape = def.id.to_string();
            // Text that makes the same head.
            if let Some(head) = def.lifeline.then(|| def.fixed_y[0].1) {
                (e.font_size, e.stroke_width) = ((head - LABEL_PADDING) / SECTION_LINE_HEIGHT, 0.0);
            }
        }
        e
    }
}

impl From<ElementKind> for Form {
    fn from(kind: ElementKind) -> Self {
        Form { kind, def: None }
    }
}

impl From<&Element> for Form {
    fn from(e: &Element) -> Self {
        Form { kind: e.kind, def: shapes::of(e) }
    }
}

impl PartialEq for Form {
    fn eq(&self, other: &Self) -> bool {
        self.kind == other.kind && self.def.map(|d| d.id) == other.def.map(|d| d.id)
    }
}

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

pub fn rect_contains_rect(outer: Rect, inner: Rect) -> bool {
    inner.x >= outer.x
        && inner.y >= outer.y
        && inner.x + inner.w <= outer.x + outer.w
        && inner.y + inner.h <= outer.y + outer.h
}

pub fn rect_contains_point(r: Rect, p: Point, tol: f32) -> bool {
    p.x >= r.x - tol && p.x <= r.x + r.w + tol && p.y >= r.y - tol && p.y <= r.y + r.h + tol
}

pub fn rect_intersects(a: Rect, b: Rect) -> bool {
    a.x <= b.x + b.w && a.x + a.w >= b.x && a.y <= b.y + b.h && a.y + a.h >= b.y
}

/// Axis-aligned bounds of an element including its rotation.
pub fn element_aabb(e: &Element) -> Rect {
    transform_aabb(&e.transform)
}

/// [`element_aabb`] from a transform alone.
pub fn transform_aabb(t: &Transform) -> Rect {
    if t.rotation == 0.0 {
        return Rect { x: t.x, y: t.y, w: t.w, h: t.h };
    }
    let c = center(t);
    let corners = [pt(t.x, t.y), pt(t.x + t.w, t.y), pt(t.x + t.w, t.y + t.h), pt(t.x, t.y + t.h)];
    let mut r: Option<Rect> = None;
    for k in corners {
        let p = rotate_about(k, c, t.rotation);
        let pr = Rect { x: p.x, y: p.y, w: 0.0, h: 0.0 };
        r = Some(match r {
            None => pr,
            Some(r) => rect_union(r, pr),
        });
    }
    r.unwrap_or_default()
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

/// Interior hit test (shapes count as solid regardless of fill) — used for arrow binding.
/// Selection/eraser use the store's precise outline-aware `hit_element`.
pub fn hit_element(e: &Element, p: Point, tol: f32) -> bool {
    let t = &e.transform;
    let c = center(t);
    // Into the element's unrotated frame.
    let q = rotate_about(p, c, -t.rotation);
    // Arrows attach anywhere in the box of an entry that says so, such as a stick figure.
    if shapes::of(e).is_some_and(|d| d.attach_box) {
        return rect_contains_point(Rect { x: t.x, y: t.y, w: t.w, h: t.h }, q, tol);
    }
    // A shape with no outline is its box.
    let outlined = shapes::of(e).filter(|def| !def.outline.is_empty());
    if let Some(solid) = outlined.and_then(|def| outline::Solid::new(def, t)) {
        return solid.contains(q, tol);
    }
    match e.kind {
        ElementKind::Line | ElementKind::Arrow | ElementKind::Freehand => {
            let tol = tol + e.stroke_width / 2.0;
            let pts = abs_points(e);
            if pts.len() == 1 {
                return dist(q, pts[0]) <= tol;
            }
            pts.windows(2).any(|w| dist_to_segment(q, w[0], w[1]) <= tol)
        }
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

/// Where a shape's attachment points are on the board, turned with it, each with the side it
/// faces there: for built-in shapes and sticky notes the middle of each side, for a library
/// shape the catalogue's. None for other elements.
pub fn attachment_points(e: &Element) -> Vec<(Point, Side)> {
    if !pins::pinnable(e.kind) {
        return Vec::new();
    }
    pins::dot_anchors(e, &e.transform)
        .into_iter()
        .map(|a| {
            let way = pins::direction(e, &e.transform, a);
            let side = match (way.x, way.y) {
                (x, _) if x > 0.0 => Side::Right,
                (x, _) if x < 0.0 => Side::Left,
                (_, y) if y > 0.0 => Side::Bottom,
                _ => Side::Top,
            };
            (pins::point(&e.transform, a), side)
        })
        .collect()
}

/// The point of a shape's outline nearest `p`, on the board, rotation counted. For a library
/// shape that includes extra lines holding an attachment point off the outline; where arrows attach only at
/// its points, it is the nearest of those.
pub fn nearest_outline_point(e: &Element, p: Point) -> Point {
    if shapes::of(e).is_some_and(|d| d.pins_only) {
        let points = attachment_points(e).into_iter().map(|a| a.0);
        if let Some(nearest) = points.min_by(|a, b| dist(*a, p).total_cmp(&dist(*b, p))) {
            return nearest;
        }
    }
    super::bends::closest((Form::from(e), e.transform), p)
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
    outline_point(e, &e.transform, toward, gap)
}

/// [`boundary_point`] from a form and transform alone. A library outline can cross the line
/// from the centre more than once: it is the farthest crossing. Where arrows attach only at
/// points, it is the point nearest `toward`, pushed out the way it faces.
pub fn outline_point(form: impl Into<Form>, t: &Transform, toward: Point, gap: f32) -> Point {
    let form = form.into();
    let Form { kind, def } = form;
    if def.is_some_and(|d| d.pins_only) {
        let away = |a: &Point| dist(pins::point(t, *a), toward);
        if let Some(a) = pins::dot_anchors(form, t).into_iter().min_by(|a, b| away(a).total_cmp(&away(b))) {
            let out = pins::normal(form, t, a);
            return add(pins::point(t, a), pt(out.x * gap, out.y * gap));
        }
    }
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
    // Distance r along u from center to boundary. A library shape the ray misses stops it
    // at the box.
    let found = def.and_then(|def| outline::reach(def, t, u));
    let r = found.unwrap_or_else(|| match kind {
        ElementKind::Ellipse => 1.0 / ((u.x / a).powi(2) + (u.y / b).powi(2)).sqrt(),
        ElementKind::Diamond => 1.0 / (u.x.abs() / a + u.y.abs() / b),
        ElementKind::RoundedRectangle => ray_to_round_rect(u, a, b, round_rect_radius(t.w, t.h)),
        _ => {
            let rx = if u.x.abs() > 1e-6 { a / u.x.abs() } else { f32::INFINITY };
            let ry = if u.y.abs() > 1e-6 { b / u.y.abs() } else { f32::INFINITY };
            rx.min(ry)
        }
    });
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
}
