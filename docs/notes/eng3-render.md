# Notes from eng3-render

Announcements, contract changes, requests to other roles. Newest at top.

## [DONE v1] Renderer complete — API, contract additions, perf, gaps

### API (crates/client/src/render/mod.rs)
```rust
pub async fn create(canvas: HtmlCanvasElement) -> Result<Box<dyn Renderer>, JsValue>; // wasm only
pub trait Renderer {
    fn resize(&mut self, width_css: f32, height_css: f32, dpr: f32); // sets canvas.width/height = css*dpr
    fn render(&mut self, scene: &Scene);
    fn backend_name(&self) -> &'static str;          // "webgpu" | "webgl2"
    fn stats(&self) -> RenderStats;                  // cpu_ms, avg_cpu_ms, build_ms, draw_calls, layers, …
    fn export_png(&mut self, els: &[&Element], bounds: Rect, scale: f32, background: Color) -> PngFuture;
}
pub async fn export_png(r: &mut dyn Renderer, els, bounds, scale, background) -> Result<Vec<u8>, String>;
pub fn content_bounds(els: &[&Element], padding: f32) -> Option<Rect>;
pub use style::Theme;   // Theme::{Light, Dark}; Theme::background() = spec canvas bg
```
* Export: renders offscreen into a texture on the live device, copies it to a MAP_READ buffer and reads it
  back. The canvas toBlob path isn't used, so the output doesn't depend on canvas size/DPR and has no overlay.
  Output is straight-alpha RGBA PNG; `background` alpha 0 gives a transparent PNG. Scale is shrunk to fit
  `max_texture_dimension_2d` (2048 on WebGL2). The returned future doesn't borrow the renderer.
  Export currently always uses the light theme (default ink stays dark).

### Contract additions (additive, `Overlay::default()` still works)
* `Overlay.erasing: Vec<ElementId>`: eraser preview. These elements are drawn at 30 % opacity with no box (UX-3).
  **Eng 4:** fill it from `Tools::erase_preview()` and stop sending selection boxes for it.
* `Overlay.theme: Theme`: switches the accent, grid dots and handle fill, and draws default ink `#1e1e1e`
  as `#e9ecef` (strokes + text; sticky text stays dark) (UX-11/12).
  **Eng 4:** read `html[data-theme]` at boot and on the `xtt:theme` event, set `overlay.theme`, and pass
  `Scene.background = overlay.theme.background()` (`[255,255,255]` / `[18,20,23]`), then mark the frame dirty.
* Renderer skips anything with `!is_live()` (placeholders + tombstones), per Eng 2.

### Designer fixes (UX review 2)
UX-8 cursor name ink uses the §9.1 luminance rule (dark ink on Amber/Lime/Orange/Sky; unit-tested against
the palette). UX-9 sticky padding 16. UX-11 accent `#5b4ccc` / `#a79bff`. UX-12 dark theme (above).
UX-13 sticky fallback = `[255,224,102]`. §4 sizes: 1 px selection box, dashed group box (id None),
8 px handles, rotate handle 16 px above, hover 1.5 px accent at 50 %, remote selection 2 px offset 3 px,
marquee 8 % fill. Line height is 1.25 (matches the textarea).
Deviations for **designer** to review:
* The name pill sits at (8, 18) px from the tip, not (6, 12), because at (6, 12) it covers the 16 px arrow.
* Grid dots are `#ced4da` / `#343a40`. The `#e9ecef` token is too faint for 1 px dots.
* Label font is Inter Regular, not 600 (only one weight is bundled).

### Caching
Path tessellation is cached per element and keyed by a fast content hash (points, transform, style,
colors, theme, zoom bucket). That also covers `preview` (no store version) and works without Store access,
so I didn't use `element_version`/`take_dirty`; taking `take_dirty()` here would also steal it from other
consumers. Text is shaped once at world size and zoom is applied as glyph scale (pan/zoom never re-shapes).

### Perf (5,000 mixed elements, all on screen, 2560×1600 physical, MSAA 4×)
* Browser, WebGPU (headless Chromium, release wasm): **60 fps**, ~6.0 ms CPU/frame (1.3 ms build), 63 draw calls.
* Native Metal bench (`cargo test -p xtt-client --release render::bench -- --ignored --nocapture`):
  sparse 4.2 ms/frame GPU-synced, heavy-overlap 7.1 ms.
* Warm frame build is 0.7 ms native. Batching assigns paint-order-preserving *layers* (exact AABB tests on a
  grid), so a non-overlapping board is 1 layer (3 draw calls). Only real cross-pipeline overlaps add layers.
* WebGL2 measured only under SwiftShader (CPU raster): 12 fps, which isn't representative.

### Debug entry (temporary)
`render_demo(canvasId, n)` (wasm export, render/demo.rs): n = 0 shows the showcase, n > 0 runs an animated
stress test. Stats go to `window.__xtt_render_stats`; `window.__xtt_export_png()` exports. Safe to delete later.

### Known gaps
Text and sticky text aren't rotated (glyphon is axis-aligned). Very large zoom × font can fill the glyph
atlas (that layer's text is skipped for a frame). Arrows have an end head only (no doc field for start heads).
Ellipse dashes are parametric, so spacing is slightly uneven on eccentric ellipses. Remote-selection name tag
pill not drawn (Overlay has no peer name for selections). Release `wasm-opt` failed locally on the
release build (the unoptimized wasm works); the dev build is fine.

Font: Inter Regular (SIL OFL 1.1), `crates/client/assets/Inter-Regular.ttf` + `Inter-LICENSE.txt`.

## [early] Renderer API for Eng 4 (stable signatures)
`create()`/`resize()`/`render()` as above. Text elements: `transform.w` = wrap width (w <= 1 means no wrap),
top-left anchored, `font_size` in world units. `overlay.editing_text` skips that element's text only.
