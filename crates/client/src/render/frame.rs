//! CPU frame building: turns a [`Scene`] into GPU-ready arrays (shape instances, path triangles,
//! text items) grouped into paint-order-preserving layers. No GPU types here → unit-testable.
//!
//! Batching: every element belongs to one pipeline (shapes < paths < text, drawn in that order
//! inside a layer). An element is pushed to a later layer only if it overlaps an earlier element
//! that would otherwise be painted above it. Boards with little overlap render in ~3 draw calls
//! for all elements + 3 for the overlay, regardless of element count.

use super::paths::{self, Mesh, PathCache};
use super::style::*;
use super::{Overlay, Scene, SelectionBox};
use bytemuck::{Pod, Zeroable};
use lyon::tessellation::LineCap;
use std::collections::HashMap;
use std::ops::Range;
use xtt_doc::{Color, Element, ElementId, ElementKind, Point, StrokeStyle};
use xtt_protocol::Rect;

pub const KIND_RECT: u32 = 0;
pub const KIND_ELLIPSE: u32 = 1;
pub const KIND_DIAMOND: u32 = 2;
pub const KIND_STICKY: u32 = 3;
pub const KIND_GRID: u32 = 4;
/// Flag bit (in `kind`, bit 16): skip stroke.
pub const FLAG_NO_STROKE: u32 = 1 << 16;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct ShapeInstance {
    pub center: [f32; 2],
    pub half: [f32; 2],
    /// rotation (rad), stroke width (world), corner radius (world), opacity
    pub params: [f32; 4],
    /// kind | dash_style << 8 | flags
    pub kind: u32,
    pub fill: [u8; 4],
    pub stroke: [u8; 4],
    pub _pad: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Align {
    Left,
    Center,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TextItem {
    /// Cache key (element id or label hash).
    pub key: u128,
    pub text: String,
    /// World-space top-left of the layout box.
    pub x: f32,
    pub y: f32,
    pub font_size: f32,
    /// Wrap width in world units (None = no wrapping).
    pub wrap: Option<f32>,
    pub align: Align,
    /// Vertically center inside a box of this world height starting at `y`.
    pub vcenter: Option<f32>,
    pub color: [u8; 4],
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Layer {
    pub shapes: Range<u32>,
    pub indices: Range<u32>,
    pub texts: Range<usize>,
}

#[derive(Default)]
pub struct FrameData {
    pub shapes: Vec<ShapeInstance>,
    pub mesh: Mesh,
    pub texts: Vec<TextItem>,
    pub layers: Vec<Layer>,
}

impl FrameData {
    pub fn clear(&mut self) {
        self.shapes.clear();
        self.mesh.verts.clear();
        self.mesh.indices.clear();
        self.texts.clear();
        self.layers.clear();
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Pipe {
    Shape = 0,
    Path = 1,
    Text = 2,
}

pub fn pipe_of(kind: ElementKind) -> Pipe {
    match kind {
        ElementKind::Rectangle | ElementKind::Ellipse | ElementKind::Diamond | ElementKind::Sticky => Pipe::Shape,
        ElementKind::Line | ElementKind::Arrow | ElementKind::Freehand => Pipe::Path,
        ElementKind::Text => Pipe::Text,
    }
}

/// Axis-aligned world bounds of an element (rotation + stroke + sticky shadow included).
pub fn element_aabb(el: &Element) -> Rect {
    let t = &el.transform;
    let pad = el.stroke_width.max(0.0) * 0.5 + 1.0 + if el.kind == ElementKind::Sticky { 12.0 } else { 0.0 };
    let (w, h) = (t.w.abs(), t.h.abs());
    let (cx, cy) = (t.x + t.w * 0.5, t.y + t.h * 0.5);
    let (s, c) = t.rotation.sin_cos();
    let hw = (w * c.abs() + h * s.abs()) * 0.5 + pad;
    let hh = (w * s.abs() + h * c.abs()) * 0.5 + pad;
    let mut r = Rect { x: cx - hw, y: cy - hh, w: hw * 2.0, h: hh * 2.0 };
    if el.kind == ElementKind::Text {
        // Text isn't rotated by the renderer and may overflow its box: estimate its extent.
        let max_chars = el.text.lines().map(|l| l.chars().count()).max().unwrap_or(0) as f32;
        let est_w = if t.w > 1.0 { t.w } else { max_chars * el.font_size * 0.62 };
        let n_lines = el.text.lines().count().max(1) as f32;
        let wrapped = if t.w > 1.0 { (max_chars * el.font_size * 0.55 / t.w).ceil().max(1.0) } else { 1.0 };
        let est_h = n_lines * wrapped * el.font_size * LINE_HEIGHT;
        r = Rect { x: t.x - pad, y: t.y - pad, w: est_w.max(t.w) + 2.0 * pad, h: est_h.max(t.h) + 2.0 * pad };
    }
    r
}

/// Bounds of the overlay preview. Its points may be world space with an identity transform
/// (a live stroke), so use the points rather than the transform's box.
fn preview_aabb(el: &Element) -> Rect {
    if el.points.is_empty() {
        return element_aabb(el);
    }
    let (a, b) = el.bounds();
    let pad = el.stroke_width.max(0.0) + 1.0;
    Rect { x: a.x - pad, y: a.y - pad, w: b.x - a.x + 2.0 * pad, h: b.y - a.y + 2.0 * pad }
}

pub fn intersects(a: &Rect, b: &Rect) -> bool {
    a.x <= b.x + b.w && b.x <= a.x + a.w && a.y <= b.y + b.h && b.y <= a.y + a.h
}

/// Input to [`assign_layers`]: element bounds + pipeline. Stickies also occupy the text pipe
/// (over their inner rect `text_rect`).
#[derive(Clone, Copy, Debug)]
pub struct LayerItem {
    pub rect: Rect,
    pub pipe: Pipe,
    pub text_rect: Option<Rect>,
}

/// Assign each item a layer index so that drawing layers in order, and within a layer
/// pipelines in `Pipe` order, preserves paint order for every overlapping pair.
///
/// Broad phase: uniform grid over `area` (sized to the item count) built with a counting sort
/// into flat arrays; narrow phase: exact AABB intersection. O(n · items-per-cell).
/// Items should be culled to `area` first (outside parts are clamped to border cells).
pub fn assign_layers(items: &[LayerItem], area: Rect) -> Vec<u32> {
    let n = items.len();
    let g = ((n as f32).sqrt() * 1.5).clamp(8.0, 128.0) as usize;
    let (cw, ch) = (area.w.max(1e-3) / g as f32, area.h.max(1e-3) / g as f32);
    let span = |r: &Rect| -> (usize, usize, usize, usize) {
        let f = |v: f32, o: f32, s: f32| ((v - o) / s).floor().clamp(0.0, (g - 1) as f32) as usize;
        (f(r.x, area.x, cw), f(r.x + r.w, area.x, cw), f(r.y, area.y, ch), f(r.y + r.h, area.y, ch))
    };
    // union of an item's rects (main + text) for cell registration
    let reg = |it: &LayerItem| match &it.text_rect {
        None => it.rect,
        Some(t) => {
            let (x0, y0) = (it.rect.x.min(t.x), it.rect.y.min(t.y));
            let (x1, y1) = ((it.rect.x + it.rect.w).max(t.x + t.w), (it.rect.y + it.rect.h).max(t.y + t.h));
            Rect { x: x0, y: y0, w: x1 - x0, h: y1 - y0 }
        }
    };
    let spans: Vec<_> = items.iter().map(|it| span(&reg(it))).collect();
    // counting sort: cell → item indices (ascending)
    let mut start = vec![0u32; g * g + 1];
    for &(x0, x1, y0, y1) in &spans {
        for y in y0..=y1 {
            for x in x0..=x1 {
                start[y * g + x + 1] += 1;
            }
        }
    }
    for c in 0..g * g {
        start[c + 1] += start[c];
    }
    let mut fill = start.clone();
    let mut list = vec![0u32; start[g * g] as usize];
    for (i, &(x0, x1, y0, y1)) in spans.iter().enumerate() {
        for y in y0..=y1 {
            for x in x0..=x1 {
                let c = y * g + x;
                list[fill[c] as usize] = i as u32;
                fill[c] += 1;
            }
        }
    }

    let mut layers = vec![0u32; n];
    for (i, it) in items.iter().enumerate() {
        let p = it.pipe;
        let (x0, x1, y0, y1) = span(&it.rect);
        let mut layer = 0u32;
        for y in y0..=y1 {
            for x in x0..=x1 {
                let c = y * g + x;
                for &j in &list[start[c] as usize..start[c + 1] as usize] {
                    let j = j as usize;
                    if j >= i {
                        break; // lists are ascending; only earlier items matter
                    }
                    let o = &items[j];
                    if intersects(&it.rect, &o.rect) {
                        layer = layer.max(layers[j] + (o.pipe > p) as u32);
                    }
                    if let Some(tr) = &o.text_rect
                        && intersects(&it.rect, tr)
                    {
                        layer = layer.max(layers[j] + (Pipe::Text > p) as u32);
                    }
                }
            }
        }
        layers[i] = layer;
    }
    layers
}

fn dash_bits(s: StrokeStyle) -> u32 {
    (match s {
        StrokeStyle::Solid => 0,
        StrokeStyle::Dashed => 1,
        StrokeStyle::Dotted => 2,
    }) << 8
}

fn shape_instance(el: &Element, theme: Theme) -> ShapeInstance {
    let t = &el.transform;
    let (w, h) = (t.w.abs(), t.h.abs());
    let half = [w * 0.5, h * 0.5];
    let center = [t.x + t.w * 0.5, t.y + t.h * 0.5];
    let (kind, radius, fill, flags) = match el.kind {
        ElementKind::Rectangle => (KIND_RECT, RECT_CORNER_RADIUS.min(w.min(h) * 0.25), el.fill_color, 0),
        ElementKind::Ellipse => (KIND_ELLIPSE, 0.0, el.fill_color, 0),
        ElementKind::Diamond => (KIND_DIAMOND, 0.0, el.fill_color, 0),
        _ => {
            let fill = if el.fill_color.0[3] == 0 { STICKY_DEFAULT } else { el.fill_color };
            (KIND_STICKY, STICKY_CORNER_RADIUS.min(w.min(h) * 0.25), fill, FLAG_NO_STROKE)
        }
    };
    ShapeInstance {
        center,
        half,
        params: [t.rotation, el.stroke_width.max(0.0), radius, el.opacity.clamp(0.0, 1.0)],
        kind: kind | dash_bits(el.stroke_style) | flags,
        fill: fill.0,
        stroke: theme.ink(el.stroke_color).0,
        _pad: 0,
    }
}

fn text_item(el: &Element, theme: Theme) -> Option<TextItem> {
    if el.text.is_empty() {
        return None;
    }
    let t = &el.transform;
    let key = el.id.0.as_u128();
    let item = match el.kind {
        ElementKind::Text => TextItem {
            key,
            text: el.text.clone(),
            x: t.x,
            y: t.y,
            font_size: el.font_size,
            wrap: (t.w > 1.0).then_some(t.w),
            align: Align::Left,
            vcenter: None,
            color: paths::with_opacity(theme.ink(el.stroke_color), el.opacity),
        },
        ElementKind::Sticky => TextItem {
            key,
            text: el.text.clone(),
            x: t.x + STICKY_PADDING,
            y: t.y + STICKY_PADDING,
            font_size: el.font_size,
            wrap: Some((t.w - 2.0 * STICKY_PADDING).max(1.0)),
            align: Align::Center,
            vcenter: Some((t.h - 2.0 * STICKY_PADDING).max(0.0)),
            color: paths::with_opacity(STICKY_TEXT, el.opacity),
        },
        _ => return None,
    };
    Some(item)
}

/// Measures a single line of text: (text, font_size_world) → width in world units.
pub type Measure<'a> = dyn FnMut(&str, f32) -> f32 + 'a;

/// Build the whole frame. `path_cache.begin_frame()` is called by the caller.
pub fn build_frame(scene: &Scene, cache: &mut PathCache, measure: &mut Measure, out: &mut FrameData) {
    out.clear();
    let cam = scene.camera;
    let zoom = cam.zoom.max(1e-4);
    let (tol_bucket, tol) = paths::tolerance_for_zoom(zoom * cam.dpr.max(0.5));
    let ov = scene.overlay;
    let theme = ov.theme;
    let pal = theme.palette();
    // Elements about to be erased are drawn dimmed (few → cheap clones).
    let erasing: Vec<Element> = if ov.erasing.is_empty() {
        Vec::new()
    } else {
        scene
            .elements
            .iter()
            .filter(|e| ov.erasing.contains(&e.id))
            .map(|e| {
                let mut c = (*e).clone();
                c.opacity *= ERASING_OPACITY;
                c
            })
            .collect()
    };
    let dimmed = |e: &'_ Element| -> Option<usize> {
        if erasing.is_empty() { None } else { erasing.iter().position(|d| d.id == e.id) }
    };

    // --- cull to the view (the app already culls; this keeps export/demo/bench honest) ---
    let view = cam.view_rect();
    let mut els: Vec<&Element> = Vec::with_capacity(scene.elements.len() + 1);
    let mut items: Vec<LayerItem> = Vec::with_capacity(scene.elements.len() + 1);
    // The preview (a stroke being drawn) replaces the store element with the same id.
    let preview_id = ov.preview.as_ref().map(|p| p.id);
    let is_preview = |e: &Element| ov.preview.as_ref().is_some_and(|p| std::ptr::eq(p, e));
    let scene_els = scene.elements.iter().copied().filter(|e| e.is_live() && Some(e.id) != preview_id);
    for e in scene_els.chain(ov.preview.as_ref()) {
        let e = match dimmed(e) {
            Some(i) => &erasing[i],
            None => e,
        };
        let rect = if is_preview(e) { preview_aabb(e) } else { element_aabb(e) };
        if !intersects(&rect, &view) {
            continue;
        }
        let text_rect = (e.kind == ElementKind::Sticky).then(|| {
            let t = &e.transform;
            Rect { x: t.x + STICKY_PADDING, y: t.y + STICKY_PADDING, w: (t.w - 2.0 * STICKY_PADDING).max(0.0), h: (t.h - 2.0 * STICKY_PADDING).max(0.0) }
        });
        els.push(e);
        items.push(LayerItem { rect, pipe: pipe_of(e.kind), text_rect });
    }

    // --- layering ---
    let layer_of = assign_layers(&items, view);
    let n_layers = layer_of.iter().copied().max().map_or(0, |m| m + 1) as usize;
    let mut order: Vec<usize> = (0..els.len()).collect();
    order.sort_by_key(|&i| layer_of[i]); // stable → preserves paint order within a layer

    // grid goes first so it's beneath everything
    if ov.show_grid {
        out.shapes.push(grid_instance(cam.view_rect(), zoom, pal.grid_dot));
    }

    let mut idx = 0;
    for layer in 0..n_layers {
        let start = idx;
        while idx < order.len() && layer_of[order[idx]] as usize == layer {
            idx += 1;
        }
        let members = &order[start..idx];
        let s0 = if layer == 0 { 0 } else { out.shapes.len() as u32 };
        let i0 = out.mesh.indices.len() as u32;
        let t0 = out.texts.len();
        for &i in members {
            let e = els[i];
            if pipe_of(e.kind) == Pipe::Shape {
                out.shapes.push(shape_instance(e, theme));
            }
        }
        for &i in members {
            let e = els[i];
            if pipe_of(e.kind) == Pipe::Path {
                let m = if is_preview(e) { cache.get_live(e, tol_bucket, tol, theme) } else { cache.get(e, tol_bucket, tol, theme) };
                out.mesh.extend(m);
            }
        }
        for &i in members {
            let e = els[i];
            if matches!(e.kind, ElementKind::Text | ElementKind::Sticky)
                && ov.editing_text != Some(e.id)
                && let Some(t) = text_item(e, theme)
            {
                out.texts.push(t);
            }
        }
        out.layers.push(Layer {
            shapes: s0..out.shapes.len() as u32,
            indices: i0..out.mesh.indices.len() as u32,
            texts: t0..out.texts.len(),
        });
    }
    if out.layers.is_empty() && !out.shapes.is_empty() {
        out.layers.push(Layer { shapes: 0..out.shapes.len() as u32, indices: 0..0, texts: 0..0 });
    }

    // --- overlay layer ---
    let s0 = out.shapes.len() as u32;
    let i0 = out.mesh.indices.len() as u32;
    let t0 = out.texts.len();
    build_overlay(ov, &pal, &els, zoom, tol, measure, out);
    let layer = Layer { shapes: s0..out.shapes.len() as u32, indices: i0..out.mesh.indices.len() as u32, texts: t0..out.texts.len() };
    if !(layer.shapes.is_empty() && layer.indices.is_empty() && layer.texts.is_empty()) {
        out.layers.push(layer);
    }
}

pub fn grid_instance(view: Rect, zoom: f32, dot: Color) -> ShapeInstance {
    let mut spacing = GRID_SPACING;
    while spacing * zoom < GRID_MIN_PX {
        spacing *= 2.0;
    }
    ShapeInstance {
        center: [view.x + view.w * 0.5, view.y + view.h * 0.5],
        half: [view.w * 0.5 + spacing, view.h * 0.5 + spacing],
        params: [0.0, spacing, GRID_DOT_RADIUS_PX / zoom, 1.0],
        kind: KIND_GRID,
        fill: [0; 4],
        stroke: dot.0,
        _pad: 0,
    }
}

fn outline_rect(center: [f32; 2], half: [f32; 2], rotation: f32, kind: u32, radius: f32, sw: f32, color: Color) -> ShapeInstance {
    ShapeInstance { center, half, params: [rotation, sw, radius, 1.0], kind, fill: [0; 4], stroke: color.0, _pad: 0 }
}

/// Outline following the element's own shape (for hover / remote selection).
pub fn element_outline(el: &Element, zoom: f32, color: Color, px: f32, offset_px: f32) -> ShapeInstance {
    let t = &el.transform;
    let grow = el.stroke_width * 0.5 + offset_px / zoom;
    let center = [t.x + t.w * 0.5, t.y + t.h * 0.5];
    let half = [t.w.abs() * 0.5 + grow, t.h.abs() * 0.5 + grow];
    let (kind, radius) = match el.kind {
        ElementKind::Ellipse => (KIND_ELLIPSE, 0.0),
        ElementKind::Diamond => (KIND_DIAMOND, 0.0),
        ElementKind::Sticky => (KIND_RECT, STICKY_CORNER_RADIUS + grow),
        _ => (KIND_RECT, 2.0 / zoom),
    };
    outline_rect(center, half, t.rotation, kind, radius, px / zoom, color)
}

fn rotate(p: [f32; 2], c: [f32; 2], rot: f32) -> [f32; 2] {
    let (s, co) = rot.sin_cos();
    let (dx, dy) = (p[0] - c[0], p[1] - c[1]);
    [c[0] + dx * co - dy * s, c[1] + dx * s + dy * co]
}

/// Handle centers in world space: 4 corners, 4 edge midpoints, then the rotation handle.
pub fn handle_positions(sel: &SelectionBox, zoom: f32) -> [[f32; 2]; 9] {
    let r = sel.rect;
    let c = [r.x + r.w * 0.5, r.y + r.h * 0.5];
    let (x0, y0, x1, y1) = (r.x, r.y, r.x + r.w, r.y + r.h);
    let pts = [
        [x0, y0],
        [x1, y0],
        [x1, y1],
        [x0, y1],
        [c[0], y0],
        [x1, c[1]],
        [c[0], y1],
        [x0, c[1]],
        [c[0], y0 - ROTATE_HANDLE_OFFSET_PX / zoom],
    ];
    pts.map(|p| rotate(p, c, sel.rotation))
}

/// Remote cursor arrow polygon in CSS px, tip at origin.
pub const CURSOR_SHAPE: [(f32, f32); 7] =
    [(0.0, 0.0), (0.0, 17.0), (4.6, 12.8), (7.6, 19.6), (10.4, 18.4), (7.4, 11.8), (13.0, 11.8)];

fn build_overlay(ov: &Overlay, pal: &Palette, els: &[&Element], zoom: f32, tol: f32, measure: &mut Measure, out: &mut FrameData) {
    let accent = pal.accent;
    let by_id: HashMap<ElementId, &Element> =
        if ov.hover.is_some() || !ov.remote_selections.is_empty() || !ov.selection.is_empty() {
            els.iter().map(|e| (e.id, *e)).collect()
        } else {
            HashMap::new()
        };

    for (id, color) in &ov.remote_selections {
        if let Some(e) = by_id.get(id) {
            out.shapes.push(element_outline(e, zoom, *color, REMOTE_SEL_STROKE_PX, REMOTE_SEL_OFFSET_PX));
        }
    }
    if let Some(e) = ov.hover.and_then(|h| by_id.get(&h)) {
        out.shapes.push(element_outline(e, zoom, with_alpha(accent, HOVER_ALPHA), HOVER_STROKE_PX, 1.0));
    }
    if let Some(m) = ov.marquee {
        let (x, y, w, h) = (m.x.min(m.x + m.w), m.y.min(m.y + m.h), m.w.abs(), m.h.abs());
        out.shapes.push(ShapeInstance {
            center: [x + w * 0.5, y + h * 0.5],
            half: [w * 0.5, h * 0.5],
            params: [0.0, 1.0 / zoom, 0.0, 1.0],
            kind: KIND_RECT,
            fill: with_alpha(accent, MARQUEE_ALPHA).0,
            stroke: accent.0,
            _pad: 0,
        });
    }
    for sel in &ov.selection {
        let r = sel.rect;
        let c = [r.x + r.w * 0.5, r.y + r.h * 0.5];
        let mut bx = outline_rect(c, [r.w.abs() * 0.5, r.h.abs() * 0.5], sel.rotation, KIND_RECT, 0.0, SELECTION_STROKE_PX / zoom, accent);
        if sel.id.is_none() {
            bx.kind |= dash_bits(StrokeStyle::Dashed); // multi-selection group box
        }
        out.shapes.push(bx);
        if sel.show_handles {
            let hp = handle_positions(sel, zoom);
            // stem to rotation handle
            let top = hp[4];
            let rot = hp[8];
            let stem_c = [(top[0] + rot[0]) * 0.5, (top[1] + rot[1]) * 0.5];
            let stem_len = ROTATE_HANDLE_OFFSET_PX / zoom;
            out.shapes.push(ShapeInstance {
                center: stem_c,
                half: [0.5 / zoom, stem_len * 0.5],
                params: [sel.rotation, 0.0, 0.0, 1.0],
                kind: KIND_RECT | FLAG_NO_STROKE,
                fill: accent.0,
                stroke: [0; 4],
                _pad: 0,
            });
            let hs = HANDLE_PX * 0.5 / zoom;
            for p in &hp[..8] {
                out.shapes.push(ShapeInstance {
                    center: *p,
                    half: [hs, hs],
                    params: [sel.rotation, SELECTION_STROKE_PX / zoom, 1.5 / zoom, 1.0],
                    kind: KIND_RECT,
                    fill: pal.handle_fill.0,
                    stroke: accent.0,
                    _pad: 0,
                });
            }
            let rs = ROTATE_HANDLE_PX * 0.5 / zoom;
            out.shapes.push(ShapeInstance {
                center: rot,
                half: [rs, rs],
                params: [0.0, SELECTION_STROKE_PX / zoom, 0.0, 1.0],
                kind: KIND_ELLIPSE,
                fill: pal.handle_fill.0,
                stroke: accent.0,
                _pad: 0,
            });
        }
    }

    // Remote cursors: arrow glyph (path pipe) + pill (shape pipe) + name (text pipe).
    for rc in &ov.remote_cursors {
        let inv = 1.0 / zoom;
        let poly: Vec<Point> = CURSOR_SHAPE.iter().map(|&(x, y)| Point { x: rc.world.x + x * inv, y: rc.world.y + y * inv }).collect();
        let mut closed = poly.clone();
        closed.push(poly[0]);
        paths::stroke_polyline(&mut out.mesh, &closed, true, 3.0 * inv, // 1.5 px visible outside the fill
            LineCap::Round, [255, 255, 255, 255], tol);
        paths::fill_polygon(&mut out.mesh, &poly, false, rc.color.0, tol);
        if !rc.name.is_empty() {
            let font = CURSOR_LABEL_FONT_PX * inv;
            let tw = measure(&rc.name, font);
            let h = CURSOR_LABEL_H_PX * inv;
            let w = tw + 2.0 * CURSOR_LABEL_PAD_PX * inv;
            let (x, y) = (rc.world.x + CURSOR_LABEL_DX_PX * inv, rc.world.y + CURSOR_LABEL_DY_PX * inv);
            out.shapes.push(ShapeInstance {
                center: [x + w * 0.5, y + h * 0.5],
                half: [w * 0.5, h * 0.5],
                params: [0.0, 0.0, h * 0.5, 1.0],
                kind: KIND_RECT | FLAG_NO_STROKE,
                fill: rc.color.0,
                stroke: [0; 4],
                _pad: 0,
            });
            let mut hsh = paths::Fx(7);
            for b in rc.name.bytes() {
                hsh.add(b as u64);
            }
            out.texts.push(TextItem {
                key: (1u128 << 127) | hsh.0 as u128,
                text: rc.name.clone(),
                x: x + CURSOR_LABEL_PAD_PX * inv,
                y,
                font_size: font,
                wrap: None,
                align: Align::Left,
                vcenter: Some(h),
                color: ink_for(rc.color).0,
            });
        }
    }
}

/// Rough text width estimate (world units) used when no font measurer is available.
pub fn estimate_width(text: &str, font_size: f32) -> f32 {
    text.chars().count() as f32 * font_size * 0.55
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::camera::Camera;
    use crate::render::RemoteCursor;
    use xtt_doc::Transform;

    fn el(kind: ElementKind, x: f32, y: f32) -> Element {
        let mut e = Element::new(ElementId::new(), kind);
        e.transform = Transform { x, y, w: 100.0, h: 60.0, rotation: 0.0 };
        if matches!(kind, ElementKind::Line | ElementKind::Arrow | ElementKind::Freehand) {
            e.points = vec![Point { x: 0.0, y: 0.0 }, Point { x: 100.0, y: 60.0 }];
        }
        if matches!(kind, ElementKind::Text | ElementKind::Sticky) {
            e.text = "hello".into();
        }
        e
    }

    fn cam() -> Camera {
        Camera { width: 1000.0, height: 800.0, ..Default::default() }
    }

    fn build(els: &[Element], ov: &Overlay) -> FrameData {
        let refs: Vec<&Element> = els.iter().collect();
        let c = cam();
        let scene = Scene { camera: &c, elements: &refs, overlay: ov, background: Color([255; 4]) };
        let mut cache = PathCache::default();
        cache.begin_frame();
        let mut out = FrameData::default();
        build_frame(&scene, &mut cache, &mut |s, f| estimate_width(s, f), &mut out);
        out
    }

    #[test]
    fn non_overlapping_mixed_elements_share_one_layer() {
        let els: Vec<Element> = (0..30)
            .map(|i| {
                let k = [ElementKind::Rectangle, ElementKind::Arrow, ElementKind::Text][i % 3];
                el(k, (i % 6) as f32 * 160.0, (i / 6) as f32 * 150.0)
            })
            .collect();
        let f = build(&els, &Overlay::default());
        assert_eq!(f.layers.len(), 1);
        assert_eq!(f.shapes.len(), 10);
        assert_eq!(f.texts.len(), 10);
    }

    #[test]
    fn overlap_preserves_paint_order() {
        // text, then rect on top of it → rect must go to a later layer than the text
        let it = |x, y, w, h, pipe| LayerItem { rect: Rect { x, y, w, h }, pipe, text_rect: None };
        let items = [
            it(0.0, 0.0, 50.0, 50.0, Pipe::Text),
            it(10.0, 10.0, 50.0, 50.0, Pipe::Shape),
            it(500.0, 500.0, 50.0, 50.0, Pipe::Shape),
            it(20.0, 20.0, 5.0, 5.0, Pipe::Path),
        ];
        let l = assign_layers(&items, Rect { x: 0.0, y: 0.0, w: 1000.0, h: 1000.0 });
        assert_eq!(l, vec![0, 1, 0, 1]);
    }

    #[test]
    fn shape_instances_carry_style() {
        let mut e = el(ElementKind::Ellipse, 10.0, 20.0);
        e.stroke_style = StrokeStyle::Dotted;
        e.opacity = 0.5;
        e.transform.rotation = 0.3;
        let s = shape_instance(&e, Theme::Light);
        assert_eq!(s.center, [60.0, 50.0]);
        assert_eq!(s.half, [50.0, 30.0]);
        assert_eq!(s.kind & 0xff, KIND_ELLIPSE);
        assert_eq!((s.kind >> 8) & 0xff, 2);
        assert_eq!(s.params, [0.3, 2.0, 0.0, 0.5]);
        // Sticky with transparent fill gets default color + no stroke
        let st = shape_instance(&el(ElementKind::Sticky, 0.0, 0.0), Theme::Light);
        assert_eq!(st.fill, STICKY_DEFAULT.0);
        assert!(st.kind & FLAG_NO_STROKE != 0);
    }

    #[test]
    fn editing_text_is_skipped_and_preview_drawn() {
        let els = vec![el(ElementKind::Text, 0.0, 0.0), el(ElementKind::Sticky, 300.0, 0.0)];
        let ov = Overlay { editing_text: Some(els[1].id), preview: Some(el(ElementKind::Rectangle, 600.0, 0.0)), ..Default::default() };
        let f = build(&els, &ov);
        assert_eq!(f.texts.len(), 1);
        assert_eq!(f.shapes.len(), 2, "sticky body + preview rect");
    }

    #[test]
    fn live_stroke_preview_replaces_its_store_element() {
        let mut stale = el(ElementKind::Freehand, 0.0, 0.0);
        stale.points = vec![Point { x: 0.0, y: 0.0 }, Point { x: 5.0, y: 5.0 }];
        let mut live = Element::new(stale.id, ElementKind::Freehand);
        live.stroke_width = 2.0;
        live.points = (0..200).map(|i| Point { x: 300.0 + i as f32, y: 300.0 }).collect();
        let ov = Overlay { preview: Some(live), ..Default::default() };
        let f = build(&[stale], &ov);
        assert!(!f.mesh.is_empty());
        let xs = f.mesh.verts.iter().map(|v| v.pos[0]);
        assert!(xs.fold(f32::MAX, f32::min) > 290.0, "stale store copy not drawn, preview is");
    }

    #[test]
    fn handles_are_constant_screen_size() {
        let sel = SelectionBox { id: None, rect: Rect { x: 0.0, y: 0.0, w: 100.0, h: 50.0 }, rotation: 0.0, show_handles: true };
        let ov = Overlay { selection: vec![sel.clone()], ..Default::default() };
        let f = build(&[], &ov);
        // outline + stem + 8 handles + rotate handle
        assert_eq!(f.shapes.len(), 11);
        assert_eq!(f.shapes[2].half, [HANDLE_PX * 0.5, HANDLE_PX * 0.5]);
        let hp2 = handle_positions(&sel, 2.0);
        assert_eq!(hp2[8], [50.0, -ROTATE_HANDLE_OFFSET_PX / 2.0]);
        let rotated = SelectionBox { rotation: std::f32::consts::FRAC_PI_2, ..sel };
        let hp = handle_positions(&rotated, 1.0);
        // top-left corner rotated 90° about center (50,25) → (75,-25)
        assert!((hp[0][0] - 75.0).abs() < 1e-3 && (hp[0][1] + 25.0).abs() < 1e-3);
    }

    #[test]
    fn grid_spacing_grows_when_zoomed_out() {
        let g1 = grid_instance(Rect { x: 0.0, y: 0.0, w: 100.0, h: 100.0 }, 1.0, Color([0; 4]));
        let g2 = grid_instance(Rect { x: 0.0, y: 0.0, w: 100.0, h: 100.0 }, 0.1, Color([0; 4]));
        assert_eq!(g1.params[1], GRID_SPACING);
        assert!(g2.params[1] * 0.1 >= GRID_MIN_PX);
    }

    #[test]
    fn remote_cursor_overlay() {
        let ov = Overlay {
            remote_cursors: vec![RemoteCursor { world: Point { x: 5.0, y: 5.0 }, color: Color([200, 0, 0, 255]), name: "Ann".into() }],
            show_grid: true,
            ..Default::default()
        };
        let f = build(&[], &ov);
        assert_eq!(f.texts.len(), 1);
        assert!(!f.mesh.is_empty());
        assert_eq!(f.shapes[0].kind, KIND_GRID);
        assert_eq!(f.layers.len(), 2);
    }

    #[test]
    fn stress_grid_has_few_layers_and_culls() {
        // 5,000 mixed, non-overlapping elements (like a dense real board) → O(1) layers.
        let kinds = [ElementKind::Rectangle, ElementKind::Arrow, ElementKind::Text, ElementKind::Sticky, ElementKind::Freehand];
        let els: Vec<Element> = (0..5000)
            .map(|i| {
                let k = kinds[i % kinds.len()];
                let mut e = el(k, (i % 71) as f32 * 120.0, (i / 71) as f32 * 100.0);
                e.transform.w = 70.0;
                e.transform.h = 60.0;
                if k == ElementKind::Freehand {
                    e.points = (0..40).map(|j| Point { x: j as f32 * 1.7, y: 30.0 + (j as f32 * 0.4).sin() * 25.0 }).collect();
                }
                e
            })
            .collect();
        let refs: Vec<&Element> = els.iter().collect();
        let c = Camera { width: 1000.0, height: 800.0, zoom: 0.1, ..Default::default() };
        let ov = Overlay::default();
        let scene = Scene { camera: &c, elements: &refs, overlay: &ov, background: Color([255; 4]) };
        let mut cache = PathCache::default();
        let mut out = FrameData::default();
        cache.begin_frame();
        let t = std::time::Instant::now();
        build_frame(&scene, &mut cache, &mut |s, f| estimate_width(s, f), &mut out);
        let cold = t.elapsed();
        cache.begin_frame();
        let t = std::time::Instant::now();
        build_frame(&scene, &mut cache, &mut |s, f| estimate_width(s, f), &mut out);
        let warm = t.elapsed();
        eprintln!("build 5000: cold {cold:?} warm {warm:?} layers {}", out.layers.len());
        assert!(out.layers.len() <= 3, "layers = {}", out.layers.len());
        assert_eq!(cache.misses, 0);
        // zoomed in: most elements are culled
        let c2 = Camera { width: 1000.0, height: 800.0, zoom: 1.0, ..Default::default() };
        let scene2 = Scene { camera: &c2, ..scene };
        build_frame(&scene2, &mut cache, &mut |s, f| estimate_width(s, f), &mut out);
        assert!(out.shapes.len() < 100);
    }

    #[test]
    fn theme_erasing_and_cursor_ink() {
        let mut ink = el(ElementKind::Rectangle, 0.0, 0.0);
        ink.stroke_color = DEFAULT_INK;
        let red = {
            let mut r = el(ElementKind::Ellipse, 200.0, 0.0);
            r.stroke_color = Color([224, 49, 49, 255]);
            r
        };
        let ov = Overlay {
            theme: Theme::Dark,
            erasing: vec![red.id],
            remote_cursors: vec![
                RemoteCursor { world: Point { x: 5.0, y: 500.0 }, color: Color([250, 176, 5, 255]), name: "Amber".into() },
                RemoteCursor { world: Point { x: 300.0, y: 500.0 }, color: Color([224, 49, 49, 255]), name: "Red".into() },
            ],
            ..Default::default()
        };
        let f = build(&[ink, red], &ov);
        assert_eq!(f.shapes[0].stroke, DARK_INK.0, "default ink flips on dark");
        assert_eq!(f.shapes[1].stroke, [224, 49, 49, 255], "other colors untouched");
        assert!((f.shapes[1].params[3] - ERASING_OPACITY).abs() < 1e-6, "erasing dims");
        assert_eq!(f.texts[0].color, DEFAULT_INK.0, "dark ink on amber pill");
        assert_eq!(f.texts[1].color, [255, 255, 255, 255], "white on red pill");
    }

    #[test]
    fn peer_palette_ink_matches_spec() {
        let pal = [[224, 49, 49], [11, 114, 133], [250, 176, 5], [112, 72, 232], [130, 201, 30], [214, 51, 108], [25, 113, 194], [253, 126, 20], [43, 122, 57], [174, 62, 201], [77, 171, 247], [141, 90, 43]];
        for (i, c) in pal.iter().enumerate() {
            let dark = ink_for(Color([c[0], c[1], c[2], 255])) == DEFAULT_INK;
            assert_eq!(dark, [2, 4, 7, 10].contains(&i), "palette index {i}");
        }
    }
}
