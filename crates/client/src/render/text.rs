//! Text via glyphon (cosmic-text shaping + wgpu glyph atlas).
//!
//! Text is shaped once per element at its world font size and cached; zoom is applied through
//! `TextArea::scale`, so pan/zoom never re-shapes. One glyphon `TextRenderer` per layer keeps
//! text correctly interleaved with shapes/paths in paint order.
//!
//! Font: Inter Regular (SIL Open Font License 1.1), embedded from crates/client/assets/.

use super::frame::{Align, Layer, TextItem};
use super::paths::Fx;
use super::style::LINE_HEIGHT;
use crate::camera::Camera;
use glyphon::{
    Attrs, Buffer, Cache, Color as GColor, ColorMode, Family, FontSystem, Metrics, Resolution, Shaping, SwashCache,
    TextArea, TextAtlas, TextBounds, TextRenderer, Viewport,
};
use std::collections::HashMap;

pub static FONT_BYTES: &[u8] = include_bytes!("../../assets/Inter-Regular.ttf");
pub const FONT_FAMILY: &str = "Inter";

pub fn new_font_system() -> FontSystem {
    let mut db = glyphon::fontdb::Database::new();
    db.load_font_data(FONT_BYTES.to_vec());
    db.set_sans_serif_family(FONT_FAMILY);
    FontSystem::new_with_locale_and_db("en-US".to_string(), db)
}

struct Cached {
    hash: u64,
    buffer: Buffer,
    height: f32,
    last_used: u64,
}

/// CPU-side text layout cache (no GPU), usable natively for tests.
pub struct TextLayout {
    pub font_system: FontSystem,
    entries: HashMap<u128, Cached>,
    measure_cache: HashMap<(String, u32), f32>,
    frame: u64,
    pub reshaped: u32,
}

impl Default for TextLayout {
    fn default() -> Self {
        Self::new()
    }
}

impl TextLayout {
    pub fn new() -> Self {
        Self { font_system: new_font_system(), entries: HashMap::new(), measure_cache: HashMap::new(), frame: 0, reshaped: 0 }
    }

    fn item_hash(t: &TextItem) -> u64 {
        let mut h = Fx(3);
        for b in t.text.bytes() {
            h.add(b as u64);
        }
        h.f(t.font_size);
        h.f(t.wrap.unwrap_or(-1.0));
        h.add(t.align as u64);
        h.0
    }

    /// Ensure every item has an up-to-date shaped buffer.
    pub fn update(&mut self, items: &[TextItem]) {
        self.frame += 1;
        self.reshaped = 0;
        for t in items {
            let hash = Self::item_hash(t);
            let fs = &mut self.font_system;
            let e = self.entries.entry(t.key).or_insert_with(|| Cached {
                hash: !hash,
                buffer: Buffer::new(fs, Metrics::new(t.font_size.max(1.0), t.font_size.max(1.0) * LINE_HEIGHT)),
                height: 0.0,
                last_used: 0,
            });
            e.last_used = self.frame;
            if e.hash == hash {
                continue;
            }
            self.reshaped += 1;
            e.hash = hash;
            let fsz = t.font_size.max(0.5);
            let mut b = e.buffer.borrow_with(fs);
            b.set_metrics_and_size(Metrics::new(fsz, fsz * LINE_HEIGHT), t.wrap, None);
            let align = match t.align {
                Align::Left => None,
                Align::Center => Some(glyphon::cosmic_text::Align::Center),
            };
            b.set_text(&t.text, &Attrs::new().family(Family::Name(FONT_FAMILY)), Shaping::Advanced, align);
            b.shape_until_scroll(false);
            let lines = b.layout_runs().count().max(1);
            e.height = lines as f32 * fsz * LINE_HEIGHT;
        }
        if self.entries.len() > items.len() * 2 + 64 {
            let f = self.frame;
            self.entries.retain(|_, e| f - e.last_used < 120);
        }
    }

    pub fn height(&self, key: u128) -> Option<f32> {
        self.entries.get(&key).map(|e| e.height)
    }

    /// Width (world units) of a single line of text at `font_size`.
    pub fn measure(&mut self, text: &str, font_size: f32) -> f32 {
        let k = (text.to_string(), font_size.to_bits());
        if let Some(w) = self.measure_cache.get(&k) {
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
        self.measure_cache.insert(k, w);
        w
    }
}

/// GPU side: atlas + one TextRenderer per layer.
pub struct TextGpu {
    pub layout: TextLayout,
    swash: SwashCache,
    viewport: Viewport,
    atlas: TextAtlas,
    renderers: Vec<TextRenderer>,
    multisample: wgpu::MultisampleState,
    /// Per-layer: whether that renderer has prepared content this frame.
    active: Vec<bool>,
}

impl TextGpu {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, format: wgpu::TextureFormat, samples: u32) -> Self {
        let cache = Cache::new(device);
        let viewport = Viewport::new(device, &cache);
        let mode = if format.is_srgb() { ColorMode::Accurate } else { ColorMode::Web };
        let atlas = TextAtlas::with_color_mode(device, queue, &cache, format, mode);
        Self {
            layout: TextLayout::new(),
            swash: SwashCache::new(),
            viewport,
            atlas,
            renderers: Vec::new(),
            multisample: wgpu::MultisampleState { count: samples, mask: !0, alpha_to_coverage_enabled: false },
            active: Vec::new(),
        }
    }

    /// Prepare all layers' text for the given camera. `px_w/px_h` = target size in physical px.
    #[allow(clippy::too_many_arguments)]
    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        items: &[TextItem],
        layers: &[Layer],
        cam: &Camera,
        dpr: f32,
        px_w: u32,
        px_h: u32,
    ) {
        self.layout.update(items);
        self.viewport.update(queue, Resolution { width: px_w, height: px_h });
        let scale = cam.zoom * dpr;
        while self.renderers.len() < layers.len() {
            self.renderers.push(TextRenderer::new(&mut self.atlas, device, self.multisample, None));
        }
        self.active.clear();
        self.active.resize(layers.len(), false);
        let bounds = TextBounds { left: 0, top: 0, right: px_w as i32, bottom: px_h as i32 };
        for (li, layer) in layers.iter().enumerate() {
            if layer.texts.is_empty() {
                continue;
            }
            let entries = &self.layout.entries;
            let areas = items[layer.texts.clone()].iter().filter_map(|t| {
                let e = entries.get(&t.key)?;
                let voff = t.vcenter.map_or(0.0, |h| ((h - e.height) * 0.5).max(0.0));
                let left = (t.x - cam.x) * scale;
                let top = (t.y + voff - cam.y) * scale;
                // cull fully off-screen text cheaply
                let w_px = t.wrap.unwrap_or(f32::MAX / 4.0) * scale;
                if top > px_h as f32 || top + e.height * scale < 0.0 || left > px_w as f32 || left + w_px < 0.0 {
                    return None;
                }
                let [r, g, b, a] = t.color;
                Some(TextArea {
                    buffer: &e.buffer,
                    left,
                    top,
                    scale,
                    bounds,
                    default_color: GColor::rgba(r, g, b, a),
                    custom_glyphs: &[],
                })
            });
            let res = self.renderers[li].prepare(
                device,
                queue,
                &mut self.layout.font_system,
                &mut self.atlas,
                &self.viewport,
                areas,
                &mut self.swash,
            );
            if res.is_err() {
                // Atlas full (e.g. huge zoom). Trim and skip this layer's text for one frame.
                self.atlas.trim();
                continue;
            }
            self.active[li] = true;
        }
    }

    pub fn render(&self, layer: usize, pass: &mut wgpu::RenderPass<'_>) {
        if self.active.get(layer).copied().unwrap_or(false) {
            let _ = self.renderers[layer].render(&self.atlas, &self.viewport, pass);
        }
    }

    pub fn end_frame(&mut self) {
        self.atlas.trim();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(key: u128, text: &str, wrap: Option<f32>) -> TextItem {
        TextItem { key, text: text.into(), x: 0.0, y: 0.0, font_size: 20.0, wrap, align: Align::Left, vcenter: None, color: [0, 0, 0, 255] }
    }

    #[test]
    fn wraps_to_width_and_caches() {
        let mut l = TextLayout::new();
        let long = "the quick brown fox jumps over the lazy dog again and again";
        l.update(&[item(1, long, Some(120.0)), item(2, long, None)]);
        assert_eq!(l.reshaped, 2);
        let wrapped = l.height(1).unwrap();
        let single = l.height(2).unwrap();
        assert!(wrapped > single * 3.0, "wrapped={wrapped} single={single}");
        l.update(&[item(1, long, Some(120.0)), item(2, long, None)]);
        assert_eq!(l.reshaped, 0);
        let w = l.measure("hello", 20.0);
        assert!(w > 30.0 && w < 80.0, "{w}");
    }
}
