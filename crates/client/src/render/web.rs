//! Browser surface: WebGPU (preferred) or WebGL2 via wgpu, bound to an HtmlCanvasElement.

use super::gpu::Gpu;
use super::{PngFuture, RenderStats, Renderer, Scene};
use wasm_bindgen::JsValue;
use web_sys::HtmlCanvasElement;
use xtt_doc::{Color, Element};
use xtt_protocol::Rect;

pub struct WebRenderer {
    gpu: Gpu,
    instance: wgpu::Instance,
    adapter: wgpu::Adapter,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    canvas: HtmlCanvasElement,
    backend: &'static str,
    dpr: f32,
}

fn log(msg: &str) {
    web_sys::console::log_1(&msg.into());
}

impl WebRenderer {
    pub async fn create(canvas: HtmlCanvasElement) -> Result<Self, JsValue> {
        let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
        desc.backends = wgpu::Backends::BROWSER_WEBGPU | wgpu::Backends::GL;
        let instance = wgpu::util::new_instance_with_webgpu_detection(desc).await;
        let surface = instance
            .create_surface(wgpu::SurfaceTarget::Canvas(canvas.clone()))
            .map_err(|e| JsValue::from_str(&format!("create_surface: {e}")))?;
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                force_fallback_adapter: false,
                compatible_surface: Some(&surface),
                ..Default::default()
            })
            .await
            .map_err(|e| JsValue::from_str(&format!("request_adapter: {e}")))?;
        let info = adapter.get_info();
        let backend = match info.backend {
            wgpu::Backend::BrowserWebGpu => "webgpu",
            wgpu::Backend::Gl => "webgl2",
            _ => "other",
        };
        let base = if backend == "webgl2" { wgpu::Limits::downlevel_webgl2_defaults() } else { wgpu::Limits::downlevel_defaults() };
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("xtt"),
                required_limits: base.using_resolution(adapter.limits()),
                ..Default::default()
            })
            .await
            .map_err(|e| JsValue::from_str(&format!("request_device: {e}")))?;
        device.set_device_lost_callback(|reason, msg| {
            web_sys::console::error_1(&format!("xtt: GPU device lost ({reason:?}): {msg}").into());
        });

        let caps = surface.get_capabilities(&adapter);
        // Non-sRGB target: colors are sRGB bytes blended in gamma space, matching CSS/DOM.
        let format = caps.formats.iter().copied().find(|f| !f.is_srgb()).unwrap_or(caps.formats[0]);
        let alpha_mode = if caps.alpha_modes.contains(&wgpu::CompositeAlphaMode::PreMultiplied) {
            wgpu::CompositeAlphaMode::PreMultiplied
        } else {
            caps.alpha_modes[0]
        };
        let samples = if adapter.get_texture_format_features(format).flags.sample_count_supported(4) { 4 } else { 1 };
        let w = canvas.width().max(1);
        let h = canvas.height().max(1);
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width: w,
            height: h,
            present_mode: wgpu::PresentMode::Fifo,
            desired_maximum_frame_latency: 2,
            alpha_mode,
            view_formats: vec![],
            color_space: Default::default(),
        };
        surface.configure(&device, &config);
        log(&format!("xtt renderer: {backend} ({}) format={format:?} msaa={samples} alpha={alpha_mode:?}", info.name));
        let gpu = Gpu::new(device, queue, format, samples);
        Ok(Self { gpu, instance, adapter, surface, config, canvas, backend, dpr: 1.0 })
    }

    fn reconfigure(&mut self) {
        self.surface.configure(&self.gpu.device, &self.config);
    }

    fn recreate_surface(&mut self) -> bool {
        match self.instance.create_surface(wgpu::SurfaceTarget::Canvas(self.canvas.clone())) {
            Ok(s) => {
                self.surface = s;
                let _ = &self.adapter;
                self.reconfigure();
                true
            }
            Err(e) => {
                web_sys::console::error_1(&format!("xtt: surface recreate failed: {e}").into());
                false
            }
        }
    }

    /// Returns the frame texture and whether the surface reported it as suboptimal.
    fn acquire(&mut self) -> Option<(wgpu::SurfaceTexture, bool)> {
        for _ in 0..2 {
            match self.surface.get_current_texture() {
                wgpu::CurrentSurfaceTexture::Success(t) => return Some((t, false)),
                // Use this one; reconfigure after presenting.
                wgpu::CurrentSurfaceTexture::Suboptimal(t) => return Some((t, true)),
                wgpu::CurrentSurfaceTexture::Outdated => self.reconfigure(),
                wgpu::CurrentSurfaceTexture::Lost => {
                    if !self.recreate_surface() {
                        return None;
                    }
                }
                wgpu::CurrentSurfaceTexture::Timeout
                | wgpu::CurrentSurfaceTexture::Occluded
                | wgpu::CurrentSurfaceTexture::Validation => return None,
            }
        }
        None
    }
}

impl Renderer for WebRenderer {
    fn resize(&mut self, width_css: f32, height_css: f32, dpr: f32) {
        let dpr = if dpr.is_finite() && dpr > 0.0 { dpr } else { 1.0 };
        let max = self.gpu.max_dim;
        let w = ((width_css * dpr).round() as u32).clamp(1, max);
        let h = ((height_css * dpr).round() as u32).clamp(1, max);
        self.dpr = dpr;
        if w == self.config.width && h == self.config.height {
            return;
        }
        self.canvas.set_width(w);
        self.canvas.set_height(h);
        self.config.width = w;
        self.config.height = h;
        self.reconfigure();
    }

    fn render(&mut self, scene: &Scene) {
        let Some((frame, suboptimal)) = self.acquire() else { return };
        let view = frame.texture.create_view(&Default::default());
        let (w, h) = (self.config.width, self.config.height);
        let cmd = self.gpu.encode(scene, &view, w, h, self.dpr, true);
        self.gpu.queue.submit([cmd]);
        self.gpu.queue.present(frame);
        self.gpu.end_frame();
        if suboptimal {
            self.reconfigure();
        }
    }

    fn backend_name(&self) -> &'static str {
        self.backend
    }

    fn stats(&self) -> RenderStats {
        self.gpu.stats.clone()
    }

    fn export_png(&mut self, elements: &[&Element], bounds: Rect, scale: f32, background: Color) -> PngFuture {
        self.gpu.export_png(elements, bounds, scale, background)
    }
}
