//! Path geometry: Line / Arrow / Freehand tessellated with lyon into world-space triangles.
//!
//! Pure CPU code (unit-tested natively). Results are cached per element and only rebuilt when a
//! cheap content hash (points, transform, stroke, colors, zoom bucket) changes.

use super::style::{self, Theme};
use bytemuck::{Pod, Zeroable};
use lyon::math::point;
use lyon::path::Path;
use lyon::tessellation::{
    BuffersBuilder, FillOptions, FillRule, FillTessellator, FillVertex, LineCap, LineJoin,
    StrokeOptions, StrokeTessellator, StrokeVertex, VertexBuffers,
};
use std::collections::HashMap;
use xtt_doc::{Color, Element, ElementId, ElementKind, Point, StrokeStyle};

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

/// Stroke an open/closed polyline with constant width.
pub fn stroke_polyline(mesh: &mut Mesh, pts: &[Point], closed: bool, width: f32, cap: LineCap, color: [u8; 4], tol: f32) {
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
        .with_line_cap(cap)
        .with_line_join(LineJoin::Round);
    let mut buf = mesh.buffers();
    let _ = StrokeTessellator::new().tessellate_path(
        &path,
        &opts,
        &mut BuffersBuilder::new(&mut buf, |v: StrokeVertex| PathVertex { pos: v.position().to_array(), color }),
    );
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
    let _ = FillTessellator::new().tessellate_path(
        &path,
        &FillOptions::tolerance(tol).with_fill_rule(FillRule::NonZero),
        &mut BuffersBuilder::new(&mut buf, |v: FillVertex| PathVertex { pos: v.position().to_array(), color }),
    );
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

/// Two-sided open arrowhead lines ending at `tip`, pointing along `from → tip`.
pub fn arrowhead(from: Point, tip: Point, stroke_width: f32, seg_len: f32) -> Option<[Point; 3]> {
    let d = dist(from, tip);
    if d < 1e-4 {
        return None;
    }
    let (ux, uy) = ((tip.x - from.x) / d, (tip.y - from.y) / d);
    let len = (4.0 * stroke_width + 8.0).min(seg_len * 0.6).max(stroke_width * 2.0);
    let ang = 0.45f32; // ~26°
    let (s, c) = ang.sin_cos();
    let rot = |x: f32, y: f32, s: f32| Point { x: tip.x - len * (x * c - y * s), y: tip.y - len * (x * s + y * c) };
    Some([rot(ux, uy, s), tip, rot(ux, uy, -s)])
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

/// Tessellate a Line / Arrow / Freehand element in world space.
pub fn tessellate_element(el: &Element, tol: f32, theme: Theme) -> Mesh {
    let mut mesh = Mesh::default();
    let pts = world_points(el);
    if pts.is_empty() {
        return mesh;
    }
    let sw = el.stroke_width.max(0.1);
    let stroke = with_opacity(theme.ink(el.stroke_color), el.opacity);
    let fill = with_opacity(el.fill_color, el.opacity);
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
            if closed && fill[3] > 0 {
                fill_polygon(&mut mesh, &pts, false, fill, tol);
            }
            styled_stroke(&mut mesh, &pts, el.stroke_style, sw, stroke, tol);
            if el.kind == ElementKind::Arrow && pts.len() >= 2 {
                let tip = pts[pts.len() - 1];
                // Use the last point that's meaningfully far from the tip for direction.
                let from = pts.iter().rev().skip(1).find(|p| dist(**p, tip) > sw).copied().unwrap_or(pts[0]);
                if let Some(h) = arrowhead(from, tip, sw, dist(pts[pts.len() - 2], tip).max(dist(from, tip))) {
                    stroke_polyline(&mut mesh, &h, false, sw, LineCap::Round, stroke, tol);
                }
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

pub fn geometry_key(el: &Element, tol_bucket: i32, theme: Theme) -> u64 {
    let mut h = Fx(0x9e37_79b9);
    h.add(el.kind as u64);
    let t = &el.transform;
    for v in [t.x, t.y, t.w, t.h, t.rotation, el.stroke_width, el.opacity] {
        h.f(v);
    }
    h.add(u32::from_le_bytes(el.stroke_color.0) as u64);
    h.add(u32::from_le_bytes(el.fill_color.0) as u64);
    h.add(el.stroke_style as u64);
    h.add(tol_bucket as u64);
    h.add(theme as u64);
    h.add(el.points.len() as u64);
    for p in &el.points {
        h.add(((p.x.to_bits() as u64) << 32) | p.y.to_bits() as u64);
    }
    h.0
}

/// Tolerance in world units for a given zoom, bucketed to powers of two so zooming only
/// re-tessellates when the zoom crosses a 2× boundary. Returns (bucket, tolerance).
pub fn tolerance_for_zoom(zoom_px: f32) -> (i32, f32) {
    let bucket = zoom_px.max(1e-3).log2().ceil() as i32;
    (bucket, 0.2 / 2f32.powi(bucket))
}

struct CacheEntry {
    key: u64,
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
    entries: HashMap<ElementId, CacheEntry>,
    live: Option<LiveEntry>,
    live_used: bool,
    frame: u64,
    pub hits: u32,
    pub misses: u32,
}

impl PathCache {
    pub fn begin_frame(&mut self) {
        self.frame += 1;
        self.hits = 0;
        self.misses = 0;
        self.live_used = false;
    }

    /// Mesh for a stroke that is still being drawn. Its points must be world space (identity
    /// transform) and only ever grow at the end; anything else falls back to [`Self::get`].
    pub fn get_live(&mut self, el: &Element, tol_bucket: i32, tol: f32, theme: Theme) -> &Mesh {
        let t = &el.transform;
        let identity = t.x == 0.0 && t.y == 0.0 && t.rotation == 0.0;
        if el.kind != ElementKind::Freehand || el.stroke_style != StrokeStyle::Solid || !identity || el.points.is_empty() {
            return self.get(el, tol_bucket, tol, theme);
        }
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
        let color = with_opacity(theme.ink(el.stroke_color), el.opacity);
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
    pub fn get(&mut self, el: &Element, tol_bucket: i32, tol: f32, theme: Theme) -> &Mesh {
        let key = geometry_key(el, tol_bucket, theme);
        let frame = self.frame;
        let e = self.entries.entry(el.id).or_insert_with(|| CacheEntry { key: !key, mesh: Mesh::default(), last_used: 0 });
        if e.key != key {
            e.mesh = tessellate_element(el, tol, theme);
            e.key = key;
            self.misses += 1;
        } else {
            self.hits += 1;
        }
        e.last_used = frame;
        &e.mesh
    }
    /// Evict entries unused for `max_age` frames.
    pub fn evict(&mut self, max_age: u64) {
        let f = self.frame;
        self.entries.retain(|_, e| f - e.last_used <= max_age);
        if !self.live_used {
            self.live = None;
        }
    }
    pub fn len(&self) -> usize {
        self.entries.len()
    }
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
        c.get(&e, 0, 0.1, Theme::Light);
        c.begin_frame();
        c.get(&e, 0, 0.1, Theme::Light);
        assert_eq!((c.hits, c.misses), (1, 0));
        e.points[1].x = 60.0;
        c.begin_frame();
        c.get(&e, 0, 0.1, Theme::Light);
        assert_eq!(c.misses, 1);
        // zoom bucket change also re-tessellates
        c.begin_frame();
        c.get(&e, 1, 0.05, Theme::Light);
        assert_eq!(c.misses, 1);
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
            c.get_live(&e, 0, 0.1, Theme::Light);
        }
        let l = c.live.as_ref().unwrap();
        assert!(l.frozen_upto > 400, "body frozen, got {}", l.frozen_upto);
        let tail_pts = l.stroke.view().len() - l.frozen_upto;
        assert!(tail_pts < 80, "tail stays short: {tail_pts}");
        let live = area(&l.mesh);
        let whole = area(&tessellate_element(&full, 0.1, Theme::Light));
        assert!((live - whole).abs() / whole < 0.01, "live {live} vs whole {whole}");
        // An unused live entry is dropped.
        c.begin_frame();
        c.evict(120);
        assert!(c.live.is_none());
    }

    #[test]
    fn live_stroke_resets_when_points_are_not_extended() {
        let mut c = PathCache::default();
        let mut e = live_stroke(300);
        c.begin_frame();
        c.get_live(&e, 0, 0.1, Theme::Light);
        assert!(c.live.as_ref().unwrap().frozen_upto > 0);
        // Same id, rewritten history: start over rather than extend.
        e.points.truncate(100);
        e.points[50].y += 30.0;
        c.begin_frame();
        let got = area(c.get_live(&e, 0, 0.1, Theme::Light));
        let want = area(&tessellate_element(&e, 0.1, Theme::Light));
        assert!((got - want).abs() / want < 0.01);
        // A non-identity transform falls back to the regular cache.
        e.transform.x = 5.0;
        c.begin_frame();
        c.get_live(&e, 0, 0.1, Theme::Light);
        assert_eq!(c.len(), 1);
    }

    #[test]
    fn tolerance_buckets() {
        assert_eq!(tolerance_for_zoom(1.0).0, 0);
        assert_eq!(tolerance_for_zoom(1.5).0, 1);
        assert_eq!(tolerance_for_zoom(2.0).0, 1);
        assert!(tolerance_for_zoom(8.0).1 < tolerance_for_zoom(1.0).1);
    }
}
