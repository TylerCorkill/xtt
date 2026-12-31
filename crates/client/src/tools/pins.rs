//! Pins (XTT-3): where on a shape's outline an attached arrow end is held, saved in Anchors
//! as fractions (0..1) across the shape's unrotated box. Pure geometry.

use super::bends;
use super::geom::*;
use super::outline::Solid;
use super::router::End;
use xtt_doc::geom::round_rect_radius;
use xtt_doc::shapes::{Rect as Area, ShapeDef, Side};
use xtt_doc::{Element, ElementKind, Point, Transform};

/// A drop this far (screen px) inside an outline still pins, but never more than a quarter
/// of the shape's shorter side.
const PIN_INSIDE_PX: f32 = 8.0;
/// World units within which a pin counts as on an edge or a corner.
const ON: f32 = 1e-2;

/// A built-in shape's attachment points, as anchors: the middle of the top, right, bottom and left.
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
    // A library shape too; one with an unknown id is a rectangle.
    matches!(kind, Rectangle | RoundedRectangle | Ellipse | Diamond | Sticky | Shape)
}

/// Where `def`'s catalogue point `i` is in a box the size of `t`, as an anchor. It depends on
/// the size only where the entry has parts that keep theirs.
fn pin_anchor(def: &ShapeDef, t: &Transform, i: usize) -> Point {
    let p = def.pins[i];
    let (w, h) = (t.w.abs(), t.h.abs());
    if !keeps_sizes(def) || w < ON || h < ON {
        return pt(p.x / def.width, p.y / def.height);
    }
    let at = def.attachments(Area { x: 0.0, y: 0.0, w, h })[i].point;
    pt(at.x / w, at.y / h)
}

/// Whether a resize can move the entry's outline and points off the fractions saved.
fn keeps_sizes(def: &ShapeDef) -> bool {
    !def.fixed_x.is_empty() || !def.fixed_y.is_empty()
}

/// The attachment points of a shape of this form, as anchors: the catalogue's for a library
/// shape, however many, else [`DOT_ANCHORS`].
pub fn dot_anchors(form: impl Into<Form>, t: &Transform) -> Vec<Point> {
    match form.into().def {
        Some(def) => (0..def.pins.len()).map(|i| pin_anchor(def, t, i)).collect(),
        None => DOT_ANCHORS.to_vec(),
    }
}

/// `t` with non-negative sizes.
fn normalized(t: Transform) -> Transform {
    Transform { x: t.x.min(t.x + t.w), y: t.y.min(t.y + t.h), w: t.w.abs(), h: t.h.abs(), ..t }
}

/// The pin an end dropped at `p` takes on the shape it attaches to: the nearest point of the
/// outline, or none when `p` is deeper inside than the pin zone.
pub fn anchor_at(form: impl Into<Form>, t: &Transform, p: Point, zoom: f32) -> Option<Point> {
    let form = form.into();
    let t = normalized(*t);
    if !pinnable(form.kind) || t.w < ON || t.h < ON {
        return None;
    }
    // Where arrows attach only at points, a drop anywhere takes the nearest one.
    if form.def.is_some_and(|d| d.pins_only) {
        let away = |a: &Point| dist(point(&t, *a), p);
        return dot_anchors(form, &t).into_iter().min_by(|a, b| away(a).total_cmp(&away(b)));
    }
    let on = bends::closest((form, t), p);
    // Lifelines and activation bars always pin: their middle is no place to aim at.
    let level = form.def.is_some_and(|d| d.level_pins);
    let probe = form.probe(t);
    let limit = (PIN_INSIDE_PX / zoom).min(t.w.min(t.h) / 4.0);
    if !level && hit_element(&probe, p, 1e-3) && dist(p, on) > limit + 1e-3 {
        return None;
    }
    let c = center(&t);
    let q = sub(rotate_about(on, c, -t.rotation), c);
    Some(pt((q.x / t.w + 0.5).clamp(0.0, 1.0), (q.y / t.h + 0.5).clamp(0.0, 1.0)))
}

/// Where the attachment points of a shape are on the board: none for a kind that takes no
/// pin, or a shape too small on screen.
pub fn dots(form: impl Into<Form>, t: &Transform, zoom: f32) -> Option<Vec<Point>> {
    let form = form.into();
    let big = t.w.abs().min(t.h.abs()) * zoom >= DOT_MIN_SIDE_PX - 1e-3;
    (pinnable(form.kind) && big).then(|| dot_anchors(form, t).into_iter().map(|a| point(t, a)).collect())
}

/// The attachment point an end at `p` snaps to: the nearest in reach, which is never more
/// than a quarter of the shape's shorter side.
pub fn dot_near(form: impl Into<Form>, t: &Transform, p: Point, zoom: f32, touch: bool) -> Option<usize> {
    let reach = if touch { DOT_TOUCH_REACH_PX } else { DOT_REACH_PX };
    let reach = (reach / zoom).min(t.w.abs().min(t.h.abs()) / 4.0) + 1e-3;
    let near: Vec<f32> = dots(form, t, zoom)?.into_iter().map(|d| dist(d, p)).collect();
    (0..near.len()).filter(|&i| near[i] <= reach).min_by(|&a, &b| near[a].total_cmp(&near[b]))
}

/// The outline as a polygon about the centre, unturned, clockwise on screen, each vertex
/// marked if it is a corner a long step stops at.
fn outline(form: Form, t: &Transform, near: Point) -> Vec<(Point, bool)> {
    use std::f32::consts::{FRAC_PI_2, TAU};
    let (a, b) = (t.w / 2.0, t.h / 2.0);
    if let Some(ring) = form.def.and_then(|def| library_ring(def, t, near)) {
        return ring;
    }
    let kind = form.kind;
    let sharp = |v: [(f32, f32); 4]| v.iter().map(|&(x, y)| (pt(x, y), true)).collect();
    match kind {
        ElementKind::Ellipse => (0..64)
            .map(|i| (i as f32 / 64.0 * TAU).sin_cos())
            .map(|(s, c)| (pt(a * c, b * s), false))
            .collect(),
        ElementKind::Diamond => sharp([(0.0, -b), (a, 0.0), (0.0, b), (-a, 0.0)]),
        ElementKind::RoundedRectangle => {
            let r = round_rect_radius(t.w, t.h).min(a).min(b);
            let centres = [(a - r, r - b), (a - r, b - r), (r - a, b - r), (r - a, r - b)];
            let mut out: Vec<(Point, bool)> = Vec::new();
            for (i, (x, y)) in centres.into_iter().enumerate() {
                for step in 0..=16 {
                    let (s, c) = ((i as f32 - 1.0 + step as f32 / 16.0) * FRAC_PI_2).sin_cos();
                    let p = pt(x + r * c, y + r * s);
                    if out.last().is_none_or(|l| dist(l.0, p) > ON) {
                        out.push((p, false));
                    }
                }
            }
            out
        }
        _ => sharp([(-a, -b), (a, -b), (a, b), (-a, b)]),
    }
}

/// [`outline`] of a library shape: the contour or held line nearest `near` (about the
/// centre), a line walked there and back. A turn sharper than 20° is a corner.
fn library_ring(def: &ShapeDef, t: &Transform, near: Point) -> Option<Vec<(Point, bool)>> {
    let solid = Solid::new(def, t)?;
    let c = center(t);
    let lines = solid.lines.iter().map(|p| {
        let back = p.points.iter().rev().skip(1).take(p.points.len().saturating_sub(2));
        p.points.iter().chain(back).copied().collect::<Vec<_>>()
    });
    let away = |ring: &Vec<Point>| {
        (0..ring.len())
            .map(|i| dist_to_segment(add(c, near), ring[i], ring[(i + 1) % ring.len()]))
            .fold(f32::INFINITY, f32::min)
    };
    let ring = solid.contours.iter().map(|p| p.points.clone()).chain(lines);
    let ring = ring.min_by(|x, y| away(x).total_cmp(&away(y)))?;
    let n = ring.len();
    let corner = |i: usize| {
        let (u, v) = (sub(ring[i], ring[(i + n - 1) % n]), sub(ring[(i + 1) % n], ring[i]));
        u.x * v.x + u.y * v.y <= 0.94 * u.x.hypot(u.y) * v.x.hypot(v.y)
    };
    Some((0..n).map(|i| (sub(ring[i], c), corner(i))).collect())
}

/// The pin `anchor` moved `step` world units along the outline, the way on the board `key`
/// points. It stops at a corner, and where the outline stops going that way. `None` when the
/// key can't move it at all.
pub fn slide(form: impl Into<Form>, t: &Transform, anchor: Point, key: Point, step: f32) -> Option<Point> {
    let form = form.into();
    let t = normalized(*t);
    if t.w < ON || t.h < ON {
        return None;
    }
    // Where arrows attach only at points, the pin steps to the next one that way.
    if form.def.is_some_and(|d| d.pins_only) {
        let from = point(&t, anchor);
        let way = |a: &Point| sub(point(&t, *a), from);
        return dot_anchors(form, &t)
            .into_iter()
            .filter(|a| way(a).x * key.x + way(a).y * key.y > ON)
            .min_by(|a, b| way(a).x.hypot(way(a).y).total_cmp(&way(b).x.hypot(way(b).y)));
    }
    let start = pt((anchor.x - 0.5) * t.w, (anchor.y - 0.5) * t.h);
    let ring = outline(form, &t, start);
    let n = ring.len();
    // The vertex the pin is on, else the side it is on.
    let near = |i: &usize| dist_to_segment(start, ring[*i].0, ring[(*i + 1) % n].0);
    let side = (0..n).min_by(|a, b| near(a).total_cmp(&near(b)))?;
    let on = [side, (side + 1) % n].into_iter().find(|&i| dist(ring[i].0, start) <= 0.05);
    let next = |i: usize, clockwise: bool| if clockwise { (i + 1) % n } else { (i + n - 1) % n };
    let towards = |clockwise: bool| on.map_or(if clockwise { (side + 1) % n } else { side }, |i| next(i, clockwise));
    // How much of the way to `to` is the way the key points.
    let fit = |from: Point, to: Point| {
        let d = rotate(sub(to, from), t.rotation);
        (d.x * key.x + d.y * key.y) / d.x.hypot(d.y).max(f32::MIN_POSITIVE)
    };
    let (cw, ccw) = (fit(start, ring[towards(true)].0), fit(start, ring[towards(false)].0));
    // The closer way wins, then clockwise.
    let clockwise = cw >= ccw - 1e-3;
    let (mut at, mut i, mut left) = (start, towards(clockwise), step);
    for _ in 0..=n {
        if fit(at, ring[i].0) <= 0.01 {
            break;
        }
        let len = dist(at, ring[i].0);
        if left < len {
            let f = left / len;
            at = pt(at.x + (ring[i].0.x - at.x) * f, at.y + (ring[i].0.y - at.y) * f);
            break;
        }
        left -= len;
        at = ring[i].0;
        if ring[i].1 || left <= 1e-3 {
            break;
        }
        i = next(i, clockwise);
    }
    if dist(at, start) <= 1e-3 {
        return None;
    }
    let c = center(&t);
    let world = rotate_about(pt(c.x + at.x, c.y + at.y), c, t.rotation);
    let q = sub(rotate_about(bends::closest((form, t), world), c, -t.rotation), c);
    Some(pt((q.x / t.w + 0.5).clamp(0.0, 1.0), (q.y / t.h + 0.5).clamp(0.0, 1.0)))
}

/// How a pin is announced: the side of the shape, unturned, and how far along it from the
/// left or the top.
pub fn side_name(form: impl Into<Form>, t: &Transform, anchor: Point) -> String {
    let out = direction(form, &Transform { rotation: 0.0, ..*t }, anchor);
    let (side, along) = match (out.x, out.y) {
        (x, _) if x > 0.0 => ("Right", anchor.y),
        (x, _) if x < 0.0 => ("Left", anchor.y),
        (_, y) if y > 0.0 => ("Bottom", anchor.x),
        _ => ("Top", anchor.x),
    };
    format!("{side} side, {}%", (along * 100.0).round())
}

/// `anchor` as it is routed: a rounded rectangle's corner radius follows its shorter side and
/// is capped, so after a resize a saved spot can be off the outline. It goes back onto it along
/// the line from the centre; the saved value stays as it is. A library shape with parts that
/// keep their size moves a spot that a resize left off its outline to the nearest point of it,
/// or to the nearest attachment point where arrows attach only at those.
pub fn settle(form: impl Into<Form>, t: &Transform, anchor: Point) -> Point {
    let form = form.into();
    let kind = form.kind;
    let t = normalized(*t);
    if let Some(def) = form.def.filter(|d| keeps_sizes(d))
        && t.w >= ON
        && t.h >= ON
    {
        return settle_fixed(def, &t, anchor);
    }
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

/// [`settle`] for a library shape with parts that keep their size.
fn settle_fixed(def: &ShapeDef, t: &Transform, anchor: Point) -> Point {
    let flat = Transform { x: 0.0, y: 0.0, rotation: 0.0, ..*t };
    let q = pt(anchor.x * t.w, anchor.y * t.h);
    let spot = if def.pins_only {
        let pins = (0..def.pins.len()).map(|i| pin_anchor(def, &flat, i)).map(|a| pt(a.x * t.w, a.y * t.h));
        pins.min_by(|a, b| dist(*a, q).total_cmp(&dist(*b, q)))
    } else {
        Solid::new(def, &flat).and_then(|s| s.closest(q))
    };
    match spot {
        Some(s) if dist(s, q) > ON => pt(s.x / t.w, s.y / t.h),
        _ => anchor,
    }
}

/// Where the pin `anchor` is on the board.
pub fn point(t: &Transform, anchor: Point) -> Point {
    let t = normalized(*t);
    let c = center(&t);
    rotate_about(pt(c.x + (anchor.x - 0.5) * t.w, c.y + (anchor.y - 0.5) * t.h), c, t.rotation)
}

/// The way out of a library shape at the pin, unturned: a catalogue point faces its side.
fn library_normal(def: &ShapeDef, t: &Transform, anchor: Point) -> Option<Point> {
    // A lifeline's line has two ways out; a tie goes right.
    if super::lifelines::on_stem(def, t, anchor) {
        return Some(pt(1.0, 0.0));
    }
    let at_pin = |i: &usize| {
        let a = pin_anchor(def, t, *i);
        (a.x - anchor.x).abs() <= 1e-3 && (a.y - anchor.y).abs() <= 1e-3
    };
    if let Some(i) = (0..def.pins.len()).find(at_pin) {
        return Some(match def.pins[i].side {
            Side::Top => pt(0.0, -1.0),
            Side::Right => pt(1.0, 0.0),
            Side::Bottom => pt(0.0, 1.0),
            Side::Left => pt(-1.0, 0.0),
        });
    }
    let p = pt(t.x + anchor.x * t.w, t.y + anchor.y * t.h);
    Some(Solid::new(def, t)?.normal(p, center(t)))
}

/// The way out of the outline at the pin, of unit length, rotation counted. A corner takes
/// the average of its two edges.
pub fn normal(form: impl Into<Form>, t: &Transform, anchor: Point) -> Point {
    let form = form.into();
    let t = normalized(*t);
    if let Some(n) = form.def.and_then(|def| library_normal(def, &t, anchor)) {
        return rotate(n, t.rotation);
    }
    let kind = form.kind;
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
pub fn direction(form: impl Into<Form>, t: &Transform, anchor: Point) -> Point {
    let n = normal(form, t, anchor);
    if n.x.abs() > n.y.abs() + 1e-4 { pt(n.x.signum(), 0.0) } else { pt(0.0, if n.y > 0.0 { 1.0 } else { -1.0 }) }
}

/// The router's end for an arrow attached to `shape`, pinned or not.
pub fn end_of(shape: &Element, anchor: Option<Point>) -> End {
    let pin = anchor.filter(|_| pinnable(shape.kind)).map(|a| settle(shape, &shape.transform, a));
    End::Shape { form: shape.into(), transform: shape.transform, pin }
}
