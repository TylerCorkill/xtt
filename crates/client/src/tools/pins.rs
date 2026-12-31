//! Pins (XTT-3): where on a shape's outline an attached arrow end is held, saved in Anchors
//! as fractions (0..1) across the shape's unrotated box. Pure geometry.

use super::bends;
use super::geom::*;
use super::router::End;
use xtt_doc::geom::round_rect_radius;
use xtt_doc::{Element, ElementId, ElementKind, Point, Transform};

/// A drop this far (screen px) inside an outline still pins, but never more than a quarter
/// of the shape's shorter side.
const PIN_INSIDE_PX: f32 = 8.0;
/// World units within which a pin counts as on an edge or a corner.
const ON: f32 = 1e-2;

/// The attachment points, as anchors: the middle of the top, right, bottom and left.
pub const DOT_ANCHORS: [Point; 4] =
    [Point { x: 0.5, y: 0.0 }, Point { x: 1.0, y: 0.5 }, Point { x: 0.5, y: 1.0 }, Point { x: 0.0, y: 0.5 }];
/// A shape shorter than this on its shorter side (screen px) has none.
const DOT_MIN_SIDE_PX: f32 = 32.0;
/// How near (screen px) an end snaps to a point, for a mouse or pen and for a finger.
const DOT_REACH_PX: f32 = 8.0;
const DOT_TOUCH_REACH_PX: f32 = 20.0;

/// The kinds that take a pin; the rest are attached to without one.
pub fn pinnable(kind: ElementKind) -> bool {
    use ElementKind::*;
    matches!(kind, Rectangle | RoundedRectangle | Ellipse | Diamond | Sticky)
}

/// `t` with non-negative sizes.
fn normalized(t: Transform) -> Transform {
    Transform { x: t.x.min(t.x + t.w), y: t.y.min(t.y + t.h), w: t.w.abs(), h: t.h.abs(), ..t }
}

/// The pin an end dropped at `p` takes on the shape it attaches to: the nearest point of the
/// outline, or none when `p` is deeper inside than the pin zone.
pub fn anchor_at(kind: ElementKind, t: &Transform, p: Point, zoom: f32) -> Option<Point> {
    let t = normalized(*t);
    if !pinnable(kind) || t.w < ON || t.h < ON {
        return None;
    }
    let mut probe = Element::new(ElementId(Default::default()), kind);
    probe.transform = t;
    let on = bends::closest((kind, t), p);
    let limit = (PIN_INSIDE_PX / zoom).min(t.w.min(t.h) / 4.0);
    if hit_element(&probe, p, 1e-3) && dist(p, on) > limit + 1e-3 {
        return None;
    }
    let c = center(&t);
    let q = sub(rotate_about(on, c, -t.rotation), c);
    Some(pt((q.x / t.w + 0.5).clamp(0.0, 1.0), (q.y / t.h + 0.5).clamp(0.0, 1.0)))
}

/// Where the attachment points of a shape are on the board: none for a kind that takes no
/// pin, or a shape too small on screen.
pub fn dots(kind: ElementKind, t: &Transform, zoom: f32) -> Option<[Point; 4]> {
    let big = t.w.abs().min(t.h.abs()) * zoom >= DOT_MIN_SIDE_PX - 1e-3;
    (pinnable(kind) && big).then(|| DOT_ANCHORS.map(|a| point(t, a)))
}

/// The attachment point an end at `p` snaps to: the nearest in reach, which is never more
/// than a quarter of the shape's shorter side.
pub fn dot_near(kind: ElementKind, t: &Transform, p: Point, zoom: f32, touch: bool) -> Option<usize> {
    let reach = if touch { DOT_TOUCH_REACH_PX } else { DOT_REACH_PX };
    let reach = (reach / zoom).min(t.w.abs().min(t.h.abs()) / 4.0) + 1e-3;
    let near = dots(kind, t, zoom)?.map(|d| dist(d, p));
    (0..4).filter(|&i| near[i] <= reach).min_by(|&a, &b| near[a].total_cmp(&near[b]))
}

/// `anchor` as it is routed: a rounded rectangle's corner radius follows its shorter side and
/// is capped, so after a resize a saved spot can be off the outline. It goes back onto it along
/// the line from the centre; the saved value stays as it is.
pub fn settle(kind: ElementKind, t: &Transform, anchor: Point) -> Point {
    let t = normalized(*t);
    if kind != ElementKind::RoundedRectangle || t.w < ON || t.h < ON {
        return anchor;
    }
    let (a, b) = (t.w / 2.0, t.h / 2.0);
    let q = pt((anchor.x - 0.5) * t.w, (anchor.y - 0.5) * t.h);
    let (x, y) = (q.x.abs(), q.y.abs());
    if x < ON && y < ON {
        return anchor;
    }
    let r = round_rect_radius(t.w, t.h).min(a).min(b);
    // How far along the line from the centre through `q` the outline is.
    let s = if x > ON && y * a / x <= b - r {
        a / x
    } else if y > ON && x * b / y <= a - r {
        b / y
    } else {
        let (i, j) = (a - r, b - r);
        let (len, dot) = (x * x + y * y, x * i + y * j);
        (dot + (dot * dot - len * (i * i + j * j - r * r)).max(0.0).sqrt()) / len
    };
    if ((s - 1.0) * x.hypot(y)).abs() < ON {
        return anchor;
    }
    pt(0.5 + q.x * s / t.w, 0.5 + q.y * s / t.h)
}

/// Where the pin `anchor` is on the board.
pub fn point(t: &Transform, anchor: Point) -> Point {
    let t = normalized(*t);
    let c = center(&t);
    rotate_about(pt(c.x + (anchor.x - 0.5) * t.w, c.y + (anchor.y - 0.5) * t.h), c, t.rotation)
}

/// The way out of the outline at the pin, of unit length, rotation counted. A corner takes
/// the average of its two edges.
pub fn normal(kind: ElementKind, t: &Transform, anchor: Point) -> Point {
    let t = normalized(*t);
    let (a, b) = ((t.w / 2.0).max(ON), (t.h / 2.0).max(ON));
    let q = pt((anchor.x - 0.5) * t.w, (anchor.y - 0.5) * t.h);
    let sign = |v: f32| if v.abs() <= ON { 0.0 } else { v.signum() };
    let edges = || {
        let on = |v: f32, half: f32| if v.abs() >= half - ON { sign(v) } else { 0.0 };
        let n = pt(on(q.x, a), on(q.y, b));
        if n.x != 0.0 || n.y != 0.0 {
            n
        } else if a - q.x.abs() < b - q.y.abs() {
            pt(sign(q.x), 0.0)
        } else {
            pt(0.0, sign(q.y))
        }
    };
    let n = match kind {
        ElementKind::Ellipse => pt(q.x / (a * a), q.y / (b * b)),
        ElementKind::Diamond if q.y.abs() <= ON => pt(sign(q.x), 0.0),
        ElementKind::Diamond if q.x.abs() <= ON => pt(0.0, sign(q.y)),
        ElementKind::Diamond => pt(sign(q.x) / a, sign(q.y) / b),
        ElementKind::RoundedRectangle => {
            let r = round_rect_radius(t.w, t.h).min(a).min(b);
            if q.x.abs() > a - r && q.y.abs() > b - r {
                sub(q, pt((a - r).copysign(q.x), (b - r).copysign(q.y)))
            } else {
                edges()
            }
        }
        _ => edges(),
    };
    let len = n.x.hypot(n.y);
    let n = if len > 0.0 { pt(n.x / len, n.y / len) } else { pt(0.0, -1.0) };
    rotate(n, t.rotation)
}

/// The horizontal or vertical direction nearest [`normal`]: which way an elbow path leaves
/// the pin. A tie goes to the top or bottom.
pub fn direction(kind: ElementKind, t: &Transform, anchor: Point) -> Point {
    let n = normal(kind, t, anchor);
    if n.x.abs() > n.y.abs() + 1e-4 { pt(n.x.signum(), 0.0) } else { pt(0.0, if n.y > 0.0 { 1.0 } else { -1.0 }) }
}

/// The router's end for an arrow attached to `shape`, pinned or not.
pub fn end_of(shape: &Element, anchor: Option<Point>) -> End {
    let pin = anchor.filter(|_| pinnable(shape.kind)).map(|a| settle(shape.kind, &shape.transform, a));
    End::Shape { kind: shape.kind, transform: shape.transform, pin }
}
