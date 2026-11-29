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
            b.quadratic_bezier_to(point(p.x, p.y), mid(p, q));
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
    // 1. drop near-duplicate points + streamline (low-pass) filter
    let min_step = (size * 0.1).max(0.05);
    let mut pts: Vec<Point> = Vec::with_capacity(input.len());
    for &p in input {
        match pts.last() {
            Some(&last) if dist(last, p) < min_step => {}
            Some(&last) => pts.push(lerp(last, p, 0.65)),
            None => pts.push(p),
        }
    }
    if let (Some(&last_in), Some(&last)) = (input.last(), pts.last())
        && dist(last_in, last) > 1e-3
    {
        pts.push(last_in);
    }
    let r_base = size * 0.5;
    if pts.len() < 2 {
        let c = pts.first().copied().unwrap_or_default();
        return circle(c, r_base, 12);
    }
    // 2. cumulative length + pressure
    let mut cum = vec![0.0f32; pts.len()];
    for i in 1..pts.len() {
        cum[i] = cum[i - 1] + dist(pts[i - 1], pts[i]);
    }
    let total = *cum.last().unwrap();
    let taper = (total * 0.25).min(size * 6.0).max(1e-3);
    let mut pressure = 0.5f32;
    let radii: Vec<f32> = (0..pts.len())
        .map(|i| {
            let step = if i == 0 { 0.0 } else { cum[i] - cum[i - 1] };
            // faster → thinner (thinning 0.5), smoothed
            let target = 1.0 - (step / (size * 2.0)).min(1.0);
            pressure += (target - pressure) * 0.3;
            let mut r = r_base * (0.55 + 0.6 * pressure);
            let ts = (cum[i] / taper).min(1.0);
            let te = ((total - cum[i]) / taper).min(1.0);
            let ease = |t: f32| t * (2.0 - t);
            r *= ease(ts).min(ease(te)).max(0.15);
            r
        })
        .collect();
    // 3. offset left/right
    let n = pts.len();
    let mut left = Vec::with_capacity(n);
    let mut right = Vec::with_capacity(n);
    for i in 0..n {
        let a = pts[i.saturating_sub(1)];
        let b = pts[(i + 1).min(n - 1)];
        let (dx, dy) = (b.x - a.x, b.y - a.y);
        let l = (dx * dx + dy * dy).sqrt().max(1e-6);
        let (nx, ny) = (-dy / l, dx / l);
        let r = radii[i];
        left.push(Point { x: pts[i].x + nx * r, y: pts[i].y + ny * r });
        right.push(Point { x: pts[i].x - nx * r, y: pts[i].y - ny * r });
    }
    // 4. assemble with round caps
    let mut out = left.clone();
    out.extend(cap_arc(pts[n - 1], left[n - 1], radii[n - 1], 6));
    out.extend(right.iter().rev());
    out.extend(cap_arc(pts[0], right[0], radii[0], 6));
    out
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

#[derive(Default)]
pub struct PathCache {
    entries: HashMap<ElementId, CacheEntry>,
    frame: u64,
    pub hits: u32,
    pub misses: u32,
}

impl PathCache {
    pub fn begin_frame(&mut self) {
        self.frame += 1;
        self.hits = 0;
        self.misses = 0;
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

    #[test]
    fn tolerance_buckets() {
        assert_eq!(tolerance_for_zoom(1.0).0, 0);
        assert_eq!(tolerance_for_zoom(1.5).0, 1);
        assert_eq!(tolerance_for_zoom(2.0).0, 1);
        assert!(tolerance_for_zoom(8.0).1 < tolerance_for_zoom(1.0).1);
    }
}
