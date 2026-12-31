//! wgpu core shared by the on-screen renderer (canvas surface), PNG export and the native
//! benchmark: pipelines, grow-on-demand buffers, MSAA target, per-frame encoding.
//!
//! Camera-only frames: element geometry is in world space and the camera is a uniform, so the
//! built [`Content`] and its GPU buffers are kept while the content key (document version,
//! theme, eraser preview, text being edited), the tolerance bucket and the dpr stay the same
//! and the view stays inside the overscanned rect the content was culled to. Such a frame only
//! rebuilds the small overlay, writes `globals` and (if the view moved) re-prepares text.

use super::frame::{self, Content, LayerScratch, OverlayData, ShapeInstance};
use super::paths::{self, Fx, PathCache, PathVertex};
use super::text::{self, TextGpu, TextView};
use super::{Overlay, RenderStats, Scene, SliceSource, Theme};
use crate::camera::Camera;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use xtt_doc::Element;
use xtt_protocol::Rect;

/// Content is culled to the view grown by this fraction of its size on each side.
const OVERSCAN: f32 = 0.5;
/// Text is rasterized at a snapped scale until the zoom has been still this long.
const ZOOM_SETTLE_MS: f64 = 150.0;
/// Path-cache eviction runs every this many content builds.
const EVICT_EVERY: u64 = 60;

/// What a frame is rendered for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    /// Interactive frames: content caching, budgeted path refinement, snapped text while zooming.
    Screen,
    /// One-off exact render (PNG export): no caching, no budgets, exact text scale.
    Export,
}

/// What the cached [`Content`] was built for.
#[derive(Clone, Copy, Debug, Default)]
struct ContentState {
    key: Option<u64>,
    bucket: i32,
    dpr: f32,
    cull: Rect,
    /// Bumped on every content build (text prepare + upload key).
    generation: u64,
    /// No path mesh is waiting for refinement.
    complete: bool,
}

/// Identity of the scene's element content apart from the camera; None = rebuild every frame.
fn content_key(scene: &Scene) -> Option<u64> {
    let ov = scene.overlay;
    let mut h = Fx(scene.source.content_version()?);
    h.add(ov.theme as u64);
    let id_bits = |h: &mut Fx, id: xtt_doc::ElementId| {
        let v = id.0.as_u128();
        h.add(v as u64);
        h.add((v >> 64) as u64);
    };
    match ov.editing_text {
        Some(id) => id_bits(&mut h, id),
        None => h.add(0),
    }
    // The preview is drawn by the overlay; the content only leaves out its store copy.
    match &ov.preview {
        Some(p) => id_bits(&mut h, p.id),
        None => h.add(0),
    }
    h.add(ov.erasing.len() as u64);
    for id in &ov.erasing {
        id_bits(&mut h, *id);
    }
    Some(h.0)
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Globals {
    view_proj: [[f32; 4]; 4],
    px: [f32; 4],
}

struct GrowBuffer {
    buf: wgpu::Buffer,
    cap: u64,
    usage: wgpu::BufferUsages,
    label: &'static str,
}

impl GrowBuffer {
    fn new(device: &wgpu::Device, label: &'static str, usage: wgpu::BufferUsages, cap: u64) -> Self {
        let usage = usage | wgpu::BufferUsages::COPY_DST;
        let buf = device.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size: cap, usage, mapped_at_creation: false });
        Self { buf, cap, usage, label }
    }
    /// Make room for `len` bytes (power-of-two growth). Returns true when the buffer was
    /// reallocated, i.e. its previous contents are gone.
    fn reserve(&mut self, device: &wgpu::Device, len: u64) -> bool {
        if len <= self.cap {
            return false;
        }
        self.cap = len.next_power_of_two();
        self.buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(self.label),
            size: self.cap,
            usage: self.usage,
            mapped_at_creation: false,
        });
        true
    }
    /// Write `data` at byte `offset` (call [`Self::reserve`] first).
    fn write_at(&self, queue: &wgpu::Queue, offset: u64, data: &[u8]) {
        if !data.is_empty() {
            queue.write_buffer(&self.buf, offset, data);
        }
    }
}

fn bytes_of<T>(n: usize) -> u64 {
    (n * std::mem::size_of::<T>()) as u64
}

pub(crate) fn now_ms() -> f64 {
    #[cfg(target_arch = "wasm32")]
    {
        web_sys::window().and_then(|w| w.performance()).map_or(0.0, |p| p.now())
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        use std::sync::OnceLock;
        static START: OnceLock<std::time::Instant> = OnceLock::new();
        START.get_or_init(std::time::Instant::now).elapsed().as_secs_f64() * 1000.0
    }
}

pub struct Gpu {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub format: wgpu::TextureFormat,
    pub samples: u32,
    pub max_dim: u32,
    shape_pipeline: wgpu::RenderPipeline,
    path_pipeline: wgpu::RenderPipeline,
    globals_buf: wgpu::Buffer,
    globals_bg: wgpu::BindGroup,
    shape_buf: GrowBuffer,
    vbuf: GrowBuffer,
    ibuf: GrowBuffer,
    pub text: TextGpu,
    path_cache: PathCache,
    content: Content,
    overlay: OverlayData,
    scratch: LayerScratch,
    state: ContentState,
    /// Content generation currently in the GPU buffers.
    uploaded: Option<u64>,
    /// Overlay indices rebased after the content's vertices.
    overlay_indices: Vec<u32>,
    last_zoom: Option<f32>,
    zoom_changed_at: f64,
    /// The last frame drew text at a snapped (provisional) scale.
    provisional_text: bool,
    msaa: Option<(wgpu::TextureView, u32, u32)>,
    pub stats: RenderStats,
}

impl Gpu {
    pub fn new(device: wgpu::Device, queue: wgpu::Queue, format: wgpu::TextureFormat, samples: u32) -> Self {
        let max_dim = device.limits().max_texture_dimension_2d;
        let globals_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("xtt globals"),
            size: std::mem::size_of::<Globals>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("xtt globals"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let globals_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("xtt globals"),
            layout: &bgl,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: globals_buf.as_entire_binding() }],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("xtt"),
            bind_group_layouts: &[Some(&bgl)],
            immediate_size: 0,
        });
        let multisample = wgpu::MultisampleState { count: samples, mask: !0, alpha_to_coverage_enabled: false };
        let target = [Some(wgpu::ColorTargetState {
            format,
            blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
            write_mask: wgpu::ColorWrites::ALL,
        })];

        let shape_mod = device.create_shader_module(wgpu::include_wgsl!("shaders/shape.wgsl"));
        let shape_attrs = wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x2, 2 => Float32x4, 3 => Uint32, 4 => Unorm8x4, 5 => Unorm8x4];
        let shape_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("xtt shapes"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shape_mod,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<ShapeInstance>() as u64,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &shape_attrs,
                })],
            },
            primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleStrip, ..Default::default() },
            depth_stencil: None,
            multisample,
            fragment: Some(wgpu::FragmentState {
                module: &shape_mod,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &target,
            }),
            multiview_mask: None,
            cache: None,
        });

        let path_mod = device.create_shader_module(wgpu::include_wgsl!("shaders/path.wgsl"));
        let path_attrs = wgpu::vertex_attr_array![0 => Float32x2, 1 => Unorm8x4];
        let path_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("xtt paths"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &path_mod,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<PathVertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &path_attrs,
                })],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample,
            fragment: Some(wgpu::FragmentState {
                module: &path_mod,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &target,
            }),
            multiview_mask: None,
            cache: None,
        });

        let text = TextGpu::new(&device, &queue, format, samples);
        let shape_buf = GrowBuffer::new(&device, "xtt shape instances", wgpu::BufferUsages::VERTEX, 64 * 1024);
        let vbuf = GrowBuffer::new(&device, "xtt path vertices", wgpu::BufferUsages::VERTEX, 256 * 1024);
        let ibuf = GrowBuffer::new(&device, "xtt path indices", wgpu::BufferUsages::INDEX, 256 * 1024);
        Self {
            device,
            queue,
            format,
            samples,
            max_dim,
            shape_pipeline,
            path_pipeline,
            globals_buf,
            globals_bg,
            shape_buf,
            vbuf,
            ibuf,
            text,
            path_cache: PathCache::default(),
            content: Content::default(),
            overlay: OverlayData::default(),
            scratch: LayerScratch::default(),
            state: ContentState::default(),
            uploaded: None,
            overlay_indices: Vec::new(),
            last_zoom: None,
            zoom_changed_at: f64::NEG_INFINITY,
            provisional_text: false,
            msaa: None,
            stats: RenderStats::default(),
        }
    }

    /// Another frame would improve on the last one: path meshes are waiting for refinement,
    /// or text was drawn at a snapped scale and the zoom has now been still long enough.
    pub fn needs_redraw(&self) -> bool {
        !self.state.complete || (self.provisional_text && now_ms() - self.zoom_changed_at >= ZOOM_SETTLE_MS)
    }

    /// Drop the cached content (it will be rebuilt by the next frame).
    pub fn invalidate(&mut self) {
        self.state.key = None;
        self.uploaded = None;
        self.text.invalidate();
    }

    fn msaa_texture(&self, w: u32, h: u32) -> wgpu::TextureView {
        self.device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("xtt msaa"),
                size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: self.samples,
                dimension: wgpu::TextureDimension::D2,
                format: self.format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
            })
            .create_view(&Default::default())
    }

    /// Build what changed, upload it and encode one frame into `target` (size `w`×`h` physical
    /// px). `Target::Export` renders exactly and doesn't use (or keep) the cached content.
    pub fn encode(&mut self, scene: &Scene, target: &wgpu::TextureView, w: u32, h: u32, dpr: f32, mode: Target) -> wgpu::CommandBuffer {
        let t0 = now_ms();
        let cam = scene.camera;
        let export = mode == Target::Export;
        let ppw = cam.zoom.max(1e-4) * dpr.max(0.5);
        let (bucket, _) = paths::tolerance_for_zoom(ppw);
        let view = cam.view_rect();
        let key = if export { None } else { content_key(scene) };
        let st = self.state;
        let reuse = key.is_some()
            && st.key == key
            && st.bucket == bucket
            && st.dpr == dpr
            && st.complete
            && frame::contains(&st.cull, &view);
        self.text.layout.reshaped = 0;
        let mut retessellated = 0;
        if !reuse {
            let cull = if export { view } else { frame::overscan(view, OVERSCAN) };
            self.path_cache.begin_frame_with_budget(if export { u32::MAX } else { paths::REFINE_PER_FRAME });
            self.text.layout.begin_frame();
            frame::build_content(scene, cull, bucket, &mut self.path_cache, &mut self.text.layout, &mut self.scratch, &mut self.content);
            retessellated = self.path_cache.misses;
            self.state = ContentState {
                key,
                bucket,
                dpr,
                cull,
                generation: st.generation + 1,
                complete: self.path_cache.pending == 0,
            };
            self.text.layout.evict(self.content.texts.len());
            if self.path_cache.frame().is_multiple_of(EVICT_EVERY) {
                self.path_cache.evict(120);
            }
        }
        frame::build_overlay(scene, &mut self.path_cache, &mut self.text.layout, &mut self.overlay);
        let t_build = now_ms();

        // --- upload: shapes [content | grid | overlay], verts/indices [content | overlay] ---
        let (c, o) = (&self.content, &self.overlay);
        let grid_at = c.shapes.len() as u32;
        let ov_s0 = grid_at + o.grid.is_some() as u32;
        let shapes_total = ov_s0 as usize + o.shapes.len();
        let (c_verts, c_idx) = (c.mesh.verts.len(), c.mesh.indices.len());
        let idx_total = (c_idx + o.mesh.indices.len()) as u32;
        let grown = self.shape_buf.reserve(&self.device, bytes_of::<ShapeInstance>(shapes_total))
            | self.vbuf.reserve(&self.device, bytes_of::<PathVertex>(c_verts + o.mesh.verts.len()))
            | self.ibuf.reserve(&self.device, bytes_of::<u32>(idx_total as usize));
        let generation = self.state.generation;
        let upload_content = grown || self.uploaded != Some(generation);
        if upload_content {
            self.shape_buf.write_at(&self.queue, 0, bytemuck::cast_slice(&c.shapes));
            self.vbuf.write_at(&self.queue, 0, bytemuck::cast_slice(&c.mesh.verts));
            self.ibuf.write_at(&self.queue, 0, bytemuck::cast_slice(&c.mesh.indices));
            self.uploaded = if export { None } else { Some(generation) };
        }
        if let Some(g) = &o.grid {
            self.shape_buf.write_at(&self.queue, bytes_of::<ShapeInstance>(grid_at as usize), bytemuck::bytes_of(g));
        }
        self.shape_buf.write_at(&self.queue, bytes_of::<ShapeInstance>(ov_s0 as usize), bytemuck::cast_slice(&o.shapes));
        self.vbuf.write_at(&self.queue, bytes_of::<PathVertex>(c_verts), bytemuck::cast_slice(&o.mesh.verts));
        self.overlay_indices.clear();
        self.overlay_indices.extend(o.mesh.indices.iter().map(|i| i + c_verts as u32));
        self.ibuf.write_at(&self.queue, bytes_of::<u32>(c_idx), bytemuck::cast_slice(&self.overlay_indices));

        let globals = Globals { view_proj: cam.view_proj(), px: [1.0 / ppw.max(1e-6), ppw, 0.0, 0.0] };
        self.queue.write_buffer(&self.globals_buf, 0, bytemuck::bytes_of(&globals));

        // Text: rasterize at a snapped scale while the zoom is changing (glyphs are cached per
        // raster size), then once more at the exact scale when it settles.
        let raster_scale = if export {
            ppw
        } else {
            if self.last_zoom.is_some_and(|z| z != cam.zoom) {
                self.zoom_changed_at = t0;
            }
            self.last_zoom = Some(cam.zoom);
            if t0 - self.zoom_changed_at < ZOOM_SETTLE_MS { text::snap_scale(ppw) } else { ppw }
        };
        self.provisional_text = !export && raster_scale != ppw;
        let tv = TextView { camera: cam, scale: ppw, raster_scale, px_w: w, px_h: h };
        self.text.prepare(&self.device, &self.queue, &c.texts, &c.layers, &o.texts, generation, &tv);

        let temp_msaa;
        let msaa_view = if self.samples > 1 {
            if !export {
                if !matches!(&self.msaa, Some((_, mw, mh)) if *mw == w && *mh == h) {
                    self.msaa = Some((self.msaa_texture(w, h), w, h));
                }
                self.msaa.as_ref().map(|m| &m.0)
            } else {
                temp_msaa = self.msaa_texture(w, h);
                Some(&temp_msaa)
            }
        } else {
            None
        };

        let bg = scene.background.0;
        let a = bg[3] as f64 / 255.0;
        let clear = wgpu::Color { r: bg[0] as f64 / 255.0 * a, g: bg[1] as f64 / 255.0 * a, b: bg[2] as f64 / 255.0 * a, a };
        let mut enc = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("xtt frame") });
        let mut draws = 0u32;
        {
            let (view, resolve) = match msaa_view {
                Some(m) => (m, Some(target)),
                None => (target, None),
            };
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("xtt main"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: resolve,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(clear),
                        store: if resolve.is_some() { wgpu::StoreOp::Discard } else { wgpu::StoreOp::Store },
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_bind_group(0, &self.globals_bg, &[]);
            let shapes = |pass: &mut wgpu::RenderPass<'_>, r: std::ops::Range<u32>| {
                pass.set_pipeline(&self.shape_pipeline);
                pass.set_vertex_buffer(0, self.shape_buf.buf.slice(..));
                pass.draw(0..4, r);
            };
            let paths = |pass: &mut wgpu::RenderPass<'_>, r: std::ops::Range<u32>| {
                pass.set_pipeline(&self.path_pipeline);
                pass.set_bind_group(0, &self.globals_bg, &[]);
                pass.set_vertex_buffer(0, self.vbuf.buf.slice(..));
                pass.set_index_buffer(self.ibuf.buf.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(r, 0, 0..1);
            };
            // grid beneath everything
            if o.grid.is_some() {
                shapes(&mut pass, grid_at..grid_at + 1);
                draws += 1;
            }
            for (li, layer) in c.layers.iter().enumerate() {
                if !layer.shapes.is_empty() {
                    shapes(&mut pass, layer.shapes.clone());
                    draws += 1;
                }
                if !layer.indices.is_empty() {
                    paths(&mut pass, layer.indices.clone());
                    draws += 1;
                }
                if !layer.texts.is_empty() {
                    self.text.render(li, &mut pass);
                    pass.set_bind_group(0, &self.globals_bg, &[]);
                    draws += 1;
                }
            }
            // overlay last
            let under = c_idx as u32 + o.mesh_under;
            if o.mesh_under > 0 {
                paths(&mut pass, c_idx as u32..under);
                draws += 1;
            }
            if !o.shapes.is_empty() {
                shapes(&mut pass, ov_s0..shapes_total as u32);
                draws += 1;
            }
            if under < idx_total {
                paths(&mut pass, under..idx_total);
                draws += 1;
            }
            if !o.texts.is_empty() {
                self.text.render_overlay(&mut pass);
                draws += 1;
            }
        }
        let cmd = enc.finish();
        let t_end = now_ms();
        let s = &mut self.stats;
        s.build_ms = (t_build - t0) as f32;
        s.cpu_ms = (t_end - t0) as f32;
        s.avg_cpu_ms = if s.frames == 0 { s.cpu_ms } else { s.avg_cpu_ms * 0.9 + s.cpu_ms * 0.1 };
        s.frames += 1;
        s.elements = c.elements;
        s.shape_instances = shapes_total as u32;
        s.path_vertices = (c_verts + o.mesh.verts.len()) as u32;
        s.path_triangles = idx_total / 3;
        s.text_items = (c.texts.len() + o.texts.len()) as u32;
        s.layers = c.layers.len() as u32 + 1;
        s.draw_calls = draws;
        s.retessellated = retessellated;
        s.reshaped_text = self.text.layout.reshaped;
        s.rebuilt = !reuse;
        s.text_prepared = self.text.prepared;
        s.pending_paths = if reuse { 0 } else { self.path_cache.pending };
        s.total_build_ms += s.build_ms as f64;
        s.total_cpu_ms += s.cpu_ms as f64;
        s.total_retessellated += s.retessellated as u64;
        s.total_reshaped_text += s.reshaped_text as u64;
        s.total_rebuilds += !reuse as u64;
        cmd
    }

    /// Render `elements` offscreen and return an encoded PNG (straight alpha). The returned
    /// future does not borrow `self`; the GPU work is submitted before it is returned.
    pub fn export_png(
        &mut self,
        elements: &[&Element],
        bounds: Rect,
        scale: f32,
        theme: Theme,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<u8>, String>>>> {
        let (w, h, scale) = export_size(bounds, scale, self.max_dim);
        let tex = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("xtt export"),
            size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: self.format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = tex.create_view(&Default::default());
        let cam = Camera { x: bounds.x, y: bounds.y, zoom: scale, width: w as f32, height: h as f32, dpr: 1.0 };
        let overlay = Overlay { theme, ..Default::default() };
        let source = SliceSource::new(elements);
        let scene = Scene { camera: &cam, source: &source, overlay: &overlay, background: theme.background() };
        let saved_stats = self.stats.clone();
        let cmd = self.encode(&scene, &view, w, h, 1.0, Target::Export);
        self.stats = saved_stats;
        self.invalidate();

        let row = align_to(w * 4, wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let buf = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("xtt export readback"),
            size: row as u64 * h as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut enc = self.device.create_command_encoder(&Default::default());
        enc.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo { texture: &tex, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            wgpu::TexelCopyBufferInfo { buffer: &buf, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: Some(h) } },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
        self.queue.submit([cmd, enc.finish()]);

        let done: Arc<Mutex<Option<Result<(), wgpu::BufferAsyncError>>>> = Arc::new(Mutex::new(None));
        let d2 = done.clone();
        buf.slice(..).map_async(wgpu::MapMode::Read, move |r| *d2.lock().unwrap() = Some(r));
        let device = self.device.clone();
        let bgra = matches!(self.format, wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb);
        Box::pin(async move {
            loop {
                #[cfg(not(target_arch = "wasm32"))]
                let _ = device.poll(wgpu::PollType::wait_indefinitely());
                #[cfg(target_arch = "wasm32")]
                let _ = device.poll(wgpu::PollType::Poll);
                if let Some(r) = done.lock().unwrap().take() {
                    r.map_err(|e| format!("readback failed: {e}"))?;
                    break;
                }
                yield_now().await;
            }
            let rgba = {
                let data = buf.slice(..).get_mapped_range().map_err(|e| format!("map range: {e:?}"))?;
                unpad_rows(&data, w, h, row, bgra)
            };
            buf.unmap();
            encode_png(&rgba, w, h)
        })
    }
}

pub fn align_to(v: u32, a: u32) -> u32 {
    v.div_ceil(a) * a
}

/// Pixel size of an export, shrinking `scale` if needed to fit the device's max texture size.
pub fn export_size(bounds: Rect, scale: f32, max_dim: u32) -> (u32, u32, f32) {
    let mut scale = scale.max(0.01);
    let longest = bounds.w.max(bounds.h).max(1.0) * scale;
    if longest > max_dim as f32 {
        scale *= max_dim as f32 / longest;
    }
    let w = ((bounds.w.max(1.0) * scale).ceil() as u32).clamp(1, max_dim);
    let h = ((bounds.h.max(1.0) * scale).ceil() as u32).clamp(1, max_dim);
    (w, h, scale)
}

/// Strip row padding, swizzle BGRA→RGBA if needed, and un-premultiply alpha.
pub fn unpad_rows(data: &[u8], w: u32, h: u32, row: u32, bgra: bool) -> Vec<u8> {
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h as usize {
        let r = &data[y * row as usize..y * row as usize + w as usize * 4];
        for px in r.as_chunks::<4>().0 {
            let (mut c0, c1, mut c2, a) = (px[0], px[1], px[2], px[3]);
            if bgra {
                std::mem::swap(&mut c0, &mut c2);
            }
            let un = |c: u8| if a == 0 { 0 } else { ((c as u32 * 255 + a as u32 / 2) / a as u32).min(255) as u8 };
            if a == 255 {
                out.extend_from_slice(&[c0, c1, c2, a]);
            } else {
                out.extend_from_slice(&[un(c0), un(c1), un(c2), a]);
            }
        }
    }
    out
}

pub fn encode_png(rgba: &[u8], w: u32, h: u32) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, w, h);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut wr = enc.write_header().map_err(|e| e.to_string())?;
        wr.write_image_data(rgba).map_err(|e| e.to_string())?;
    }
    Ok(out)
}

/// Yield to the event loop (wasm: a setTimeout(0) macrotask) so GPU callbacks can fire.
async fn yield_now() {
    #[cfg(target_arch = "wasm32")]
    {
        let p = js_sys::Promise::new(&mut |res, _rej| {
            if let Some(w) = web_sys::window() {
                let _ = w.set_timeout_with_callback(&res);
            }
        });
        let _ = wasm_bindgen_futures::JsFuture::from(p).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Selecting an arrow only adds to the overlay: the content isn't rebuilt.
    #[test]
    fn selecting_an_arrow_keeps_the_content_key() {
        use crate::store::Store;
        use crate::tools::Tools;
        use xtt_doc::{Color, ElementKind, Field, Point, Routing};

        let mut store = Store::default();
        let fields = vec![
            Field::Points(vec![Point { x: 0.0, y: 0.0 }, Point { x: 100.0, y: 0.0 }]),
            Field::Routing(Routing::Elbow),
        ];
        let op = xtt_doc::ops::create(&mut store.doc, 1, ElementKind::Arrow, fields);
        store.apply(&op);
        let mut tools = Tools::new(1);
        let camera = Camera::default();
        let mut overlay = Overlay::default();
        let key = |store: &Store, camera: &Camera, overlay: &Overlay| {
            content_key(&Scene { camera, source: store, overlay, background: Color([0; 4]) })
        };
        tools.fill_overlay(&store, &mut overlay);
        let before = key(&store, &camera, &overlay);
        tools.select(vec![op.id()]);
        tools.fill_overlay(&store, &mut overlay);
        assert_eq!(overlay.segments.len(), 1);
        assert!(before.is_some());
        assert_eq!(key(&store, &camera, &overlay), before);
    }

    #[test]
    fn export_size_fits_limits() {
        let (w, h, s) = export_size(Rect { x: 0.0, y: 0.0, w: 1000.0, h: 500.0 }, 2.0, 8192);
        assert_eq!((w, h, s), (2000, 1000, 2.0));
        let (w, h, _) = export_size(Rect { x: 0.0, y: 0.0, w: 10000.0, h: 500.0 }, 1.0, 2048);
        assert_eq!(w, 2048);
        assert!(h <= 103);
    }

    #[test]
    fn unpad_swizzles_and_unpremultiplies() {
        let data = [10u8, 20, 30, 255, 9, 9, 9, 9, 0, 64, 128, 128, 7, 7, 7, 7];
        let out = unpad_rows(&data, 1, 2, 8, true);
        assert_eq!(&out[..4], &[30, 20, 10, 255]);
        assert_eq!(&out[4..], &[255, 128, 0, 128]);
        let png = encode_png(&out, 1, 2).unwrap();
        assert_eq!(&png[1..4], b"PNG");
    }
}
