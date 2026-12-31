//! Elbow arrow routing: pure geometry, no store and no element format.
//!
//! An end offers *ports*: the middle of each side of a shape, a library shape's catalogue
//! points (turned with it, leaving along the nearest axis), or the point itself for a free
//! end, once per direction. The path is the cheapest one (length plus [`BEND_COST`] per bend)
//! from a start port to an end port over the grid made of the walls' edges, the ports and
//! the lines halfway between the two ends. Equal costs are settled by the start port, then
//! the end port (bottom, top, right, left), then by staying on the halfway line.
//!
//! [`route`] looks at the two ends only and always answers; [`route_around`] also goes
//! round a list of boxes, and can find that there is no way.

use super::lifelines::stem_loop;
use super::geom::{Form, center, outline_point, pt, transform_aabb};
use super::pins;
use std::cmp::Reverse;
use std::collections::BinaryHeap;
use xtt_doc::{Point, Transform};
use xtt_protocol::Rect;

/// Straight run out of a shape before the path can turn (world units).
pub const MARGIN: f32 = 16.0;
/// What one bend costs, in units of path length.
pub const BEND_COST: f32 = 60.0;
/// How far outside its box a shape's arrow to itself loops.
pub const LOOP_OUT: f32 = 32.0;

/// One end of an elbow arrow.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum End {
    Free(Point),
    Shape { form: Form, transform: Transform, pin: Option<Point> },
}

// Directions, in tie-break order. `d ^ 1` is the opposite direction and `d < 2` is vertical.
const DOWN: usize = 0;
const UP: usize = 1;
const RIGHT: usize = 2;
const LEFT: usize = 3;

/// An upright box by its edges. A free end is a box of no size.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Edges {
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
}

impl Edges {
    fn point(p: Point) -> Edges {
        Edges { x0: p.x, y0: p.y, x1: p.x, y1: p.y }
    }

    /// A rectangle's edges, whichever way round its sizes are.
    fn from_rect(r: Rect) -> Edges {
        let (x, y) = (r.x + r.w, r.y + r.h);
        Edges { x0: r.x.min(x), y0: r.y.min(y), x1: r.x.max(x), y1: r.y.max(y) }
    }

    /// Whether the horizontal or vertical segment `a`–`b` passes through the inside.
    fn crossed_by(self, a: Point, b: Point) -> bool {
        a.x.min(b.x) < self.x1 && a.x.max(b.x) > self.x0 && a.y.min(b.y) < self.y1 && a.y.max(b.y) > self.y0
    }

    fn grown(self, m: f32) -> Edges {
        Edges { x0: self.x0 - m, y0: self.y0 - m, x1: self.x1 + m, y1: self.y1 + m }
    }
}

/// Where a path may leave or enter an end: `tip` on the outline, `stub` the first point it
/// may turn at, `dir` the outward direction from one to the other.
#[derive(Clone, Copy)]
struct Port {
    tip: Point,
    stub: Point,
    dir: usize,
}

/// `t` with non-negative sizes.
fn normalized(t: Transform) -> Transform {
    Transform { x: t.x.min(t.x + t.w), y: t.y.min(t.y + t.h), w: t.w.abs(), h: t.h.abs(), ..t }
}

/// The upright box of an end, rotation counted.
fn upright(end: &End) -> Edges {
    match end {
        End::Free(p) => Edges::point(*p),
        End::Shape { transform, .. } => Edges::from_rect(transform_aabb(&normalized(*transform))),
    }
}

fn usable(e: Edges) -> bool {
    [e.x0, e.y0, e.x1, e.y1].iter().all(|v| v.is_finite() && v.abs() < 1e9)
}

/// Every port of `end`, pinned or not: see the module's notes. `wall` is the box the path
/// must stay out of, whose edges are where the stubs sit.
fn ports(end: &End, wall: Edges) -> Vec<Port> {
    let (form, t) = match *end {
        End::Free(p) => return (0..4).map(|dir| Port { tip: p, stub: p, dir }).collect(),
        End::Shape { form, transform, .. } => (form, normalized(transform)),
    };
    if form.def.is_some_and(|d| !d.pins.is_empty()) {
        return pins::dot_anchors(form, &t).into_iter().flat_map(|a| ports_at(form, &t, a, wall)).collect();
    }
    let c = center(&t);
    let b = upright(end);
    (0..4)
        .map(|dir| {
            let mid = match dir {
                DOWN => pt(c.x, b.y1),
                UP => pt(c.x, b.y0),
                RIGHT => pt(b.x1, c.y),
                _ => pt(b.x0, c.y),
            };
            // A turned shape's outline lies inside its upright box: run on inward to it,
            // taking only the coordinate along the run so the segment stays exact.
            let tip = if t.rotation == 0.0 {
                mid
            } else {
                let q = outline_point(form, &t, mid, 0.0);
                if dir < 2 { pt(mid.x, q.y) } else { pt(q.x, mid.y) }
            };
            let stub = match dir {
                DOWN => pt(mid.x, wall.y1),
                UP => pt(mid.x, wall.y0),
                RIGHT => pt(wall.x1, mid.y),
                _ => pt(wall.x0, mid.y),
            };
            Port { tip, stub, dir }
        })
        .collect()
}

/// The ports at the anchor `a`: one, the way it faces. A library shape's point in the middle
/// of its box, such as Collate's, can be left from either side.
fn ports_at(form: Form, t: &Transform, a: Point, wall: Edges) -> Vec<Port> {
    let tip = pins::point(t, a);
    let out = pins::direction(form, t, a);
    let port = |out| port_from(tip, out, wall);
    let middle = form.def.is_some() && (a.x - 0.5).abs() <= 1e-3 && (a.y - 0.5).abs() <= 1e-3;
    if middle { vec![port(out), port(pt(-out.x, -out.y))] } else { vec![port(out)] }
}

/// The port from `tip` straight out to `wall`.
fn port_from(tip: Point, out: Point, wall: Edges) -> Port {
    let (stub, dir) = if out.x > 0.0 {
        (pt(wall.x1, tip.y), RIGHT)
    } else if out.x < 0.0 {
        (pt(wall.x0, tip.y), LEFT)
    } else if out.y > 0.0 {
        (pt(tip.x, wall.y1), DOWN)
    } else {
        (pt(tip.x, wall.y0), UP)
    };
    Port { tip, stub, dir }
}

fn pinned(end: &End) -> bool {
    matches!(end, End::Shape { pin: Some(_), .. })
}

/// The ports a path may use: all of [`ports`], or a pinned end's one.
fn open(end: &End, wall: Edges) -> Vec<Port> {
    let End::Shape { form, transform, pin: Some(anchor) } = *end else { return ports(end, wall) };
    ports_at(form, &transform, anchor, wall)
}

/// [`overlapped`] with a pin: the walls are ignored, but a pinned end is still left the way
/// its pin faces.
fn pinned_overlap(start: &End, end: &End) -> Vec<Point> {
    let out = |e: &End| open(e, upright(e).grown(if matches!(e, End::Shape { .. }) { MARGIN } else { 0.0 }));
    search(&out(start), &out(end), &[], (None, None)).unwrap_or_else(|| overlapped(start, end))
}

/// A loop on one shape with a pinned end: round the outside of its box.
fn pinned_loop(start: &End, end: &End) -> Vec<Point> {
    let wall = upright(start).grown(LOOP_OUT);
    let (mut from, mut to) = (open(start, wall), open(end, wall));
    // An unpinned end doesn't take the pin's own spot.
    let apart = |a: Point, b: Point| (a.x - b.x).abs() > 1.0 || (a.y - b.y).abs() > 1.0;
    if !pinned(start) {
        from.retain(|p| to.iter().all(|q| apart(p.tip, q.tip)));
    }
    if !pinned(end) {
        to.retain(|p| from.iter().all(|q| apart(p.tip, q.tip)));
    }
    search(&from, &to, &[wall], (None, None)).unwrap_or_else(|| overlapped(start, end))
}

/// How far apart two boxes are on each axis; zero or less where they touch or overlap.
fn gaps(a: Edges, b: Edges) -> (f32, f32) {
    ((b.x0 - a.x1).max(a.x0 - b.x1), (b.y0 - a.y1).max(a.y0 - b.y1))
}

/// The lines halfway across the gap between the two ends, on each axis that has one.
fn halfway(a: Edges, b: Edges) -> (Option<f32>, Option<f32>) {
    let mid = |a0: f32, a1: f32, b0: f32, b1: f32| {
        if b0 > a1 {
            Some((a1 + b0) / 2.0)
        } else if a0 > b1 {
            Some((b1 + a0) / 2.0)
        } else {
            None
        }
    };
    (mid(a.x0, a.x1, b.x0, b.x1), mid(a.y0, a.y1, b.y0, b.y1))
}

#[cfg(test)]
thread_local! {
    /// How many times this thread has worked out an arrow's path (router, plain elbow or
    /// straight re-aim).
    pub(crate) static ROUTINGS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

thread_local! {
    /// Search work done on this thread since the last [`take_work`]: grid states expanded,
    /// plus an eighth of the grid's nodes for setting it up. Unlike time, the same on every
    /// computer (see `budget`).
    static WORK: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

pub(crate) fn take_work() -> u64 {
    WORK.replace(0)
}

pub(crate) fn count_routing() {
    #[cfg(test)]
    ROUTINGS.set(ROUTINGS.get() + 1);
}

/// The corner points of an elbow arrow from `start` to `end`, in world coordinates, with
/// horizontal and vertical segments only and at least two points. `same_shape` says both
/// ends are attached to one shape, which makes a loop around its top-right corner.
pub fn route(start: End, end: End, same_shape: bool) -> Vec<Point> {
    count_routing();
    let (a, b) = (upright(&start), upright(&end));
    if !usable(a) || !usable(b) {
        return vec![pt(a.x0, a.y0), pt(b.x0, b.y0)];
    }
    if same_shape && let Some(path) = stem_loop(&start, &end) {
        return path;
    }
    if same_shape && matches!(start, End::Shape { .. }) {
        return if pinned(&start) || pinned(&end) { pinned_loop(&start, &end) } else { self_loop(&start) };
    }
    if container(&start, &end).is_some() {
        return around(start, end, &[]).unwrap_or_else(|| {
            if pinned(&start) || pinned(&end) { pinned_overlap(&start, &end) } else { overlapped(&start, &end) }
        });
    }
    let shapes = [&start, &end].map(|e| matches!(e, End::Shape { .. }));
    let (gx, gy) = gaps(a, b);
    let gap = gx.max(gy);
    if (shapes[0] || shapes[1]) && gap <= 0.0 {
        return if pinned(&start) || pinned(&end) { pinned_overlap(&start, &end) } else { overlapped(&start, &end) };
    }
    // Two shapes share a narrow gap; a free end needs no run of its own.
    let run = MARGIN.min(if shapes[0] && shapes[1] { gap / 2.0 } else { gap.max(0.0) });
    let (mut wa, mut wb) = (a.grown(run), b.grown(run));
    let mid = halfway(a, b);
    if shapes[0] && shapes[1] && gap < 2.0 * MARGIN {
        // Make the facing sides meet on exactly the same line.
        match (gx >= gy, mid) {
            (true, (Some(x), _)) if a.x0 < b.x0 => (wa.x1, wb.x0) = (x, x),
            (true, (Some(x), _)) => (wa.x0, wb.x1) = (x, x),
            (false, (_, Some(y))) if a.y0 < b.y0 => (wa.y1, wb.y0) = (y, y),
            (false, (_, Some(y))) => (wa.y0, wb.y1) = (y, y),
            _ => {}
        }
    }
    let walls: Vec<Edges> =
        [(shapes[0], wa), (shapes[1], wb)].into_iter().filter_map(|(s, w)| s.then_some(w)).collect();
    search(&open(&start, wa), &open(&end, wb), &walls, mid).unwrap_or_else(|| {
        if pinned(&start) || pinned(&end) { pinned_overlap(&start, &end) } else { overlapped(&start, &end) }
    })
}

/// Like [`route`], but clear of `obstacles` as well as the two end shapes: upright boxes (as
/// `geom::element_aabb` gives them) that must not include the end shapes themselves. Every
/// box keeps [`MARGIN`] around it, shrunk where a neighbour or a free end is closer, and
/// boxes that touch or overlap leave no way between them. `None` when there is no route or
/// an end is not finite. Obstacles that are not finite are skipped. Both ends on one shape
/// (a self-loop) is [`route`]'s job. A frame holding the other end is not a box: it is left
/// and entered from inside.
pub fn route_around(start: End, end: End, obstacles: &[Rect]) -> Option<Vec<Point>> {
    count_routing();
    around(start, end, obstacles)
}

/// Which end is a frame with the other end inside it (the larger one, of two frames).
fn container(start: &End, end: &End) -> Option<usize> {
    let within = |a: Edges, b: Edges| {
        const SLACK: f32 = 0.01;
        a.x0 >= b.x0 - SLACK && a.y0 >= b.y0 - SLACK && a.x1 <= b.x1 + SLACK && a.y1 <= b.y1 + SLACK
    };
    let holds = |frame: &End, other: &End| {
        matches!(frame, End::Shape { form, .. } if form.def.is_some_and(|d| d.frame))
            && within(upright(other), upright(frame))
            && !within(upright(frame), upright(other))
    };
    if holds(start, end) {
        Some(0)
    } else if holds(end, start) {
        Some(1)
    } else {
        None
    }
}

/// The ports of a frame that holds the other end: its usual tips, left inwards. Where a box
/// is close ahead, the run and that box's wall both stop halfway to it.
fn inward_ports(frame: &End, boxes: &[Edges], walls: &mut [Edges]) -> Vec<Port> {
    let mut ports = open(frame, upright(frame));
    for port in &mut ports {
        let dir = port.dir ^ 1;
        let tip = port.tip;
        // How far ahead of the tip `b` begins, if it is in the way.
        let ahead = |b: &Edges| {
            let (across, lo, hi) = if dir < 2 { (tip.x, b.x0, b.x1) } else { (tip.y, b.y0, b.y1) };
            let d = match dir {
                DOWN => b.y0 - tip.y,
                UP => tip.y - b.y1,
                RIGHT => b.x0 - tip.x,
                _ => tip.x - b.x1,
            };
            (across > lo && across < hi && (0.0..2.0 * MARGIN).contains(&d)).then_some(d)
        };
        let run = boxes.iter().filter_map(ahead).fold(MARGIN, |run, d| run.min(d / 2.0));
        let stub = match dir {
            DOWN => pt(tip.x, tip.y + run),
            UP => pt(tip.x, tip.y - run),
            RIGHT => pt(tip.x + run, tip.y),
            _ => pt(tip.x - run, tip.y),
        };
        for (b, w) in boxes.iter().zip(walls.iter_mut()) {
            if ahead(b).is_some() {
                match dir {
                    DOWN => w.y0 = w.y0.max(stub.y),
                    UP => w.y1 = w.y1.min(stub.y),
                    RIGHT => w.x0 = w.x0.max(stub.x),
                    _ => w.x1 = w.x1.min(stub.x),
                }
            }
        }
        *port = Port { tip, stub, dir };
    }
    ports
}

fn around(start: End, end: End, obstacles: &[Rect]) -> Option<Vec<Point>> {
    let (a, b) = (upright(&start), upright(&end));
    if !usable(a) || !usable(b) {
        return None;
    }
    // The boxes to stay out of; an end shape's own is known by its index, not its numbers.
    let mut boxes = Vec::with_capacity(obstacles.len() + 2);
    let holder = container(&start, &end);
    let own = [(&start, a, 0), (&end, b, 1)].map(|(end, edges, i)| {
        (matches!(end, End::Shape { .. }) && holder != Some(i)).then(|| {
            boxes.push(edges);
            boxes.len() - 1
        })
    });
    boxes.extend(obstacles.iter().map(|r| Edges::from_rect(*r)).filter(|e| usable(*e)));
    let free = [&start, &end].map(|e| match e {
        End::Free(p) => Some(*p),
        End::Shape { .. } => None,
    });
    let mut walls = clearances(&boxes, free.into_iter().flatten());
    let inward = holder.map(|i| inward_ports([&start, &end][i], &boxes, &mut walls));
    let open_ports = |end: &End, own: Option<usize>, i: usize| -> Vec<Port> {
        let wall = own.map_or_else(|| upright(end), |i| walls[i]);
        let clear = |p: &Port| walls.iter().enumerate().all(|(i, w)| Some(i) == own || !w.crossed_by(p.tip, p.stub));
        let ports = match &inward {
            Some(inward) if holder == Some(i) => inward.clone(),
            _ => open(end, wall),
        };
        ports.into_iter().filter(clear).collect()
    };
    search(&open_ports(&start, own[0], 0), &open_ports(&end, own[1], 1), &walls, halfway(a, b))
}

/// Each box grown by its margin on every side. Two boxes closer than two margins meet halfway,
/// and a box closer than one margin to a free end stops at that end.
fn clearances(boxes: &[Edges], free: impl Iterator<Item = Point>) -> Vec<Edges> {
    let mut walls: Vec<Edges> = boxes.iter().map(|b| b.grown(MARGIN)).collect();
    for i in 0..boxes.len() {
        for j in i + 1..boxes.len() {
            let (a, b) = (boxes[i], boxes[j]);
            let (gx, gy) = gaps(a, b);
            if gx.max(gy) <= 0.0 || gx.max(gy) >= 2.0 * MARGIN {
                continue;
            }
            // Only the facing sides, along the wider gap; each keeps its smallest value.
            let (lo, hi) = if (gx >= gy && a.x0 < b.x0) || (gx < gy && a.y0 < b.y0) { (i, j) } else { (j, i) };
            if gx >= gy {
                let x = (boxes[lo].x1 + boxes[hi].x0) / 2.0;
                walls[lo].x1 = walls[lo].x1.min(x);
                walls[hi].x0 = walls[hi].x0.max(x);
            } else {
                let y = (boxes[lo].y1 + boxes[hi].y0) / 2.0;
                walls[lo].y1 = walls[lo].y1.min(y);
                walls[hi].y0 = walls[hi].y0.max(y);
            }
        }
    }
    for p in free {
        for (b, w) in boxes.iter().zip(&mut walls) {
            let (gx, gy) = gaps(*b, Edges::point(p));
            if gx.max(gy) <= 0.0 || gx.max(gy) >= MARGIN {
                continue;
            }
            match (gx >= gy, p.x > b.x1, p.y > b.y1) {
                (true, true, _) => w.x1 = w.x1.min(p.x),
                (true, false, _) => w.x0 = w.x0.max(p.x),
                (false, _, true) => w.y1 = w.y1.min(p.y),
                (false, _, false) => w.y0 = w.y0.max(p.y),
            }
        }
    }
    walls
}

/// Out of the top, round the top-right corner and into the right side. Of several points
/// facing a way, the one nearest that corner; with none facing up or right, whichever two of
/// them make the cheapest way round.
fn self_loop(shape: &End) -> Vec<Point> {
    let wall = upright(shape).grown(LOOP_OUT);
    let p = ports(shape, wall);
    let corner = pt(wall.x1, wall.y0);
    let facing = |dir: usize| {
        let away = |q: &&Port| length(q.tip, corner);
        p.iter().filter(|q| q.dir == dir).min_by_key(away)
    };
    if let (Some(up), Some(right)) = (facing(UP), facing(RIGHT)) {
        return tidy(vec![up.tip, up.stub, pt(right.stub.x, up.stub.y), right.stub, right.tip]);
    }
    let apart = p.iter().enumerate().flat_map(|(i, a)| p.iter().skip(i + 1).map(move |b| (*a, *b)));
    apart
        .filter(|(a, b)| a.tip != b.tip)
        .find_map(|(a, b)| search(&[a], &[b], &[wall], (None, None)))
        .unwrap_or_else(|| overlapped(shape, shape))
}

/// The simplest elbow between two ports, for shapes that touch, overlap or contain
/// each other: the boxes are ignored.
fn overlapped(start: &End, end: &End) -> Vec<Point> {
    let (from, to) = (ports(start, upright(start)), ports(end, upright(end)));
    let mut best: Option<(i64, Vec<Point>)> = None;
    for s in &from {
        for e in &to {
            if s.tip == e.tip {
                continue;
            }
            let corner = if s.dir < 2 { pt(s.tip.x, e.tip.y) } else { pt(e.tip.x, s.tip.y) };
            let path = tidy(vec![s.tip, corner, e.tip]);
            let cost =
                path.windows(2).map(|w| length(w[0], w[1])).sum::<i64>() + (path.len() as i64 - 2) * fixed(BEND_COST);
            if best.as_ref().is_none_or(|b| cost < b.0) {
                best = Some((cost, path));
            }
        }
    }
    best.map_or_else(|| vec![from[0].tip, to[0].tip], |b| b.1)
}

/// Drop repeated and collinear points, keeping at least two.
fn tidy(points: Vec<Point>) -> Vec<Point> {
    let mut out: Vec<Point> = Vec::with_capacity(points.len());
    for p in points {
        if out.last() == Some(&p) {
            continue;
        }
        while let [.., a, b] = out[..] {
            if (a.x == b.x && b.x == p.x) || (a.y == b.y && b.y == p.y) {
                out.pop();
            } else {
                break;
            }
        }
        out.push(p);
    }
    if out.len() == 1 {
        out.push(out[0]);
    }
    out
}

/// Costs are whole 64ths of a unit, so that equal paths compare equal.
fn fixed(v: f32) -> i64 {
    (v as f64 * 64.0).round() as i64
}

fn length(a: Point, b: Point) -> i64 {
    (fixed(a.x) - fixed(b.x)).abs() + (fixed(a.y) - fixed(b.y)).abs()
}

/// Grid lines: sorted, with only exactly equal values merged.
fn lines(values: impl Iterator<Item = f32>) -> Vec<f32> {
    let mut v: Vec<f32> = values.collect();
    v.sort_by(f32::total_cmp);
    v.dedup();
    v
}

fn index(lines: &[f32], v: f32) -> usize {
    lines.partition_point(|&l| l < v)
}

/// A* over (grid node, direction of travel). The path never enters a wall's inside, though it
/// may run along its edge.
fn search(starts: &[Port], ends: &[Port], walls: &[Edges], mid: (Option<f32>, Option<f32>)) -> Option<Vec<Point>> {
    if starts.is_empty() || ends.is_empty() {
        return None;
    }
    let stubs = || starts.iter().chain(ends).map(|p| p.stub);
    let xs = lines(walls.iter().flat_map(|w| [w.x0, w.x1]).chain(stubs().map(|p| p.x)).chain(mid.0));
    let ys = lines(walls.iter().flat_map(|w| [w.y0, w.y1]).chain(stubs().map(|p| p.y)).chain(mid.1));
    let (nx, ny) = (xs.len(), ys.len());
    // `east[n]`/`south[n]`: the step right/down from node `n` crosses a wall.
    let mut east = vec![false; nx * ny];
    let mut south = vec![false; nx * ny];
    for w in walls {
        let (x0, x1) = (index(&xs, w.x0), index(&xs, w.x1));
        let (y0, y1) = (index(&ys, w.y0), index(&ys, w.y1));
        for j in y0 + 1..y1 {
            east[j * nx + x0..j * nx + x1].fill(true);
        }
        for j in y0..y1 {
            for i in x0 + 1..x1 {
                south[j * nx + i] = true;
            }
        }
    }
    let node = |p: Point| index(&ys, p.y) * nx + index(&xs, p.x);
    let at = |n: usize| pt(xs[n % nx], ys[n / nx]);
    // Least cost still to pay, ignoring bends and walls.
    let ahead = |p: Point| ends.iter().map(|e| length(p, e.stub) + length(e.stub, e.tip)).min().unwrap_or(0);

    // A port's rank: its direction, then its place in the list.
    const PER_DIR: usize = 1 << 16;
    let rank_of = |i: usize, p: &Port| p.dir * PER_DIR + i;
    // Per state: (cost so far, start port, length off the halfway lines), and the state before.
    const NONE: usize = usize::MAX;
    let mut label = vec![(i64::MAX, 0usize, 0i64); nx * ny * 4];
    let mut prev = vec![NONE; nx * ny * 4];
    let mut open = BinaryHeap::new();
    for (i, s) in starts.iter().enumerate() {
        let state = node(s.stub) * 4 + s.dir;
        let l = (length(s.tip, s.stub), rank_of(i, s), 0);
        if l < label[state] {
            label[state] = l;
            open.push(Reverse((l.0 + ahead(s.stub), l.1, l.2, state)));
        }
    }
    // (cost, start port, end port, off halfway, state)
    let mut best: Option<(i64, usize, usize, i64, usize)> = None;
    let mut work = (nx * ny / 8) as u64;
    while let Some(Reverse((estimate, rank, off, state))) = open.pop() {
        if best.is_some_and(|b| estimate > b.0) {
            break;
        }
        work += 1;
        let (n, dir) = (state / 4, state % 4);
        let p = at(n);
        let (cost, r, o) = label[state];
        if (cost + ahead(p), r, o) != (estimate, rank, off) {
            continue; // superseded
        }
        for (j, e) in ends.iter().enumerate() {
            // Arriving while still heading out of the shape would double back on itself.
            if node(e.stub) != n || (dir == e.dir && e.tip != e.stub) {
                continue;
            }
            let bend = if dir == e.dir ^ 1 { 0 } else { fixed(BEND_COST) };
            let found = (cost + bend + length(e.stub, e.tip), rank, rank_of(j, e), off, state);
            if best.is_none_or(|b| found < b) {
                best = Some(found);
            }
        }
        let (i, j) = (n % nx, n / nx);
        for next in [DOWN, UP, RIGHT, LEFT] {
            if next == dir ^ 1 {
                continue;
            }
            let to = match next {
                DOWN if j + 1 < ny && !south[n] => n + nx,
                UP if j > 0 && !south[n - nx] => n - nx,
                RIGHT if i + 1 < nx && !east[n] => n + 1,
                LEFT if i > 0 && !east[n - 1] => n - 1,
                _ => continue,
            };
            let q = at(to);
            let step = length(p, q);
            let on_halfway = if next < 2 { mid.0 == Some(p.x) } else { mid.1 == Some(p.y) };
            let bend = if next == dir { 0 } else { fixed(BEND_COST) };
            let l = (cost + step + bend, rank, off + if on_halfway { 0 } else { step });
            let s = to * 4 + next;
            if l < label[s] {
                label[s] = l;
                prev[s] = state;
                open.push(Reverse((l.0 + ahead(q), l.1, l.2, s)));
            }
        }
    }
    WORK.set(WORK.get() + work);
    let (_, _, end, _, mut state) = best?;
    let end = ends.get(end % PER_DIR)?;
    let mut path = vec![end.tip];
    loop {
        path.push(at(state / 4));
        if prev[state] == NONE {
            break;
        }
        state = prev[state];
    }
    let start = starts.get(label[state].1 % PER_DIR)?;
    path.push(start.tip);
    path.reverse();
    Some(tidy(path))
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use xtt_doc::ElementKind;

    fn turned(kind: ElementKind, x: f32, y: f32, w: f32, h: f32, rotation: f32) -> End {
        End::Shape { form: kind.into(), transform: Transform { x, y, w, h, rotation }, pin: None }
    }

    fn rect(x: f32, y: f32, w: f32, h: f32) -> End {
        turned(ElementKind::Rectangle, x, y, w, h, 0.0)
    }

    fn free(x: f32, y: f32) -> End {
        End::Free(pt(x, y))
    }

    fn pts(v: &[(f32, f32)]) -> Vec<Point> {
        v.iter().map(|&(x, y)| pt(x, y)).collect()
    }

    #[track_caller]
    fn check(a: End, b: End, want: &[(f32, f32)]) {
        assert_eq!(route(a, b, false), pts(want));
    }

    #[test]
    fn the_plan_example() {
        check(
            rect(60.0, 50.0, 200.0, 100.0),
            rect(600.0, 320.0, 200.0, 100.0),
            &[(160.0, 150.0), (160.0, 370.0), (600.0, 370.0)],
        );
    }

    #[test]
    fn self_loop_round_the_top_right_corner() {
        let s = rect(10.0, 20.0, 200.0, 100.0);
        let want = pts(&[(110.0, 20.0), (110.0, -12.0), (242.0, -12.0), (242.0, 70.0), (210.0, 70.0)]);
        assert_eq!(route(s, s, true), want);
    }

    #[test]
    fn facing_sides_in_each_direction() {
        let a = rect(0.0, 0.0, 100.0, 100.0);
        check(a, rect(300.0, 0.0, 100.0, 100.0), &[(100.0, 50.0), (300.0, 50.0)]);
        check(a, rect(-300.0, 0.0, 100.0, 100.0), &[(0.0, 50.0), (-200.0, 50.0)]);
        check(a, rect(0.0, 300.0, 100.0, 100.0), &[(50.0, 100.0), (50.0, 300.0)]);
        check(a, rect(0.0, -300.0, 100.0, 100.0), &[(50.0, 0.0), (50.0, -200.0)]);
    }

    #[test]
    fn diagonal_shapes_take_one_bend_leaving_top_or_bottom() {
        let a = rect(0.0, 0.0, 100.0, 100.0);
        check(a, rect(300.0, 300.0, 100.0, 100.0), &[(50.0, 100.0), (50.0, 350.0), (300.0, 350.0)]);
        check(a, rect(-300.0, 300.0, 100.0, 100.0), &[(50.0, 100.0), (50.0, 350.0), (-200.0, 350.0)]);
        check(a, rect(300.0, -300.0, 100.0, 100.0), &[(50.0, 0.0), (50.0, -250.0), (300.0, -250.0)]);
        check(a, rect(-300.0, -300.0, 100.0, 100.0), &[(50.0, 0.0), (50.0, -250.0), (-200.0, -250.0)]);
    }

    #[test]
    fn middle_segment_is_halfway_between_different_sizes() {
        let a = rect(0.0, 0.0, 100.0, 100.0);
        check(a, rect(300.0, 30.0, 60.0, 80.0), &[(100.0, 50.0), (200.0, 50.0), (200.0, 70.0), (300.0, 70.0)]);
        check(a, rect(30.0, 300.0, 80.0, 60.0), &[(50.0, 100.0), (50.0, 200.0), (70.0, 200.0), (70.0, 300.0)]);
    }

    #[test]
    fn narrow_gap_shares_the_run() {
        let a = rect(0.0, 0.0, 100.0, 100.0);
        check(a, rect(110.0, 30.0, 100.0, 100.0), &[(100.0, 50.0), (105.0, 50.0), (105.0, 80.0), (110.0, 80.0)]);
    }

    #[test]
    fn free_ends() {
        check(free(0.0, 0.0), free(100.0, 80.0), &[(0.0, 0.0), (0.0, 80.0), (100.0, 80.0)]);
        check(free(100.0, 80.0), free(0.0, 0.0), &[(100.0, 80.0), (100.0, 0.0), (0.0, 0.0)]);
        check(free(0.0, 0.0), free(90.0, 0.0), &[(0.0, 0.0), (90.0, 0.0)]);
        check(free(7.0, 7.0), free(7.0, 7.0), &[(7.0, 7.0), (7.0, 7.0)]);
        let a = rect(0.0, 0.0, 100.0, 100.0);
        // No run at the free end, and a close one is still a straight line.
        check(a, free(300.0, 50.0), &[(100.0, 50.0), (300.0, 50.0)]);
        check(a, free(105.0, 50.0), &[(100.0, 50.0), (105.0, 50.0)]);
        check(a, free(300.0, 300.0), &[(50.0, 100.0), (50.0, 300.0), (300.0, 300.0)]);
        check(free(300.0, 300.0), a, &[(300.0, 300.0), (300.0, 50.0), (100.0, 50.0)]);
        check(a, free(105.0, 300.0), &[(50.0, 100.0), (50.0, 300.0), (105.0, 300.0)]);
    }

    #[test]
    fn touching_overlapping_and_contained() {
        let a = rect(0.0, 0.0, 100.0, 100.0);
        let others = [
            rect(100.0, 0.0, 100.0, 100.0),
            rect(100.0, 100.0, 100.0, 100.0),
            rect(50.0, 40.0, 100.0, 100.0),
            rect(20.0, 20.0, 40.0, 40.0),
            rect(-50.0, -50.0, 300.0, 300.0),
            a,
        ];
        for b in others {
            for (a, b) in [(a, b), (b, a)] {
                let p = route(a, b, false);
                assert!(p.len() >= 2 && p.windows(2).all(|w| w[0].x == w[1].x || w[0].y == w[1].y), "{p:?}");
                assert_ne!(p[0], p[p.len() - 1], "{b:?}");
            }
        }
        check(a, rect(50.0, 40.0, 100.0, 100.0), &[(50.0, 100.0), (50.0, 90.0)]);
        check(a, free(50.0, 40.0), &[(50.0, 0.0), (50.0, 40.0)]);
        let z = rect(5.0, 5.0, 0.0, 0.0);
        check(z, z, &[(5.0, 5.0), (5.0, 5.0)]);
    }

    #[test]
    fn ties_prefer_bottom_then_right() {
        // Concentric shapes: each side pair is as far apart as the opposite one.
        check(rect(0.0, 0.0, 100.0, 100.0), rect(10.0, 10.0, 80.0, 80.0), &[(50.0, 100.0), (50.0, 90.0)]);
        check(rect(0.0, 0.0, 100.0, 100.0), rect(10.0, 20.0, 80.0, 60.0), &[(100.0, 50.0), (90.0, 50.0)]);
    }

    fn off_outline(kind: ElementKind, t: Transform, tip: Point) -> f32 {
        let q = outline_point(kind, &t, tip, 0.0);
        (q.x - tip.x).hypot(q.y - tip.y)
    }

    #[test]
    fn tips_are_on_the_outline() {
        use ElementKind::*;
        for kind in [Rectangle, Ellipse, Diamond, RoundedRectangle, Sticky] {
            for rotation in [0.0, 0.4, 1.3, -2.5] {
                let a = turned(kind, 0.0, 0.0, 140.0, 80.0, rotation);
                for b in [free(500.0, 30.0), free(-400.0, 20.0), free(60.0, 500.0), free(80.0, -500.0)] {
                    let p = route(a, b, false);
                    let End::Shape { transform, .. } = a else { unreachable!() };
                    assert!(off_outline(kind, transform, p[0]) < 1e-2, "{kind:?} {rotation} {p:?}");
                    let p = route(b, a, false);
                    assert!(off_outline(kind, transform, p[p.len() - 1]) < 1e-2, "{kind:?} {rotation} {p:?}");
                }
                for tip in [route(a, a, true)[0], *route(a, a, true).last().unwrap()] {
                    let End::Shape { transform, .. } = a else { unreachable!() };
                    assert!(off_outline(kind, transform, tip) < 1e-2);
                }
            }
        }
    }

    fn any_end() -> impl Strategy<Value = End> {
        let kind = prop_oneof![
            Just(ElementKind::Rectangle),
            Just(ElementKind::Ellipse),
            Just(ElementKind::Diamond),
            Just(ElementKind::RoundedRectangle),
        ];
        let rotation = prop_oneof![3 => Just(0.0f32), 1 => -3.0f32..3.0];
        (kind, -400.0f32..400.0, -400.0f32..400.0, 1.0f32..250.0, 1.0f32..250.0, rotation)
            .prop_map(|(k, x, y, w, h, r)| turned(k, x, y, w, h, r))
    }

    /// Whether the segment `a`–`b` passes inside `e`, allowing for rounding at the edges.
    fn enters(a: Point, b: Point, e: Edges) -> bool {
        let e = e.grown(-1e-2);
        a.x.min(b.x) < e.x1 && a.x.max(b.x) > e.x0 && a.y.min(b.y) < e.y1 && a.y.max(b.y) > e.y0
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(2000))]
        #[test]
        fn random_pairs(a in any_end(), b in any_end()) {
            let p = route(a, b, false);
            prop_assert!(p.len() >= 2);
            prop_assert!(p.windows(2).all(|w| w[0].x == w[1].x || w[0].y == w[1].y), "{p:?}");
            prop_assert_eq!(&p, &route(a, b, false));
            let (gx, gy) = gaps(upright(&a), upright(&b));
            if gx.max(gy) > 0.0 {
                for (i, w) in p.windows(2).enumerate() {
                    for (end, own) in [(a, i == 0), (b, i == p.len() - 2)] {
                        let End::Shape { transform, .. } = end else { unreachable!() };
                        // A turned shape's inward segment is inside its upright box.
                        if own && transform.rotation != 0.0 {
                            continue;
                        }
                        prop_assert!(!enters(w[0], w[1], upright(&end)), "segment {i} of {p:?}");
                    }
                }
            }
        }
    }

    fn boxed(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect { x, y, w, h }
    }

    #[test]
    fn goes_round_a_box_between_and_ties_go_below() {
        let (a, b) = (rect(0.0, 0.0, 100.0, 100.0), rect(400.0, 0.0, 100.0, 100.0));
        // Over the top costs the same.
        let got = route_around(a, b, &[boxed(200.0, 0.0, 100.0, 100.0)]);
        assert_eq!(got, Some(pts(&[(50.0, 100.0), (50.0, 116.0), (450.0, 116.0), (450.0, 100.0)])));
        assert_eq!(route_around(a, b, &[]), Some(route(a, b, false)));
    }

    #[test]
    fn s_shape_bends_halfway() {
        let (a, b) = (rect(0.0, 0.0, 100.0, 100.0), rect(300.0, 30.0, 100.0, 100.0));
        let got = route_around(a, b, &[boxed(0.0, 500.0, 50.0, 50.0)]);
        assert_eq!(got, Some(pts(&[(100.0, 50.0), (200.0, 50.0), (200.0, 80.0), (300.0, 80.0)])));
    }

    #[test]
    fn passes_through_a_narrow_gap() {
        let walls = [boxed(100.0, -1000.0, 50.0, 995.0), boxed(100.0, 5.0, 50.0, 995.0)];
        let got = route_around(free(0.0, 0.0), free(300.0, 0.0), &walls);
        assert_eq!(got, Some(pts(&[(0.0, 0.0), (300.0, 0.0)])));
    }

    /// A ring of boxes round the origin's neighbourhood, neighbours sharing `overlap` units.
    fn ring(overlap: f32) -> [Rect; 4] {
        let o = overlap;
        [
            boxed(-100.0, -100.0, 200.0, 40.0),
            boxed(-100.0, 60.0, 200.0, 40.0),
            boxed(-100.0, -60.0 - o, 40.0, 120.0 + 2.0 * o),
            boxed(60.0, -60.0 - o, 40.0, 120.0 + 2.0 * o),
        ]
    }

    #[test]
    fn closed_in_end_has_no_route() {
        let (a, b) = (rect(500.0, 0.0, 100.0, 100.0), rect(-10.0, -10.0, 20.0, 20.0));
        for overlap in [10.0, 0.0] {
            assert_eq!(route_around(a, b, &ring(overlap)), None, "overlap {overlap}");
            assert_eq!(route_around(free(0.0, 0.0), a, &ring(overlap)), None);
        }
        // A gap between them lets it through, however small.
        assert!(route_around(a, b, &ring(-2.0)).is_some());
        // The two end shapes overlapping still leaves their outer sides.
        assert!(route_around(rect(0.0, 0.0, 100.0, 100.0), rect(80.0, 80.0, 100.0, 100.0), &[]).is_some());
    }

    #[test]
    fn free_ends_around_boxes() {
        let wall = [boxed(100.0, -50.0, 50.0, 100.0)];
        let got = route_around(free(0.0, 0.0), free(300.0, 0.0), &wall);
        assert_eq!(got, Some(pts(&[(0.0, 0.0), (0.0, 66.0), (300.0, 66.0), (300.0, 0.0)])));
        // Within the margin the box gives way; inside the box there is no route.
        let got = route_around(free(0.0, 0.0), free(95.0, 0.0), &wall);
        assert_eq!(got, Some(pts(&[(0.0, 0.0), (95.0, 0.0)])));
        assert_eq!(route_around(free(0.0, 0.0), free(120.0, 0.0), &wall), None);
        assert_eq!(route_around(free(3.0, 3.0), free(3.0, 3.0), &[]), Some(pts(&[(3.0, 3.0), (3.0, 3.0)])));
    }

    #[test]
    fn negative_sizes_and_non_finite_input() {
        let (a, b) = (rect(0.0, 0.0, 100.0, 100.0), rect(400.0, 0.0, 100.0, 100.0));
        let plain = route_around(a, b, &[boxed(200.0, 0.0, 100.0, 100.0)]);
        let odd =
            [boxed(300.0, 100.0, -100.0, -100.0), boxed(f32::NAN, 0.0, 9.0, 9.0), boxed(0.0, 0.0, f32::INFINITY, 1.0)];
        assert_eq!(route_around(a, b, &odd), plain);
        assert_eq!(route_around(rect(100.0, 100.0, -100.0, -100.0), b, &odd), plain);
        assert_eq!(route_around(free(f32::NAN, 0.0), b, &[]), None);
        assert_eq!(route_around(a, rect(0.0, f32::INFINITY, 1.0, 1.0), &[]), None);
    }

    #[test]
    fn nearly_equal_grid_lines_leave_the_ends_exact() {
        let a = rect(12741.883, 4168.985, 150.478, 94.696);
        let b = rect(13200.0, 4000.0, 100.0, 100.0);
        // An obstacle whose margin line is 0.0075 above the start's top stub line.
        let near = boxed(12600.0, 4100.0, 40.0, 4168.985 - 32.0 - 0.0075 - 4100.0);
        let stub = 4168.985f32 - MARGIN;
        let line = near.y + near.h + MARGIN;
        assert!((0.005..0.01).contains(&(stub - line)), "{}", stub - line);
        let got = route_around(a, b, &[near]).unwrap();
        let want = route(a, b, false);
        assert_eq!((got.first(), got.last()), (want.first(), want.last()));
    }

    struct XorShift(u64);

    impl XorShift {
        fn below(&mut self, n: u64) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0 % n
        }
    }

    /// The test's own reading of the margins: each box grown per side, then shrunk a hair so
    /// that edges which meet count as open.
    fn allowed_walls(boxes: &[Edges], free: &[Point]) -> (Vec<[f32; 4]>, Vec<Edges>) {
        // Margins in direction order: bottom, top, right, left.
        let mut m = vec![[MARGIN; 4]; boxes.len()];
        let others = boxes.iter().map(|b| (*b, true)).chain(free.iter().map(|p| (Edges::point(*p), false)));
        for (other, is_box) in others {
            for (i, b) in boxes.iter().enumerate() {
                let (gx, gy) = gaps(*b, other);
                let gap = gx.max(gy);
                let keep = if is_box { gap / 2.0 } else { gap };
                if gap <= 0.0 || keep >= MARGIN {
                    continue;
                }
                let side = match gx >= gy {
                    true if other.x0 > b.x1 => RIGHT,
                    true => LEFT,
                    false if other.y0 > b.y1 => DOWN,
                    false => UP,
                };
                m[i][side] = m[i][side].min(keep);
            }
        }
        let walls = boxes
            .iter()
            .zip(&m)
            .map(|(b, m)| {
                let e = 0.004;
                Edges { x0: b.x0 - m[LEFT] + e, y0: b.y0 - m[UP] + e, x1: b.x1 + m[RIGHT] - e, y1: b.y1 + m[DOWN] - e }
            })
            .collect();
        (m, walls)
    }

    /// Whether any open way joins the two sets of first steps: a flood fill over every wall
    /// edge and step, and the points halfway between them.
    fn flood(walls: &[Edges], from: &[Point], to: &[Point]) -> bool {
        let axis = |of: fn(Point) -> f32, lo: fn(&Edges) -> f32, hi: fn(&Edges) -> f32| {
            let l = lines(walls.iter().flat_map(|w| [lo(w), hi(w)]).chain(from.iter().chain(to).map(|p| of(*p))));
            let halves: Vec<f32> = l.windows(2).map(|w| (w[0] + w[1]) / 2.0).collect();
            lines(l.into_iter().chain(halves))
        };
        let xs = axis(|p| p.x, |w| w.x0, |w| w.x1);
        let ys = axis(|p| p.y, |w| w.y0, |w| w.y1);
        let nx = xs.len();
        let mut seen = vec![false; nx * ys.len()];
        for w in walls {
            for j in ys.partition_point(|&y| y <= w.y0)..ys.partition_point(|&y| y < w.y1) {
                for i in xs.partition_point(|&x| x <= w.x0)..xs.partition_point(|&x| x < w.x1) {
                    seen[j * nx + i] = true;
                }
            }
        }
        let node = |p: &Point| index(&ys, p.y) * nx + index(&xs, p.x);
        let mut stack: Vec<usize> = from.iter().map(node).filter(|&n| !seen[n]).collect();
        stack.iter().for_each(|&n| seen[n] = true);
        let goals: Vec<usize> = to.iter().map(node).collect();
        while let Some(n) = stack.pop() {
            if goals.contains(&n) {
                return true;
            }
            let (i, j) = (n % nx, n / nx);
            let next = [
                (i + 1 < nx).then(|| n + 1),
                (i > 0).then(|| n - 1),
                (j + 1 < ys.len()).then(|| n + nx),
                (j > 0).then(|| n - nx),
            ];
            for m in next.into_iter().flatten() {
                if !seen[m] {
                    seen[m] = true;
                    stack.push(m);
                }
            }
        }
        false
    }

    fn random_board(seed: u64) -> (End, End, Vec<Rect>) {
        let mut r = XorShift(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let n = if seed % 100 == 99 { 200 } else { 5 + r.below(46) };
        let origin = if seed.is_multiple_of(4) { 10_000.0 + r.below(5000) as f32 } else { 0.0 };
        // Some boards have fractional coordinates, the rest whole ones.
        let unit = if seed.is_multiple_of(3) { 0.001 } else { 1.0 };
        let span = (n as f64).sqrt() * 130.0;
        let mut value = |lo: f64, range: f64| lo as f32 + r.below((range / unit) as u64) as f32 * unit as f32;
        let mut boxes: Vec<Rect> = (0..n)
            .map(|_| {
                let (x, y) = (origin + value(0.0, span), origin + value(0.0, span));
                boxed(x, y, value(10.0, 120.0), value(10.0, 120.0))
            })
            .collect();
        let end = |i: usize| {
            let b = boxes[i];
            if (seed + i as u64).is_multiple_of(5) { free(b.x, b.y) } else { rect(b.x, b.y, b.w, b.h) }
        };
        let (a, b) = (end(0), end(1));
        boxes.drain(..2);
        (a, b, boxes)
    }

    #[test]
    fn random_boards() {
        let mut found = 0;
        for seed in 0..1000 {
            let (a, b, obstacles) = random_board(seed);
            let got = route_around(a, b, &obstacles);
            assert_eq!(got, route_around(a, b, &obstacles), "seed {seed}");
            let reversed: Vec<Rect> = obstacles.iter().rev().copied().collect();
            assert_eq!(got, route_around(a, b, &reversed), "seed {seed}");

            let shapes = [a, b].map(|e| matches!(e, End::Shape { .. }));
            let own: Vec<Edges> =
                [(shapes[0], a), (shapes[1], b)].iter().filter(|s| s.0).map(|s| upright(&s.1)).collect();
            let own_index = [shapes[0].then_some(0), shapes[1].then_some(usize::from(shapes[0]))];
            let boxes: Vec<Edges> = own.iter().copied().chain(obstacles.iter().map(|r| Edges::from_rect(*r))).collect();
            let free: Vec<Point> =
                [a, b].iter().filter_map(|e| if let End::Free(p) = e { Some(*p) } else { None }).collect();
            let (margins, walls) = allowed_walls(&boxes, &free);
            let firsts = |end: End, own: Option<usize>| -> Vec<Point> {
                let Some(own) = own else {
                    let End::Free(p) = end else { unreachable!() };
                    return vec![p];
                };
                let (b, m) = (boxes[own], margins[own]);
                let (cx, cy) = (b.x0 + (b.x1 - b.x0) / 2.0, b.y0 + (b.y1 - b.y0) / 2.0);
                let steps = [
                    (pt(cx, b.y1), pt(cx, b.y1 + m[DOWN])),
                    (pt(cx, b.y0), pt(cx, b.y0 - m[UP])),
                    (pt(b.x1, cy), pt(b.x1 + m[RIGHT], cy)),
                    (pt(b.x0, cy), pt(b.x0 - m[LEFT], cy)),
                ];
                let clear =
                    |s: &(Point, Point)| walls.iter().enumerate().all(|(i, w)| i == own || !w.crossed_by(s.0, s.1));
                steps.into_iter().filter(clear).map(|s| s.1).collect()
            };
            let reachable = flood(&walls, &firsts(a, own_index[0]), &firsts(b, own_index[1]));
            assert_eq!(got.is_some(), reachable, "seed {seed}: {got:?}");

            let Some(p) = got else { continue };
            found += 1;
            for (i, s) in p.windows(2).enumerate() {
                assert!(s[0].x == s[1].x || s[0].y == s[1].y, "seed {seed}: {p:?}");
                for (j, (raw, wall)) in boxes.iter().zip(&walls).enumerate() {
                    assert!(!raw.grown(-0.004).crossed_by(s[0], s[1]), "seed {seed}: segment {i} enters box {j}");
                    let own_step = (i == 0 && own_index[0] == Some(j)) || (i == p.len() - 2 && own_index[1] == Some(j));
                    assert!(
                        own_step || !wall.grown(-0.004).crossed_by(s[0], s[1]),
                        "seed {seed}: segment {i} is too close to box {j}"
                    );
                }
            }
        }
        // Both answers are well represented.
        assert!((100..990).contains(&found), "{found} routes");
    }
}
