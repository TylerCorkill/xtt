//! A catalogue entry stretched to a box, with curves flattened.

use super::fixed::Axis;
use super::letters::{self, Lettering};
use super::{Band, LABEL_BELOW_WIDTH, Label, Seg, ShapeDef, Side};
use crate::{Point, Transform};
use std::f32::consts::{FRAC_PI_2, PI, TAU};

/// The smallest flattening tolerance: a zero, negative or NaN one becomes this.
pub const MIN_TOLERANCE: f32 = 0.01;

/// Cap on the line segments one curve is flattened into.
const MAX_CURVE_SEGMENTS: usize = 128;

/// A box: top left and size.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl From<&Transform> for Rect {
    /// The unrotated box.
    fn from(t: &Transform) -> Self {
        Rect { x: t.x, y: t.y, w: t.w, h: t.h }
    }
}

impl Rect {
    /// With a non-negative size (shapes are never mirrored); `None` if anything is not finite.
    pub(crate) fn normalised(self) -> Option<Rect> {
        let r =
            Rect { x: self.x.min(self.x + self.w), y: self.y.min(self.y + self.h), w: self.w.abs(), h: self.h.abs() };
        // The far corner too: two finite numbers can add up to infinity.
        [self.w, self.h, r.x, r.y, r.x + r.w, r.y + r.h].iter().all(|v| v.is_finite()).then_some(r)
    }
}

/// A flattened subpath.
#[derive(Clone, Debug, PartialEq)]
pub struct Path {
    pub points: Vec<Point>,
    /// The last point joins the first, which is not repeated.
    pub closed: bool,
}

/// An attachment point in a box.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Attachment {
    pub point: Point,
    pub side: Side,
}

/// A shape's paths in a box. Draw: fill `outline` (non-zero), stroke [`Geometry::stroked`],
/// stroke `lines`, stroke `heavy` at twice the width, fill `details` in the stroke colour.
#[derive(Clone, Debug, PartialEq)]
pub struct Geometry {
    /// Closed contours. Empty for a shape made only of lines.
    pub outline: Vec<Path>,
    /// Set for an outline that is not fully stroked: what to stroke of it.
    pub edges: Option<Vec<Path>>,
    pub lines: Vec<Path>,
    /// Stroked at twice the stroke width.
    pub heavy: Vec<Path>,
    /// Closed contours.
    pub details: Vec<Path>,
    /// Filled and stroked like the outline: what a shape's text adds, such as a stack's cells.
    pub boxes: Vec<Path>,
    /// Stroked solid at their own width, whatever the stroke width.
    pub letters: Vec<Lettering>,
}

impl Geometry {
    /// What is stroked of the outline.
    pub fn stroked(&self) -> &[Path] {
        self.edges.as_deref().unwrap_or(&self.outline)
    }
}

/// Maps the entry's coordinates into a box.
#[derive(Clone, Copy)]
pub(super) struct Stretch {
    pub(super) x: Axis,
    pub(super) y: Axis,
}

impl Stretch {
    pub(super) fn point(self, x: f32, y: f32) -> Point {
        Point { x: self.x.at(x), y: self.y.at(y) }
    }
}

impl ShapeDef {
    pub(super) fn stretch(&self, bx: Rect) -> Option<Stretch> {
        let r = bx.normalised()?;
        Some(Stretch {
            x: Axis::new(r.x, r.w, self.width, self.fixed_x),
            y: Axis::new(r.y, r.h, self.height, self.fixed_y),
        })
    }

    /// The paths stretched to `bx` (unrotated, results in the same space), curves flattened to
    /// within `tolerance`. `None` for a non-finite box.
    pub fn geometry(&self, bx: Rect, tolerance: f32) -> Option<Geometry> {
        let s = self.stretch(bx)?;
        // Not `max`: NaN must fall to the floor too.
        let tol = if tolerance > MIN_TOLERANCE { tolerance } else { MIN_TOLERANCE };
        let k = self.scale(bx);
        let details = if self.round_details { dots(self.details, s, k, tol) } else { flatten(self.details, s, tol) };
        let letter = |l: &letters::Letter| {
            // The middle of the letter moves with the box; its size keeps its proportions.
            let at = s.point(l.x, letters::middle(l.y, l.size));
            letters::draw(&l.glyph.to_string(), (at.x, at.y), l.size, k, false, tol)
        };
        Some(Geometry {
            outline: flatten(self.outline, s, tol),
            edges: self.edges.map(|e| flatten(e, s, tol)),
            lines: flatten(self.lines, s, tol),
            heavy: flatten(self.heavy, s, tol),
            details,
            boxes: Vec::new(),
            letters: self.letters.iter().map(letter).collect(),
        })
    }

    /// [`Geometry`] with what `text` adds to it in a shape with cells: what is drawn and hit.
    pub fn geometry_with(&self, bx: Rect, tolerance: f32, text: &str) -> Option<Geometry> {
        let mut g = self.geometry(bx, tolerance)?;
        if let Some(c) = self.cell_layout(bx, text) {
            g.boxes = c.boxes;
            g.lines.extend(c.lines);
            g.details.extend(c.details);
            g.letters.extend(c.letters);
        }
        Some(g)
    }

    /// The label area stretched to `bx`; how text sits in it is `self.label`. For
    /// [`Label::Below`] it is [`LABEL_BELOW_WIDTH`] wide, centred under the box, with no
    /// height of its own. `None` for no label or a non-finite box.
    pub fn label_area(&self, bx: Rect) -> Option<Rect> {
        let r = bx.normalised()?;
        match self.label {
            Label::Centred(a) | Label::TopLeft(a) => self.area_in(bx, a),
            Label::Below => {
                Some(Rect { x: r.x + r.w / 2.0 - LABEL_BELOW_WIDTH / 2.0, y: r.y + r.h, w: LABEL_BELOW_WIDTH, h: 0.0 })
            }
            Label::None => None,
        }
    }

    /// An area in the entry's coordinates stretched to `bx`. `None` for a non-finite box.
    pub fn area_in(&self, bx: Rect, a: Rect) -> Option<Rect> {
        let s = self.stretch(bx)?;
        let o = s.point(a.x, a.y);
        Some(Rect { x: o.x, y: o.y, w: s.x.length(a.x, a.w), h: s.y.length(a.y, a.h) })
    }

    /// The title band stretched to `bx`. `None` for an entry without one or a non-finite box.
    /// Whether a point is on an element's title is [`crate::title::on_title`].
    pub fn title_band(&self, bx: Rect) -> Option<Rect> {
        if self.band == Band::Title { self.label_area(bx) } else { None }
    }

    /// The box height whose label area is `area_h` tall. `None` where the height doesn't
    /// change the area: no label area, or one that keeps its height.
    pub fn height_for_area(&self, area_h: f32) -> Option<f32> {
        let (Label::Centred(a) | Label::TopLeft(a)) = self.label else { return None };
        Axis::size_for(self.height, self.fixed_y, a.y, a.h, area_h)
    }

    /// The attachment points stretched to `bx`, in the entry's order (any number of them).
    /// Empty for a non-finite box.
    pub fn attachments(&self, bx: Rect) -> Vec<Attachment> {
        let Some(s) = self.stretch(bx) else { return Vec::new() };
        self.pins.iter().map(|p| Attachment { point: s.point(p.x, p.y), side: p.side }).collect()
    }
}

/// Ends the subpath being built, if any.
fn finish(out: &mut Vec<Path>, points: &mut Vec<Point>, closed: bool) {
    if closed && points.len() > 1 && points.first() == points.last() {
        points.pop();
    }
    if !points.is_empty() {
        out.push(Path { points: std::mem::take(points), closed });
    }
}

/// Contours that keep their proportions: each one's middle moves with the box, and its size
/// is scaled by `k`.
fn dots(segs: &[Seg], s: Stretch, k: f32, tol: f32) -> Vec<Path> {
    let one = Stretch { x: Axis::new(0.0, 1.0, 1.0, &[]), y: Axis::new(0.0, 1.0, 1.0, &[]) };
    let mut out = flatten(segs, one, (tol / k).max(MIN_TOLERANCE));
    for path in &mut out {
        let span = |f: fn(&Point) -> f32| {
            let v = path.points.iter().map(f);
            (v.clone().fold(f32::MAX, f32::min) + v.fold(f32::MIN, f32::max)) / 2.0
        };
        let mid = Point { x: span(|p| p.x), y: span(|p| p.y) };
        let at = s.point(mid.x, mid.y);
        for p in &mut path.points {
            *p = Point { x: at.x + (p.x - mid.x) * k, y: at.y + (p.y - mid.y) * k };
        }
    }
    out
}

pub(super) fn flatten(segs: &[Seg], s: Stretch, tol: f32) -> Vec<Path> {
    let mut out = Vec::new();
    let mut pts: Vec<Point> = Vec::new();
    // The current position, in the entry's coordinates (arcs are solved there).
    let mut at = (0.0, 0.0);
    for &seg in segs {
        match seg {
            Seg::Move(x, y) => {
                finish(&mut out, &mut pts, false);
                pts.push(s.point(x, y));
                at = (x, y);
            }
            Seg::Line(x, y) => {
                pts.push(s.point(x, y));
                at = (x, y);
            }
            Seg::Cubic(x1, y1, x2, y2, x, y) => {
                cubic(&mut pts, [s.point(at.0, at.1), s.point(x1, y1), s.point(x2, y2), s.point(x, y)], tol);
                at = (x, y);
            }
            Seg::Arc(rx, ry, large, sweep, x, y) => {
                arc(&mut pts, s, at, (rx, ry), (large, sweep), (x, y), tol);
                at = (x, y);
            }
            Seg::Close => finish(&mut out, &mut pts, true),
        }
    }
    finish(&mut out, &mut pts, false);
    out
}

/// Appends the curve after its start point.
fn cubic(pts: &mut Vec<Point>, [a, b, c, d]: [Point; 4], tol: f32) {
    // Wang's formula, from how far the control points are from evenly spaced.
    let bend = |p: Point, q: Point, r: Point| (p.x - 2.0 * q.x + r.x).hypot(p.y - 2.0 * q.y + r.y);
    let m = bend(a, b, c).max(bend(b, c, d));
    let n = ((0.75 * m / tol).sqrt().ceil() as usize).clamp(1, MAX_CURVE_SEGMENTS);
    for i in 1..n {
        let t = i as f32 / n as f32;
        let u = 1.0 - t;
        let (k0, k1, k2, k3) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
        pts.push(Point { x: k0 * a.x + k1 * b.x + k2 * c.x + k3 * d.x, y: k0 * a.y + k1 * b.y + k2 * c.y + k3 * d.y });
    }
    pts.push(d);
}

/// Appends the arc from `from` after its start point. The centre and angles follow SVG's
/// endpoint-to-centre conversion (SVG 1.1 F.6.5) without axis rotation.
fn arc(
    pts: &mut Vec<Point>,
    s: Stretch,
    from: (f32, f32),
    radii: (f32, f32),
    (large, sweep): (bool, bool),
    to: (f32, f32),
    tol: f32,
) {
    let end = s.point(to.0, to.1);
    let (mut rx, mut ry) = (radii.0.abs(), radii.1.abs());
    let (hx, hy) = ((from.0 - to.0) / 2.0, (from.1 - to.1) / 2.0);
    if rx == 0.0 || ry == 0.0 || (hx == 0.0 && hy == 0.0) {
        pts.push(end);
        return;
    }
    // Radii too small to reach both ends are scaled up.
    let reach = (hx / rx).powi(2) + (hy / ry).powi(2);
    if reach > 1.0 {
        rx *= reach.sqrt();
        ry *= reach.sqrt();
    }
    let den = (rx * hy).powi(2) + (ry * hx).powi(2);
    let k = (((rx * ry).powi(2) - den) / den).max(0.0).sqrt().copysign(if large != sweep { 1.0 } else { -1.0 });
    let (cx, cy) = (k * rx * hy / ry, -k * ry * hx / rx);
    let start = ((hy - cy) / ry).atan2((hx - cx) / rx);
    let mut delta = ((-hy - cy) / ry).atan2((-hx - cx) / rx) - start;
    if sweep && delta < 0.0 {
        delta += TAU;
    } else if !sweep && delta > 0.0 {
        delta -= TAU;
    }
    let centre = (cx + (from.0 + to.0) / 2.0, cy + (from.1 + to.1) / 2.0);
    // The sagitta of a chord, on the larger stretched radius.
    let r = (rx * s.x.most()).max(ry * s.y.most());
    let step = 2.0 * (1.0 - tol / r).clamp(-1.0, 1.0).acos().min(PI);
    // At least one segment a quarter turn, so a coarse tolerance keeps the shape.
    let least = (delta.abs() / FRAC_PI_2 - 1e-3).ceil().max(1.0) as usize;
    let n = ((delta.abs() / step).ceil() as usize).clamp(least, MAX_CURVE_SEGMENTS);
    for i in 1..n {
        let (sin, cos) = (start + delta * i as f32 / n as f32).sin_cos();
        pts.push(s.point(centre.0 + rx * cos, centre.1 + ry * sin));
    }
    pts.push(end);
}
