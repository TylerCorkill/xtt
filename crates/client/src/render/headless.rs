//! Test-only headless rendering: one wgpu device shared by every GPU test (Metal on macOS,
//! Vulkan elsewhere, mesa lavapipe in Linux CI), an offscreen target with readback, and
//! golden-image comparison.
//!
//! Without an adapter the GPU tests print a note and pass, unless `CI` is set: then a missing
//! adapter fails them, so CI can't silently stop running them. `WGPU_BACKEND` (e.g. `vulkan`)
//! and `WGPU_ADAPTER_NAME` pick the adapter.
//!
//! Goldens are in `crates/client/tests/goldens/` (one set for every backend, compared with
//! [`TOLERANCE`]; a backend that can't match gets its own in `goldens/<backend>/`).
//! `XTT_UPDATE_GOLDENS=1` rewrites them. A mismatch, or a missing golden under `CI`, writes
//! `<name>.actual.png` (and `<name>.diff.png`) to `target/golden-diffs/` (`XTT_GOLDEN_DIFFS`
//! overrides the directory): copy an actual into the goldens directory to accept it.

use super::Scene;
use super::gpu::{Gpu, Target};
use std::path::PathBuf;
use std::sync::OnceLock;

pub const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

pub struct Shared {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    /// MSAA sample count the target format supports (4, else 1).
    pub samples: u32,
    pub info: wgpu::AdapterInfo,
}

fn create() -> Result<Shared, String> {
    let mut desc = wgpu::InstanceDescriptor::new_without_display_handle_from_env();
    if wgpu::Backends::from_env().is_none() {
        // No GL: on Linux it would win over lavapipe, and the browser's WebGL2 isn't this anyway.
        desc.backends = wgpu::Backends::PRIMARY;
    }
    let instance = wgpu::Instance::new(desc);
    pollster::block_on(async {
        let adapter = match wgpu::util::initialize_adapter_from_env(&instance, None).await {
            Ok(a) => a,
            Err(_) => {
                let opts = |fallback| wgpu::RequestAdapterOptions {
                    power_preference: wgpu::PowerPreference::None,
                    force_fallback_adapter: fallback,
                    compatible_surface: None,
                    ..Default::default()
                };
                // A software adapter (lavapipe) only answers when asked for a fallback.
                match instance.request_adapter(&opts(false)).await {
                    Ok(a) => a,
                    Err(_) => instance.request_adapter(&opts(true)).await.map_err(|e| e.to_string())?,
                }
            }
        };
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("xtt test"),
                required_limits: wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits()),
                ..Default::default()
            })
            .await
            .map_err(|e| e.to_string())?;
        let samples = if adapter.get_texture_format_features(FORMAT).flags.sample_count_supported(4) { 4 } else { 1 };
        Ok(Shared { device, queue, samples, info: adapter.get_info() })
    })
}

/// The shared device, or None (the test should return) when there's no adapter. Panics
/// instead when `CI` is set.
pub fn shared() -> Option<&'static Shared> {
    static DEVICE: OnceLock<Result<Shared, String>> = OnceLock::new();
    match DEVICE.get_or_init(|| {
        let d = create();
        if let Ok(d) = &d {
            eprintln!("GPU tests: {:?} {} ({:?})", d.info.backend, d.info.name, d.info.device_type);
        }
        d
    }) {
        Ok(d) => Some(d),
        Err(e) if std::env::var_os("CI").is_some() => {
            panic!("no GPU adapter ({e}); CI needs one (Linux: mesa-vulkan-drivers, WGPU_BACKEND=vulkan)")
        }
        Err(e) => {
            eprintln!("no GPU adapter ({e}); skipping GPU test");
            None
        }
    }
}

/// A [`Gpu`] rendering into a `w`×`h` offscreen texture.
pub struct Headless {
    pub gpu: Gpu,
    target: wgpu::Texture,
    view: wgpu::TextureView,
    pub w: u32,
    pub h: u32,
}

impl Headless {
    pub fn new(w: u32, h: u32) -> Option<Self> {
        Self::with_samples(w, h, None)
    }

    /// `samples`: None = the device's MSAA count.
    pub fn with_samples(w: u32, h: u32, samples: Option<u32>) -> Option<Self> {
        let s = shared()?;
        let gpu = Gpu::new(s.device.clone(), s.queue.clone(), FORMAT, samples.unwrap_or(s.samples));
        let (target, view) = make_target(&gpu, w, h);
        Some(Self { gpu, target, view, w, h })
    }

    pub fn resize(&mut self, w: u32, h: u32) {
        (self.target, self.view) = make_target(&self.gpu, w, h);
        (self.w, self.h) = (w, h);
    }

    /// Render a screen frame (camera dpr) and wait for the GPU.
    pub fn render(&mut self, scene: &Scene) {
        let cmd = self.gpu.encode(scene, &self.view, self.w, self.h, scene.camera.dpr, Target::Screen);
        self.gpu.queue.submit([cmd]);
        let _ = self.gpu.device.poll(wgpu::PollType::wait_indefinitely());
    }

    /// The target's pixels, straight-alpha RGBA.
    pub fn read(&self) -> Vec<u8> {
        pollster::block_on(self.gpu.read_texture(&self.target, self.w, self.h, None)).expect("readback")
    }
}

fn make_target(gpu: &Gpu, w: u32, h: u32) -> (wgpu::Texture, wgpu::TextureView) {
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

/// How far a render may be from its golden. Backends rasterize edges and round shader math a
/// little differently (Metal locally, lavapipe in CI), so a pixel only counts as different past
/// `channel`, and a few such pixels (anti-aliased edges) are allowed. For scale, at 256×192:
/// turning MSAA off changes 0.86 % of the pixels past 40, dropping one 5-letter label 0.35 %,
/// and a 0.3 px pan 4 %.
#[derive(Clone, Copy, Debug)]
pub struct Tolerance {
    /// Largest per-channel difference (0–255) that still counts as equal.
    pub channel: u8,
    /// Fraction of pixels allowed to differ by more than `channel`.
    pub max_fraction: f64,
}

pub const TOLERANCE: Tolerance = Tolerance { channel: 40, max_fraction: 0.003 };

impl Tolerance {
    pub fn allows(&self, d: &Diff, pixels: usize) -> bool {
        d.differing as f64 <= self.max_fraction * pixels as f64
    }
}

#[derive(Debug, Default, PartialEq)]
pub struct Diff {
    /// Pixels with a channel off by more than the tolerance.
    pub differing: usize,
    pub max_delta: u8,
}

fn px_delta(a: &[u8], b: &[u8]) -> u8 {
    a.iter().zip(b).map(|(x, y)| x.abs_diff(*y)).max().unwrap_or(0)
}

pub fn diff(a: &[u8], b: &[u8], channel: u8) -> Diff {
    let mut d = Diff::default();
    for (pa, pb) in a.as_chunks::<4>().0.iter().zip(b.as_chunks::<4>().0) {
        let m = px_delta(pa, pb);
        d.max_delta = d.max_delta.max(m);
        d.differing += (m > channel) as usize;
    }
    d
}

fn goldens_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/goldens")
}

/// `goldens/<backend>/<name>.png` (e.g. `vulkan/`) when that exists, else `goldens/<name>.png`.
/// A backend whose output is past the tolerance gets its own copy there.
fn golden_path(name: &str) -> PathBuf {
    let file = format!("{name}.png");
    if let Some(s) = shared() {
        let own = goldens_dir().join(format!("{:?}", s.info.backend).to_lowercase()).join(&file);
        if own.exists() {
            return own;
        }
    }
    goldens_dir().join(file)
}

fn diffs_dir() -> PathBuf {
    std::env::var_os("XTT_GOLDEN_DIFFS")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/golden-diffs"))
}

pub fn decode_png(bytes: &[u8]) -> (Vec<u8>, u32, u32) {
    let mut r = png::Decoder::new(std::io::Cursor::new(bytes)).read_info().expect("png header");
    let mut buf = vec![0; r.output_buffer_size().expect("png size")];
    let info = r.next_frame(&mut buf).expect("png data");
    assert_eq!((info.color_type, info.bit_depth), (png::ColorType::Rgba, png::BitDepth::Eight));
    buf.truncate(info.buffer_size());
    (buf, info.width, info.height)
}

/// The golden `name` as (RGBA, width, height), if there is one.
pub fn load_golden(name: &str) -> Option<(Vec<u8>, u32, u32)> {
    std::fs::read(golden_path(name)).ok().map(|b| decode_png(&b))
}

fn write_png(path: &PathBuf, rgba: &[u8], w: u32, h: u32) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, super::gpu::encode_png(rgba, w, h).unwrap()).unwrap();
}

/// Compare `rgba` (`w`×`h`) with the golden `name`. A missing golden is written (and fails
/// under `CI`, where it would be lost); `XTT_UPDATE_GOLDENS=1` rewrites them all.
pub fn check_golden(name: &str, rgba: &[u8], w: u32, h: u32, tol: Tolerance) {
    let path = golden_path(name);
    let update = std::env::var_os("XTT_UPDATE_GOLDENS").is_some_and(|v| v != "0");
    let want = if update { None } else { load_golden(name) };
    let Some((want, gw, gh)) = want else {
        if !update && std::env::var_os("CI").is_some() {
            let out = diffs_dir().join(format!("{name}.actual.png"));
            write_png(&out, rgba, w, h);
            panic!("golden {} is missing; the render is in {}", path.display(), out.display());
        }
        write_png(&path, rgba, w, h);
        eprintln!("wrote golden {}", path.display());
        return;
    };
    assert_eq!((gw, gh), (w, h), "{name}: golden size differs; rerun with XTT_UPDATE_GOLDENS=1");
    let d = diff(rgba, &want, tol.channel);
    let pixels = (w * h) as usize;
    eprintln!("golden {name}: {}/{pixels} px differ by > {} (max delta {})", d.differing, tol.channel, d.max_delta);
    if !tol.allows(&d, pixels) {
        let dir = diffs_dir();
        write_png(&dir.join(format!("{name}.actual.png")), rgba, w, h);
        // Red where a pixel is off by more than the tolerance, the golden washed out elsewhere.
        let mask: Vec<u8> = rgba
            .as_chunks::<4>()
            .0
            .iter()
            .zip(want.as_chunks::<4>().0)
            .flat_map(|(a, b)| {
                if px_delta(a, b) > tol.channel {
                    [255, 0, 0, 255]
                } else {
                    [b[0] / 3 + 170, b[1] / 3 + 170, b[2] / 3 + 170, 255]
                }
            })
            .collect();
        write_png(&dir.join(format!("{name}.diff.png")), &mask, w, h);
        panic!(
            "{name}: {} px ({:.2}%) differ from {} by more than {} (allowed {:.2}%); see {}",
            d.differing,
            d.differing as f64 / pixels as f64 * 100.0,
            path.display(),
            tol.channel,
            tol.max_fraction * 100.0,
            dir.display()
        );
    }
}

#[test]
fn diff_counts_pixels_past_the_channel_tolerance() {
    let a = [0, 0, 0, 255, 10, 10, 10, 255, 200, 0, 0, 255];
    let b = [0, 0, 0, 255, 20, 10, 10, 255, 0, 0, 0, 255];
    assert_eq!(diff(&a, &b, 10), Diff { differing: 1, max_delta: 200 });
    assert_eq!(diff(&a, &b, 9), Diff { differing: 2, max_delta: 200 });
    let t = Tolerance { channel: 9, max_fraction: 0.5 };
    assert!(!t.allows(&diff(&a, &b, 9), 3));
    assert!(t.allows(&diff(&a, &b, 10), 3));
}
