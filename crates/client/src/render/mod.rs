//! Rendering. OWNER: Eng 3.
//!
//! Contract: the app builds a [`Scene`] each dirty frame and calls
//! [`Renderer::render`]. The renderer never mutates app state. The trait keeps
//! the backend swappable (wgpu WebGPU primary, wgpu WebGL2 fallback).
//!
//! Layout:
//!   frame.rs  — Scene → instance/vertex/text arrays + paint-order layers (pure, tested)
//!   paths.rs  — lyon tessellation of lines/arrows/freehand + per-element cache (pure, tested)
//!   text.rs   — glyphon text layout cache + per-layer text renderers
//!   gpu.rs    — wgpu pipelines/buffers/encoding, offscreen PNG export
//!   web.rs    — canvas surface, `create()`, resize/DPR, surface-loss recovery (wasm only)
//!   demo.rs   — `render_demo()` debug entry point (wasm only)

pub mod frame;
pub mod gpu;
#[cfg(test)]
mod catalogue_tests;
#[cfg(test)]
mod library_tests;
pub mod paths;
mod cells;
mod lines;
mod sections;
mod turned;
#[cfg(test)]
mod turned_tests;
#[cfg(test)]
mod process_tests;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod turned_gpu;
pub mod style;
pub mod text;
pub mod tokens;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod bench;
#[cfg(target_arch = "wasm32")]
mod demo;
#[cfg(target_arch = "wasm32")]
mod web;

use crate::camera::Camera;
pub use style::Theme;
use std::future::Future;
use std::pin::Pin;
use xtt_doc::{Color, Element, ElementId, Point};
use xtt_protocol::Rect;

/// Transient, non-document visuals drawn above elements.
#[derive(Clone, Debug, Default)]
pub struct Overlay {
    /// Local selection: bounding boxes with handles.
    pub selection: Vec<SelectionBox>,
    /// The horizontal and vertical segments of the selected elbow arrow (world space). Those
    /// long enough on screen get a handle in the middle.
    pub segments: Vec<[Point; 2]>,
    /// The segment chosen with Tab: its handle is always drawn, filled with the accent.
    pub chosen_segment: Option<[Point; 2]>,
    /// The first and last point of the selected arrow (world space): each gets a handle.
    pub ends: Option<[Point; 2]>,
    /// Which of `ends` the keyboard is on: filled, with an outer ring.
    pub focused_end: Option<usize>,
    /// The shape an arrow end would attach to: outlined, with its attachment points.
    pub attach: Option<AttachHint>,
    /// Marquee drag rectangle (world space).
    pub marquee: Option<Rect>,
    /// Element being drawn right now (not yet committed), rendered like a normal element.
    pub preview: Option<Element>,
    /// Hovered element outline.
    pub hover: Option<ElementId>,
    pub remote_cursors: Vec<RemoteCursor>,
    /// Elements selected by peers, outlined in the peer's color.
    pub remote_selections: Vec<(ElementId, Color)>,
    /// Element currently being text-edited via the DOM overlay (renderer should skip its text).
    pub editing_text: Option<ElementId>,
    pub show_grid: bool,
    /// (additive, eraser preview) Elements about to be erased: drawn at 30 % opacity, no box.
    pub erasing: Vec<ElementId>,
    /// (additive) Canvas theme: accent, grid dots, default-ink remap. Scene.background is
    /// still passed by the app — use `Theme::background()` for the spec colors.
    pub theme: Theme,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AttachHint {
    pub id: ElementId,
    /// Show the attachment points (not only the outline).
    pub dots: bool,
    /// The one the end would snap to, in [`crate::tools::pins::DOT_ANCHORS`] order.
    pub snap: Option<usize>,
}

#[derive(Clone, Debug)]
pub struct SelectionBox {
    pub id: Option<ElementId>, // None = group box around a multi-selection
    pub rect: Rect,
    pub rotation: f32,
    pub show_handles: bool,
    /// With the handles, the one that turns (a shape with sections has none).
    pub rotate_handle: bool,
}

#[derive(Clone, Debug)]
pub struct RemoteCursor {
    pub world: Point,
    pub color: Color,
    pub name: String,
}

/// An element returned by [`SceneSource::query`].
#[derive(Clone, Copy, Debug)]
pub struct Visible<'a> {
    pub el: &'a Element,
    /// Its render bounds ([`frame::element_aabb`]).
    pub aabb: Rect,
    /// Per-element change counter for render caches; 0 = unknown (content is hashed instead).
    pub version: u64,
}

/// Where the renderer gets document elements from. The renderer decides what to cull to (an
/// overscanned view) and only asks when it actually rebuilds the frame's content.
pub trait SceneSource {
    /// Live elements whose render bounds meet `r`, in paint order.
    fn query(&self, r: Rect) -> Vec<Visible<'_>>;
    /// Live element by id (overlay outlines).
    fn get(&self, id: ElementId) -> Option<&Element>;
    /// Changes whenever any element changes. None = unknown: content is rebuilt every frame.
    fn content_version(&self) -> Option<u64> {
        None
    }
}

/// A fixed list of elements (paint order) as a [`SceneSource`]: export, benchmarks, tests.
pub struct SliceSource<'a> {
    pub elements: &'a [&'a Element],
    /// Some(v) promises the slice won't change while `v` stays the same.
    pub version: Option<u64>,
}

impl<'a> SliceSource<'a> {
    pub fn new(elements: &'a [&'a Element]) -> Self {
        Self { elements, version: None }
    }
}

impl SceneSource for SliceSource<'_> {
    fn query(&self, r: Rect) -> Vec<Visible<'_>> {
        self.elements
            .iter()
            .filter(|e| e.is_live())
            .map(|e| Visible { el: e, aabb: frame::element_aabb(e), version: 0 })
            .filter(|v| frame::intersects(&v.aabb, &r))
            .collect()
    }
    fn get(&self, id: ElementId) -> Option<&Element> {
        self.elements.iter().copied().find(|e| e.id == id && e.is_live())
    }
    fn content_version(&self) -> Option<u64> {
        self.version
    }
}

pub struct Scene<'a> {
    pub camera: &'a Camera,
    pub source: &'a dyn SceneSource,
    pub overlay: &'a Overlay,
    pub background: Color,
}

/// Per-frame debug statistics (additive; shown in a debug UI / used by benchmarks).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RenderStats {
    /// CPU time of the last `render()` (frame build + upload + encode + submit), ms.
    pub cpu_ms: f32,
    /// Exponential moving average of `cpu_ms`.
    pub avg_cpu_ms: f32,
    /// Part of `cpu_ms` spent building instance/vertex arrays.
    pub build_ms: f32,
    pub frames: u64,
    pub elements: u32,
    pub shape_instances: u32,
    pub path_vertices: u32,
    pub path_triangles: u32,
    pub text_items: u32,
    pub layers: u32,
    pub draw_calls: u32,
    /// Path elements re-tessellated this frame (cache misses).
    pub retessellated: u32,
    /// Text buffers re-shaped this frame.
    pub reshaped_text: u32,
    /// Whether this frame rebuilt and re-uploaded the element content (false: camera-only).
    pub rebuilt: bool,
    /// Text layers whose glyph vertices were rebuilt this frame.
    pub text_prepared: u32,
    /// Path meshes still drawn from another zoom bucket, waiting to be refined.
    pub pending_paths: u32,
    pub total_rebuilds: u64,
    /// Running totals since the renderer was created, so a probe that samples less often than
    /// once per rendered frame can still diff them over an interval.
    pub total_build_ms: f64,
    pub total_cpu_ms: f64,
    pub total_retessellated: u64,
    pub total_reshaped_text: u64,
}

impl RenderStats {
    /// JSON object published as `window.__xtt_render_stats` (debug only; read by e2e perf probes).
    /// `extra` is appended verbatim as more `"key":value` members (without a leading comma).
    pub fn to_json(&self, backend: &str, ts: f64, extra: &str) -> String {
        let s = self;
        format!(
            "{{\"backend\":\"{backend}\",\"cpu_ms\":{:.3},\"avg_cpu_ms\":{:.3},\"build_ms\":{:.3},\"frames\":{},\"elements\":{},\"draw_calls\":{},\"layers\":{},\"shapes\":{},\"path_tris\":{},\"texts\":{},\"retess\":{},\"reshaped\":{},\"rebuilt\":{},\"text_prepared\":{},\"pending_paths\":{},\"total_build_ms\":{:.3},\"total_cpu_ms\":{:.3},\"total_retess\":{},\"total_reshaped\":{},\"total_rebuilds\":{},\"ts\":{ts:.1}{}{extra}}}",
            s.cpu_ms,
            s.avg_cpu_ms,
            s.build_ms,
            s.frames,
            s.elements,
            s.draw_calls,
            s.layers,
            s.shape_instances,
            s.path_triangles,
            s.text_items,
            s.retessellated,
            s.reshaped_text,
            s.rebuilt,
            s.text_prepared,
            s.pending_paths,
            s.total_build_ms,
            s.total_cpu_ms,
            s.total_retessellated,
            s.total_reshaped_text,
            s.total_rebuilds,
            if extra.is_empty() { "" } else { "," },
        )
    }
}

/// Future returned by PNG export. It owns everything it needs (does not borrow the renderer).
pub type PngFuture = Pin<Box<dyn Future<Output = Result<Vec<u8>, String>>>>;

pub trait Renderer {
    fn resize(&mut self, width_css: f32, height_css: f32, dpr: f32);
    fn render(&mut self, scene: &Scene);
    /// Which backend actually initialized, e.g. "webgpu" or "webgl2" (shown in debug UI).
    fn backend_name(&self) -> &'static str;
    /// Last-frame statistics (frame time, draw calls, …).
    fn stats(&self) -> RenderStats {
        RenderStats::default()
    }
    /// True when the last frame was provisional (text rasterized at a snapped zoom, or path
    /// meshes from another zoom bucket) and another render would refine it.
    fn needs_redraw(&self) -> bool {
        false
    }
    /// Render `elements` (paint order) covering world-space `bounds` at `scale` px per world
    /// unit into an offscreen texture and return PNG bytes, drawn in `theme` (its background and
    /// palette mapping).
    fn export_png(&mut self, elements: &[&Element], bounds: Rect, scale: f32, theme: Theme) -> PngFuture {
        let _ = (elements, bounds, scale, theme);
        Box::pin(async { Err("export not supported by this renderer".to_string()) })
    }
}

/// Create the renderer for `canvas`: WebGPU when `navigator.gpu` yields an adapter, else WebGL2.
#[cfg(target_arch = "wasm32")]
pub async fn create(canvas: web_sys::HtmlCanvasElement) -> Result<Box<dyn Renderer>, wasm_bindgen::JsValue> {
    web::WebRenderer::create(canvas).await.map(|r| Box::new(r) as Box<dyn Renderer>)
}

/// Convenience wrapper: PNG of `elements` within `bounds` (add your own padding) at `scale`.
pub async fn export_png(
    renderer: &mut dyn Renderer,
    elements: &[&Element],
    bounds: Rect,
    scale: f32,
    theme: Theme,
) -> Result<Vec<u8>, String> {
    renderer.export_png(elements, bounds, scale, theme).await
}

/// Union of element bounds (rotation + stroke included) plus `padding`, for export.
pub fn content_bounds(elements: &[&Element], padding: f32) -> Option<Rect> {
    let mut it = elements.iter().map(|e| frame::element_aabb(e));
    let first = it.next()?;
    let (mut x0, mut y0, mut x1, mut y1) = (first.x, first.y, first.x + first.w, first.y + first.h);
    for r in it {
        x0 = x0.min(r.x);
        y0 = y0.min(r.y);
        x1 = x1.max(r.x + r.w);
        y1 = y1.max(r.y + r.h);
    }
    Some(Rect { x: x0 - padding, y: y0 - padding, w: x1 - x0 + 2.0 * padding, h: y1 - y0 + 2.0 * padding })
}

/// Headless renderer (native or wasm) rendering into an offscreen texture: used by the native
/// benchmark/tests. Not used by the app.
pub struct Headless {
    pub gpu: gpu::Gpu,
    target: wgpu::Texture,
    view: wgpu::TextureView,
    w: u32,
    h: u32,
}

impl Headless {
    pub async fn new(w: u32, h: u32) -> Result<Self, String> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions::default())
            .await
            .map_err(|e| e.to_string())?;
        let (device, queue) = adapter.request_device(&wgpu::DeviceDescriptor::default()).await.map_err(|e| e.to_string())?;
        let format = wgpu::TextureFormat::Rgba8Unorm;
        let samples = if adapter.get_texture_format_features(format).flags.sample_count_supported(4) { 4 } else { 1 };
        let gpu = gpu::Gpu::new(device, queue, format, samples);
        let (target, view) = Self::make_target(&gpu, w, h);
        Ok(Self { gpu, target, view, w, h })
    }

    fn make_target(gpu: &gpu::Gpu, w: u32, h: u32) -> (wgpu::Texture, wgpu::TextureView) {
        let t = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("headless target"),
            size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: gpu.format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let v = t.create_view(&Default::default());
        (t, v)
    }

    pub fn target(&self) -> &wgpu::Texture {
        &self.target
    }

    /// Render and block until the GPU finished (native: true GPU frame time).
    pub fn render_sync(&mut self, scene: &Scene) {
        let cmd = self.gpu.encode(scene, &self.view, self.w, self.h, scene.camera.dpr, gpu::Target::Screen);
        self.gpu.queue.submit([cmd]);
        #[cfg(not(target_arch = "wasm32"))]
        let _ = self.gpu.device.poll(wgpu::PollType::wait_indefinitely());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use xtt_doc::{ElementKind, Transform};

    /// The shaders only compile inside a device (wasm, or the GPU bench), so parse and
    /// validate them here to catch WGSL mistakes in plain `cargo test`.
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn shaders_validate() {
        use wgpu::naga;
        for (name, src) in [("shape.wgsl", include_str!("shaders/shape.wgsl")), ("path.wgsl", include_str!("shaders/path.wgsl"))] {
            let module = naga::front::wgsl::parse_str(src).unwrap_or_else(|e| panic!("{name}: {}", e.emit_to_string(src)));
            naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::empty())
                .validate(&module)
                .unwrap_or_else(|e| panic!("{name}: {e:?}"));
        }
    }

    #[test]
    fn content_bounds_unions_and_pads() {
        let mut a = Element::new(ElementId::new(), ElementKind::Rectangle);
        a.transform = Transform { x: 0.0, y: 0.0, w: 10.0, h: 10.0, rotation: 0.0 };
        let mut b = a.clone();
        b.transform.x = 100.0;
        let r = content_bounds(&[&a, &b], 5.0).unwrap();
        assert!(r.x < -5.0 && r.x + r.w > 115.0);
        assert!(content_bounds(&[], 1.0).is_none());
    }

    #[test]
    fn stats_json_parses() {
        let s = RenderStats { build_ms: 1.5, frames: 3, total_retessellated: 7, total_reshaped_text: 2, ..Default::default() };
        let plain: serde_json::Value = serde_json::from_str(&s.to_json("webgpu", 12.0, "")).unwrap();
        assert_eq!(plain["backend"], "webgpu");
        assert_eq!(plain["frames"], 3);
        assert_eq!(plain["total_retess"], 7);
        let extra: serde_json::Value =
            serde_json::from_str(&s.to_json("webgl2", 0.0, "\"camera\":{\"x\":1,\"y\":2,\"zoom\":0.5},\"selected\":4")).unwrap();
        assert_eq!(extra["camera"]["zoom"], 0.5);
        assert_eq!(extra["selected"], 4);
        assert_eq!(extra["total_reshaped"], 2);
    }
}
