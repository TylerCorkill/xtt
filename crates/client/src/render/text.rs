//! Text via glyphon (cosmic-text shaping + wgpu glyph atlas).
//!
//! Text is shaped once per element at its world font size and cached; zoom is applied through
//! `TextArea::scale`, so pan/zoom never re-shapes. Shaping happens while the frame is built (the
//! frame builder hands each item's `&str` to [`TextSink::shape`]), keyed on a cheap signature
//! (element version, font size, wrap, align), so text is neither copied nor hashed per frame.
//!
//! One glyphon `TextRenderer` per content layer keeps text interleaved with shapes/paths in
//! paint order; the overlay (cursor labels) has its own. `prepare` (which rebuilds glyph
//! vertices) is skipped for content layers when neither the content nor the camera changed,
//! and for the overlay when its items didn't change either.
//!
//! Font: a Latin subset of Inter Regular (SIL Open Font License 1.1), embedded from
//! crates/client/assets/ (see its README for the ranges and how to regenerate it).

use super::frame::{Align, Layer, TextItem, TextSink};
use super::paths::Fx;
use super::style::LINE_HEIGHT;
use super::turned::{self, Outline};
use std::rc::Rc;
use crate::camera::Camera;
use glyphon::{
    Attrs, Buffer, Cache, CacheKey, Color as GColor, ColorMode, Family, FontSystem, Metrics, Resolution, Shaping, SwashCache,
    TextArea, TextAtlas, TextBounds, TextRenderer, Viewport,
};
use crate::idmap::IdMap;
use std::collections::HashMap;

pub static FONT_BYTES: &[u8] = include_bytes!("../../assets/Inter-Regular.ttf");
pub const FONT_FAMILY: &str = "Inter";

pub fn new_font_system() -> FontSystem {
    let mut db = glyphon::fontdb::Database::new();
    db.load_font_data(FONT_BYTES.to_vec());
    db.set_sans_serif_family(FONT_FAMILY);
    FontSystem::new_with_locale_and_db("en-US".to_string(), db)
}

/// Text raster scale while a zoom gesture is running: the next lower 2^(k/4) step, so glyphs
/// are rasterized at a handful of sizes instead of a new size every frame.
pub fn snap_scale(scale: f32) -> f32 {
    if !(scale.is_finite() && scale > 0.0) {
        return scale;
    }
    2f32.powf((scale.log2() * 4.0).floor() / 4.0)
}

/// Shaping signature of a text: everything that changes its layout, but not its position or
/// color. `version` is the element's store version (0 = unknown → hash the text itself).
pub fn text_sig(text: &str, version: u64, font_size: f32, wrap: Option<f32>, align: Align) -> u64 {
    let mut h = Fx(3);
    if version == 0 {
        h.add(text.len() as u64);
        for c in text.as_bytes().chunks(8) {
            let mut w = [0u8; 8];
            w[..c.len()].copy_from_slice(c);
            h.add(u64::from_le_bytes(w));
        }
    } else {
        h.add(version);
    }
    h.f(font_size);
    h.f(wrap.unwrap_or(-1.0));
    h.add(align as u64);
    h.0
}

fn str_hash(s: &str) -> u64 {
    text_sig(s, 0, 0.0, None, Align::Left)
}

struct Cached {
    /// Signature the item was last seen with (version-based when the element has a version).
    sig: u64,
    /// Content signature of what's shaped: a changed `sig` (e.g. the element only moved)
    /// re-shapes only if this differs too. None = never shaped.
    content: Option<u64>,
    buffer: Buffer,
    height: f32,
    /// The widest line's width.
    width: f32,
    last_used: u64,
}

/// CPU-side text layout cache (no GPU), usable natively for tests.
pub struct TextLayout {
    pub font_system: FontSystem,
    entries: IdMap<u128, Cached>,
    measure_cache: HashMap<(u64, u32), (String, f32)>,
    frame: u64,
    pub reshaped: u32,
    swash: SwashCache,
    /// Glyph outlines of turned titles, by their line.
    outlines: HashMap<String, Rc<Outline>>,
}

impl Default for TextLayout {
    fn default() -> Self {
        Self::new()
    }
}

impl TextLayout {
    pub fn new() -> Self {
        Self { font_system: new_font_system(), entries: IdMap::default(), measure_cache: HashMap::new(), frame: 0, reshaped: 0, swash: SwashCache::new(), outlines: HashMap::new() }
    }

    /// Start a content build: entries not shaped for 120 builds become evictable.
    pub fn begin_frame(&mut self) {
        self.frame += 1;
    }

    /// Drop stale entries once there are many more than `live` items.
    pub fn evict(&mut self, live: usize) {
        if self.entries.len() > live * 2 + 64 {
            let f = self.frame;
            self.entries.retain(|_, e| f - e.last_used < 120);
        }
    }

    /// Shape `items` (each paired with its text). Convenience for tests.
    pub fn update(&mut self, items: &[(TextItem, &str)]) {
        self.begin_frame();
        self.reshaped = 0;
        for (t, s) in items {
            self.shape(t, s);
        }
        self.evict(items.len());
    }

    pub fn height(&self, key: u128) -> Option<f32> {
        self.entries.get(&key).map(|e| e.height)
    }
}

impl TextSink for TextLayout {
    fn outline(&mut self, text: &str) -> Rc<Outline> {
        if let Some(o) = self.outlines.get(text) {
            return o.clone();
        }
        // Outlines are taken at this size, unhinted, and scaled down to one font size.
        const SIZE: f32 = 100.0;
        let fs = &mut self.font_system;
        let mut b = Buffer::new(fs, Metrics::new(SIZE, SIZE * LINE_HEIGHT));
        let mut b = b.borrow_with(fs);
        b.set_text(text, &Attrs::new().family(Family::Name(FONT_FAMILY)), Shaping::Advanced, None);
        let mut glyphs = Vec::new();
        let mut width = 0.0f32;
        for run in b.layout_runs() {
            width = width.max(run.line_w);
            glyphs.extend(run.glyphs.iter().map(|g| {
                let flags = g.cache_key_flags | glyphon::cosmic_text::CacheKeyFlags::DISABLE_HINTING;
                let key = CacheKey::new(g.font_id, g.glyph_id, SIZE, (0.0, 0.0), g.font_weight, flags).0;
                (key, g.x + g.x_offset * SIZE, run.line_y - g.y_offset * SIZE)
            }));
        }
        let mut path = turned::OutlineBuilder::new(1.0 / SIZE);
        for (key, x, baseline) in glyphs {
            if let Some(commands) = self.swash.get_outline_commands(&mut self.font_system, key) {
                path.glyph(commands, x, baseline);
            }
        }
        let outline = Rc::new(path.finish(width / SIZE));
        if self.outlines.len() > 512 {
            self.outlines.clear();
        }
        self.outlines.insert(text.to_owned(), outline.clone());
        outline
    }

    /// Width (world units) of a single line of text at `font_size`.
    fn measure(&mut self, text: &str, font_size: f32) -> f32 {
        let k = (str_hash(text), font_size.to_bits());
        if let Some((s, w)) = self.measure_cache.get(&k)
            && s == text
        {
            return *w;
        }
        let fs = &mut self.font_system;
        let mut b = Buffer::new(fs, Metrics::new(font_size.max(0.5), font_size.max(0.5) * LINE_HEIGHT));
        let mut b = b.borrow_with(fs);
        b.set_text(text, &Attrs::new().family(Family::Name(FONT_FAMILY)), Shaping::Advanced, None);
        let w = b.layout_runs().map(|r| r.line_w).fold(0.0, f32::max);
        if self.measure_cache.len() > 512 {
            self.measure_cache.clear();
        }
        self.measure_cache.insert(k, (text.to_owned(), w));
        w
    }

    fn line_spans(&mut self, item: &TextItem, _: &str) -> Vec<(f32, f32)> {
        let Some(e) = self.entries.get(&item.key) else { return Vec::new() };
        let left = |g: &[glyphon::cosmic_text::LayoutGlyph]| g.iter().map(|g| g.x).reduce(f32::min).unwrap_or(0.0);
        e.buffer.layout_runs().map(|r| (left(r.glyphs), r.line_w)).collect()
    }

    /// Ensure `t` has an up-to-date shaped buffer. Unchanged `sig` → nothing to do (no text
    /// bytes touched); changed `sig` → hash the content and re-shape only if that changed.
    fn shape(&mut self, t: &TextItem, text: &str) {
        let fs = &mut self.font_system;
        let e = self.entries.entry(t.key).or_insert_with(|| Cached {
            sig: !t.sig,
            content: None,
            buffer: Buffer::new(fs, Metrics::new(t.font_size.max(1.0), t.font_size.max(1.0) * LINE_HEIGHT)),
            height: 0.0,
            width: 0.0,
            last_used: 0,
        });
        e.last_used = self.frame;
        if e.sig == t.sig {
            return;
        }
        e.sig = t.sig;
        let content = text_sig(text, 0, t.font_size, t.wrap, t.align);
        if e.content == Some(content) {
            return;
        }
        e.content = Some(content);
        self.reshaped += 1;
        let fsz = t.font_size.max(0.5);
        let mut b = e.buffer.borrow_with(fs);
        b.set_metrics_and_size(Metrics::new(fsz, fsz * LINE_HEIGHT), t.wrap, None);
        // A single line is placed by `line_offset` when it is drawn.
        let align = match if t.line.is_some() { Align::Left } else { t.align } {
            Align::Left => None,
            Align::Center => Some(glyphon::cosmic_text::Align::Center),
            Align::Right => Some(glyphon::cosmic_text::Align::Right),
        };
        b.set_text(text, &Attrs::new().family(Family::Name(FONT_FAMILY)), Shaping::Advanced, align);
        b.shape_until_scroll(false);
        let lines = b.layout_runs().count().max(1);
        e.width = b.layout_runs().map(|r| r.line_w).fold(0.0, f32::max);
        e.height = lines as f32 * fsz * LINE_HEIGHT;
    }
}

/// Where and how big text is drawn this frame.
#[derive(Clone, Copy, Debug)]
pub struct TextView<'a> {
    pub camera: &'a Camera,
    /// Physical px per world unit used for positions.
    pub scale: f32,
    /// Physical px per world unit used for glyph rasterization (snapped while zooming).
    pub raster_scale: f32,
    pub px_w: u32,
    pub px_h: u32,
}

impl TextView<'_> {
    fn sig(&self) -> Fx {
        let mut h = Fx(11);
        for v in [self.camera.x, self.camera.y, self.scale, self.raster_scale] {
            h.f(v);
        }
        h.add(((self.px_w as u64) << 32) | self.px_h as u64);
        h
    }
}

/// GPU side: atlas + one TextRenderer per content layer + one for the overlay.
pub struct TextGpu {
    pub layout: TextLayout,
    swash: SwashCache,
    viewport: Viewport,
    atlas: TextAtlas,
    renderers: Vec<TextRenderer>,
    overlay: TextRenderer,
    multisample: wgpu::MultisampleState,
    /// Per content layer: whether that renderer holds prepared content.
    active: Vec<bool>,
    overlay_active: bool,
    content_sig: Option<u64>,
    overlay_sig: Option<u64>,
    /// Layers prepared by the last `prepare` call (0 = skipped), for stats.
    pub prepared: u32,
}

impl TextGpu {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, format: wgpu::TextureFormat, samples: u32) -> Self {
        let cache = Cache::new(device);
        let viewport = Viewport::new(device, &cache);
        let mode = if format.is_srgb() { ColorMode::Accurate } else { ColorMode::Web };
        let mut atlas = TextAtlas::with_color_mode(device, queue, &cache, format, mode);
        let multisample = wgpu::MultisampleState { count: samples, mask: !0, alpha_to_coverage_enabled: false };
        let overlay = TextRenderer::new(&mut atlas, device, multisample, None);
        Self {
            layout: TextLayout::new(),
            swash: SwashCache::new(),
            viewport,
            atlas,
            renderers: Vec::new(),
            overlay,
            multisample,
            active: Vec::new(),
            overlay_active: false,
            content_sig: None,
            overlay_sig: None,
            prepared: 0,
        }
    }

    /// Forget what was prepared (e.g. after an offscreen export reused the renderers).
    pub fn invalidate(&mut self) {
        self.content_sig = None;
        self.overlay_sig = None;
    }

    /// Prepare text for drawing. `content_gen` changes whenever `content`/`layers` changed.
    /// Content layers are re-prepared only when the content or the view changed; the overlay
    /// also when its own items changed. `trim` (which lets the atlas evict glyphs) only runs
    /// before a full re-prepare, so glyphs of layers that were skipped stay resident.
    #[allow(clippy::too_many_arguments)]
    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        content: &[TextItem],
        layers: &[Layer],
        overlay: &[TextItem],
        content_gen: u64,
        view: &TextView,
    ) {
        self.prepared = 0;
        let vsig = view.sig();
        let mut c = vsig;
        c.add(content_gen);
        let mut o = vsig;
        for t in overlay {
            o.add(t.key as u64);
            o.add(t.sig);
            o.f(t.x);
            o.f(t.y);
            o.add(u32::from_le_bytes(t.color) as u64);
        }
        let full = self.content_sig != Some(c.0);
        let do_overlay = full || self.overlay_sig != Some(o.0);
        if !do_overlay {
            return;
        }
        self.viewport.update(queue, Resolution { width: view.px_w, height: view.px_h });
        if full {
            self.atlas.trim();
            while self.renderers.len() < layers.len() {
                self.renderers.push(TextRenderer::new(&mut self.atlas, device, self.multisample, None));
            }
            self.active.clear();
            self.active.resize(layers.len(), false);
            self.content_sig = Some(c.0);
            for (li, layer) in layers.iter().enumerate() {
                if layer.texts.is_empty() {
                    continue;
                }
                let items = &content[layer.texts.clone()];
                let l = &mut self.layout;
                let ok = prepare_one(&mut self.renderers[li], &l.entries, &mut l.font_system, &mut self.atlas, &self.viewport, &mut self.swash, device, queue, items, view);
                self.active[li] = ok;
                self.prepared += 1;
                if !ok {
                    // Atlas full (e.g. huge zoom): skip this layer's text and retry next frame.
                    self.atlas.trim();
                    self.content_sig = None;
                }
            }
        }
        let l = &mut self.layout;
        self.overlay_active = !overlay.is_empty()
            && prepare_one(&mut self.overlay, &l.entries, &mut l.font_system, &mut self.atlas, &self.viewport, &mut self.swash, device, queue, overlay, view);
        self.overlay_sig = (overlay.is_empty() || self.overlay_active).then_some(o.0);
        self.prepared += !overlay.is_empty() as u32;
    }

    pub fn render(&self, layer: usize, pass: &mut wgpu::RenderPass<'_>) {
        if self.active.get(layer).copied().unwrap_or(false) {
            let _ = self.renderers[layer].render(&self.atlas, &self.viewport, pass);
        }
    }

    pub fn render_overlay(&self, pass: &mut wgpu::RenderPass<'_>) {
        if self.overlay_active {
            let _ = self.overlay.render(&self.atlas, &self.viewport, pass);
        }
    }
}

/// How far into a box `box_w` wide a single line `line_w` wide starts. One too long for the
/// box starts at its beginning.
fn line_offset(align: Align, box_w: f32, line_w: f32) -> f32 {
    let room = (box_w - line_w).max(0.0);
    match align {
        Align::Left => 0.0,
        Align::Center => room * 0.5,
        Align::Right => room,
    }
}

/// Prepare one renderer with `items`. Returns false when the atlas is full.
#[allow(clippy::too_many_arguments)]
fn prepare_one(
    r: &mut TextRenderer,
    entries: &IdMap<u128, Cached>,
    font_system: &mut FontSystem,
    atlas: &mut TextAtlas,
    viewport: &Viewport,
    swash: &mut SwashCache,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    items: &[TextItem],
    view: &TextView,
) -> bool {
    let cam = view.camera;
    let (scale, raster) = (view.scale, view.raster_scale);
    let (px_w, px_h) = (view.px_w as f32, view.px_h as f32);
    let bounds = TextBounds { left: 0, top: 0, right: view.px_w as i32, bottom: view.px_h as i32 };
    let areas = items.iter().filter_map(|t| {
        let e = entries.get(&t.key)?;
        let voff = t.vcenter.map_or(0.0, |h| (h - e.height) * 0.5);
        let hoff = t.line.map_or(0.0, |w| line_offset(t.align, w, e.width));
        let left = (t.x + hoff - cam.x) * scale;
        let top = (t.y + voff - cam.y) * scale;
        // cull fully off-screen text cheaply
        let w_px = t.wrap.or(t.line).unwrap_or(f32::MAX / 4.0) * scale;
        if top > px_h || top + e.height * scale < 0.0 || left > px_w || left + w_px < 0.0 {
            return None;
        }
        let [r, g, b, a] = t.color;
        // Cut off at the item's clip rect, if it has one.
        let bounds = t.clip.map_or(bounds, |[x, y, w, h]| TextBounds {
            left: ((x - cam.x) * scale).floor() as i32,
            top: ((y - cam.y) * scale).floor() as i32,
            right: ((x + w - cam.x) * scale).ceil() as i32,
            bottom: ((y + h - cam.y) * scale).ceil() as i32,
        });
        // A single line is cut at its box's end (and keeps a pixel for overhang at its start).
        let bounds = match t.line {
            Some(w) => TextBounds {
                left: ((t.x - cam.x) * scale).floor() as i32 - 1,
                right: ((t.x + w - cam.x) * scale).ceil() as i32,
                ..bounds
            },
            None => bounds,
        };
        Some(TextArea { buffer: &e.buffer, left, top, scale: raster, bounds, default_color: GColor::rgba(r, g, b, a), custom_glyphs: &[] })
    });
    // FontSystem is only needed to rasterize glyphs not yet in the atlas; layout owns it, so
    // borrow it mutably through a raw split: entries (shared) and font_system are disjoint.
    r.prepare(device, queue, font_system, atlas, viewport, areas, swash).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(key: u128, text: &str, wrap: Option<f32>) -> TextItem {
        TextItem {
            key,
            sig: text_sig(text, 0, 20.0, wrap, Align::Left),
            x: 0.0,
            y: 0.0,
            font_size: 20.0,
            wrap,
            align: Align::Left,
            vcenter: None,
            line: None,
            color: [0, 0, 0, 255],
            clip: None,
        }
    }

    #[test]
    fn wraps_to_width_and_caches() {
        let mut l = TextLayout::new();
        let long = "the quick brown fox jumps over the lazy dog again and again";
        l.update(&[(item(1, long, Some(120.0)), long), (item(2, long, None), long)]);
        assert_eq!(l.reshaped, 2);
        let wrapped = l.height(1).unwrap();
        let single = l.height(2).unwrap();
        assert!(wrapped > single * 3.0, "wrapped={wrapped} single={single}");
        l.update(&[(item(1, long, Some(120.0)), long), (item(2, long, None), long)]);
        assert_eq!(l.reshaped, 0);
        // a new version with the same content (the element moved) doesn't re-shape
        let moved = TextItem { sig: text_sig(long, 9, 20.0, Some(120.0), Align::Left), ..item(1, long, Some(120.0)) };
        l.update(&[(moved.clone(), long)]);
        assert_eq!(l.reshaped, 0);
        let edited = TextItem { sig: text_sig("x", 10, 20.0, Some(120.0), Align::Left), ..moved };
        l.update(&[(edited, "x")]);
        assert_eq!(l.reshaped, 1);
        let w = l.measure("hello", 20.0);
        assert!(w > 30.0 && w < 80.0, "{w}");
        assert_eq!(l.measure("hello", 20.0), w);
        assert!(l.measure("hello!", 20.0) > w);
    }

    /// `xtt-doc` sizes arrow labels without font metrics: its estimate must hold the text.
    #[test]
    fn arrow_label_estimates_are_never_smaller_than_the_text() {
        use xtt_doc::{ElementId, ElementKind, Point};
        let mut l = TextLayout::new();
        let ascii: String = (' '..='~').collect();
        for text in [
            "1..*", "yes", "«use»", "WWWWWWWWWWWWWWWWWWWWWWWW", "MMMM @@@@ %%%%", "iiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiii",
            "the quick brown fox jumps over the lazy dog and keeps on running", "first\nsecond\n\nfourth", "ÆŒ Åéîõü → ≤ …—",
            ascii.as_str(),
        ] {
            let mut e = xtt_doc::Element::new(ElementId::new(), ElementKind::Arrow);
            e.points = vec![Point { x: 0.0, y: 0.0 }, Point { x: 300.0, y: 0.0 }];
            e.text = text.into();
            let label = xtt_doc::geom::arrow_label(&e).unwrap();
            for line in &label.lines {
                let w = l.measure(line, 20.0);
                assert!(w <= label.size.x, "{line:?}: {w} > {}", label.size.x);
            }
            // Shaped as the renderer does it, nothing wraps again.
            let joined = label.lines.join("\n");
            l.update(&[(item(1, &joined, Some(label.size.x)), joined.as_str())]);
            assert!(l.height(1).unwrap() <= label.size.y + 0.01, "{text:?}");
        }
    }

    #[test]
    fn versioned_sig_ignores_text_and_snap_is_monotone() {
        assert_eq!(text_sig("a", 5, 20.0, None, Align::Left), text_sig("b", 5, 20.0, None, Align::Left));
        assert_ne!(text_sig("a", 0, 20.0, None, Align::Left), text_sig("b", 0, 20.0, None, Align::Left));
        assert_ne!(text_sig("a", 5, 20.0, None, Align::Left), text_sig("a", 6, 20.0, None, Align::Left));
        assert_ne!(text_sig("abcdefgh", 0, 1.0, None, Align::Left), text_sig("abcdefgh\0", 0, 1.0, None, Align::Left));
        assert_eq!(snap_scale(2.0), 2.0);
        assert!((snap_scale(1.1) - 1.0).abs() < 1e-6);
        assert!((snap_scale(1.2) - 2f32.powf(0.25)).abs() < 1e-6);
        let mut last = 0.0;
        for i in 1..200 {
            let s = snap_scale(i as f32 * 0.05);
            assert!(s >= last && s <= i as f32 * 0.05 + 1e-6);
            last = s;
        }
    }

    #[test]
    fn a_single_line_never_wraps_and_is_placed_in_its_box() {
        let mut layout = TextLayout::new();
        let long = "a title much longer than the box it is drawn in";
        let t = TextItem { line: Some(50.0), ..item(1, long, None) };
        layout.update(&[(t, long)]);
        assert_eq!(layout.height(1), Some(20.0 * LINE_HEIGHT));
        assert_eq!(line_offset(Align::Center, 100.0, 40.0), 30.0);
        assert_eq!(line_offset(Align::Left, 100.0, 40.0), 0.0);
        // Too long: it starts at the start.
        assert_eq!(line_offset(Align::Center, 100.0, 400.0), 0.0);
    }
}
