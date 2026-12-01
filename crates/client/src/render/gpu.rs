//! wgpu core shared by the on-screen renderer (canvas surface), PNG export and the native
//! benchmark: pipelines, grow-on-demand buffers, MSAA target, per-frame encoding.

use super::frame::{self, FrameData, ShapeInstance};
use super::paths::{PathCache, PathVertex};
use super::text::TextGpu;
use super::{Overlay, RenderStats, Scene};
use crate::camera::Camera;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use xtt_doc::{Color, Element};
use xtt_protocol::Rect;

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
    /// Upload `data`, reallocating (power-of-two growth) only when it doesn't fit.
    fn write(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, data: &[u8]) {
        let len = data.len() as u64;
        if len > self.cap {
            self.cap = len.next_power_of_two();
            self.buf = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(self.label),
                size: self.cap,
                usage: self.usage,
                mapped_at_creation: false,
            });
        }
        if len > 0 {
            queue.write_buffer(&self.buf, 0, data);
        }
    }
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
    frame: FrameData,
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
            frame: FrameData::default(),
            msaa: None,
            stats: RenderStats::default(),
        }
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

    /// Build + upload + encode one frame into `target` (size `w`×`h` physical px).
    /// `own_msaa`: use (and cache) the shared MSAA texture; false allocates a temporary one.
    pub fn encode(&mut self, scene: &Scene, target: &wgpu::TextureView, w: u32, h: u32, dpr: f32, own_msaa: bool) -> wgpu::CommandBuffer {
        let t0 = now_ms();
        let cam = scene.camera;
        self.path_cache.begin_frame();
        {
            let layout = &mut self.text.layout;
            let mut measure = |s: &str, f: f32| layout.measure(s, f);
            frame::build_frame(scene, &mut self.path_cache, &mut measure, &mut self.frame);
        }
        self.path_cache.evict(120);
        let t_build = now_ms();

        let f = &self.frame;
        self.shape_buf.write(&self.device, &self.queue, bytemuck::cast_slice(&f.shapes));
        self.vbuf.write(&self.device, &self.queue, bytemuck::cast_slice(&f.mesh.verts));
        self.ibuf.write(&self.device, &self.queue, bytemuck::cast_slice(&f.mesh.indices));
        let ppw = cam.zoom * dpr;
        let globals = Globals { view_proj: cam.view_proj(), px: [1.0 / ppw.max(1e-6), ppw, 0.0, 0.0] };
        self.queue.write_buffer(&self.globals_buf, 0, bytemuck::bytes_of(&globals));
        self.text.prepare(&self.device, &self.queue, &f.texts, &f.layers, cam, dpr, w, h);

        let temp_msaa;
        let msaa_view = if self.samples > 1 {
            if own_msaa {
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
            for (li, layer) in f.layers.iter().enumerate() {
                if !layer.shapes.is_empty() {
                    pass.set_pipeline(&self.shape_pipeline);
                    pass.set_vertex_buffer(0, self.shape_buf.buf.slice(..));
                    pass.draw(0..4, layer.shapes.clone());
                    draws += 1;
                }
                if !layer.indices.is_empty() {
                    pass.set_pipeline(&self.path_pipeline);
                    pass.set_bind_group(0, &self.globals_bg, &[]);
                    pass.set_vertex_buffer(0, self.vbuf.buf.slice(..));
                    pass.set_index_buffer(self.ibuf.buf.slice(..), wgpu::IndexFormat::Uint32);
                    pass.draw_indexed(layer.indices.clone(), 0, 0..1);
                    draws += 1;
                }
                if !layer.texts.is_empty() {
                    self.text.render(li, &mut pass);
                    pass.set_bind_group(0, &self.globals_bg, &[]);
                    draws += 1;
                }
            }
        }
        let cmd = enc.finish();
        let t_end = now_ms();
        let s = &mut self.stats;
        s.build_ms = (t_build - t0) as f32;
        s.cpu_ms = (t_end - t0) as f32;
        s.avg_cpu_ms = if s.frames == 0 { s.cpu_ms } else { s.avg_cpu_ms * 0.9 + s.cpu_ms * 0.1 };
        s.frames += 1;
        s.elements = scene.elements.len() as u32;
        s.shape_instances = f.shapes.len() as u32;
        s.path_vertices = f.mesh.verts.len() as u32;
        s.path_triangles = f.mesh.indices.len() as u32 / 3;
        s.text_items = f.texts.len() as u32;
        s.layers = f.layers.len() as u32;
        s.draw_calls = draws;
        s.retessellated = self.path_cache.misses;
        s.reshaped_text = self.text.layout.reshaped;
        s.total_build_ms += s.build_ms as f64;
        s.total_cpu_ms += s.cpu_ms as f64;
        s.total_retessellated += s.retessellated as u64;
        s.total_reshaped_text += s.reshaped_text as u64;
        cmd
    }

    pub fn end_frame(&mut self) {
        self.text.end_frame();
    }

    /// Render `elements` offscreen and return an encoded PNG (straight alpha). The returned
    /// future does not borrow `self`; the GPU work is submitted before it is returned.
    pub fn export_png(
        &mut self,
        elements: &[&Element],
        bounds: Rect,
        scale: f32,
        background: Color,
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
        let overlay = Overlay::default();
        let scene = Scene { camera: &cam, elements, overlay: &overlay, background };
        let saved_stats = self.stats.clone();
        let cmd = self.encode(&scene, &view, w, h, 1.0, false);
        self.stats = saved_stats;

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
        self.end_frame();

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
