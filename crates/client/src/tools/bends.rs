//! The geometry of hand-placed elbow paths: pure, on world points.

use super::geom::pt;
use super::router::MARGIN;
use super::segments::{SQUARE_EPS, orientation};
use xtt_doc::Point;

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
    let (a, b) = (path[index], path[index + 1]);
    let Some(horizontal) = orientation(a, b) else { return path.to_vec() };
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
    if let Some(line) = snap.filter(|line| (line - to).abs() * zoom <= SNAP_PX + 1e-3) {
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
    tidy(&q)
}
