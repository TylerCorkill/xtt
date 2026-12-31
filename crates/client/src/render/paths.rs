//! Path geometry: Line / Arrow / Freehand tessellated with lyon into world-space triangles.
//!
//! Pure CPU code (unit-tested natively). Results are cached per element and only rebuilt when the
//! element's store version (or, without a store, a content hash), the theme or the zoom bucket
//! changes. Crossing a zoom bucket is spread over several frames (see [`PathCache::get`]).

use super::style::{self, Theme};
use bytemuck::{Pod, Zeroable};
use lyon::math::point;
use lyon::path::Path;
use lyon::tessellation::{
    BuffersBuilder, FillOptions, FillRule, FillTessellator, FillVertex, LineCap, LineJoin,
    StrokeOptions, StrokeTessellator, StrokeVertex, VertexBuffers,
};
use std::cell::RefCell;
use std::collections::HashMap;
use crate::idmap::IdMap;
use xtt_doc::geom::{Head, arrow_heads, arrow_line, drawn_points, rotate};
use xtt_doc::shapes::{self, Geometry, Rect, ShapeDef};
use xtt_doc::{Color, Element, ElementId, ElementKind, Point, Routing, StrokeStyle};

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct PathVertex {
    pub pos: [f32; 2],
    /// Straight (non-premultiplied) RGBA8; the shader premultiplies.
    pub color: [u8; 4],
}

#[derive(Clone, Debug, Default)]
pub struct Mesh {
    pub verts: Vec<PathVertex>,
    pub indices: Vec<u32>,
}

impl Mesh {
    pub fn is_empty(&self) -> bool {
        self.indices.is_empty()
    }
    /// Append `other`, rebasing its indices.
    pub fn extend(&mut self, other: &Mesh) {
        let base = self.verts.len() as u32;
        self.verts.extend_from_slice(&other.verts);
        self.indices.extend(other.indices.iter().map(|i| i + base));
    }
    fn buffers(&mut self) -> VertexBuffers<PathVertex, u32> {
        VertexBuffers { vertices: std::mem::take(&mut self.verts), indices: std::mem::take(&mut self.indices) }
    }
    fn restore(&mut self, b: VertexBuffers<PathVertex, u32>) {
        self.verts = b.vertices;
        self.indices = b.indices;
    }
}

pub fn with_opacity(c: Color, opacity: f32) -> [u8; 4] {
    let a = (c.0[3] as f32 * opacity.clamp(0.0, 1.0)).round() as u8;
    [c.0[0], c.0[1], c.0[2], a]
}

// ---------------------------------------------------------------------------------------------
// Low-level builders
// ---------------------------------------------------------------------------------------------

thread_local! {
    // lyon tessellators keep internal buffers; reusing them avoids allocating per call.
    static STROKER: RefCell<StrokeTessellator> = RefCell::new(StrokeTessellator::new());
    static FILLER: RefCell<FillTessellator> = RefCell::new(FillTessellator::new());
}

/// Stroke an open/closed polyline with constant width.
pub fn stroke_polyline(mesh: &mut Mesh, pts: &[Point], closed: bool, width: f32, cap: LineCap, color: [u8; 4], tol: f32) {
    stroke_capped(mesh, pts, closed, width, (cap, cap), color, tol);
}

/// [`stroke_polyline`] with a cap for each end.
fn stroke_capped(mesh: &mut Mesh, pts: &[Point], closed: bool, width: f32, caps: (LineCap, LineCap), color: [u8; 4], tol: f32) {
    if pts.is_empty() || color[3] == 0 {
        return;
    }
    let mut b = Path::builder();
    b.begin(point(pts[0].x, pts[0].y));
    if pts.len() == 1 {
        // Zero-length segment so round caps produce a dot.
        b.line_to(point(pts[0].x + 0.001, pts[0].y));
    }
    for p in &pts[1..] {
        b.line_to(point(p.x, p.y));
    }
    b.end(closed);
    let path = b.build();
    let opts = StrokeOptions::tolerance(tol)
        .with_line_width(width.max(0.01))
        .with_start_cap(caps.0)
        .with_end_cap(caps.1)
        .with_line_join(LineJoin::Round);
    let mut buf = mesh.buffers();
    STROKER.with_borrow_mut(|t| {
        let _ = t.tessellate_path(
            &path,
            &opts,
            &mut BuffersBuilder::new(&mut buf, |v: StrokeVertex| PathVertex { pos: v.position().to_array(), color }),
        );
    });
    mesh.restore(buf);
}

/// Fill a polygon given as a closed outline. If `smooth`, the outline is drawn with quadratic
/// curves through edge midpoints (Chaikin-like smoothing, how perfect-freehand renders).
pub fn fill_polygon(mesh: &mut Mesh, pts: &[Point], smooth: bool, color: [u8; 4], tol: f32) {
    fill_outline(mesh, pts, smooth, &[], color, tol);
}

/// [`fill_polygon`] where the vertices listed in `sharp` are hard corners even when `smooth`.
/// Two pieces of one outline that meet along a straight edge between sharp vertices tile
/// without gaps or overlap (used to tessellate a live freehand stroke in chunks).
fn fill_outline(mesh: &mut Mesh, pts: &[Point], smooth: bool, sharp: &[usize], color: [u8; 4], tol: f32) {
    if pts.len() < 3 || color[3] == 0 {
        return;
    }
    let mut b = Path::builder();
    let n = pts.len();
    let mid = |a: Point, c: Point| point((a.x + c.x) * 0.5, (a.y + c.y) * 0.5);
    if smooth {
        b.begin(mid(pts[0], pts[1]));
        for i in 1..=n {
            let p = pts[i % n];
            let q = pts[(i + 1) % n];
            if sharp.contains(&(i % n)) {
                b.line_to(point(p.x, p.y));
                b.line_to(mid(p, q));
            } else {
                b.quadratic_bezier_to(point(p.x, p.y), mid(p, q));
            }
        }
    } else {
        b.begin(point(pts[0].x, pts[0].y));
        for p in &pts[1..] {
            b.line_to(point(p.x, p.y));
        }
    }
    b.end(true);
    let path = b.build();
    let mut buf = mesh.buffers();
    FILLER.with_borrow_mut(|t| {
        let _ = t.tessellate_path(
            &path,
            &FillOptions::tolerance(tol).with_fill_rule(FillRule::NonZero),
            &mut BuffersBuilder::new(&mut buf, |v: FillVertex| PathVertex { pos: v.position().to_array(), color }),
        );
    });
    mesh.restore(buf);
}

fn dist(a: Point, b: Point) -> f32 {
    ((a.x - b.x).powi(2) + (a.y - b.y).powi(2)).sqrt()
}
fn lerp(a: Point, b: Point, t: f32) -> Point {
    Point { x: a.x + (b.x - a.x) * t, y: a.y + (b.y - a.y) * t }
}

/// Split a polyline into dash sub-polylines along its arc length.
pub fn dash_polyline(pts: &[Point], dash: f32, gap: f32) -> Vec<Vec<Point>> {
    let mut out = Vec::new();
    if pts.len() < 2 || dash <= 0.0 {
        return vec![pts.to_vec()];
    }
    let period = dash + gap;
    let mut cur: Vec<Point> = vec![pts[0]];
    let mut on = true;
    let mut remaining = dash; // length left in the current on/off phase
    for w in pts.windows(2) {
        let (mut a, b) = (w[0], w[1]);
        let mut seg = dist(a, b);
        while seg > 0.0 {
            if seg < remaining {
                remaining -= seg;
                if on {
                    cur.push(b);
                }
                seg = 0.0;
            } else {
                let p = lerp(a, b, remaining / seg);
                seg -= remaining;
                a = p;
                if on {
                    cur.push(p);
                    out.push(std::mem::take(&mut cur));
                    remaining = gap;
                } else {
                    cur = vec![p];
                    remaining = dash;
                }
                on = !on;
                if period <= 0.0 {
                    break;
                }
            }
        }
    }
    if on && cur.len() >= 2 {
        out.push(cur);
    }
    out
}

/// Evenly spaced dot centers along a polyline.
pub fn dots_along(pts: &[Point], spacing: f32) -> Vec<Point> {
    let mut out = Vec::new();
    if pts.is_empty() || spacing <= 0.0 {
        return out;
    }
    out.push(pts[0]);
    let mut next = spacing;
    let mut acc = 0.0;
    for w in pts.windows(2) {
        let l = dist(w[0], w[1]);
        while next <= acc + l && l > 0.0 {
            out.push(lerp(w[0], w[1], (next - acc) / l));
            next += spacing;
        }
        acc += l;
    }
    out
}

/// Stroke with the element's dash style.
fn styled_stroke(mesh: &mut Mesh, pts: &[Point], style: StrokeStyle, width: f32, color: [u8; 4], tol: f32) {
    match style {
        StrokeStyle::Solid => stroke_polyline(mesh, pts, false, width, LineCap::Round, color, tol),
        StrokeStyle::Dashed => {
            let (d, g) = style::dash_pattern(width);
            for seg in dash_polyline(pts, d, g) {
                stroke_polyline(mesh, &seg, false, width, LineCap::Butt, color, tol);
            }
        }
        StrokeStyle::Dotted => {
            for c in dots_along(pts, style::dot_spacing(width)) {
                stroke_polyline(mesh, &[c], false, width, LineCap::Round, color, tol);
            }
        }
    }
}

/// Points to draw a circle of radius `r` within `tol`.
fn circle_segments(r: f32, tol: f32) -> usize {
    let step = 2.0 * (1.0 - tol / r).clamp(-1.0, 1.0).acos();
    ((std::f32::consts::TAU / step).ceil() as usize).clamp(12, 128)
}

/// The convex polygon `pts` grown by `r`, with round corners: what filling it and stroking
/// its outline `2r` wide would cover, in one layer, so translucent heads have no dark rim.
fn grow_convex(pts: &[Point], r: f32, tol: f32) -> Vec<Point> {
    let n = pts.len();
    // Twice the signed area: which side of each edge is outside.
    let area: f32 = (0..n).map(|i| pts[i].x * pts[(i + 1) % n].y - pts[(i + 1) % n].x * pts[i].y).sum();
    let normal = |a: Point, b: Point| {
        let (dx, dy) = (b.x - a.x, b.y - a.y);
        let l = dx.hypot(dy).max(1e-6) * area.signum();
        dy.atan2(dx) - std::f32::consts::FRAC_PI_2 * l.signum()
    };
    let per_turn = circle_segments(r, tol) as f32 / std::f32::consts::TAU;
    let mut out = Vec::new();
    for i in 0..n {
        let (prev, p, next) = (pts[(i + n - 1) % n], pts[i], pts[(i + 1) % n]);
        let (from, to) = (normal(prev, p), normal(p, next));
        let sweep = (to - from + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI;
        let steps = (sweep.abs() * per_turn).ceil().max(1.0) as usize;
        for k in 0..=steps {
            let a = from + sweep * k as f32 / steps as f32;
            out.push(Point { x: p.x + r * a.cos(), y: p.y + r * a.sin() });
        }
    }
    out
}

/// One head, solid whatever the arrow's line style.
fn draw_head(mesh: &mut Mesh, head: &Head, width: f32, color: [u8; 4], tol: f32) {
    for l in &head.lines {
        stroke_polyline(mesh, l, false, width, LineCap::Round, color, tol);
    }
    if head.filled {
        fill_polygon(mesh, &grow_convex(&head.outline, width / 2.0, tol), false, color, tol);
    } else if !head.outline.is_empty() {
        stroke_polyline(mesh, &head.outline, true, width, LineCap::Round, color, tol);
    }
    if let Some((c, r)) = head.circle {
        stroke_polyline(mesh, &circle(c, r, circle_segments(r, tol)), true, width, LineCap::Round, color, tol);
    }
}

/// An arrow's line and heads. `pts` are its saved points, `path` the line they're drawn along.
fn draw_arrow(mesh: &mut Mesh, el: &Element, pts: &[Point], path: &[Point], width: f32, color: [u8; 4], tol: f32) {
    let heads = arrow_heads(pts, el.routing == Routing::Elbow, el.arrowheads, width);
    let split = el.stroke_style != StrokeStyle::Solid;
    for part in arrow_line(path, &heads, width, split) {
        let style = if part.solid { StrokeStyle::Solid } else { el.stroke_style };
        if style == StrokeStyle::Solid {
            let cap = |end: bool| if end { LineCap::Round } else { LineCap::Butt };
            stroke_capped(mesh, &part.pts, false, width, (cap(part.caps.0), cap(part.caps.1)), color, tol);
        } else {
            styled_stroke(mesh, &part.pts, style, width, color, tol);
        }
    }
    let [start, end] = heads;
    for head in [end, start].into_iter().flatten() {
        draw_head(mesh, &head, width, color, tol);
    }
}

// ---------------------------------------------------------------------------------------------
// Element-level geometry
// ---------------------------------------------------------------------------------------------

/// Element points in world space (applies x/y offset and rotation about the box center).
pub fn world_points(el: &Element) -> Vec<Point> {
    let t = &el.transform;
    let (cx, cy) = (t.x + t.w * 0.5, t.y + t.h * 0.5);
    let (s, c) = t.rotation.sin_cos();
    el.points
        .iter()
        .map(|p| {
            let (x, y) = (t.x + p.x, t.y + p.y);
            if t.rotation == 0.0 {
                Point { x, y }
            } else {
                let (dx, dy) = (x - cx, y - cy);
                Point { x: cx + dx * c - dy * s, y: cy + dx * s + dy * c }
            }
        })
        .collect()
}

/// Perfect-freehand-style outline: simulated pressure from speed, tapered ends, round caps.
/// `size` is the nominal stroke diameter in world units.
pub fn freehand_outline(input: &[Point], size: f32) -> Vec<Point> {
    let mut s = Stroke::new(size);
    for &p in input {
        s.push(p);
    }
    let v = s.view();
    v.polygon(0, v.len().saturating_sub(1)).0
}

/// Incremental freehand outline state. Points are fed in order; the filtered points, their
/// cumulative length and simulated pressure only depend on earlier input, so they are
/// append-only. Only the end taper depends on the total length.
#[derive(Clone, Debug, Default)]
struct Stroke {
    size: f32,
    min_step: f32,
    /// Filtered + streamlined (low-pass) points.
    pts: Vec<Point>,
    cum: Vec<f32>,
    pressure: Vec<f32>,
    /// Raw input points consumed so far, and the last one.
    consumed: usize,
    last_in: Option<Point>,
}

fn next_pressure(prev: f32, step: f32, size: f32) -> f32 {
    // faster → thinner (thinning 0.5), smoothed
    let target = 1.0 - (step / (size * 2.0)).min(1.0);
    prev + (target - prev) * 0.3
}

impl Stroke {
    fn new(size: f32) -> Self {
        Self { size, min_step: (size * 0.1).max(0.05), ..Default::default() }
    }

    fn push(&mut self, p: Point) {
        self.consumed += 1;
        self.last_in = Some(p);
        // drop near-duplicate points + streamline (low-pass) filter
        let q = match self.pts.last() {
            Some(&last) if dist(last, p) < self.min_step => return,
            Some(&last) => lerp(last, p, 0.65),
            None => p,
        };
        let (c, step) = match (self.pts.last(), self.cum.last()) {
            (Some(&l), Some(&c)) => {
                let s = dist(l, q);
                (c + s, s)
            }
            _ => (0.0, 0.0),
        };
        let prev = self.pressure.last().copied().unwrap_or(0.5);
        self.pts.push(q);
        self.cum.push(c);
        self.pressure.push(next_pressure(prev, step, self.size));
    }

    /// Filtered points plus the raw last input point (when it isn't already the last one).
    fn view(&self) -> StrokeView<'_> {
        let extra = match (self.last_in, self.pts.last(), self.cum.last(), self.pressure.last()) {
            (Some(li), Some(&l), Some(&c), Some(&pr)) if dist(li, l) > 1e-3 => {
                let d = dist(l, li);
                Some((li, c + d, next_pressure(pr, d, self.size)))
            }
            _ => None,
        };
        StrokeView { s: self, extra }
    }

    /// The end taper length, once the stroke is long enough for it to stop changing.
    fn fixed_taper(&self) -> Option<f32> {
        let total = *self.cum.last()?;
        let taper = self.size * 6.0;
        (total * 0.25 >= taper && taper >= 1e-3).then_some(taper)
    }
}

struct StrokeView<'a> {
    s: &'a Stroke,
    /// Raw last input point: (point, cumulative length, pressure).
    extra: Option<(Point, f32, f32)>,
}

impl StrokeView<'_> {
    fn len(&self) -> usize {
        self.s.pts.len() + usize::from(self.extra.is_some())
    }

    fn at(&self, i: usize) -> (Point, f32, f32) {
        match self.s.pts.get(i) {
            Some(&p) => (p, self.s.cum[i], self.s.pressure[i]),
            None => self.extra.expect("index in range"),
        }
    }

    /// (left, right, radius) at point `i`.
    fn side(&self, i: usize, total: f32, taper: f32) -> (Point, Point, f32) {
        let n = self.len();
        let (p, c, pr) = self.at(i);
        let ease = |t: f32| t * (2.0 - t);
        let ts = (c / taper).min(1.0);
        let te = ((total - c) / taper).min(1.0);
        let r = self.s.size * 0.5 * (0.55 + 0.6 * pr) * ease(ts).min(ease(te)).max(0.15);
        let a = self.at(i.saturating_sub(1)).0;
        let b = self.at((i + 1).min(n - 1)).0;
        let (dx, dy) = (b.x - a.x, b.y - a.y);
        let l = (dx * dx + dy * dy).sqrt().max(1e-6);
        let (nx, ny) = (-dy / l, dx / l);
        (Point { x: p.x + nx * r, y: p.y + ny * r }, Point { x: p.x - nx * r, y: p.y - ny * r }, r)
    }

    /// Outline of points `a..=b` and the indices of its hard corners. The stroke's real ends
    /// get round caps; a cut end is a straight edge between two sharp vertices, so adjacent
    /// pieces tile exactly.
    fn polygon(&self, a: usize, b: usize) -> (Vec<Point>, Vec<usize>) {
        let n = self.len();
        if n < 2 {
            let c = self.s.pts.first().copied().unwrap_or_default();
            return (circle(c, self.s.size * 0.5, 12), Vec::new());
        }
        let total = self.at(n - 1).1;
        let taper = (total * 0.25).min(self.s.size * 6.0).max(1e-3);
        let sides: Vec<(Point, Point, f32)> = (a..=b).map(|i| self.side(i, total, taper)).collect();
        let mut out: Vec<Point> = sides.iter().map(|s| s.0).collect();
        let mut sharp = Vec::new();
        let last = sides[sides.len() - 1];
        if b == n - 1 {
            out.extend(cap_arc(self.at(b).0, last.0, last.2, 6));
        } else {
            sharp.push(out.len() - 1);
            sharp.push(out.len());
        }
        out.extend(sides.iter().rev().map(|s| s.1));
        if a == 0 {
            out.extend(cap_arc(self.at(0).0, sides[0].1, sides[0].2, 6));
        } else {
            sharp.push(0);
            sharp.push(out.len() - 1);
        }
        (out, sharp)
    }
}

fn circle(c: Point, r: f32, segs: usize) -> Vec<Point> {
    (0..segs)
        .map(|i| {
            let a = i as f32 / segs as f32 * std::f32::consts::TAU;
            Point { x: c.x + r * a.cos(), y: c.y + r * a.sin() }
        })
        .collect()
}

/// Half-circle around `c` starting at `start` (exclusive), sweeping 180° clockwise (screen coords).
fn cap_arc(c: Point, start: Point, r: f32, segs: usize) -> Vec<Point> {
    let a0 = (start.y - c.y).atan2(start.x - c.x);
    (1..segs)
        .map(|i| {
            let a = a0 + std::f32::consts::PI * i as f32 / segs as f32;
            Point { x: c.x + r * a.cos(), y: c.y + r * a.sin() }
        })
        .collect()
}

// ---------------------------------------------------------------------------------------------
// Library shapes
// ---------------------------------------------------------------------------------------------

/// The catalogue paths of a library shape, its box grown by `grow` on every side, turned
/// about the box centre into world space.
fn world_geometry(def: &ShapeDef, el: &Element, grow: f32, tol: f32) -> Option<Geometry> {
    let t = &el.transform;
    let c = el.center();
    // Parts that keep their size don't move out with a grown box, so for those each contour
    // is grown about its own middle instead.
    let held = !def.fixed_x.is_empty() || !def.fixed_y.is_empty();
    let by = if held { 0.0 } else { grow };
    let (w, h) = (t.w.abs() + 2.0 * by, t.h.abs() + 2.0 * by);
    let mut g = def.geometry_with(Rect { x: c.x - w * 0.5, y: c.y - h * 0.5, w, h }, tol, &el.text)?;
    if held && grow != 0.0 {
        g.outline.iter_mut().for_each(|path| grow_path(path, grow));
    }
    if t.rotation != 0.0 {
        let paths = g.outline.iter_mut().chain(g.edges.iter_mut().flatten()).chain(&mut g.lines);
        let paths = paths.chain(&mut g.heavy).chain(&mut g.details).chain(&mut g.boxes);
        let paths = paths.chain(g.letters.iter_mut().flat_map(|l| &mut l.paths));
        for p in paths.flat_map(|path| &mut path.points) {
            *p = rotate(*p, c, t.rotation);
        }
    }
    Some(g)
}

/// Push each side of a contour's own box out by `grow`.
fn grow_path(path: &mut shapes::Path, grow: f32) {
    let zero = Point { x: f32::INFINITY, y: f32::INFINITY };
    let (lo, hi) = path.points.iter().fold((zero, Point { x: -zero.x, y: -zero.y }), |(lo, hi), p| {
        (Point { x: lo.x.min(p.x), y: lo.y.min(p.y) }, Point { x: hi.x.max(p.x), y: hi.y.max(p.y) })
    });
    let scale = |v: f32, lo: f32, hi: f32| {
        let (mid, half) = ((lo + hi) * 0.5, (hi - lo) * 0.5);
        if half > 0.0 { mid + (v - mid) * (half + grow) / half } else { v }
    };
    for p in &mut path.points {
        *p = Point { x: scale(p.x, lo.x, hi.x), y: scale(p.y, lo.y, hi.y) };
    }
}

/// Fill `path` (non-zero).
pub(crate) fn fill_path(mesh: &mut Mesh, path: &Path, color: [u8; 4], tol: f32) {
    if color[3] == 0 {
        return;
    }
    let mut buf = mesh.buffers();
    FILLER.with_borrow_mut(|t| {
        let _ = t.tessellate_path(
            path,
            &FillOptions::tolerance(tol).with_fill_rule(FillRule::NonZero),
            &mut BuffersBuilder::new(&mut buf, |v: FillVertex| PathVertex { pos: v.position().to_array(), color }),
        );
    });
    mesh.restore(buf);
}

/// Fill closed contours that don't overlap, as one path (non-zero).
fn fill_contours(mesh: &mut Mesh, contours: &[shapes::Path], color: [u8; 4], tol: f32) {
    if color[3] == 0 || contours.iter().all(|c| c.points.len() < 3) {
        return;
    }
    let mut b = Path::builder();
    for c in contours.iter().filter(|c| c.points.len() >= 3) {
        b.begin(point(c.points[0].x, c.points[0].y));
        for p in &c.points[1..] {
            b.line_to(point(p.x, p.y));
        }
        b.end(true);
    }
    let path = b.build();
    let mut buf = mesh.buffers();
    FILLER.with_borrow_mut(|t| {
        let _ = t.tessellate_path(
            &path,
            &FillOptions::tolerance(tol).with_fill_rule(FillRule::NonZero),
            &mut BuffersBuilder::new(&mut buf, |v: FillVertex| PathVertex { pos: v.position().to_array(), color }),
        );
    });
    mesh.restore(buf);
}

/// Stroke one catalogue path with the element's dash style. Around a closed contour the dashes
/// or dots are fitted so that a whole number of them goes round.
fn stroke_contour(mesh: &mut Mesh, path: &shapes::Path, style: StrokeStyle, width: f32, color: [u8; 4], tol: f32) {
    if !path.closed {
        styled_stroke(mesh, &path.points, style, width, color, tol);
        return;
    }
    if style == StrokeStyle::Solid {
        stroke_polyline(mesh, &path.points, true, width, LineCap::Round, color, tol);
        return;
    }
    let mut ring = path.points.clone();
    ring.extend(path.points.first());
    let len: f32 = ring.windows(2).map(|w| dist(w[0], w[1])).sum();
    if len <= 0.0 || !len.is_finite() {
        return;
    }
    if style == StrokeStyle::Dashed {
        let (d, g) = style::dash_pattern(width);
        let k = len / ((len / (d + g)).round().max(1.0) * (d + g));
        for seg in dash_polyline(&ring, d * k, g * k) {
            stroke_polyline(mesh, &seg, false, width, LineCap::Butt, color, tol);
        }
    } else {
        let n = (len / style::dot_spacing(width)).round().max(1.0);
        // The last dot would sit on the first.
        for c in dots_along(&ring, len / n).into_iter().take(n as usize) {
            stroke_polyline(mesh, &[c], false, width, LineCap::Round, color, tol);
        }
    }
}

/// A library shape: fill the outline, stroke it (or the part the entry strokes), stroke the
/// extra lines, then fill the details in the stroke colour. A stroke width of 0 strokes nothing.
fn tessellate_shape(mesh: &mut Mesh, def: &ShapeDef, el: &Element, tol: f32, theme: Theme) {
    let Some(g) = world_geometry(def, el, 0.0, tol) else { return };
    let stroke = with_opacity(theme.color(el.stroke_color), el.opacity);
    let fill = with_opacity(theme.color(el.fill_color), el.opacity);
    if !def.unseen_outline {
        fill_contours(mesh, &g.outline, fill, tol);
    }
    fill_contours(mesh, &g.boxes, fill, tol);
    let sw = el.stroke_width;
    if sw > 0.0 {
        for path in g.stroked().iter().chain(&g.boxes) {
            stroke_contour(mesh, path, el.stroke_style, sw, stroke, tol);
        }
        let style = if def.dashed_lines { StrokeStyle::Dashed } else { el.stroke_style };
        for path in &g.lines {
            stroke_contour(mesh, path, style, sw, stroke, tol);
        }
        for path in &g.heavy {
            stroke_contour(mesh, path, el.stroke_style, 2.0 * sw, stroke, tol);
        }
    }
    fill_contours(mesh, &g.details, stroke, tol);
    // Letters are part of the drawing: always solid, with a pen of their own.
    for letters in &g.letters {
        let color = if letters.muted { with_opacity(theme.palette().muted, el.opacity) } else { stroke };
        for path in &letters.paths {
            stroke_contour(mesh, path, StrokeStyle::Solid, letters.width, color, tol);
        }
    }
}

/// A rule inside a shape (a section's divider), in its outline's colour and width.
pub(crate) fn rule(mesh: &mut Mesh, el: &Element, points: Vec<Point>, style: StrokeStyle, theme: Theme, tol: f32) {
    // The layout is upright; on a turned shape the rule turns with the outline.
    let turn = |p: Point| xtt_doc::geom::rotate(p, el.center(), el.transform.rotation);
    placed_rule(mesh, el, points.into_iter().map(turn).collect(), style, theme, tol);
}

/// [`rule`] for points already where they go on the board (a grid's column).
pub(crate) fn placed_rule(mesh: &mut Mesh, el: &Element, points: Vec<Point>, style: StrokeStyle, theme: Theme, tol: f32) {
    if el.stroke_width > 0.0 {
        let color = with_opacity(theme.color(el.stroke_color), el.opacity);
        let path = shapes::Path { points, closed: false };
        stroke_contour(mesh, &path, style, el.stroke_width, color, tol);
    }
}

/// Tessellate a Line / Arrow / Freehand element, or a library shape, in world space.
pub fn tessellate_element(el: &Element, tol: f32, theme: Theme) -> Mesh {
    let mut mesh = Mesh::default();
    if let Some(def) = shapes::of(el) {
        tessellate_shape(&mut mesh, def, el, tol, theme);
        return mesh;
    }
    let pts = world_points(el);
    if pts.is_empty() {
        return mesh;
    }
    let sw = el.stroke_width.max(0.1);
    let stroke = with_opacity(theme.color(el.stroke_color), el.opacity);
    let fill = with_opacity(theme.color(el.fill_color), el.opacity);
    match el.kind {
        ElementKind::Freehand => {
            if el.stroke_style == StrokeStyle::Solid {
                let outline = freehand_outline(&pts, sw * 1.6 + 1.0);
                fill_polygon(&mut mesh, &outline, true, stroke, tol);
            } else {
                styled_stroke(&mut mesh, &pts, el.stroke_style, sw, stroke, tol);
            }
        }
        ElementKind::Line | ElementKind::Arrow => {
            let closed = pts.len() > 2 && dist(pts[0], pts[pts.len() - 1]) < sw.max(1.0);
            let path = drawn_points(el, &pts, tol);
            if closed && fill[3] > 0 {
                fill_polygon(&mut mesh, &path, false, fill, tol);
            }
            if el.kind == ElementKind::Arrow && pts.len() >= 2 {
                draw_arrow(&mut mesh, el, &pts, &path, sw, stroke, tol);
            } else {
                styled_stroke(&mut mesh, &path, el.stroke_style, sw, stroke, tol);
            }
        }
        _ => {}
    }
    mesh
}

// ---------------------------------------------------------------------------------------------
// Cache
// ---------------------------------------------------------------------------------------------

/// Small, fast non-cryptographic hasher (FxHash-style) for change detection.
#[derive(Default, Clone, Copy)]
pub struct Fx(pub u64);
impl Fx {
    #[inline]
    pub fn add(&mut self, v: u64) {
        self.0 = (self.0.rotate_left(5) ^ v).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95);
    }
    #[inline]
    pub fn f(&mut self, v: f32) {
        self.add(v.to_bits() as u64)
    }
}

/// Content hash of everything that shapes an element's mesh except the zoom bucket. Used when
/// the element has no store version (export, benchmarks, previews).
pub fn geometry_key(el: &Element, theme: Theme) -> u64 {
    let mut h = Fx(0x9e37_79b9);
    h.add(el.kind as u64);
    let t = &el.transform;
    for v in [t.x, t.y, t.w, t.h, t.rotation, el.stroke_width, el.opacity] {
        h.f(v);
    }
    h.add(u32::from_le_bytes(el.stroke_color.0) as u64);
    h.add(u32::from_le_bytes(el.fill_color.0) as u64);
    h.add(el.stroke_style as u64);
    if let Some(def) = shapes::of(el) {
        // A lifeline's head follows its text.
        if def.lifeline {
            h.f(def.height);
        }
        // Cells are drawn from the text.
        if def.cells.is_some() {
            h.add(el.text.len() as u64);
            el.text.bytes().for_each(|b| h.add(b as u64));
        }
    }
    h.add(el.shape.len() as u64);
    for b in el.shape.bytes() {
        h.add(b as u64);
    }
    h.add(el.routing as u64);
    h.add((el.arrowheads.start as u64) << 8 | el.arrowheads.end as u64);
    h.add(theme as u64);
    h.add(el.points.len() as u64);
    for p in &el.points {
        h.add(((p.x.to_bits() as u64) << 32) | p.y.to_bits() as u64);
    }
    h.0
}

/// Cache key for an element: its store version when known (O(1)), else [`geometry_key`].
/// Opacity is mixed in because the eraser preview dims elements without changing their version.
pub fn mesh_key(el: &Element, version: u64, theme: Theme) -> u64 {
    if version == 0 {
        return geometry_key(el, theme);
    }
    let mut h = Fx(0x51ed_270b);
    h.add(version);
    h.add(theme as u64);
    h.f(el.opacity);
    h.0
}

/// Tolerance in world units for a given zoom, bucketed to powers of two so zooming only
/// re-tessellates when the zoom crosses a 2× boundary. Returns (bucket, tolerance).
pub fn tolerance_for_zoom(zoom_px: f32) -> (i32, f32) {
    let bucket = zoom_px.max(1e-3).log2().ceil() as i32;
    (bucket, tol_of_bucket(bucket))
}

pub(crate) fn tol_of_bucket(bucket: i32) -> f32 {
    0.2 / 2f32.powi(bucket)
}

/// A mesh tessellated for a finer bucket is reused while zooming out by up to this many buckets.
pub const MAX_FINER_BUCKETS: i32 = 2;
/// Meshes refined per frame after crossing a zoom bucket (the rest keep their old mesh).
pub const REFINE_PER_FRAME: u32 = 48;

struct CacheEntry {
    key: u64,
    bucket: i32,
    mesh: Mesh,
    last_used: u64,
}

/// Points of a live stroke whose outline can no longer change are frozen in chunks of at
/// least this many filtered points.
const LIVE_CHUNK: usize = 32;

/// Tessellation of the stroke being drawn (`Overlay::preview`): the finished part is
/// tessellated once, in chunks, and only the tail (the end taper) is redone each frame.
struct LiveEntry {
    id: ElementId,
    /// Everything that affects the mesh except the points.
    key: u64,
    first: Point,
    stroke: Stroke,
    /// Filtered point index where the frozen mesh ends (0 = nothing frozen).
    frozen_upto: usize,
    frozen: Mesh,
    mesh: Mesh,
}

fn live_key(el: &Element, tol_bucket: i32, theme: Theme) -> u64 {
    let mut h = Fx(0x51ed_270b);
    h.f(el.stroke_width);
    h.f(el.opacity);
    h.add(u32::from_le_bytes(el.stroke_color.0) as u64);
    h.add(tol_bucket as u64);
    h.add(theme as u64);
    h.0
}

#[derive(Default)]
pub struct PathCache {
    entries: IdMap<ElementId, CacheEntry>,
    live: Option<LiveEntry>,
    /// `live` was used since the last [`Self::evict`].
    live_used: bool,
    frame: u64,
    budget: u32,
    pub hits: u32,
    pub misses: u32,
    /// Elements drawn this frame with a mesh from another zoom bucket, waiting for the budget.
    pub pending: u32,
    cursor: Option<(Mesh, Mesh)>,
    /// Hover and selection outlines of library shapes, by element and colour.
    outlines: HashMap<(ElementId, [u8; 4]), Outline>,
    /// Turned titles, apart from their shapes' meshes: they are hidden while edited.
    titles: IdMap<ElementId, CacheEntry>,
}

struct Outline {
    key: u64,
    mesh: Mesh,
    /// Drawn since [`PathCache::begin_outlines`].
    used: bool,
}

impl PathCache {
    /// Start a frame that may refine at most `refine_budget` meshes from another zoom bucket.
    pub fn begin_frame_with_budget(&mut self, refine_budget: u32) {
        self.frame += 1;
        self.hits = 0;
        self.misses = 0;
        self.pending = 0;
        self.budget = refine_budget;
    }

    /// Mesh for a stroke that is still being drawn. Its points must be world space (identity
    /// transform) and only ever grow at the end; anything else falls back to [`Self::get`]
    /// (keyed by content, as the preview has no store version of its own).
    pub fn get_live(&mut self, el: &Element, tol_bucket: i32, theme: Theme) -> &Mesh {
        let t = &el.transform;
        let identity = t.x == 0.0 && t.y == 0.0 && t.rotation == 0.0;
        if el.kind != ElementKind::Freehand || el.stroke_style != StrokeStyle::Solid || !identity || el.points.is_empty() {
            return self.get(el, 0, tol_bucket, theme);
        }
        let tol = tol_of_bucket(tol_bucket);
        let key = live_key(el, tol_bucket, theme);
        let reuse = self.live.as_ref().is_some_and(|l| {
            l.id == el.id
                && l.key == key
                && l.first == el.points[0]
                && el.points.len() >= l.stroke.consumed
                && l.stroke.last_in == Some(el.points[l.stroke.consumed - 1])
        });
        if !reuse {
            let size = el.stroke_width.max(0.1) * 1.6 + 1.0;
            self.live = Some(LiveEntry {
                id: el.id,
                key,
                first: el.points[0],
                stroke: Stroke::new(size),
                frozen_upto: 0,
                frozen: Mesh::default(),
                mesh: Mesh::default(),
            });
        }
        self.live_used = true;
        self.misses += 1;
        let color = with_opacity(theme.color(el.stroke_color), el.opacity);
        let l = self.live.as_mut().expect("live entry");
        for &p in &el.points[l.stroke.consumed..] {
            l.stroke.push(p);
        }
        // Freeze every point whose outline is final: the taper has reached its full length
        // and the point is further than one taper from the (filtered) end.
        let m = l.stroke.pts.len();
        if let Some(taper) = l.stroke.fixed_taper() {
            let limit = l.stroke.cum[m - 1] - taper;
            let j = l.stroke.cum.partition_point(|&c| c <= limit).saturating_sub(1).min(m.saturating_sub(2));
            if j >= l.frozen_upto + LIVE_CHUNK {
                let (poly, sharp) = l.stroke.view().polygon(l.frozen_upto, j);
                fill_outline(&mut l.frozen, &poly, true, &sharp, color, tol);
                l.frozen_upto = j;
            }
        }
        l.mesh.verts.clear();
        l.mesh.indices.clear();
        l.mesh.extend(&l.frozen);
        let v = l.stroke.view();
        let (poly, sharp) = v.polygon(l.frozen_upto, v.len().saturating_sub(1));
        fill_outline(&mut l.mesh, &poly, true, &sharp, color, tol);
        &l.mesh
    }

    pub fn begin_frame(&mut self) {
        self.begin_frame_with_budget(REFINE_PER_FRAME);
    }

    pub fn frame(&self) -> u64 {
        self.frame
    }

    /// Mesh for `el` at `tol_bucket`. `version` is the element's store version (0 = unknown).
    ///
    /// Content changes always re-tessellate. A bucket change alone doesn't have to: a mesh up
    /// to [`MAX_FINER_BUCKETS`] finer is kept as is (zooming out); otherwise at most the frame's
    /// budget is refined, and the rest draw their old mesh and count as `pending`.
    pub fn get(&mut self, el: &Element, version: u64, tol_bucket: i32, theme: Theme) -> &Mesh {
        let key = mesh_key(el, version, theme);
        let frame = self.frame;
        let e = self
            .entries
            .entry(el.id)
            .or_insert_with(|| CacheEntry { key: !key, bucket: tol_bucket, mesh: Mesh::default(), last_used: 0 });
        let finer = e.bucket - tol_bucket;
        let retess = if e.key != key {
            true
        } else if (0..=MAX_FINER_BUCKETS).contains(&finer) {
            false
        } else if self.budget > 0 {
            self.budget -= 1;
            true
        } else {
            self.pending += 1;
            false
        };
        if retess {
            e.mesh = tessellate_element(el, tol_of_bucket(tol_bucket), theme);
            e.key = key;
            e.bucket = tol_bucket;
            self.misses += 1;
        } else {
            self.hits += 1;
        }
        e.last_used = frame;
        &e.mesh
    }

    /// The mesh of `el`'s turned title, made by `build` when the element or the zoom bucket
    /// changes, under the same refinement budget as [`Self::get`].
    pub(crate) fn title(
        &mut self,
        el: &Element,
        version: u64,
        tol_bucket: i32,
        theme: Theme,
        build: impl FnOnce(f32) -> Mesh,
    ) -> &Mesh {
        let mut key = Fx(mesh_key(el, version, theme));
        // Without a version the key is of the geometry, which leaves the text out.
        if version == 0 {
            key.f(el.font_size);
            el.text.bytes().for_each(|b| key.add(b as u64));
        }
        let (key, frame) = (key.0, self.frame);
        let e = self
            .titles
            .entry(el.id)
            .or_insert_with(|| CacheEntry { key: !key, bucket: tol_bucket, mesh: Mesh::default(), last_used: 0 });
        let stale = e.key != key;
        let refine = !stale && !(0..=MAX_FINER_BUCKETS).contains(&(e.bucket - tol_bucket));
        if stale || (refine && self.budget > 0) {
            self.budget -= u32::from(!stale);
            e.mesh = build(tol_of_bucket(tol_bucket));
            (e.key, e.bucket) = (key, tol_bucket);
        } else if refine {
            self.pending += 1;
        }
        e.last_used = frame;
        &e.mesh
    }

    /// Start an overlay: outlines not drawn before [`Self::end_outlines`] are dropped.
    pub fn begin_outlines(&mut self) {
        self.outlines.values_mut().for_each(|o| o.used = false);
    }

    pub fn end_outlines(&mut self) {
        self.outlines.retain(|_, o| o.used);
    }

    /// The outline of the library shape `el` for its box grown by `grow`, `width` wide,
    /// without the extra lines (unless there is nothing else). Kept while it is drawn, apart
    /// from the element's own mesh.
    #[allow(clippy::too_many_arguments)]
    pub fn outline(
        &mut self,
        def: &ShapeDef,
        el: &Element,
        grow: f32,
        width: f32,
        color: [u8; 4],
        tol_bucket: i32,
    ) -> &Mesh {
        let mut h = Fx(0x0517_1b3d);
        let t = &el.transform;
        for v in [t.x, t.y, t.w, t.h, t.rotation, grow, width] {
            h.f(v);
        }
        for b in def.id.bytes() {
            h.add(b as u64);
        }
        h.add(tol_bucket as u64);
        let o = self.outlines.entry((el.id, color)).or_insert_with(|| Outline { key: !h.0, mesh: Mesh::default(), used: true });
        o.used = true;
        if o.key != h.0 {
            o.key = h.0;
            o.mesh = Mesh::default();
            let tol = tol_of_bucket(tol_bucket);
            if let Some(g) = world_geometry(def, el, grow, tol) {
                for path in if g.outline.is_empty() { &g.lines } else { &g.outline } {
                    stroke_polyline(&mut o.mesh, &path.points, path.closed, width, LineCap::Round, color, tol);
                }
            }
        }
        &o.mesh
    }

    /// Remote-cursor arrow in CSS px with its tip at the origin: (white outline, fill). The fill
    /// is tessellated white; callers recolor it.
    pub fn cursor_mesh(&mut self, shape: &[(f32, f32)]) -> &(Mesh, Mesh) {
        self.cursor.get_or_insert_with(|| {
            let poly: Vec<Point> = shape.iter().map(|&(x, y)| Point { x, y }).collect();
            let mut closed = poly.clone();
            closed.push(poly[0]);
            let (mut outline, mut fill) = (Mesh::default(), Mesh::default());
            // 1.5 px visible outside the fill
            stroke_polyline(&mut outline, &closed, true, 3.0, LineCap::Round, [255, 255, 255, 255], 0.05);
            fill_polygon(&mut fill, &poly, false, [255, 255, 255, 255], 0.05);
            (outline, fill)
        })
    }

    /// Evict entries unused for `max_age` frames, and the live stroke if it wasn't used since
    /// the previous call (it's drawn by the overlay, which runs outside content builds).
    pub fn evict(&mut self, max_age: u64) {
        let f = self.frame;
        self.entries.retain(|_, e| f - e.last_used <= max_age);
        if !self.live_used {
            self.live = None;
        }
        self.live_used = false;
        self.titles.retain(|_, e| f - e.last_used <= max_age);
    }
    pub fn len(&self) -> usize {
        self.entries.len()
    }
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// Append `src` to `out` mapped by `p → origin + p·scale`, optionally recolored.
pub fn extend_transformed(out: &mut Mesh, src: &Mesh, origin: Point, scale: f32, color: Option<[u8; 4]>) {
    let base = out.verts.len() as u32;
    out.verts.extend(src.verts.iter().map(|v| PathVertex {
        pos: [origin.x + v.pos[0] * scale, origin.y + v.pos[1] * scale],
        color: color.unwrap_or(v.color),
    }));
    out.indices.extend(src.indices.iter().map(|i| i + base));
}

#[cfg(test)]
mod tests {
    use super::*;
    use xtt_doc::Arrowhead;
    use xtt_doc::geom::open_arrowhead;
    use xtt_doc::Transform;

    fn line(kind: ElementKind, pts: &[(f32, f32)]) -> Element {
        let mut e = Element::new(ElementId::new(), kind);
        e.points = pts.iter().map(|&(x, y)| Point { x, y }).collect();
        e.transform = Transform { x: 10.0, y: 20.0, w: 100.0, h: 100.0, rotation: 0.0 };
        e
    }

    #[test]
    fn dash_splits_by_length() {
        let pts = [Point { x: 0.0, y: 0.0 }, Point { x: 100.0, y: 0.0 }];
        let d = dash_polyline(&pts, 10.0, 10.0);
        assert_eq!(d.len(), 5);
        assert!((d[0][1].x - 10.0).abs() < 1e-4);
        assert!((d[1][0].x - 20.0).abs() < 1e-4);
    }

    #[test]
    fn dots_are_evenly_spaced() {
        let pts = [Point { x: 0.0, y: 0.0 }, Point { x: 50.0, y: 0.0 }, Point { x: 50.0, y: 50.0 }];
        let d = dots_along(&pts, 10.0);
        assert_eq!(d.len(), 11);
        assert!((d[6].y - 10.0).abs() < 1e-3);
    }

    #[test]
    fn world_points_apply_offset_and_rotation() {
        let mut e = line(ElementKind::Line, &[(0.0, 0.0), (100.0, 100.0)]);
        assert_eq!(world_points(&e)[1], Point { x: 110.0, y: 120.0 });
        e.transform.rotation = std::f32::consts::PI; // 180° about center (60, 70)
        let w = world_points(&e);
        assert!((w[0].x - 110.0).abs() < 1e-3 && (w[0].y - 120.0).abs() < 1e-3);
    }

    #[test]
    fn line_and_arrow_tessellate() {
        let l = tessellate_element(&line(ElementKind::Line, &[(0.0, 0.0), (100.0, 0.0)]), 0.1, Theme::Light);
        let a = tessellate_element(&line(ElementKind::Arrow, &[(0.0, 0.0), (100.0, 0.0)]), 0.1, Theme::Light);
        assert!(!l.is_empty());
        assert!(a.indices.len() > l.indices.len(), "arrow adds a head");
        assert!(l.indices.iter().all(|&i| (i as usize) < l.verts.len()));
        // vertices are in world space near the line
        assert!(l.verts.iter().all(|v| v.pos[0] >= 8.0 && v.pos[0] <= 112.0 && (v.pos[1] - 20.0).abs() <= 2.0));
    }

    #[test]
    fn arrowheads_at_either_end() {
        use xtt_doc::Arrowheads;
        let mesh = |a: Arrowheads| {
            let mut e = line(ElementKind::Arrow, &[(0.0, 0.0), (100.0, 0.0)]);
            e.arrowheads = a;
            tessellate_element(&e, 0.1, Theme::Light)
        };
        let n = |a| mesh(a).indices.len();
        let plain = tessellate_element(&line(ElementKind::Line, &[(0.0, 0.0), (100.0, 0.0)]), 0.1, Theme::Light);
        assert_eq!(n(Arrowheads::NONE), plain.indices.len(), "no heads: just the line");
        assert_eq!(n(Arrowheads::START), n(Arrowheads::END));
        assert_eq!(n(Arrowheads::BOTH) - n(Arrowheads::NONE), 2 * (n(Arrowheads::END) - n(Arrowheads::NONE)));
        // Each head's wings spread back from its own tip: the line runs x 10..110 (offset 10, 20).
        let spread = |m: &Mesh, x0: f32, x1: f32| m.verts.iter().any(|v| v.pos[0] > x0 && v.pos[0] < x1 && (v.pos[1] - 20.0).abs() > 4.0);
        let start = mesh(Arrowheads::START);
        assert!(spread(&start, 10.0, 40.0) && !spread(&start, 80.0, 110.0), "start head at the first point");
        let end = mesh(Arrowheads::END);
        assert!(spread(&end, 80.0, 110.0) && !spread(&end, 10.0, 40.0), "end head at the last point");
        // The content hash sees a change of heads (export, previews).
        let mut e = line(ElementKind::Arrow, &[(0.0, 0.0), (100.0, 0.0)]);
        let k = geometry_key(&e, Theme::Light);
        e.arrowheads = Arrowheads::BOTH;
        assert_ne!(geometry_key(&e, Theme::Light), k);
    }

    /// The arrows in `fixtures/open-heads.bin`: no head and the open arrow at either or both
    /// ends, on a bent and a short arrow, at widths 1, 2 and 4.
    fn open_head_cases() -> Vec<Element> {
        use xtt_doc::Arrowheads;
        let mut out = Vec::new();
        for width in [1.0, 2.0, 4.0] {
            for pts in [&[(0.0, 0.0), (100.0, 0.0), (100.0, 60.0)][..], &[(0.0, 0.0), (6.0, 3.0)]] {
                for heads in [Arrowheads::NONE, Arrowheads::START, Arrowheads::END, Arrowheads::BOTH] {
                    let mut e = line(ElementKind::Arrow, pts);
                    e.stroke_width = width;
                    e.arrowheads = heads;
                    out.push(e);
                }
            }
        }
        out
    }

    /// Recorded before the ten new heads were drawn: these arrows look the same as before.
    #[test]
    fn the_open_arrow_and_no_head_are_unchanged() {
        let mut bytes = &include_bytes!("fixtures/open-heads.bin")[..];
        let mut word = || {
            let (w, rest) = bytes.split_first_chunk::<4>().expect("fixture ends early");
            bytes = rest;
            *w
        };
        for e in open_head_cases() {
            let m = tessellate_element(&e, 0.1, Theme::Light);
            assert_eq!(u32::from_le_bytes(word()) as usize, m.verts.len());
            for v in &m.verts {
                for c in v.pos {
                    assert!((f32::from_le_bytes(word()) - c).abs() < 1e-3, "{:?} {}", e.arrowheads, e.stroke_width);
                }
            }
            assert_eq!(u32::from_le_bytes(word()) as usize, m.indices.len());
            for &i in &m.indices {
                assert_eq!(u32::from_le_bytes(word()), i);
            }
        }
        assert!(bytes.is_empty());
    }

    fn covered(m: &Mesh, p: Point) -> usize {
        let cross = |a: [f32; 2], b: [f32; 2]| (b[0] - a[0]) * (p.y - a[1]) - (b[1] - a[1]) * (p.x - a[0]);
        m.indices
            .chunks(3)
            .filter(|t| {
                let [a, b, c] = [t[0], t[1], t[2]].map(|i| m.verts[i as usize].pos);
                let d = [cross(a, b), cross(b, c), cross(c, a)];
                d.iter().all(|&v| v > 1e-4) || d.iter().all(|&v| v < -1e-4)
            })
            .count()
    }

    /// A 100 long arrow from (10, 20) to (110, 20) with `head` at its end.
    fn headed(head: Arrowhead, style: StrokeStyle) -> Mesh {
        let mut e = line(ElementKind::Arrow, &[(0.0, 0.0), (100.0, 0.0)]);
        e.arrowheads = xtt_doc::Arrowheads { start: Arrowhead::None, end: head };
        e.stroke_style = style;
        tessellate_element(&e, 0.02, Theme::Light)
    }

    #[test]
    fn filled_heads_are_solid_in_one_layer_and_open_ones_are_empty() {
        let at = |x: f32, y: f32| Point { x: 110.0 + x, y: 20.0 + y };
        let filled = headed(Arrowhead::FilledTriangle, StrokeStyle::Solid);
        // Inside, beside the line and on the outline: once each, nothing stacked.
        for p in [at(-10.0, 2.3), at(-10.0, -2.3), at(-14.6, 4.3), at(-7.0, 4.3)] {
            assert_eq!(covered(&filled, p), 1, "{p:?}");
        }
        let open = headed(Arrowhead::OpenTriangle, StrokeStyle::Solid);
        assert_eq!(covered(&open, at(-10.0, 0.1)), 0, "no line and no fill inside");
        assert!(covered(&open, at(-15.0, 4.3)) > 0, "its outline");
        let circle = headed(Arrowhead::ZeroOrOne, StrokeStyle::Solid);
        assert_eq!(covered(&circle, at(-19.0, 0.1)), 0, "the line is gapped");
        assert!(covered(&circle, at(-30.0, 0.1)) > 0 && covered(&circle, at(-4.0, 0.1)) > 0);
    }

    #[test]
    fn the_line_under_a_new_head_is_solid_on_dashed_and_dotted_arrows() {
        for style in [StrokeStyle::Dashed, StrokeStyle::Dotted] {
            let m = headed(Arrowhead::OneOrMany, style);
            for x in 0..20 {
                assert!(covered(&m, Point { x: 90.2 + x as f32 * 0.9, y: 20.1 }) > 0, "{style:?} {x}");
            }
            // The rest of the line still has its gaps.
            assert!((0..60).any(|x| covered(&m, Point { x: 14.0 + x as f32, y: 20.1 }) == 0), "{style:?}");
        }
    }

    #[test]
    fn every_head_draws_and_widths_0_and_1000_are_finite() {
        for head in Arrowhead::ALL {
            for width in [0.0, 1.0, 1000.0] {
                let mut e = line(ElementKind::Arrow, &[(0.0, 0.0), (100.0, 0.0)]);
                e.arrowheads = xtt_doc::Arrowheads { start: head, end: head };
                e.stroke_width = width;
                let m = tessellate_element(&e, 0.5, Theme::Light);
                assert!(!m.is_empty(), "{head:?} {width}");
                assert!(m.verts.iter().all(|v| v.pos.iter().all(|c| c.is_finite())), "{head:?} {width}");
            }
        }
    }

    #[test]
    fn dashed_line_has_gaps() {
        let mut e = line(ElementKind::Line, &[(0.0, 0.0), (200.0, 0.0)]);
        e.stroke_style = StrokeStyle::Dashed;
        let m = tessellate_element(&e, 0.1, Theme::Light);
        // There must be an x range in the middle with no vertices covering it.
        let (d, _g) = style::dash_pattern(2.0);
        let gap_x = 10.0 + d + 1.0;
        let covering = m.indices.chunks(3).any(|t| {
            let xs: Vec<f32> = t.iter().map(|&i| m.verts[i as usize].pos[0]).collect();
            xs.iter().cloned().fold(f32::MAX, f32::min) < gap_x && xs.iter().cloned().fold(f32::MIN, f32::max) > gap_x
        });
        assert!(!covering);
    }

    #[test]
    fn freehand_outline_tapers_and_is_closed_polygon() {
        let pts: Vec<Point> = (0..50).map(|i| Point { x: i as f32 * 4.0, y: (i as f32 * 0.3).sin() * 20.0 }).collect();
        let o = freehand_outline(&pts, 4.0);
        assert!(o.len() > 2 * 40);
        let e = {
            let mut e = line(ElementKind::Freehand, &[]);
            e.points = pts;
            e
        };
        let m = tessellate_element(&e, 0.1, Theme::Light);
        assert!(m.indices.len() >= 3 && m.indices.len().is_multiple_of(3));
        // single point → dot
        assert!(freehand_outline(&[Point { x: 1.0, y: 1.0 }], 4.0).len() >= 8);
    }

    #[test]
    fn cache_only_retessellates_on_change() {
        let mut c = PathCache::default();
        let mut e = line(ElementKind::Arrow, &[(0.0, 0.0), (50.0, 10.0)]);
        c.begin_frame();
        c.get(&e, 0, 0, Theme::Light);
        c.begin_frame();
        c.get(&e, 0, 0, Theme::Light);
        assert_eq!((c.hits, c.misses), (1, 0));
        e.points[1].x = 60.0;
        c.begin_frame();
        c.get(&e, 0, 0, Theme::Light);
        assert_eq!(c.misses, 1);
        // zooming in past the bucket re-tessellates
        c.begin_frame();
        c.get(&e, 0, 1, Theme::Light);
        assert_eq!(c.misses, 1);
        // zooming back out reuses the finer mesh
        c.begin_frame();
        c.get(&e, 0, 0, Theme::Light);
        assert_eq!((c.hits, c.misses), (1, 0));
        for _ in 0..5 {
            c.begin_frame();
        }
        c.evict(3);
        assert!(c.is_empty());
    }

    fn area(m: &Mesh) -> f32 {
        m.indices
            .chunks(3)
            .map(|t| {
                let [a, b, c] = [t[0], t[1], t[2]].map(|i| m.verts[i as usize].pos);
                ((b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1])).abs() * 0.5
            })
            .sum()
    }

    fn live_stroke(n: usize) -> Element {
        let mut e = Element::new(ElementId::new(), ElementKind::Freehand);
        e.stroke_width = 2.0;
        e.points = (0..n).map(|i| Point { x: i as f32 * 2.0, y: (i as f32 * 0.05).sin() * 40.0 }).collect();
        e
    }

    /// The live stroke is tessellated in frozen chunks plus a re-done tail, and covers the
    /// same area as tessellating the whole stroke at once.
    #[test]
    fn live_stroke_freezes_its_body_and_matches_full_tessellation() {
        let full = live_stroke(600);
        let mut c = PathCache::default();
        let mut e = live_stroke(1);
        for n in (1..=600).step_by(7).chain([600]) {
            e.points = full.points[..n].to_vec();
            c.begin_frame();
            c.get_live(&e, 0, Theme::Light);
        }
        let l = c.live.as_ref().unwrap();
        assert!(l.frozen_upto > 400, "body frozen, got {}", l.frozen_upto);
        let tail_pts = l.stroke.view().len() - l.frozen_upto;
        assert!(tail_pts < 80, "tail stays short: {tail_pts}");
        let live = area(&l.mesh);
        let whole = area(&tessellate_element(&full, tol_of_bucket(0), Theme::Light));
        assert!((live - whole).abs() / whole < 0.01, "live {live} vs whole {whole}");
        // A live entry unused since the previous eviction is dropped.
        c.evict(120);
        assert!(c.live.is_some(), "used since the last eviction");
        c.begin_frame();
        c.evict(120);
        assert!(c.live.is_none());
    }

    #[test]
    fn live_stroke_resets_when_points_are_not_extended() {
        let mut c = PathCache::default();
        let mut e = live_stroke(300);
        c.begin_frame();
        c.get_live(&e, 0, Theme::Light);
        assert!(c.live.as_ref().unwrap().frozen_upto > 0);
        // Same id, rewritten history: start over rather than extend.
        e.points.truncate(100);
        e.points[50].y += 30.0;
        c.begin_frame();
        let got = area(c.get_live(&e, 0, Theme::Light));
        let want = area(&tessellate_element(&e, tol_of_bucket(0), Theme::Light));
        assert!((got - want).abs() / want < 0.01);
        // A non-identity transform falls back to the regular cache.
        e.transform.x = 5.0;
        c.begin_frame();
        c.get_live(&e, 0, Theme::Light);
        assert_eq!(c.len(), 1);
    }

    #[test]
    fn versioned_keys_skip_point_hashing() {
        let mut c = PathCache::default();
        let mut e = line(ElementKind::Line, &[(0.0, 0.0), (50.0, 10.0)]);
        c.begin_frame();
        c.get(&e, 7, 0, Theme::Light);
        // same version: points are not looked at
        e.points[1].x = 99.0;
        c.begin_frame();
        c.get(&e, 7, 0, Theme::Light);
        assert_eq!(c.misses, 0);
        c.begin_frame();
        c.get(&e, 8, 0, Theme::Light);
        assert_eq!(c.misses, 1);
        // theme and opacity (eraser dimming) are part of the key
        c.begin_frame();
        c.get(&e, 8, 0, Theme::Dark);
        assert_eq!(c.misses, 1);
        e.opacity = 0.3;
        c.begin_frame();
        c.get(&e, 8, 0, Theme::Dark);
        assert_eq!(c.misses, 1);
    }

    #[test]
    fn zoom_in_refinement_is_budgeted() {
        let els: Vec<Element> = (0..10).map(|i| line(ElementKind::Line, &[(0.0, i as f32), (50.0, 10.0)])).collect();
        let mut c = PathCache::default();
        c.begin_frame();
        for e in &els {
            c.get(e, 1, 0, Theme::Light);
        }
        assert_eq!(c.misses, 10, "first sight is never budgeted");
        c.begin_frame_with_budget(4);
        for e in &els {
            assert!(!c.get(e, 1, 3, Theme::Light).is_empty(), "old mesh drawn meanwhile");
        }
        assert_eq!((c.misses, c.pending), (4, 6));
        c.begin_frame_with_budget(4);
        for e in &els {
            c.get(e, 1, 3, Theme::Light);
        }
        assert_eq!((c.misses, c.pending), (4, 2));
        c.begin_frame_with_budget(4);
        for e in &els {
            c.get(e, 1, 3, Theme::Light);
        }
        assert_eq!((c.misses, c.pending), (2, 0));
        // far zoom-out: a mesh more than MAX_FINER_BUCKETS finer gets refined too
        c.begin_frame_with_budget(100);
        for e in &els {
            c.get(e, 1, 3 - MAX_FINER_BUCKETS - 1, Theme::Light);
        }
        assert_eq!((c.misses, c.pending), (10, 0));
    }

    #[test]
    fn cursor_mesh_is_cached_and_transformable() {
        let mut c = PathCache::default();
        let shape = [(0.0, 0.0), (0.0, 17.0), (13.0, 11.8)];
        assert!(c.cursor_mesh(&shape).1.verts.len() >= 3);
        let fill = c.cursor_mesh(&shape).1.clone();
        let mut out = Mesh::default();
        extend_transformed(&mut out, &fill, Point { x: 100.0, y: 50.0 }, 0.5, Some([1, 2, 3, 4]));
        assert!(out.verts.iter().all(|v| v.color == [1, 2, 3, 4] && v.pos[0] >= 99.9 && v.pos[1] <= 50.0 + 8.6));
    }

    #[test]
    fn tolerance_buckets() {
        assert_eq!(tolerance_for_zoom(1.0).0, 0);
        assert_eq!(tolerance_for_zoom(1.5).0, 1);
        assert_eq!(tolerance_for_zoom(2.0).0, 1);
        assert!(tolerance_for_zoom(8.0).1 < tolerance_for_zoom(1.0).1);
    }

    /// An arrow from (10, 20): 100 right, then 100 down.
    fn elbow(style: StrokeStyle) -> Element {
        let mut e = line(ElementKind::Arrow, &[(0.0, 0.0), (100.0, 0.0), (100.0, 100.0)]);
        e.routing = Routing::Elbow;
        e.stroke_style = style;
        e.arrowheads = xtt_doc::Arrowheads::NONE;
        e
    }

    /// Distance from the nearest vertex to the sharp corner at (110, 20), and to the middle of
    /// the curve that replaces it.
    fn corner_and_curve(m: &Mesh) -> (f32, f32) {
        let s = std::f32::consts::FRAC_1_SQRT_2;
        let mid = Point { x: 96.0 + 14.0 * s, y: 34.0 - 14.0 * s };
        let near = |p: Point| m.verts.iter().map(|v| dist(Point { x: v.pos[0], y: v.pos[1] }, p)).fold(f32::MAX, f32::min);
        (near(Point { x: 110.0, y: 20.0 }), near(mid))
    }

    #[test]
    fn elbow_bends_are_rounded() {
        let e = elbow(StrokeStyle::Solid);
        let (corner, curve) = corner_and_curve(&tessellate_element(&e, 0.02, Theme::Light));
        assert!(corner > 4.0 && curve < 1.5, "{corner} {curve}");
        let mut sharp = e.clone();
        sharp.routing = Routing::Straight;
        let (corner, curve) = corner_and_curve(&tessellate_element(&sharp, 0.02, Theme::Light));
        assert!(corner < 1.5 && curve > 2.0, "{corner} {curve}");
        assert_ne!(geometry_key(&e, Theme::Light), geometry_key(&sharp, Theme::Light), "only the routing differs");
    }

    #[test]
    fn dashes_and_dots_follow_the_curve() {
        for style in [StrokeStyle::Dashed, StrokeStyle::Dotted] {
            let e = elbow(style);
            let m = tessellate_element(&e, 0.02, Theme::Light);
            let path = drawn_points(&e, &world_points(&e), 0.02).into_owned();
            // Every vertex is within half a stroke of the rounded path, so none is at the corner.
            for v in &m.verts {
                let d = xtt_doc::geom::dist_to_polyline(Point { x: v.pos[0], y: v.pos[1] }, &path);
                assert!(d <= 1.0 + 0.05, "{style:?} {d}");
            }
            assert!(corner_and_curve(&m).0 > 4.0, "{style:?}");
            // The same pattern, measured along the curve.
            let mut want = Mesh::default();
            styled_stroke(&mut want, &path, style, 2.0, with_opacity(Theme::Light.color(e.stroke_color), 1.0), 0.02);
            assert_eq!((m.verts, m.indices), (want.verts, want.indices));
        }
    }

    #[test]
    fn elbow_heads_follow_their_end_segments_however_short() {
        // Both end segments (1 long) are shorter than the stroke.
        let mut e = line(ElementKind::Arrow, &[(0.0, 0.0), (0.0, 1.0), (100.0, 1.0), (100.0, 2.0), (100.0, 2.0)]);
        e.routing = Routing::Elbow;
        e.arrowheads = xtt_doc::Arrowheads::BOTH;
        e.stroke_width = 4.0;
        let m = tessellate_element(&e, 0.02, Theme::Light);
        let pts = world_points(&e);
        let color = with_opacity(Theme::Light.color(e.stroke_color), 1.0);
        let mut want = Mesh::default();
        styled_stroke(&mut want, &drawn_points(&e, &pts, 0.02), e.stroke_style, 4.0, color, 0.02);
        // The last head points down and the first points up: along the end segments.
        for (from, tip) in [(pts[2], pts[3]), (pts[1], pts[0])] {
            let h = open_arrowhead(from, tip, 4.0, 1.0).unwrap();
            assert!((h[0].x + h[2].x - 2.0 * tip.x).abs() < 1e-3, "{h:?}");
            stroke_polyline(&mut want, &h, false, 4.0, LineCap::Round, color, 0.02);
        }
        assert_eq!((m.verts, m.indices), (want.verts, want.indices));
    }

    #[test]
    fn straight_arrows_tessellate_as_before() {
        let mut e = line(ElementKind::Arrow, &[(0.0, 0.0), (100.0, 0.0), (100.0, 100.0), (200.0, 100.0)]);
        e.arrowheads = xtt_doc::Arrowheads::BOTH;
        let pts = world_points(&e);
        let color = with_opacity(Theme::Light.color(e.stroke_color), 1.0);
        let mut want = Mesh::default();
        stroke_polyline(&mut want, &pts, false, 2.0, LineCap::Round, color, 0.1);
        for (from, tip) in [(pts[2], pts[3]), (pts[1], pts[0])] {
            stroke_polyline(&mut want, &open_arrowhead(from, tip, 2.0, 100.0).unwrap(), false, 2.0, LineCap::Round, color, 0.1);
        }
        let m = tessellate_element(&e, 0.1, Theme::Light);
        assert_eq!((m.verts, m.indices), (want.verts, want.indices));
        // Lines keep their corners whatever their routing says.
        let mut l = line(ElementKind::Line, &[(0.0, 0.0), (100.0, 0.0), (100.0, 100.0)]);
        let sharp = tessellate_element(&l, 0.1, Theme::Light);
        l.routing = Routing::Elbow;
        assert_eq!(tessellate_element(&l, 0.1, Theme::Light).verts, sharp.verts);
    }
}
