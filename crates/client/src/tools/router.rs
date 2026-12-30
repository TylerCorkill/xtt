//! Elbow arrow routing: pure geometry, no store and no element format.
//!
//! An end offers one *port* per direction: the middle of each side of a shape, or the point
//! itself for a free end. The path is the cheapest one (length plus [`BEND_COST`] per bend)
//! from a start port to an end port over the grid made of the walls' edges, the ports and
//! the lines halfway between the two ends. Equal costs are settled by the start port, then
//! the end port (bottom, top, right, left), then by staying on the halfway line.

use super::geom::{center, outline_point, pt, transform_aabb};
use std::cmp::Reverse;
use std::collections::BinaryHeap;
use xtt_doc::{ElementKind, Point, Transform};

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
    Shape { kind: ElementKind, transform: Transform },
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
        End::Shape { transform, .. } => {
            let r = transform_aabb(&normalized(*transform));
            Edges { x0: r.x, y0: r.y, x1: r.x + r.w, y1: r.y + r.h }
        }
    }
}

fn usable(e: Edges) -> bool {
    [e.x0, e.y0, e.x1, e.y1].iter().all(|v| v.is_finite() && v.abs() < 1e9)
}

/// The four ports of `end`, indexed by direction. `wall` is the box the path must stay out
/// of, whose edges are where the stubs sit.
fn ports(end: &End, wall: Edges) -> [Port; 4] {
    std::array::from_fn(|dir| match *end {
        End::Free(p) => Port { tip: p, stub: p, dir },
        End::Shape { kind, transform } => {
            let t = normalized(transform);
            let c = center(&t);
            let b = upright(end);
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
                let q = outline_point(kind, &t, mid, 0.0);
                if dir < 2 { pt(mid.x, q.y) } else { pt(q.x, mid.y) }
            };
            let stub = match dir {
                DOWN => pt(mid.x, wall.y1),
                UP => pt(mid.x, wall.y0),
                RIGHT => pt(wall.x1, mid.y),
                _ => pt(wall.x0, mid.y),
            };
            Port { tip, stub, dir }
        }
    })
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

/// The corner points of an elbow arrow from `start` to `end`, in world coordinates, with
/// horizontal and vertical segments only and at least two points. `same_shape` says both
/// ends are attached to one shape, which makes a loop around its top-right corner.
pub fn route(start: End, end: End, same_shape: bool) -> Vec<Point> {
    let (a, b) = (upright(&start), upright(&end));
    if !usable(a) || !usable(b) {
        return vec![pt(a.x0, a.y0), pt(b.x0, b.y0)];
    }
    if same_shape && matches!(start, End::Shape { .. }) {
        return self_loop(&start);
    }
    let shapes = [&start, &end].map(|e| matches!(e, End::Shape { .. }));
    let (gx, gy) = gaps(a, b);
    let gap = gx.max(gy);
    if (shapes[0] || shapes[1]) && gap <= 0.0 {
        return overlapped(&start, &end);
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
    search(&ports(&start, wa), &ports(&end, wb), &walls, mid).unwrap_or_else(|| overlapped(&start, &end))
}

/// Out of the top, round the top-right corner and into the right side.
fn self_loop(shape: &End) -> Vec<Point> {
    let p = ports(shape, upright(shape).grown(LOOP_OUT));
    let (up, right) = (p[UP], p[RIGHT]);
    tidy(vec![up.tip, up.stub, pt(right.stub.x, up.stub.y), right.stub, right.tip])
}

/// The simplest elbow between two side midpoints, for shapes that touch, overlap or contain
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

    // Per state: (cost so far, start port, length off the halfway lines), and the state before.
    const NONE: usize = usize::MAX;
    let mut label = vec![(i64::MAX, 0usize, 0i64); nx * ny * 4];
    let mut prev = vec![NONE; nx * ny * 4];
    let mut open = BinaryHeap::new();
    for s in starts {
        let state = node(s.stub) * 4 + s.dir;
        let l = (length(s.tip, s.stub), s.dir, 0);
        if l < label[state] {
            label[state] = l;
            open.push(Reverse((l.0 + ahead(s.stub), l.1, l.2, state)));
        }
    }
    // (cost, start port, end port, off halfway, state)
    let mut best: Option<(i64, usize, usize, i64, usize)> = None;
    while let Some(Reverse((estimate, rank, off, state))) = open.pop() {
        if best.is_some_and(|b| estimate > b.0) {
            break;
        }
        let (n, dir) = (state / 4, state % 4);
        let p = at(n);
        let (cost, r, o) = label[state];
        if (cost + ahead(p), r, o) != (estimate, rank, off) {
            continue; // superseded
        }
        for e in ends {
            // Arriving while still heading out of the shape would double back on itself.
            if node(e.stub) != n || (dir == e.dir && e.tip != e.stub) {
                continue;
            }
            let bend = if dir == e.dir ^ 1 { 0 } else { fixed(BEND_COST) };
            let found = (cost + bend + length(e.stub, e.tip), rank, e.dir, off, state);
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
    let (_, _, end, _, mut state) = best?;
    let end = ends.iter().find(|e| e.dir == end)?;
    let mut path = vec![end.tip];
    loop {
        path.push(at(state / 4));
        if prev[state] == NONE {
            break;
        }
        state = prev[state];
    }
    let start = starts.iter().find(|s| s.dir == state % 4)?;
    path.push(start.tip);
    path.reverse();
    Some(tidy(path))
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn turned(kind: ElementKind, x: f32, y: f32, w: f32, h: f32, rotation: f32) -> End {
        End::Shape { kind, transform: Transform { x, y, w, h, rotation } }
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
}
