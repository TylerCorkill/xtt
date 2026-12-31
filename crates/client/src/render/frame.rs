//! CPU frame building: turns a [`Scene`] into GPU-ready arrays (shape instances, path triangles,
//! text items) grouped into paint-order-preserving layers. No GPU types here → unit-testable.
//!
//! A frame has two parts:
//! * [`Content`]: the document elements, culled to a rect the caller picks (the renderer uses
//!   an overscanned view). Geometry is in world space, so the renderer keeps it across frames
//!   in which only the camera moved.
//! * [`OverlayData`]: grid, selection, hover, marquee and remote cursors. Small, partly sized in
//!   screen px, rebuilt every rendered frame and drawn last.
//!
//! Batching: every element belongs to one pipeline (shapes < paths < text, drawn in that order
//! inside a layer). An element is pushed to a later layer only if it overlaps an earlier element
//! that would otherwise be painted above it. Boards with little overlap render in ~3 draw calls
//! for all elements + 3 for the overlay, regardless of element count.

use crate::tools::pins;
use super::paths::{self, Mesh, PathCache};
use super::cells;
use super::lines;
use super::sections;
use super::turned::{self, Outline};
use super::style::*;
use super::text::text_sig;
use super::{Scene, SelectionBox};
use crate::camera::Camera;
use crate::idmap::{IdMap, IdSet};
use bytemuck::{Pod, Zeroable};
use std::ops::Range;
use std::borrow::Cow;
use std::rc::Rc;
use xtt_doc::shape_text::line_boxes;
use xtt_doc::geom::{LabelAlign, arrow_label, label_box, one_line, outside_label_area, round_rect_radius};
use xtt_doc::shapes::{self, Band, Label};
use xtt_doc::{Color, Element, ElementId, ElementKind, StrokeStyle};
use xtt_protocol::Rect;

/// Centred text that must not wrap is laid out in a box this wide either side of its middle.
const UNWRAPPED: f32 = 5.0e4;

pub const KIND_RECT: u32 = 0;
pub const KIND_ELLIPSE: u32 = 1;
pub const KIND_DIAMOND: u32 = 2;
pub const KIND_STICKY: u32 = 3;
pub const KIND_GRID: u32 = 4;
/// Flag bit (in `kind`, bit 16): skip stroke.
pub const FLAG_NO_STROKE: u32 = 1 << 16;
/// Remote-selection outlines of library shapes drawn along their paths, per frame.
pub(crate) const MAX_SHAPE_OUTLINES: usize = 300;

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
    Right,
}

/// A text to draw. The string itself isn't copied: it was handed to [`TextSink::shape`] while
/// the frame was built, and `sig` says when it has to be shaped again.
#[derive(Clone, Debug, PartialEq)]
pub struct TextItem {
    /// Cache key (element id or label hash).
    pub key: u128,
    /// Shaping signature (see [`text_sig`]).
    pub sig: u64,
    /// World-space top-left of the layout box.
    pub x: f32,
    pub y: f32,
    pub font_size: f32,
    /// Wrap width in world units (None = no wrapping).
    pub wrap: Option<f32>,
    pub align: Align,
    /// Vertically center inside a box of this world height starting at `y`. Taller text
    /// overflows evenly above and below.
    pub vcenter: Option<f32>,
    /// A single line in a box this wide (world units) from `x`: `align` places it there, and a
    /// longer one starts at `x` and is cut at the box's end. `wrap` is then None.
    pub line: Option<f32>,
    pub color: [u8; 4],
    /// World `[x, y, w, h]` outside which the text is cut off (None: it isn't).
    pub clip: Option<[f32; 4]>,
}

/// Text measurement + shaping used while building a frame.
pub trait TextSink {
    /// Width (world units) of a single line of `text` at `font_size`.
    fn measure(&mut self, text: &str, font_size: f32) -> f32;
    /// Make sure `item` (whose content is `text`) is shaped. Cheap when `item.sig` is unchanged.
    fn shape(&mut self, item: &TextItem, text: &str);
    /// `(left, width)` of each line `item` is drawn as, `left` from `item.x`. Call after
    /// [`TextSink::shape`].
    fn line_spans(&mut self, item: &TextItem, text: &str) -> Vec<(f32, f32)>;
    /// The glyph outlines of one line of `text`, for a turned title. Without a font: a block
    /// per character.
    fn outline(&mut self, text: &str) -> Rc<Outline> {
        Rc::new(turned::blocks(text))
    }
}

/// [`TextSink`] without a font: widths are estimated and nothing is shaped (tests).
pub struct EstimateText;

impl TextSink for EstimateText {
    fn measure(&mut self, text: &str, font_size: f32) -> f32 {
        estimate_width(text, font_size)
    }
    fn shape(&mut self, _: &TextItem, _: &str) {}
    fn line_spans(&mut self, item: &TextItem, text: &str) -> Vec<(f32, f32)> {
        let max = item.wrap.map_or(f32::INFINITY, |w| w / item.font_size);
        let lines = text.split('\n').flat_map(|l| {
            if max.is_finite() { xtt_doc::geom::wrap_words(l, max) } else { vec![l.to_string()] }
        });
        lines
            .map(|l| {
                let w = estimate_width(&l, item.font_size);
                let free = item.wrap.map_or(0.0, |wrap| wrap - w);
                let left = match item.align {
                    Align::Left => 0.0,
                    Align::Center => free / 2.0,
                    Align::Right => free,
                };
                (left, w)
            })
            .collect()
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Layer {
    pub shapes: Range<u32>,
    pub indices: Range<u32>,
    pub texts: Range<usize>,
}

/// Document elements of a frame, in paint-order layers.
#[derive(Default)]
pub struct Content {
    pub shapes: Vec<ShapeInstance>,
    pub mesh: Mesh,
    pub texts: Vec<TextItem>,
    pub layers: Vec<Layer>,
    /// Elements built (after culling).
    pub elements: u32,
}

impl Content {
    pub fn clear(&mut self) {
        self.shapes.clear();
        self.mesh.verts.clear();
        self.mesh.indices.clear();
        self.texts.clear();
        self.layers.clear();
        self.elements = 0;
    }
}

/// Grid + overlay of a frame: drawn as one final layer (grid first, beneath everything).
#[derive(Default)]
pub struct OverlayData {
    pub grid: Option<ShapeInstance>,
    pub shapes: Vec<ShapeInstance>,
    /// Indices start at 0 (relative to this mesh's own vertices).
    pub mesh: Mesh,
    /// How many of `mesh`'s indices (the first ones) are drawn beneath `shapes`: the preview
    /// and library shapes' outlines, so handles and attach dots sit on top of them.
    pub mesh_under: u32,
    pub texts: Vec<TextItem>,
}

impl OverlayData {
    pub fn clear(&mut self) {
        self.grid = None;
        self.shapes.clear();
        self.mesh.verts.clear();
        self.mesh.indices.clear();
        self.mesh_under = 0;
        self.texts.clear();
    }
}

#[derive(Default)]
pub struct FrameData {
    pub content: Content,
    pub overlay: OverlayData,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Pipe {
    Shape = 0,
    Path = 1,
    Text = 2,
}

/// A library shape is drawn from its catalogue paths; a `Shape` with an unknown id is a
/// rectangle like the built-in one.
pub fn pipe_of(el: &Element) -> Pipe {
    if shapes::of(el).is_some() {
        return Pipe::Path;
    }
    match el.kind {
        ElementKind::Rectangle
        | ElementKind::RoundedRectangle
        | ElementKind::Ellipse
        | ElementKind::Diamond
        | ElementKind::Sticky
        | ElementKind::Shape => Pipe::Shape,
        ElementKind::Line | ElementKind::Arrow | ElementKind::Freehand => Pipe::Path,
        ElementKind::Text => Pipe::Text,
    }
}

/// Axis-aligned world bounds of everything the renderer may draw for an element: rotation,
/// stroke, polyline points + arrowheads, freehand width, sticky shadow and text overflow.
/// The store indexes elements by this box, so culling never drops something still on screen.
pub fn element_aabb(el: &Element) -> Rect {
    let t = &el.transform;
    let sw = el.stroke_width.max(0.0);
    // A heavy line is drawn twice as wide.
    let heavy = if shapes::of(el).is_some_and(|d| !d.heavy.is_empty()) { sw * 0.5 } else { 0.0 };
    let pad = sw * 0.5 + heavy + 1.0 + if el.kind == ElementKind::Sticky { 12.0 } else { 0.0 };
    let (w, h) = (t.w.abs(), t.h.abs());
    let (cx, cy) = (t.x + t.w * 0.5, t.y + t.h * 0.5);
    let (s, c) = t.rotation.sin_cos();
    let hw = (w * c.abs() + h * s.abs()) * 0.5 + pad;
    let hh = (w * s.abs() + h * c.abs()) * 0.5 + pad;
    let mut r = Rect { x: cx - hw, y: cy - hh, w: hw * 2.0, h: hh * 2.0 };
    match el.kind {
        ElementKind::Text => {
            // Text isn't rotated by the renderer and may overflow its box: estimate its extent.
            let max_chars = el.text.lines().map(|l| l.chars().count()).max().unwrap_or(0) as f32;
            let est_w = if t.w > 1.0 { t.w } else { max_chars * el.font_size * 0.62 };
            let n_lines = el.text.lines().count().max(1) as f32;
            let wrapped = if t.w > 1.0 { (max_chars * el.font_size * 0.55 / t.w).ceil().max(1.0) } else { 1.0 };
            let est_h = n_lines * wrapped * el.font_size * LINE_HEIGHT;
            r = Rect { x: t.x - pad, y: t.y - pad, w: est_w.max(t.w) + 2.0 * pad, h: est_h.max(t.h) + 2.0 * pad };
        }
        k if k.has_label() && !el.text.is_empty() => {
            // The label is drawn upright and may overflow the shape (rotated, or too small).
            if let Some(l) = label_rect(el) {
                r = rect_union(r, l);
            }
        }
        ElementKind::Line | ElementKind::Arrow | ElementKind::Freehand if !el.points.is_empty() => {
            // Points may lie outside the transform box; `bounds()` covers them + arrowheads.
            let (a, b) = el.bounds();
            let extra = 1.0 + if el.kind == ElementKind::Freehand { sw * 0.5 + 1.0 } else { 0.0 };
            r = rect_union(r, Rect { x: a.x - extra, y: a.y - extra, w: b.x - a.x + 2.0 * extra, h: b.y - a.y + 2.0 * extra });
        }
        _ => {}
    }
    // Clickable even when empty, and upright, so it may stick out of a turned shape.
    if let Some((o, s)) = outside_label_area(el) {
        r = rect_union(r, Rect { x: o.x, y: o.y, w: s.x, h: s.y });
    }
    r
}

/// The placement of a library shape's label when it isn't centred: top left or below.
fn top_anchored(el: &Element) -> Option<Label> {
    shapes::of(el).map(|d| d.label).filter(|l| matches!(l, Label::TopLeft(_) | Label::Below))
}

/// Estimated world extent of a shape's label: its [`label_box`], grown (as the renderer
/// places the text: about the centre, or downwards) to the estimated height of the wrapped text.
pub fn label_rect(el: &Element) -> Option<Rect> {
    // Text in sections or cells is cut off inside the box.
    if shapes::has_sections(el) || shapes::of(el).is_some_and(|d| d.cells.is_some()) {
        let t = &el.transform;
        return Some(Rect { x: t.x.min(t.x + t.w), y: t.y.min(t.y + t.h), w: t.w.abs(), h: t.h.abs() });
    }
    if el.kind == ElementKind::Arrow && el.text.trim().is_empty() {
        return None;
    }
    if shapes::of(el).is_some_and(|d| d.line_areas.is_some()) {
        return line_boxes(el)
            .into_iter()
            .map(|b| Rect { x: b.origin.x, y: b.origin.y, w: b.size.x, h: b.size.y })
            .reduce(rect_union);
    }
    // A turned title is a mesh inside its shape.
    if turned::is_turned(el) {
        return None;
    }
    let (o, s) = label_box(el)?;
    let band = shapes::of(el).map_or(Band::None, |d| d.band);
    // A tight area's one line runs on past it, centred.
    if band == Band::Tight {
        let w = s.x.max(estimate_width(&one_line(&el.text), el.font_size.max(0.1)));
        return Some(Rect { x: o.x + (s.x - w) / 2.0, y: o.y, w, h: s.y });
    }
    // An arrow's box already fits its wrapped lines; a band's one line is cut to its box.
    if el.kind == ElementKind::Arrow || band != Band::None {
        return Some(Rect { x: o.x, y: o.y, w: s.x, h: s.y });
    }
    let fs = el.font_size.max(0.1);
    let lines: f32 = el.text.split('\n').map(|l| (l.chars().count() as f32 * fs * 0.55 / s.x).ceil().max(1.0)).sum();
    let h = (lines * fs * LINE_HEIGHT).max(s.y);
    let y = if top_anchored(el).is_some() || shapes::of(el).is_some_and(|d| d.label_top) { o.y } else { o.y + (s.y - h) * 0.5 };
    Some(Rect { x: o.x, y, w: s.x, h })
}

fn rect_union(a: Rect, b: Rect) -> Rect {
    let (x0, y0) = (a.x.min(b.x), a.y.min(b.y));
    let (x1, y1) = ((a.x + a.w).max(b.x + b.w), (a.y + a.h).max(b.y + b.h));
    Rect { x: x0, y: y0, w: x1 - x0, h: y1 - y0 }
}

pub fn intersects(a: &Rect, b: &Rect) -> bool {
    a.x <= b.x + b.w && b.x <= a.x + a.w && a.y <= b.y + b.h && b.y <= a.y + a.h
}

/// Is `inner` fully inside `outer`?
pub fn contains(outer: &Rect, inner: &Rect) -> bool {
    inner.x >= outer.x && inner.y >= outer.y && inner.x + inner.w <= outer.x + outer.w && inner.y + inner.h <= outer.y + outer.h
}

/// `r` grown by `frac` of its size on each side.
pub fn overscan(r: Rect, frac: f32) -> Rect {
    let (dx, dy) = (r.w.abs() * frac, r.h.abs() * frac);
    Rect { x: r.x - dx, y: r.y - dy, w: r.w + 2.0 * dx, h: r.h + 2.0 * dy }
}

/// Input to [`assign_layers`]: element bounds + pipeline. Stickies and labelled shapes also
/// occupy the text pipe (over their inner rect `text_rect`).
#[derive(Clone, Copy, Debug)]
pub struct LayerItem {
    pub rect: Rect,
    pub pipe: Pipe,
    pub text_rect: Option<Rect>,
}

/// Buffers for [`assign_layers_into`], kept between frames so building doesn't allocate.
#[derive(Default)]
pub struct LayerScratch {
    spans: Vec<(usize, usize, usize, usize)>,
    start: Vec<u32>,
    fill: Vec<u32>,
    list: Vec<u32>,
    /// `stamp[j] == epoch` ⇔ item j was already tested against the current item.
    stamp: Vec<u32>,
    epoch: u32,
    pub layers: Vec<u32>,
}

/// Assign each item a layer index so that drawing layers in order, and within a layer
/// pipelines in `Pipe` order, preserves paint order for every overlapping pair.
pub fn assign_layers(items: &[LayerItem], area: Rect) -> Vec<u32> {
    let mut s = LayerScratch::default();
    assign_layers_into(items, area, &mut s);
    s.layers
}

/// [`assign_layers`] into `s.layers`, reusing `s`'s buffers.
///
/// Broad phase: uniform grid over `area` (sized to the item count) built with a counting sort
/// into flat arrays; narrow phase: exact AABB intersection, each pair tested once even when the
/// items share several cells. O(n · items-per-cell). Items should be culled to `area` first
/// (outside parts are clamped to border cells).
pub fn assign_layers_into(items: &[LayerItem], area: Rect, s: &mut LayerScratch) {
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
        Some(t) => rect_union(it.rect, *t),
    };
    s.spans.clear();
    s.spans.extend(items.iter().map(|it| span(&reg(it))));
    // counting sort: cell → item indices (ascending)
    s.start.clear();
    s.start.resize(g * g + 1, 0);
    for &(x0, x1, y0, y1) in &s.spans {
        for y in y0..=y1 {
            for x in x0..=x1 {
                s.start[y * g + x + 1] += 1;
            }
        }
    }
    for c in 0..g * g {
        s.start[c + 1] += s.start[c];
    }
    s.fill.clear();
    s.fill.extend_from_slice(&s.start);
    s.list.clear();
    s.list.resize(s.start[g * g] as usize, 0);
    for (i, &(x0, x1, y0, y1)) in s.spans.iter().enumerate() {
        for y in y0..=y1 {
            for x in x0..=x1 {
                let c = y * g + x;
                s.list[s.fill[c] as usize] = i as u32;
                s.fill[c] += 1;
            }
        }
    }
    if s.stamp.len() < n || s.epoch.checked_add(n as u32 + 1).is_none() {
        s.stamp.clear();
        s.stamp.resize(n, 0);
        s.epoch = 0;
    }

    s.layers.clear();
    s.layers.resize(n, 0);
    for (i, it) in items.iter().enumerate() {
        s.epoch += 1;
        let epoch = s.epoch;
        let p = it.pipe;
        let (x0, x1, y0, y1) = span(&it.rect);
        let mut layer = 0u32;
        for y in y0..=y1 {
            for x in x0..=x1 {
                let c = y * g + x;
                for &j in &s.list[s.start[c] as usize..s.start[c + 1] as usize] {
                    let j = j as usize;
                    if j >= i {
                        break; // lists are ascending; only earlier items matter
                    }
                    if s.stamp[j] == epoch {
                        continue;
                    }
                    s.stamp[j] = epoch;
                    let o = &items[j];
                    if intersects(&it.rect, &o.rect) {
                        layer = layer.max(s.layers[j] + (o.pipe > p) as u32);
                    }
                    if let Some(tr) = &o.text_rect
                        && intersects(&it.rect, tr)
                    {
                        layer = layer.max(s.layers[j] + (Pipe::Text > p) as u32);
                    }
                }
            }
        }
        s.layers[i] = layer;
    }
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
        // A shape the renderer has no outline for draws as a rectangle.
        ElementKind::Rectangle | ElementKind::Shape => (KIND_RECT, RECT_CORNER_RADIUS.min(w.min(h) * 0.25), theme.color(el.fill_color), 0),
        ElementKind::RoundedRectangle => (KIND_RECT, round_rect_radius(w, h), theme.color(el.fill_color), 0),
        ElementKind::Ellipse => (KIND_ELLIPSE, 0.0, theme.color(el.fill_color), 0),
        ElementKind::Diamond => (KIND_DIAMOND, 0.0, theme.color(el.fill_color), 0),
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
        stroke: theme.color(el.stroke_color).0,
        _pad: 0,
    }
}

/// Text item for an arrow's label, and its wrapped lines: the box and breaks come from
/// `xtt-doc`, so the board, hit testing and the editor agree.
fn arrow_text(el: &Element, version: u64, theme: Theme) -> Option<(TextItem, String)> {
    if el.text.trim().is_empty() {
        return None;
    }
    let l = arrow_label(el)?;
    let align = match l.align_x {
        LabelAlign::Start => Align::Left,
        LabelAlign::Middle => Align::Center,
        LabelAlign::End => Align::Right,
    };
    let text = l.lines.join("\n");
    let wrap = Some(l.size.x);
    let item = TextItem {
        key: el.id.0.as_u128(),
        sig: text_sig(&text, version, el.font_size, wrap, align),
        x: l.origin.x,
        y: l.origin.y,
        font_size: el.font_size,
        wrap,
        align,
        vcenter: None,
        line: None,
        color: paths::with_opacity(theme.color(el.stroke_color), el.opacity),
        clip: None,
    };
    Some((item, text))
}

/// Shape and queue the label of arrow `el`, if it has one.
fn push_arrow_text(el: &Element, version: u64, theme: Theme, text: &mut dyn TextSink, out: &mut Vec<TextItem>) {
    if let Some((item, lines)) = arrow_text(el, version, theme) {
        text.shape(&item, &lines);
        out.push(item);
    }
}

/// Text item for a Text/Sticky element or a shape's label. `version` is its store version
/// (0 = unknown).
fn text_item(el: &Element, version: u64, theme: Theme) -> Option<TextItem> {
    if el.text.is_empty() || turned::is_turned(el) {
        return None;
    }
    let t = &el.transform;
    let key = el.id.0.as_u128();
    let def = shapes::of(el);
    let band = def.is_some_and(|d| d.band != Band::None);
    let tight = def.is_some_and(|d| d.band == Band::Tight);
    let mut line = None;
    let (x, y, wrap, align, vcenter, color) = match el.kind {
        ElementKind::Text => {
            (t.x, t.y, (t.w > 1.0).then_some(t.w), Align::Left, None, paths::with_opacity(theme.color(el.stroke_color), el.opacity))
        }
        ElementKind::Sticky => (
            t.x + STICKY_PADDING,
            t.y + STICKY_PADDING,
            Some((t.w - 2.0 * STICKY_PADDING).max(1.0)),
            Align::Center,
            Some((t.h - 2.0 * STICKY_PADDING).max(0.0)),
            paths::with_opacity(STICKY_TEXT, el.opacity),
        ),
        _ => {
            let (o, s) = label_box(el)?;
            let (align, vcenter) = match top_anchored(el) {
                Some(Label::TopLeft(_)) => (Align::Left, None),
                Some(_) => (Align::Center, None),
                None if def.is_some_and(|d| d.label_top) => (Align::Center, None),
                None if def.is_some_and(|d| d.label_left) => (Align::Left, Some(s.y)),
                None => (Align::Center, Some(s.y)),
            };
            line = (band && !tight).then_some(s.x);
            // A tight area's line and a lifeline's text are never cut or wrapped: they are
            // centred in a very wide box.
            let (x, wrap) = if tight || def.is_some_and(|d| d.lifeline) {
                (o.x + s.x / 2.0 - UNWRAPPED, Some(2.0 * UNWRAPPED))
            } else {
                (o.x, (!band).then_some(s.x))
            };
            (x, o.y, wrap, align, vcenter, paths::with_opacity(theme.color(el.stroke_color), el.opacity))
        }
    };
    let sig = text_sig(&el.text, version, el.font_size, wrap, align);
    Some(TextItem { key, sig, x, y, font_size: el.font_size, wrap, align, vcenter, line, color, clip: None })
}

/// The string shaped for `el`'s [`text_item`].
fn drawn_text<'a>(el: &'a Element) -> Cow<'a, str> {
    let band = shapes::of(el).is_some_and(|d| d.band != Band::None);
    if band { Cow::Owned(one_line(&el.text)) } else { Cow::Borrowed(&el.text) }
}

/// Build the element part of a frame from the elements whose visual bounds meet `cull`.
/// `path_cache.begin_frame*()` is called by the caller.
pub fn build_content(
    scene: &Scene,
    cull: Rect,
    tol_bucket: i32,
    cache: &mut PathCache,
    text: &mut dyn TextSink,
    scratch: &mut LayerScratch,
    out: &mut Content,
) {
    out.clear();
    let ov = scene.overlay;
    let theme = ov.theme;
    let src = scene.source;
    let visible = src.query(cull);
    // Elements about to be erased are drawn dimmed (few → cheap clones).
    let (dimmed, dim_of): (Vec<Element>, IdMap<ElementId, usize>) = if ov.erasing.is_empty() {
        Default::default()
    } else {
        let erasing: IdSet<ElementId> = ov.erasing.iter().copied().collect();
        let dimmed: Vec<Element> = visible
            .iter()
            .filter(|v| erasing.contains(&v.el.id))
            .map(|v| {
                let mut c = v.el.clone();
                c.opacity *= ERASING_OPACITY;
                c
            })
            .collect();
        let idx = dimmed.iter().enumerate().map(|(i, e)| (e.id, i)).collect();
        (dimmed, idx)
    };

    // (element, store version). The preview (a stroke being drawn) replaces the store element
    // with the same id; it's drawn by the overlay, so the content can stay cached meanwhile.
    let preview_id = ov.preview.as_ref().map(|p| p.id);
    let mut els: Vec<(&Element, u64)> = Vec::with_capacity(visible.len());
    let mut items: Vec<LayerItem> = Vec::with_capacity(visible.len());
    for v in visible.iter().filter(|v| Some(v.el.id) != preview_id) {
        let e = if dim_of.is_empty() { v.el } else { dim_of.get(&v.el.id).map_or(v.el, |&i| &dimmed[i]) };
        let (rect, v) = (v.aabb, v.version);
        let text_rect = if e.kind == ElementKind::Sticky {
            let t = &e.transform;
            Some(Rect { x: t.x + STICKY_PADDING, y: t.y + STICKY_PADDING, w: (t.w - 2.0 * STICKY_PADDING).max(0.0), h: (t.h - 2.0 * STICKY_PADDING).max(0.0) })
        } else if e.text.is_empty() {
            None
        } else {
            label_rect(e)
        };
        els.push((e, v));
        items.push(LayerItem { rect, pipe: pipe_of(e), text_rect });
    }
    out.elements = els.len() as u32;

    // --- layering ---
    assign_layers_into(&items, cull, scratch);
    let layer_of = &scratch.layers;
    let n_layers = layer_of.iter().copied().max().map_or(0, |m| m + 1) as usize;
    let mut order: Vec<usize> = (0..els.len()).collect();
    order.sort_by_key(|&i| layer_of[i]); // stable → preserves paint order within a layer

    let mut idx = 0;
    for layer in 0..n_layers {
        let start = idx;
        while idx < order.len() && layer_of[order[idx]] as usize == layer {
            idx += 1;
        }
        let members = &order[start..idx];
        let s0 = out.shapes.len() as u32;
        let i0 = out.mesh.indices.len() as u32;
        let t0 = out.texts.len();
        for &i in members {
            let e = els[i].0;
            if pipe_of(e) == Pipe::Shape {
                out.shapes.push(shape_instance(e, theme));
            }
        }
        for &i in members {
            let (e, v) = els[i];
            if pipe_of(e) == Pipe::Path {
                let m = cache.get(e, v, tol_bucket, theme);
                out.mesh.extend(m);
                // Dividers aren't in the cached mesh: they are hidden while the text is edited.
                if ov.editing_text != Some(e.id) {
                    sections::dividers(&mut out.mesh, e, theme, paths::tol_of_bucket(tol_bucket));
                    turned::title(&mut out.mesh, e, v, tol_bucket, theme, cache, text);
                }
                // A grid's columns stay while its text is edited.
                lines::dividers(&mut out.mesh, e, theme, paths::tol_of_bucket(tol_bucket));
            }
        }
        for &i in members {
            let (e, v) = els[i];
            if e.kind == ElementKind::Arrow && ov.editing_text != Some(e.id) {
                push_arrow_text(e, v, theme, text, &mut out.texts);
            }
            if (matches!(e.kind, ElementKind::Text | ElementKind::Sticky) || (e.kind.has_label() && !e.text.is_empty()))
                && ov.editing_text != Some(e.id)
            {
                if shapes::has_sections(e) {
                    sections::texts(e, v, theme, text, &mut out.texts, &mut out.mesh);
                } else if shapes::of(e).is_some_and(|d| d.cells.is_some()) {
                    cells::texts(e, v, theme, text, &mut out.texts);
                } else if shapes::of(e).is_some_and(|d| d.line_areas.is_some()) {
                    lines::texts(e, v, theme, text, &mut out.texts);
                } else if let Some(t) = text_item(e, v, theme) {
                    let drawn = drawn_text(e);
                    text.shape(&t, &drawn);
                    sections::underline_label(e, &t, &drawn, text, &mut out.mesh);
                    out.texts.push(t);
                }
            }
        }
        out.layers.push(Layer { shapes: s0..out.shapes.len() as u32, indices: i0..out.mesh.indices.len() as u32, texts: t0..out.texts.len() });
    }
}

/// Build the grid + overlay for the scene's camera.
pub fn build_overlay(scene: &Scene, cache: &mut PathCache, text: &mut dyn TextSink, out: &mut OverlayData) {
    out.clear();
    let ov = scene.overlay;
    let cam = scene.camera;
    let zoom = cam.zoom.max(1e-4);
    let pal = ov.theme.palette();
    let accent = pal.accent;
    if ov.show_grid {
        out.grid = Some(grid_instance(cam.view_rect(), zoom, pal.grid_dot));
    }
    let src = scene.source;

    // The element being drawn (live pen stroke), on top of the content. It changes every
    // frame while the content doesn't, so it lives here rather than in the cached content.
    if let Some(p) = &ov.preview {
        match pipe_of(p) {
            Pipe::Shape => out.shapes.push(shape_instance(p, ov.theme)),
            Pipe::Path => {
                let (bucket, _) = paths::tolerance_for_zoom(zoom * cam.dpr.max(0.5));
                out.mesh.extend(cache.get_live(p, bucket, ov.theme));
                // An arrow previewed in pick mode keeps its label.
                if p.kind == ElementKind::Arrow {
                    push_arrow_text(p, 0, ov.theme, text, &mut out.texts);
                }
            }
            Pipe::Text => {
                if let Some(t) = text_item(p, 0, ov.theme) {
                    text.shape(&t, &drawn_text(p));
                    out.texts.push(t);
                }
            }
        }
    }

    cache.begin_outlines();
    let view = cam.view_rect();
    let mut shape_outlines = 0;
    for (id, color) in &ov.remote_selections {
        if let Some(e) = src.get(*id)
            && outline_in_view(e, zoom, view, REMOTE_SEL_STROKE_PX + REMOTE_SEL_OFFSET_PX)
        {
            if shapes::of(e).is_some() {
                shape_outlines += 1;
            }
            // Peers may select thousands: past the cap, a library shape gets its box.
            if shape_outlines > MAX_SHAPE_OUTLINES {
                out.shapes.push(element_outline(e, zoom, *color, REMOTE_SEL_STROKE_PX, REMOTE_SEL_OFFSET_PX));
            } else {
                push_outline(out, cache, e, cam, *color, REMOTE_SEL_STROKE_PX, REMOTE_SEL_OFFSET_PX);
            }
        }
    }
    if let Some(e) = ov.hover.and_then(|h| src.get(h)) {
        push_outline(out, cache, e, cam, with_alpha(accent, HOVER_ALPHA), HOVER_STROKE_PX, 1.0);
    }
    let attach = ov.attach.and_then(|a| src.get(a.id).map(|e| (a, e)));
    if let Some((_, e)) = attach {
        push_outline(out, cache, e, cam, accent, ATTACH_STROKE_PX, 1.0);
    }
    cache.end_outlines();
    out.mesh_under = out.mesh.indices.len() as u32;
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
            let stem = ShapeInstance {
                center: stem_c,
                half: [0.5 / zoom, stem_len * 0.5],
                params: [sel.rotation, 0.0, 0.0, 1.0],
                kind: KIND_RECT | FLAG_NO_STROKE,
                fill: accent.0,
                stroke: [0; 4],
                _pad: 0,
            };
            if sel.rotate_handle {
                out.shapes.push(stem);
            }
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
            if sel.rotate_handle {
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
    }

    for [a, b] in &ov.segments {
        // The slack is for float error at exactly the minimum length.
        if (a.x - b.x).hypot(a.y - b.y) * zoom < SEGMENT_HANDLE_MIN_PX - 1e-3 {
            continue;
        }
        let r = SEGMENT_HANDLE_PX * 0.5 / zoom;
        out.shapes.push(ShapeInstance {
            center: [(a.x + b.x) * 0.5, (a.y + b.y) * 0.5],
            half: [r, r],
            params: [0.0, SELECTION_STROKE_PX / zoom, 0.0, 1.0],
            kind: KIND_ELLIPSE,
            fill: pal.handle_fill.0,
            stroke: accent.0,
            _pad: 0,
        });
    }

    if let Some([a, b]) = ov.chosen_segment {
        let r = SEGMENT_HANDLE_PX * 0.5 / zoom;
        out.shapes.push(ShapeInstance {
            center: [(a.x + b.x) * 0.5, (a.y + b.y) * 0.5],
            half: [r, r],
            params: [0.0, SELECTION_STROKE_PX / zoom, 0.0, 1.0],
            kind: KIND_ELLIPSE,
            fill: accent.0,
            stroke: accent.0,
            _pad: 0,
        });
    }

    // The selected arrow's end handles, above the segment handles: an end wins.
    for (i, p) in ov.ends.iter().flatten().enumerate() {
        let r = END_HANDLE_PX * 0.5 / zoom;
        let focused = ov.focused_end == Some(i);
        if focused {
            let ring = END_RING_RADIUS_PX / zoom;
            out.shapes.push(ShapeInstance {
                center: [p.x, p.y],
                half: [ring, ring],
                params: [0.0, SELECTION_STROKE_PX / zoom, 0.0, 1.0],
                kind: KIND_ELLIPSE,
                fill: [0; 4],
                stroke: accent.0,
                _pad: 0,
            });
        }
        out.shapes.push(ShapeInstance {
            center: [p.x, p.y],
            half: [r, r],
            params: [0.0, SELECTION_STROKE_PX / zoom, 0.0, 1.0],
            kind: KIND_ELLIPSE,
            fill: if focused { accent.0 } else { pal.handle_fill.0 },
            stroke: accent.0,
            _pad: 0,
        });
    }

    // Above the handles: the end being dragged sits on the point it snaps to.
    if let Some((a, e)) = attach.filter(|a| a.0.dots) {
        let r = ATTACH_DOT_RADIUS_PX / zoom;
        for (i, p) in pins::dots(e, &e.transform, zoom).into_iter().flatten().enumerate() {
            out.shapes.push(ShapeInstance {
                center: [p.x, p.y],
                half: [r, r],
                params: [0.0, ATTACH_STROKE_PX / zoom, 0.0, 1.0],
                kind: KIND_ELLIPSE,
                fill: if a.snap == Some(i) { accent.0 } else { ov.theme.background().0 },
                stroke: accent.0,
                _pad: 0,
            });
        }
    }

    // Remote cursors: arrow glyph (path pipe) + pill (shape pipe) + name (text pipe).
    let inv = 1.0 / zoom;
    for rc in &ov.remote_cursors {
        let (outline, fill) = cache.cursor_mesh(&CURSOR_SHAPE);
        paths::extend_transformed(&mut out.mesh, outline, rc.world, inv, None);
        paths::extend_transformed(&mut out.mesh, fill, rc.world, inv, Some(rc.color.0));
        if !rc.name.is_empty() {
            let font = CURSOR_LABEL_FONT_PX * inv;
            let tw = text.measure(&rc.name, font);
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
            let sig = text_sig(&rc.name, 0, font, None, Align::Left);
            let item = TextItem {
                key: (1u128 << 127) | text_sig(&rc.name, 0, 0.0, None, Align::Left) as u128,
                sig,
                x: x + CURSOR_LABEL_PAD_PX * inv,
                y,
                font_size: font,
                wrap: None,
                align: Align::Left,
                vcenter: Some(h),
                line: None,
                color: ink_for(rc.color).0,
                clip: None,
            };
            text.shape(&item, &rc.name);
            out.texts.push(item);
        }
    }
}

/// Build a whole frame culled to the view (tests, one-off renders).
/// `path_cache.begin_frame()` is called by the caller.
pub fn build_frame(scene: &Scene, cache: &mut PathCache, text: &mut dyn TextSink, out: &mut FrameData) {
    let cam = scene.camera;
    let (tol_bucket, _) = paths::tolerance_for_zoom(cam.zoom.max(1e-4) * cam.dpr.max(0.5));
    build_content(scene, cam.view_rect(), tol_bucket, cache, text, &mut LayerScratch::default(), &mut out.content);
    build_overlay(scene, cache, text, &mut out.overlay);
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

/// Whether the outline of `el`, up to `reach_px` outside it, may show in `view`: the circle
/// round its box, so no labels or paths are measured.
fn outline_in_view(el: &Element, zoom: f32, view: Rect, reach_px: f32) -> bool {
    let t = &el.transform;
    let r = t.w.hypot(t.h) * 0.5 + el.stroke_width.max(0.0) + reach_px / zoom;
    let (cx, cy) = (t.x + t.w * 0.5, t.y + t.h * 0.5);
    intersects(&Rect { x: cx - r, y: cy - r, w: r * 2.0, h: r * 2.0 }, &view)
}

/// Draw [`element_outline`], or for a library shape a mesh along its catalogue outline.
fn push_outline(out: &mut OverlayData, cache: &mut PathCache, el: &Element, cam: &Camera, color: Color, px: f32, offset_px: f32) {
    let zoom = cam.zoom.max(1e-4);
    let Some(def) = shapes::of(el) else {
        out.shapes.push(element_outline(el, zoom, color, px, offset_px));
        return;
    };
    let (bucket, _) = paths::tolerance_for_zoom(zoom * cam.dpr.max(0.5));
    let grow = el.stroke_width.max(0.0) * 0.5 + offset_px / zoom;
    out.mesh.extend(cache.outline(def, el, grow, px / zoom, color.0, bucket));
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
        ElementKind::RoundedRectangle => (KIND_RECT, round_rect_radius(t.w, t.h) + grow),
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

/// Rough text width estimate (world units) used when no font measurer is available.
pub fn estimate_width(text: &str, font_size: f32) -> f32 {
    text.chars().count() as f32 * font_size * 0.55
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::{Overlay, RemoteCursor, SliceSource};
    use xtt_doc::{Point, Transform};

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
        let src = SliceSource::new(&refs);
        let c = cam();
        let scene = Scene { camera: &c, source: &src, overlay: ov, background: Color([255; 4]) };
        let mut cache = PathCache::default();
        cache.begin_frame();
        let mut out = FrameData::default();
        build_frame(&scene, &mut cache, &mut EstimateText, &mut out);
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
        assert_eq!(f.content.layers.len(), 1);
        assert_eq!(f.content.shapes.len(), 10);
        assert_eq!(f.content.texts.len(), 10);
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
    fn scratch_reuse_matches_brute_force() {
        // Big items spanning many cells, assigned repeatedly with one scratch: stamps from an
        // earlier run must never hide a pair in a later one.
        let mut s = LayerScratch::default();
        for round in 0..4 {
            let items: Vec<LayerItem> = (0..60)
                .map(|i| {
                    let pipe = [Pipe::Text, Pipe::Shape, Pipe::Path][(i + round) % 3];
                    let x = ((i * 37 + round * 11) % 400) as f32;
                    let y = ((i * 53 + round * 7) % 400) as f32;
                    LayerItem { rect: Rect { x, y, w: 180.0, h: 120.0 }, pipe, text_rect: None }
                })
                .collect();
            assign_layers_into(&items, Rect { x: 0.0, y: 0.0, w: 600.0, h: 600.0 }, &mut s);
            let mut want = vec![0u32; items.len()];
            for i in 0..items.len() {
                for j in 0..i {
                    if intersects(&items[i].rect, &items[j].rect) {
                        want[i] = want[i].max(want[j] + (items[j].pipe > items[i].pipe) as u32);
                    }
                }
            }
            assert_eq!(s.layers, want, "round {round}");
        }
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
    fn rounded_rect_instance_and_outline() {
        // 100×60: a quarter of the short side.
        let mut e = el(ElementKind::RoundedRectangle, 10.0, 20.0);
        e.fill_color = Color([10, 20, 30, 255]);
        e.stroke_style = StrokeStyle::Dashed;
        assert_eq!(pipe_of(&e), Pipe::Shape);
        let s = shape_instance(&e, Theme::Light);
        assert_eq!(s.kind & 0xff, KIND_RECT);
        assert_eq!((s.kind >> 8) & 0xff, 1);
        assert_eq!(s.kind & FLAG_NO_STROKE, 0);
        assert_eq!(s.params[2], 15.0);
        assert_eq!(s.fill, [10, 20, 30, 255]);
        // Big shapes cap the radius; a plain rectangle keeps its small one.
        e.transform.w = 2000.0;
        e.transform.h = -900.0;
        assert_eq!(shape_instance(&e, Theme::Light).params[2], xtt_doc::geom::ROUND_RECT_MAX_RADIUS);
        assert_eq!(shape_instance(&el(ElementKind::Rectangle, 0.0, 0.0), Theme::Light).params[2], RECT_CORNER_RADIUS);
        // Hover / remote-selection outline follows the rounded corner, grown with the offset.
        let r = el(ElementKind::RoundedRectangle, 0.0, 0.0);
        let o = element_outline(&r, 1.0, Color::BLACK, 1.0, 2.0);
        assert_eq!(o.kind, KIND_RECT);
        assert_eq!(o.params[2], 15.0 + r.stroke_width * 0.5 + 2.0);
        // It renders in the content pass like the other shapes.
        let f = build(&[r], &Overlay::default());
        assert_eq!(f.content.shapes.len(), 1);
    }

    #[test]
    fn shape_labels_are_centred_text() {
        let mut r = el(ElementKind::Rectangle, 10.0, 20.0);
        let mut d = el(ElementKind::Diamond, 300.0, 0.0);
        let blank = el(ElementKind::Ellipse, 600.0, 0.0);
        r.text = "label".into();
        r.font_size = 30.0;
        r.stroke_color = Color([200, 10, 10, 255]);
        r.transform.rotation = 0.7;
        d.text = "d".into();
        let f = build(&[r.clone(), d, blank], &Overlay::default());
        assert_eq!(f.content.shapes.len(), 3);
        assert_eq!(f.content.texts.len(), 2, "no text item for an unlabelled shape");
        let t = &f.content.texts[0];
        let (o, s) = label_box(&r).unwrap();
        assert_eq!((t.x, t.y, t.wrap, t.vcenter, t.align), (o.x, o.y, Some(s.x), Some(s.y), Align::Center));
        assert_eq!((t.font_size, t.color), (30.0, [200, 10, 10, 255]));
        // Centred on the (rotated) shape's centre.
        assert!((t.x + s.x / 2.0 - 60.0).abs() < 1e-3 && (t.y + s.y / 2.0 - 50.0).abs() < 1e-3);
        // The cull box covers the upright label even when the rotated shape's box doesn't.
        let mut tall = el(ElementKind::Rectangle, 0.0, 0.0);
        tall.transform = Transform { x: 0.0, y: 0.0, w: 300.0, h: 40.0, rotation: std::f32::consts::FRAC_PI_2 };
        tall.text = "a long label that wraps across the box".into();
        let (lo, ls) = label_box(&tall).unwrap();
        assert!(contains(&element_aabb(&tall), &Rect { x: lo.x, y: lo.y, w: ls.x, h: ls.y }));
        // The label is hidden while it's being edited.
        let f = build(&[r.clone()], &Overlay { editing_text: Some(r.id), ..Default::default() });
        assert!(f.content.texts.is_empty());
    }

    #[test]
    fn arrow_labels_are_upright_text_aligned_toward_the_line() {
        let mut a = el(ElementKind::Arrow, 0.0, 0.0);
        a.points = vec![Point { x: 0.0, y: 0.0 }, Point { x: 0.0, y: 200.0 }];
        a.stroke_color = Color([200, 10, 10, 255]);
        a.opacity = 0.5;
        let plain = build(&[a.clone()], &Overlay::default());
        a.text = "  \n ".into();
        let blank = build(&[a.clone()], &Overlay::default());
        assert!(blank.content.texts.is_empty());
        assert_eq!((blank.content.layers.len(), blank.content.mesh.verts.len()), (plain.content.layers.len(), plain.content.mesh.verts.len()));
        assert_eq!(element_aabb(&a), element_aabb(&Element { text: String::new(), ..a.clone() }));

        a.text = "yes".into();
        let f = build(&[a.clone()], &Overlay::default());
        let [t] = &f.content.texts[..] else { panic!("one text") };
        let (o, s) = label_box(&a).unwrap();
        assert_eq!((t.x, t.y, t.wrap, t.vcenter, t.align), (o.x, o.y, Some(s.x), None, Align::Left));
        let want = paths::with_opacity(Theme::Light.color(a.stroke_color), 0.5);
        assert_eq!(t.color, want);
        assert!(contains(&element_aabb(&a), &Rect { x: o.x, y: o.y, w: s.x, h: s.y }));
        let f = build(&[a.clone()], &Overlay { editing_text: Some(a.id), ..Default::default() });
        assert!(f.content.texts.is_empty(), "hidden while edited");
        // A previewed arrow keeps it.
        let f = build(&[a.clone()], &Overlay { preview: Some(a.clone()), ..Default::default() });
        assert_eq!((f.content.texts.len(), f.overlay.texts.len()), (0, 1));
        // A plain line has none.
        a.kind = ElementKind::Line;
        assert!(build(&[a], &Overlay::default()).content.texts.is_empty());
    }

    #[test]
    fn editing_text_is_skipped_and_preview_drawn() {
        let els = vec![el(ElementKind::Text, 0.0, 0.0), el(ElementKind::Sticky, 300.0, 0.0)];
        let ov = Overlay { editing_text: Some(els[1].id), preview: Some(el(ElementKind::Rectangle, 600.0, 0.0)), ..Default::default() };
        let f = build(&els, &ov);
        assert_eq!(f.content.texts.len(), 1);
        assert_eq!(f.content.shapes.len(), 1, "sticky body");
        assert_eq!(f.overlay.shapes.len(), 1, "preview rect drawn by the overlay");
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
        assert!(f.content.mesh.is_empty(), "stale store copy not drawn");
        assert_eq!(f.content.elements, 0);
        assert!(!f.overlay.mesh.is_empty());
        let xs = f.overlay.mesh.verts.iter().map(|v| v.pos[0]);
        assert!(xs.fold(f32::MAX, f32::min) > 290.0, "preview drawn by the overlay");
    }

    #[test]
    fn handles_are_constant_screen_size() {
        let sel = SelectionBox { id: None, rect: Rect { x: 0.0, y: 0.0, w: 100.0, h: 50.0 }, rotation: 0.0, show_handles: true, rotate_handle: true };
        let ov = Overlay { selection: vec![sel.clone()], ..Default::default() };
        let f = build(&[], &ov);
        // outline + stem + 8 handles + rotate handle
        assert_eq!(f.overlay.shapes.len(), 11);
        assert_eq!(f.overlay.shapes[2].half, [HANDLE_PX * 0.5, HANDLE_PX * 0.5]);
        let hp2 = handle_positions(&sel, 2.0);
        assert_eq!(hp2[8], [50.0, -ROTATE_HANDLE_OFFSET_PX / 2.0]);
        let rotated = SelectionBox { rotation: std::f32::consts::FRAC_PI_2, ..sel };
        let hp = handle_positions(&rotated, 1.0);
        // top-left corner rotated 90° about center (50,25) → (75,-25)
        assert!((hp[0][0] - 75.0).abs() < 1e-3 && (hp[0][1] + 25.0).abs() < 1e-3);
    }

    #[test]
    fn segment_handles_are_constant_screen_size_and_skip_short_segments() {
        let p = |x, y| Point { x, y };
        let ov = Overlay { segments: vec![[p(0.0, 0.0), p(100.0, 0.0)], [p(100.0, 0.0), p(100.0, 8.0)]], ..Default::default() };
        for (zoom, dots) in [(1.0, 1), (4.0, 2)] {
            let cam = Camera { zoom, width: 800.0, height: 600.0, ..Default::default() };
            let scene = Scene { camera: &cam, source: &SliceSource::new(&[]), overlay: &ov, background: Color([0; 4]) };
            let mut f = FrameData::default();
            build_frame(&scene, &mut PathCache::default(), &mut EstimateText, &mut f);
            assert_eq!(f.overlay.shapes.len(), dots, "{zoom}");
            let s = &f.overlay.shapes[0];
            assert_eq!(s.center, [50.0, 0.0]);
            assert_eq!(s.half, [SEGMENT_HANDLE_PX * 0.5 / zoom; 2]);
            assert_eq!(s.kind, KIND_ELLIPSE);
            assert_eq!(s.params[1], SELECTION_STROKE_PX / zoom);
        }
    }

    #[test]
    fn an_arrows_ends_are_two_circles_at_one_screen_size_and_no_box() {
        let p = |x, y| Point { x, y };
        let ov = Overlay { ends: Some([p(0.0, 0.0), p(100.0, 40.0)]), ..Default::default() };
        for zoom in [1.0, 4.0] {
            let cam = Camera { zoom, width: 800.0, height: 600.0, ..Default::default() };
            let scene = Scene { camera: &cam, source: &SliceSource::new(&[]), overlay: &ov, background: Color([0; 4]) };
            let mut f = FrameData::default();
            build_frame(&scene, &mut PathCache::default(), &mut EstimateText, &mut f);
            let circles: Vec<_> = f.overlay.shapes.iter().map(|s| (s.kind, s.center, s.half)).collect();
            let half = [END_HANDLE_PX * 0.5 / zoom; 2];
            assert_eq!(circles, [(KIND_ELLIPSE, [0.0, 0.0], half), (KIND_ELLIPSE, [100.0, 40.0], half)], "{zoom}");
        }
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
        assert_eq!(f.overlay.texts.len(), 1);
        assert!(!f.overlay.mesh.is_empty());
        assert_eq!(f.overlay.grid.unwrap().kind, KIND_GRID);
        assert!(f.content.layers.is_empty());
        // arrow anchored at the cursor tip; the fill takes the peer color
        assert!(f.overlay.mesh.verts.iter().any(|v| v.color == [200, 0, 0, 255]));
        assert!(f.overlay.mesh.verts.iter().all(|v| v.pos[0] >= 3.0 && v.pos[1] >= 3.0));
    }

    #[test]
    fn a_focused_end_is_filled_and_ringed_and_the_other_is_not() {
        let p = |x, y| Point { x, y };
        let ov = Overlay { ends: Some([p(0.0, 0.0), p(100.0, 0.0)]), focused_end: Some(1), ..Default::default() };
        let f = build(&[], &ov);
        let accent = Theme::Light.palette().accent.0;
        let at = |x: f32| f.overlay.shapes.iter().filter(move |s| s.center == [x, 0.0]).collect::<Vec<_>>();
        assert_eq!(at(0.0).len(), 1);
        assert_ne!(at(0.0)[0].fill, accent);
        let [ring, end] = at(100.0)[..] else { panic!("a ring and a handle") };
        assert!(ring.half[0] > end.half[0] && ring.fill == [0; 4] && ring.stroke == accent);
        assert_eq!(end.fill, accent);
    }

    fn attach_overlay(e: &Element, snap: Option<usize>, zoom: f32, theme: Theme) -> FrameData {
        let attach = Some(crate::render::AttachHint { id: e.id, dots: true, snap });
        let ov = Overlay { attach, theme, ..Default::default() };
        let cam = Camera { zoom, width: 800.0, height: 600.0, ..Default::default() };
        let els = [e];
        let scene = Scene { camera: &cam, source: &SliceSource::new(&els), overlay: &ov, background: Color([0; 4]) };
        let mut f = FrameData::default();
        build_frame(&scene, &mut PathCache::default(), &mut EstimateText, &mut f);
        f
    }

    fn dots(f: &FrameData) -> Vec<&ShapeInstance> {
        // The first instance is the outline.
        f.overlay.shapes.iter().skip(1).collect()
    }

    #[test]
    fn four_attachment_points_sit_at_the_middles_of_each_shapes_outline() {
        use ElementKind::*;
        for kind in [Rectangle, RoundedRectangle, Ellipse, Diamond, Sticky] {
            for rotation in [0.0, std::f32::consts::FRAC_PI_6] {
                let mut e = el(kind, 100.0, 100.0);
                e.transform = Transform { x: 100.0, y: 100.0, w: 200.0, h: 80.0, rotation };
                let f = attach_overlay(&e, None, 1.0, Theme::Light);
                let at: Vec<[f32; 2]> = dots(&f).iter().map(|s| s.center).collect();
                let want = [[0.0, -40.0], [100.0, 0.0], [0.0, 40.0], [-100.0, 0.0]]
                    .map(|[x, y]: [f32; 2]| rotate([200.0 + x, 140.0 + y], [200.0, 140.0], rotation));
                assert_eq!(at.len(), 4, "{kind:?}");
                for (got, want) in at.iter().zip(want) {
                    assert!((got[0] - want[0]).abs() < 1e-3 && (got[1] - want[1]).abs() < 1e-3, "{kind:?} {got:?} {want:?}");
                }
                assert_eq!(f.overlay.shapes[0].stroke, Theme::Light.palette().accent.0, "outline");
            }
        }
    }

    #[test]
    fn text_and_a_small_shape_get_the_outline_only() {
        let text = el(ElementKind::Text, 0.0, 0.0);
        assert_eq!(attach_overlay(&text, None, 1.0, Theme::Light).overlay.shapes.len(), 1);
        let mut small = el(ElementKind::Rectangle, 0.0, 0.0);
        small.transform = Transform { x: 0.0, y: 0.0, w: 100.0, h: 31.0, rotation: 0.0 };
        assert_eq!(attach_overlay(&small, None, 1.0, Theme::Light).overlay.shapes.len(), 1);
        assert_eq!(attach_overlay(&small, None, 2.0, Theme::Light).overlay.shapes.len(), 5);
        assert!(build(&[small], &Overlay::default()).overlay.shapes.is_empty(), "nothing in range");
    }

    #[test]
    fn attachment_points_keep_their_screen_size_and_theme_colors_and_fill_the_snap_target() {
        let mut e = el(ElementKind::Rectangle, 0.0, 0.0);
        e.transform = Transform { x: 0.0, y: 0.0, w: 100.0, h: 100.0, rotation: 0.0 };
        for theme in [Theme::Light, Theme::Dark] {
            for zoom in [1.0, 4.0] {
                let f = attach_overlay(&e, Some(2), zoom, theme);
                let accent = theme.palette().accent.0;
                for (i, s) in dots(&f).iter().enumerate() {
                    assert_eq!(s.half, [4.0 / zoom; 2]);
                    assert_eq!(s.params[1], 1.5 / zoom);
                    assert_eq!(s.stroke, accent);
                    assert_eq!(s.fill, if i == 2 { accent } else { theme.background().0 }, "{i}");
                }
            }
        }
    }

    #[test]
    fn overlay_looks_up_only_needed_ids() {
        let a = el(ElementKind::Rectangle, 0.0, 0.0);
        let b = el(ElementKind::Ellipse, 200.0, 0.0);
        let ov = Overlay {
            hover: Some(b.id),
            remote_selections: vec![(a.id, Color([1, 2, 3, 255])), (ElementId::new(), Color([0; 4]))],
            ..Default::default()
        };
        let f = build(&[a, b], &ov);
        assert_eq!(f.overlay.shapes.len(), 2, "unknown ids are skipped");
        assert_eq!(f.overlay.shapes[0].stroke, [1, 2, 3, 255]);
        assert_eq!(f.overlay.shapes[1].kind & 0xff, KIND_ELLIPSE);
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
        let src = SliceSource::new(&refs);
        let c = Camera { width: 1000.0, height: 800.0, zoom: 0.1, ..Default::default() };
        let ov = Overlay::default();
        let scene = Scene { camera: &c, source: &src, overlay: &ov, background: Color([255; 4]) };
        let mut cache = PathCache::default();
        let mut out = FrameData::default();
        cache.begin_frame();
        let t = std::time::Instant::now();
        build_frame(&scene, &mut cache, &mut EstimateText, &mut out);
        let cold = t.elapsed();
        cache.begin_frame();
        let t = std::time::Instant::now();
        build_frame(&scene, &mut cache, &mut EstimateText, &mut out);
        let warm = t.elapsed();
        eprintln!("build 5000: cold {cold:?} warm {warm:?} layers {}", out.content.layers.len());
        assert!(out.content.layers.len() <= 3, "layers = {}", out.content.layers.len());
        assert_eq!(cache.misses, 0);
        // zoomed in: most elements are culled
        let c2 = Camera { width: 1000.0, height: 800.0, zoom: 1.0, ..Default::default() };
        let scene2 = Scene { camera: &c2, ..scene };
        build_frame(&scene2, &mut cache, &mut EstimateText, &mut out);
        assert!(out.content.shapes.len() < 100);
    }

    #[test]
    fn theme_erasing_and_cursor_ink() {
        let mut ink = el(ElementKind::Rectangle, 0.0, 0.0);
        ink.stroke_color = DEFAULT_INK;
        let red = {
            let mut r = el(ElementKind::Ellipse, 200.0, 0.0);
            r.stroke_color = Color([0xdd, 0x34, 0x38, 255]);
            r.fill_color = Color([0xff, 0xd4, 0xcf, 255]);
            r
        };
        let custom = {
            let mut c = el(ElementKind::Diamond, 400.0, 0.0);
            c.stroke_color = Color([1, 2, 3, 255]);
            c.fill_color = crate::render::style::DEFAULT_FILL;
            c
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
        let f = build(&[ink.clone(), red.clone(), custom.clone()], &ov);
        assert_eq!(f.content.shapes[0].stroke, DARK_INK.0, "default ink flips on dark");
        assert_eq!(f.content.shapes[1].stroke, [0xff, 0x90, 0x88, 255], "palette stroke → dark variant");
        assert_eq!(f.content.shapes[1].fill, [0x92, 0x0b, 0x18, 255], "palette fill → dark variant");
        assert_eq!(f.content.shapes[2].stroke, [1, 2, 3, 255], "custom colors untouched");
        assert_eq!(f.content.shapes[2].fill, crate::render::style::DEFAULT_FILL.0, "default fill is the same on both");
        let light = build(&[ink, red, custom], &Overlay::default());
        assert_eq!(light.content.shapes[1].stroke, [0xdd, 0x34, 0x38, 255], "light renders as stored");
        assert_eq!(light.content.shapes[1].fill, [0xff, 0xd4, 0xcf, 255]);
        assert!((f.content.shapes[1].params[3] - ERASING_OPACITY).abs() < 1e-6, "erasing dims");
        assert_eq!(f.overlay.texts[0].color, LIGHT_INK.0, "dark ink on amber pill");
        assert_eq!(f.overlay.texts[1].color, PALE_INK.0, "pale ink on red pill");
        let mut ink = el(ElementKind::Rectangle, 0.0, 0.0);
        ink.stroke_color = DEFAULT_INK;
        let light = build(&[ink], &Overlay::default());
        assert_eq!(light.content.shapes[0].stroke, LIGHT_INK.0, "default ink draws as the light token");
    }

    #[test]
    fn aabb_covers_points_outside_the_box_and_arrowheads() {
        let mut a = el(ElementKind::Arrow, 0.0, 0.0);
        a.transform.w = 10.0;
        a.transform.h = 10.0;
        a.points = vec![Point { x: 0.0, y: 0.0 }, Point { x: 300.0, y: 0.0 }];
        let r = element_aabb(&a);
        assert!(r.x + r.w >= 300.0, "point outside the transform box");
        assert!(r.y <= -5.0, "arrowhead wings");
        assert!(contains(&overscan(r, 0.5), &r));
        assert!(!contains(&r, &overscan(r, 0.5)));
    }

    #[test]
    fn peer_palette_ink_matches_spec() {
        let pal = [[224, 49, 49], [11, 114, 133], [250, 176, 5], [112, 72, 232], [130, 201, 30], [214, 51, 108], [25, 113, 194], [253, 126, 20], [43, 122, 57], [174, 62, 201], [77, 171, 247], [141, 90, 43]];
        for (i, c) in pal.iter().enumerate() {
            let dark = ink_for(Color([c[0], c[1], c[2], 255])) == LIGHT_INK;
            assert_eq!(dark, [2, 4, 7, 10].contains(&i), "palette index {i}");
        }
    }

    #[test]
    fn unknown_shape_draws_as_a_rectangle() {
        for id in ["test.unknown", ""] {
            let mut r = el(ElementKind::Rectangle, 10.0, 20.0);
            r.fill_color = Color([10, 20, 30, 255]);
            r.stroke_style = StrokeStyle::Dashed;
            r.transform.rotation = 0.4;
            for text in ["", "label"] {
                r.text = text.into();
                let mut s = r.clone();
                s.kind = ElementKind::Shape;
                s.shape = id.into();
                let fr = build(std::slice::from_ref(&r), &Overlay::default());
                let fs = build(std::slice::from_ref(&s), &Overlay::default());
                assert_eq!(fs.content.shapes, fr.content.shapes);
                assert_eq!(fs.content.texts.len(), usize::from(!text.is_empty()));
                for (a, b) in fs.content.texts.iter().zip(&fr.content.texts) {
                    assert_eq!((a.x, a.y, a.wrap, a.vcenter, a.align, a.color), (b.x, b.y, b.wrap, b.vcenter, b.align, b.color));
                }
                assert_eq!(element_aabb(&s), element_aabb(&r));
                assert_eq!(element_outline(&s, 1.0, Color::BLACK, 1.0, 1.0), element_outline(&r, 1.0, Color::BLACK, 1.0, 1.0));
            }
        }
    }

    #[test]
    fn export_and_board_build_the_same_rounded_mesh() {
        let mut e = el(ElementKind::Arrow, 0.0, 0.0);
        e.routing = xtt_doc::Routing::Elbow;
        e.points = vec![Point { x: 0.0, y: 0.0 }, Point { x: 100.0, y: 0.0 }, Point { x: 100.0, y: 60.0 }];
        // Export hands the builder a slice (no element versions); the board has versions.
        let export = build(std::slice::from_ref(&e), &Overlay::default()).content.mesh;
        let (bucket, tol) = paths::tolerance_for_zoom(cam().zoom * cam().dpr);
        let mut cache = PathCache::default();
        cache.begin_frame();
        let board = cache.get(&e, 7, bucket, Theme::Light);
        assert_eq!((&export.verts, &export.indices), (&board.verts, &board.indices));
        assert_eq!(board.verts, paths::tessellate_element(&e, tol, Theme::Light).verts);
        e.routing = xtt_doc::Routing::Straight;
        assert_ne!(export.verts, paths::tessellate_element(&e, tol, Theme::Light).verts);
    }
}
