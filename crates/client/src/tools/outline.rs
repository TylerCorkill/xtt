//! A library shape's outline as arrows meet it (XTT-53): the catalogue's contours, and the
//! extra lines that hold an attachment point off those contours, stretched to the shape's
//! unrotated box. Other extra lines, details and labels are ignored. Pure geometry: points are the board's with the
//! shape's rotation taken off.

use super::geom::{add, center, dist, pt, sub};
use xtt_doc::geom::point_in_polygon;
use xtt_doc::shapes::{Path, Rect, ShapeDef};
use xtt_doc::{Point, Transform};

/// Curves are flattened this finely (world units), whatever the zoom.
const TOLERANCE: f32 = 0.1;
/// An attachment point this near a line, at the default size, is held by it.
const HELD: f32 = 0.25;
/// Segments this close to as near as the nearest share in the way out there.
const SAME: f32 = 0.05;

/// One straight piece, and whether it is part of a closed contour of the outline.
struct Piece {
    a: Point,
    b: Point,
    contour: Option<usize>,
}

/// Outline contours, and the extra lines that hold an attachment point off them.
pub(crate) struct Solid {
    pub contours: Vec<Path>,
    pub lines: Vec<Path>,
}

fn pieces(path: &Path) -> impl Iterator<Item = (Point, Point)> + '_ {
    let closing = (path.closed && path.points.len() > 1).then(|| (path.points[path.points.len() - 1], path.points[0]));
    path.points.windows(2).map(|w| (w[0], w[1])).chain(closing)
}

fn nearest_on(p: Point, a: Point, b: Point) -> Point {
    let d = sub(b, a);
    let len2 = d.x * d.x + d.y * d.y;
    if len2 <= f32::EPSILON {
        return a;
    }
    let u = (((p.x - a.x) * d.x + (p.y - a.y) * d.y) / len2).clamp(0.0, 1.0);
    pt(a.x + d.x * u, a.y + d.y * u)
}

/// Which of the entry's extra lines hold one of its attachment points that isn't on its
/// outline: a decoration that only runs up to the outline, such as a firewall's bricks, is
/// not somewhere to attach. Asked at the default size, so the answer doesn't change with the
/// box.
fn held(def: &ShapeDef) -> Vec<bool> {
    let bx = Rect { x: 0.0, y: 0.0, w: def.width, h: def.height };
    let Some(g) = def.geometry(bx, TOLERANCE) else { return Vec::new() };
    let on = |path: &Path, p: Point| pieces(path).any(|(a, b)| dist(nearest_on(p, a, b), p) <= HELD);
    let off: Vec<Point> =
        def.pins.iter().map(|p| pt(p.x, p.y)).filter(|p| !g.outline.iter().any(|c| on(c, *p))).collect();
    g.lines.iter().map(|l| off.iter().any(|p| on(l, *p))).collect()
}

impl Solid {
    /// `None` for a box that isn't finite.
    pub(crate) fn new(def: &ShapeDef, t: &Transform) -> Option<Solid> {
        let g = def.geometry(Rect::from(t), TOLERANCE)?;
        let held = held(def);
        let lines = g.lines.into_iter().zip(held).filter(|(_, h)| *h).map(|(l, _)| l).collect();
        Some(Solid { contours: g.outline, lines })
    }

    fn pieces(&self) -> impl Iterator<Item = Piece> + '_ {
        let contours = self.contours.iter().enumerate().flat_map(|(i, p)| {
            pieces(p).map(move |(a, b)| Piece { a, b, contour: Some(i) })
        });
        contours.chain(self.lines.iter().flat_map(|p| pieces(p).map(|(a, b)| Piece { a, b, contour: None })))
    }

    /// Whether `p` is inside a contour, or within `tol` of a contour or held line.
    pub(crate) fn contains(&self, p: Point, tol: f32) -> bool {
        self.contours.iter().any(|c| point_in_polygon(p, &c.points))
            || self.pieces().any(|s| dist(nearest_on(p, s.a, s.b), p) <= tol)
    }

    /// The point of the contours and held lines nearest `p`.
    pub(crate) fn closest(&self, p: Point) -> Option<Point> {
        self.pieces().map(|s| nearest_on(p, s.a, s.b)).min_by(|a, b| dist(*a, p).total_cmp(&dist(*b, p)))
    }

    /// How far along the ray from `from` in the unit direction `u` it meets each piece it
    /// meets, behind `from` included.
    pub(crate) fn crossings(&self, from: Point, u: Point) -> impl Iterator<Item = f32> + '_ {
        let cross = |a: Point, b: Point| a.x * b.y - a.y * b.x;
        let along = move |p: Point| (p.x - from.x) * u.x + (p.y - from.y) * u.y;
        self.pieces().flat_map(move |s| {
            let (d, to_a) = (sub(s.b, s.a), sub(s.a, from));
            let den = cross(u, d);
            let found = if den.abs() > 1e-6 * d.x.hypot(d.y) {
                let v = cross(to_a, u) / den;
                [(-1e-4..=1.0 + 1e-4).contains(&v).then(|| cross(to_a, d) / den), None]
            } else if cross(u, to_a).abs() <= 1e-3 {
                // Along the ray: both its ends.
                [Some(along(s.a)), Some(along(s.b))]
            } else {
                [None, None]
            };
            found.into_iter().flatten()
        })
    }

    /// The way out at the point `p` on the outline or a held line, of unit length. Where
    /// pieces meet it is between theirs; a line faces away from `middle`.
    pub(crate) fn normal(&self, p: Point, middle: Point) -> Point {
        let near = |s: &Piece| dist(nearest_on(p, s.a, s.b), p);
        let least = self.pieces().map(|s| near(&s)).fold(f32::INFINITY, f32::min);
        let mut sum = pt(0.0, 0.0);
        for s in self.pieces().filter(|s| near(s) <= least + SAME) {
            let d = sub(s.b, s.a);
            let len = d.x.hypot(d.y);
            if len <= f32::EPSILON {
                continue;
            }
            let mut n = pt(d.y / len, -d.x / len);
            let mid = pt((s.a.x + s.b.x) / 2.0, (s.a.y + s.b.y) / 2.0);
            let inward = match s.contour {
                Some(i) => point_in_polygon(add(mid, pt(n.x * SAME, n.y * SAME)), &self.contours[i].points),
                None => (mid.x - middle.x) * n.x + (mid.y - middle.y) * n.y < 0.0,
            };
            if inward {
                n = pt(-n.x, -n.y);
            }
            sum = add(sum, n);
        }
        // Two contours sharing an edge cancel out: face away from the middle.
        if sum.x.hypot(sum.y) < 1e-3 {
            sum = sub(p, middle);
        }
        let len = sum.x.hypot(sum.y);
        if len > 0.0 { pt(sum.x / len, sum.y / len) } else { pt(0.0, -1.0) }
    }
}

/// How far from the centre of `t` the farthest crossing of the unit direction `u` is: zero
/// when the outline only passes through the centre that way, such as Collate's middle, and
/// `None` when there is no crossing from the centre on.
pub(crate) fn reach(def: &ShapeDef, t: &Transform, u: Point) -> Option<f32> {
    let solid = Solid::new(def, t)?;
    solid.crossings(center(t), u).filter(|s| *s > -1e-3).max_by(f32::total_cmp).map(|s| s.max(0.0))
}
