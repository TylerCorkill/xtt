//! The geometry of hand-placed elbow paths: pure, on world points.

use super::geom::{Form, add, center, dist, hit_element, pt, rect_contains_point, rotate, rotate_about, sub, transform_aabb};
use super::library::Solid;
use super::pins;
use super::router::MARGIN;
use super::segments::{SQUARE_EPS, orientation};
use xtt_doc::geom::round_rect_radius;
use xtt_doc::{ElementKind, Point, Transform};
use xtt_protocol::Rect;

/// A dragged segment this close (screen px) to the line of the next parallel one snaps to it.
const SNAP_PX: f32 = 6.0;

pub(crate) fn near(a: Point, b: Point) -> bool {
    (a.x - b.x).abs() <= SQUARE_EPS && (a.y - b.y).abs() <= SQUARE_EPS
}

/// Drop repeated points and corners in a straight line, keeping the first and last point.
pub(crate) fn tidy(points: &[Point]) -> Vec<Point> {
    let in_line = |a: Point, b: Point, c: Point| {
        let same = |u: f32, v: f32| (u - v).abs() <= SQUARE_EPS;
        (same(a.x, b.x) && same(b.x, c.x)) || (same(a.y, b.y) && same(b.y, c.y))
    };
    let Some((&first, rest)) = points.split_first() else { return Vec::new() };
    let mut out = vec![first];
    for &p in rest {
        while let [.., a, b] = out[..]
            && (near(b, p) || in_line(a, b, p))
        {
            out.pop();
        }
        if !near(out[out.len() - 1], p) {
            out.push(p);
        }
    }
    if out.len() == 1 {
        out.push(*rest.last().unwrap_or(&first));
    }
    out
}

/// The corners between the two ends: what Waypoints holds.
pub(crate) fn corners(path: &[Point]) -> Vec<Point> {
    path.get(1..path.len().saturating_sub(1)).unwrap_or_default().to_vec()
}

/// `path` with segment `index` moved sideways to the line `to` (its y if the segment is
/// horizontal, else its x). The first and last segments get a short piece next to their end,
/// which stays put. `attached` says which ends are on a shape: their end pieces can't be
/// pushed back into it.
pub(crate) fn drag_segment(path: &[Point], index: usize, to: f32, attached: [bool; 2], zoom: f32) -> Vec<Point> {
    tidy(&shift_segment(path, index, to, attached, Some(zoom)).0)
}

/// [`drag_segment`] with nothing merged: the path, and where in it the moved segment now
/// starts. It snaps only when a `snap_zoom` says how far that reaches.
pub(crate) fn shift_segment(
    path: &[Point],
    index: usize,
    to: f32,
    attached: [bool; 2],
    snap_zoom: Option<f32>,
) -> (Vec<Point>, usize) {
    let (a, b) = (path[index], path[index + 1]);
    let Some(horizontal) = orientation(a, b) else { return (path.to_vec(), index) };
    let across = |p: Point| if horizontal { p.y } else { p.x };
    let moved = |p: Point, c: f32| if horizontal { pt(p.x, c) } else { pt(c, p.y) };
    let len = (b.x - a.x).hypot(b.y - a.y);
    let piece = MARGIN.min(len / 3.0);
    let unit = pt((b.x - a.x) / len, (b.y - a.y) / len);
    let (first, last) = (index == 0, index + 2 == path.len());
    let from = if first { pt(a.x + unit.x * piece, a.y + unit.y * piece) } else { a };
    let until = if last { pt(b.x - unit.x * piece, b.y - unit.y * piece) } else { b };

    let mut q = path[..index].to_vec();
    if first {
        q.extend([a, from]);
    }
    let j = q.len();
    q.extend([from, until]);
    if last {
        q.extend([until, b]);
    }
    q.extend_from_slice(&path[index + 2..]);

    let mut c = to;
    // The parallel segments two along on each side.
    let lines = [j.checked_sub(2).map(|i| across(q[i])), q.get(j + 3).map(|_| across(q[j + 2]))];
    let snap = lines.into_iter().flatten().min_by(|x, y| (x - to).abs().total_cmp(&(y - to).abs()));
    if let Some(line) = snap.filter(|line| snap_zoom.is_some_and(|zoom| (line - to).abs() * zoom <= SNAP_PX + 1e-3)) {
        c = line;
    }
    // An end piece runs out of its shape: keep it at least as long as the router's, or as
    // long as it already was.
    let pieces = [(attached[0] && j == 1).then(|| (q[0], q[j])), (attached[1] && j + 3 == q.len()).then(|| (q[j + 2], q[j + 1]))];
    for (end, corner) in pieces.into_iter().flatten() {
        let out = across(corner) - across(end);
        if out.abs() > SQUARE_EPS {
            let min = out.abs().min(MARGIN);
            if (c - across(end)) * out.signum() < min {
                c = across(end) + out.signum() * min;
            }
        }
    }
    q[j] = moved(q[j], c);
    q[j + 1] = moved(q[j + 1], c);
    (q, j)
}

// ───────────────────────── turning ─────────────────────────

/// A square `path` turned by `angle` about `about`, staying square: to the nearest quarter
/// turn (towards the smaller one at exactly half way) a horizontal segment stays horizontal
/// or becomes vertical, and each segment runs through where its middle lands. The ends slide
/// onto their segments' lines.
pub(crate) fn turn(path: &[Point], about: Point, angle: f32) -> Vec<Point> {
    let quarters = (angle.abs() / std::f32::consts::FRAC_PI_2 - 0.5 - 1e-4).ceil().max(0.0) as i64;
    let odd = quarters % 2 == 1;
    let spun = |p: Point| rotate_about(p, about, angle);
    // Each segment's line: whether it is horizontal, and its y or x.
    let lines: Vec<(bool, f32)> = path
        .windows(2)
        .map(|w| {
            let level = orientation(w[0], w[1]).unwrap_or((w[0].y - w[1].y).abs() <= SQUARE_EPS) != odd;
            let middle = spun(pt((w[0].x + w[1].x) / 2.0, (w[0].y + w[1].y) / 2.0));
            (level, if level { middle.y } else { middle.x })
        })
        .collect();
    let onto = |p: Point, (level, at): (bool, f32)| if level { pt(p.x, at) } else { pt(at, p.y) };
    let Some((&first, &last)) = lines.first().zip(lines.last()) else { return path.iter().map(|p| spun(*p)).collect() };
    let mut out = vec![onto(spun(path[0]), first)];
    for (i, w) in lines.windows(2).enumerate() {
        out.push(onto(onto(spun(path[i + 1]), w[0]), w[1]));
    }
    out.push(onto(spun(path[path.len() - 1]), last));
    out
}

// ───────────────────────── following shapes ─────────────────────────

/// A shape an end is attached to.
pub(crate) type Shape = (Form, Transform);

/// A side of a shape's upright box.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Side {
    Left,
    Right,
    Top,
    Bottom,
}

impl Side {
    const ALL: [Side; 4] = [Side::Left, Side::Right, Side::Top, Side::Bottom];

    /// The way out of the shape.
    fn normal(self) -> Point {
        match self {
            Side::Left => pt(-1.0, 0.0),
            Side::Right => pt(1.0, 0.0),
            Side::Top => pt(0.0, -1.0),
            Side::Bottom => pt(0.0, 1.0),
        }
    }
    /// Whether a segment leaving this side is horizontal.
    fn level(self) -> bool {
        matches!(self, Side::Left | Side::Right)
    }
    /// The coordinate of `p` that runs along this side.
    fn along(self, p: Point) -> f32 {
        if self.level() { p.y } else { p.x }
    }
    /// The point on this side of `b` at `c` along it.
    fn on_box(self, b: Rect, c: f32) -> Point {
        match self {
            Side::Left => pt(b.x, c),
            Side::Right => pt(b.x + b.w, c),
            Side::Top => pt(c, b.y),
            Side::Bottom => pt(c, b.y + b.h),
        }
    }
    /// Where `b` starts and how long it is along this side.
    fn span(self, b: Rect) -> (f32, f32) {
        if self.level() { (b.y, b.h) } else { (b.x, b.w) }
    }
}

/// The upright box of a shape, with non-negative sizes.
fn upright((_, t): Shape) -> Rect {
    transform_aabb(&Transform { x: t.x.min(t.x + t.w), y: t.y.min(t.y + t.h), w: t.w.abs(), h: t.h.abs(), ..t })
}

/// Where the line out of `side`, `c` along it, meets the outline. `None` if it misses.
fn project(shape: Shape, side: Side, c: f32) -> Option<Point> {
    let b = upright(shape);
    let (from, len) = side.span(b);
    if c < from - SQUARE_EPS || c > from + len + SQUARE_EPS {
        return None;
    }
    let c = c.clamp(from, from + len);
    if let Some(def) = shape.0.def {
        // The first of the outline the line meets, running in from the side.
        let (t, mid, start, n) = (shape.1, center(&shape.1), side.on_box(b, c), side.normal());
        let from = rotate_about(start, mid, -t.rotation);
        let u = rotate(pt(-n.x, -n.y), -t.rotation);
        let s = Solid::new(def, &t)?.crossings(from, u).filter(|s| *s >= -1e-2).min_by(f32::total_cmp)?;
        let at = pt(start.x - n.x * s, start.y - n.y * s);
        return Some(if side.level() { pt(at.x, c) } else { pt(c, at.y) });
    }
    let probe = shape.0.probe(shape.1);
    let inside = |p: Point| hit_element(&probe, p, 1e-3);
    let mut out = side.on_box(b, c);
    if inside(out) {
        return Some(out);
    }
    let mut within = if side.level() { pt(b.x + b.w / 2.0, c) } else { pt(c, b.y + b.h / 2.0) };
    if !inside(within) {
        return None;
    }
    for _ in 0..32 {
        let mid = pt((within.x + out.x) / 2.0, (within.y + out.y) / 2.0);
        if inside(mid) {
            within = mid;
        } else {
            out = mid;
        }
    }
    Some(within)
}

/// The point of the outline closest to `p`.
pub(crate) fn closest<F: Into<Form>>((form, t): (F, Transform), p: Point) -> Point {
    let Form { kind, def } = form.into();
    let c = center(&t);
    let turned = rotate_about(p, c, -t.rotation);
    if let Some(on) = def.and_then(|def| Solid::new(def, &t)?.closest(turned)) {
        return rotate_about(on, c, t.rotation);
    }
    let q = sub(turned, c);
    let (a, b) = (t.w.abs() / 2.0, t.h.abs() / 2.0);
    let rect = |a: f32, b: f32| {
        if q.x.abs() >= a || q.y.abs() >= b {
            pt(q.x.clamp(-a, a), q.y.clamp(-b, b))
        } else if a - q.x.abs() < b - q.y.abs() {
            pt(a.copysign(q.x), q.y)
        } else {
            pt(q.x, b.copysign(q.y))
        }
    };
    let local = match kind {
        ElementKind::Ellipse => {
            // The nearest of a ring of points, then narrowed down.
            let at = |u: f32| pt(a * u.cos(), b * u.sin());
            let step = std::f32::consts::TAU / 64.0;
            let best = (0..64)
                .map(|i| i as f32 * step)
                .min_by(|u, v| dist(at(*u), q).total_cmp(&dist(at(*v), q)))
                .unwrap_or_default();
            let (mut lo, mut hi) = (best - step, best + step);
            for _ in 0..40 {
                let third = (hi - lo) / 3.0;
                if dist(at(lo + third), q) < dist(at(hi - third), q) {
                    hi -= third;
                } else {
                    lo += third;
                }
            }
            at(lo)
        }
        ElementKind::Diamond => {
            let corners = [pt(a, 0.0), pt(0.0, b), pt(-a, 0.0), pt(0.0, -b)];
            (0..4)
                .map(|i| {
                    let (from, to) = (corners[i], corners[(i + 1) % 4]);
                    let d = sub(to, from);
                    let len2 = (d.x * d.x + d.y * d.y).max(f32::EPSILON);
                    let u = (((q.x - from.x) * d.x + (q.y - from.y) * d.y) / len2).clamp(0.0, 1.0);
                    pt(from.x + d.x * u, from.y + d.y * u)
                })
                .min_by(|u, v| dist(*u, q).total_cmp(&dist(*v, q)))
                .unwrap_or_default()
        }
        ElementKind::RoundedRectangle => {
            let r = round_rect_radius(t.w, t.h).min(a).min(b);
            let (ia, ib) = (a - r, b - r);
            if q.x.abs() > ia && q.y.abs() > ib {
                let corner = pt(ia.copysign(q.x), ib.copysign(q.y));
                let d = sub(q, corner);
                let len = d.x.hypot(d.y);
                add(corner, pt(d.x / len * r, d.y / len * r))
            } else {
                rect(a, b)
            }
        }
        _ => rect(a, b),
    };
    rotate_about(add(local, c), c, t.rotation)
}

/// Whether `tip` is where the line out of `side` meets the outline.
fn sits(shape: Shape, side: Side, tip: Point) -> bool {
    project(shape, side, side.along(tip)).is_some_and(|p| dist(p, tip) <= 0.5)
}

/// The side an end at `tip` leaves from; `next` is the path's next point, which settles a
/// corner.
fn side_of(shape: Shape, tip: Point, next: Point) -> Side {
    let b = upright(shape);
    let to_edge = |s: Side| {
        let p = s.on_box(b, s.along(tip));
        dist(p, tip)
    };
    let heads = |s: Side| {
        let (d, n) = (sub(next, tip), s.normal());
        d.x * n.x + d.y * n.y > SQUARE_EPS && (d.x * n.y - d.y * n.x).abs() <= SQUARE_EPS
    };
    let on: Vec<Side> = Side::ALL.into_iter().filter(|s| sits(shape, *s, tip)).collect();
    let among = if on.is_empty() { &Side::ALL[..] } else { &on[..] };
    let nearest = |sides: &[Side]| sides.iter().copied().min_by(|x, y| to_edge(*x).total_cmp(&to_edge(*y)));
    among.iter().copied().find(|s| heads(*s)).or_else(|| nearest(among)).unwrap_or(Side::Right)
}

/// Where the end at `tip` on `side` goes when its shape changes from `was` to `now`.
fn move_end(was: Shape, now: Shape, tip: Point, side: Side) -> Point {
    let (a, b) = (was.1, now.1);
    let same = |x: f32, y: f32| (x - y).abs() <= 1e-3;
    let on_old = sits(was, side, tip);
    if same(a.w, b.w) && same(a.h, b.h) {
        if same(a.rotation, b.rotation) {
            // Moved: the end moves with the shape.
            let p = add(tip, pt(b.x - a.x, b.y - a.y));
            return if on_old { p } else { closest(now, p) };
        }
        // Turned: the end slides along its line.
        return on_old.then(|| project(now, side, side.along(tip))).flatten().unwrap_or_else(|| closest(now, tip));
    }
    // Resized: the same side, the same fraction along it.
    let ((from, len), (to, new_len)) = (side.span(upright(was)), side.span(upright(now)));
    let fraction = if len > SQUARE_EPS { (side.along(tip) - from) / len } else { 0.5 };
    let c = to + fraction * new_len;
    on_old.then(|| project(now, side, c)).flatten().unwrap_or_else(|| closest(now, side.on_box(upright(now), c)))
}

/// The side an end pinned at `anchor` leaves from.
fn pin_side((form, t): Shape, anchor: Point) -> Side {
    let out = pins::direction(form, &t, anchor);
    Side::ALL.into_iter().find(|s| s.normal() == out).unwrap_or(Side::Top)
}

/// Take an end to the pin at `tip` on `side`. The bend next to it slides only if the end
/// piece already runs that way and the bend stays out beyond the side; otherwise the path
/// turns a corner, or goes round, to get there.
fn onto_pin(tip: Point, side: Side, level: bool, bend: &mut Point) {
    let out = sub(*bend, tip);
    let n = side.normal();
    if level == side.level() && out.x * n.x + out.y * n.y > SQUARE_EPS {
        if side.level() {
            bend.y = tip.y;
        } else {
            bend.x = tip.x;
        }
    }
}

/// One end of a hand-placed path.
#[derive(Clone, Copy)]
struct Tip {
    at: Point,
    /// The side and box of the shape it is on.
    on: Option<(Side, Rect)>,
    /// A free end: whether its segment is horizontal.
    level: bool,
}

/// The points from `tip` to the first bend that can be drawn, and how many bends (counted
/// from this end) the path must leave out. Where the nearest bend is behind the side the end
/// is on, a short piece runs out of the shape and round it.
fn leave(tip: Tip, bends: impl Iterator<Item = Point> + Clone, other: Point) -> (Vec<Point>, usize) {
    let mut lead = vec![tip.at];
    let Some((side, b)) = tip.on else { return (lead, 0) };
    let n = side.normal();
    let Some(first) = bends.clone().next() else { return (lead, 0) };
    if (first.x - tip.at.x) * n.x + (first.y - tip.at.y) * n.y > SQUARE_EPS {
        return (lead, 0);
    }
    let inside = |p: &Point| rect_contains_point(b, *p, SQUARE_EPS);
    let skip = bends.clone().take_while(inside).count();
    let next = bends.clone().nth(skip).unwrap_or(other);
    let stub = pt(tip.at.x + n.x * MARGIN, tip.at.y + n.y * MARGIN);
    let past = |p: f32, from: f32, len: f32| if p <= from + len / 2.0 { from - MARGIN } else { from + len + MARGIN };
    let turn = if side.level() { pt(stub.x, past(next.y, b.y, b.h)) } else { pt(past(next.x, b.x, b.w), stub.y) };
    lead.extend([stub, turn]);
    (lead, skip)
}

/// The path drawn for saved `bends` between two ends: through the bends, with whatever
/// corners it takes to stay square and leave each shape at a right angle. Corners in a
/// straight line are merged.
fn draw(start: Tip, end: Tip, bends: &[Point]) -> Vec<Point> {
    let (head, skipped) = leave(start, bends.iter().copied(), end.at);
    let (tail, dropped) = leave(end, bends.iter().rev().copied(), start.at);
    let middle = bends.get(skipped..bends.len().saturating_sub(dropped)).unwrap_or_default();
    let chain: Vec<Point> = head.iter().chain(middle).chain(tail.iter().rev()).copied().collect();
    let level = |t: Tip| t.on.map_or(t.level, |(side, _)| side.level());

    let mut out = vec![chain[0]];
    for (i, &b) in chain.iter().enumerate().skip(1) {
        let a = out[out.len() - 1];
        if (a.x - b.x).abs() > SQUARE_EPS && (a.y - b.y).abs() > SQUARE_EPS {
            // Which way the new segment into `b` runs.
            // The end, or the turn of the piece leading out of its shape.
            let along_x = if i + 1 == chain.len() || (tail.len() == 3 && i + 3 == chain.len()) {
                !level(end)
            } else if out.len() < 2 {
                level(start)
            } else {
                orientation(out[out.len() - 2], a) != Some(true)
            };
            out.push(if along_x { pt(b.x, a.y) } else { pt(a.x, b.y) });
        }
        out.push(b);
    }
    tidy(&out)
}

/// A hand-placed path with end `i` (0 the first, 1 the last) taken to `to`, onto the shape
/// `onto` if there is one, `other` being the shape at the far end: the drawn path and the
/// saved bends. Only the bend next to the moved end slides.
pub(crate) fn reend(
    path: &[Point],
    bends: &[Point],
    i: usize,
    to: Point,
    onto: Option<Shape>,
    other: Option<Shape>,
    pins: [Option<Point>; 2],
) -> (Vec<Point>, Vec<Point>) {
    let n = path.len();
    let mut bends = bends.to_vec();
    let ends = [(0, 1, 0), (n - 1, n - 2, bends.len() - 1)];
    let level_at = |(at, next, bend): (usize, usize, usize), bends: &[Point]| {
        orientation(path[at], path[next]).unwrap_or_else(|| (bends[bend].y - path[at].y).abs() <= SQUARE_EPS)
    };
    let (at, next, _) = ends[1 - i];
    let far = Tip {
        at: path[at],
        on: other.map(|s| (pins[1 - i].map_or_else(|| side_of(s, path[at], path[next]), |a| pin_side(s, a)), upright(s))),
        level: level_at(ends[1 - i], &bends),
    };
    let level = level_at(ends[i], &bends);
    let bend = ends[i].2;
    let moved = match onto {
        None => {
            if level {
                bends[bend].y = to.y;
            } else {
                bends[bend].x = to.x;
            }
            Tip { at: to, on: None, level }
        }
        Some(shape) if pins[i].is_some() => {
            let anchor = pins[i].unwrap_or_default();
            let (tip, side) = (pins::point(&shape.1, anchor), pin_side(shape, anchor));
            onto_pin(tip, side, level, &mut bends[bend]);
            Tip { at: tip, on: Some((side, upright(shape))), level: side.level() }
        }
        Some(shape) => {
            let b = upright(shape);
            let next = bends[bend];
            // How far the bend is out beyond a side.
            let out = |s: Side| {
                let (d, n) = (sub(next, s.on_box(b, s.along(next))), s.normal());
                d.x * n.x + d.y * n.y
            };
            let furthest = |sides: &[Side]| sides.iter().copied().max_by(|x, y| out(*x).total_cmp(&out(*y)));
            let same = Side::ALL.into_iter().filter(|s| s.level() == level).collect::<Vec<_>>();
            // Keep the way the end piece runs, if a side that way faces the bend.
            let side = furthest(&same)
                .filter(|s| out(*s) > SQUARE_EPS)
                .or_else(|| furthest(&Side::ALL))
                .unwrap_or(Side::Right);
            let (from, len) = side.span(b);
            let middle = from + len / 2.0;
            let tip = project(shape, side, middle).unwrap_or_else(|| side.on_box(b, middle));
            // A bend inside or behind the shape stays: `draw` leads the path round to it.
            if out(side) > SQUARE_EPS {
                if side.level() {
                    bends[bend].y = tip.y;
                } else {
                    bends[bend].x = tip.x;
                }
            }
            Tip { at: tip, on: Some((side, b)), level: side.level() }
        }
    };
    let (start, end) = if i == 0 { (moved, far) } else { (far, moved) };
    (draw(start, end, &bends), bends)
}

/// A hand-placed path after the shapes at its ends change from `was` to `now` (`None` for an
/// end with no shape): the drawn path and the saved bends. Only an end whose shape changed
/// moves, and the bend next to it slides to stay square with it. `None` when neither shape
/// changed.
pub(crate) fn follow(
    path: &[Point],
    bends: &[Point],
    was: [Option<Shape>; 2],
    now: [Option<Shape>; 2],
    pins: [Option<Point>; 2],
) -> Option<(Vec<Point>, Vec<Point>)> {
    let n = path.len();
    if n < 2 || bends.is_empty() {
        return None;
    }
    let pairs = [was[0].zip(now[0]), was[1].zip(now[1])];
    let changed = pairs.map(|p| p.is_some_and(|(a, b)| a.1 != b.1));
    if changed == [false; 2] {
        return None;
    }
    // Both shapes moved alike: the whole path goes with them.
    if let [Some((a, b)), Some((c, d))] = pairs {
        let by = pt(b.1.x - a.1.x, b.1.y - a.1.y);
        let moved = |a: Transform, b: Transform| {
            a.w == b.w && a.h == b.h && a.rotation == b.rotation && near(pt(b.x - a.x, b.y - a.y), by)
        };
        if moved(a.1, b.1) && moved(c.1, d.1) {
            let shift = |ps: &[Point]| ps.iter().map(|p| add(*p, by)).collect();
            return Some((shift(path), shift(bends)));
        }
    }
    let mut bends = bends.to_vec();
    let ends = [(0, 1, 0), (n - 1, n - 2, bends.len() - 1)];
    let tips = std::array::from_fn::<Tip, 2, _>(|i| {
        let (at, next, bend) = ends[i];
        let (mut tip, next) = (path[at], path[next]);
        let level = orientation(tip, next).unwrap_or_else(|| (bends[bend].y - tip.y).abs() <= SQUARE_EPS);
        let on = now[i].map(|shape| {
            let old = was[i].unwrap_or(shape);
            let side = pins[i].map_or_else(|| side_of(old, tip, next), |a| pin_side(shape, a));
            if let Some(anchor) = pins[i].filter(|_| changed[i]) {
                tip = pins::point(&shape.1, anchor);
                onto_pin(tip, side, level, &mut bends[bend]);
            } else if changed[i] {
                let to = move_end(old, shape, tip, side);
                if !near(to, tip) {
                    tip = to;
                    if side.level() {
                        bends[bend].y = to.y;
                    } else {
                        bends[bend].x = to.x;
                    }
                }
            }
            (side, upright(shape))
        });
        Tip { at: tip, on, level }
    });
    Some((draw(tips[0], tips[1], &bends), bends))
}
