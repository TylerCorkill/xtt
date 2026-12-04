//! Headless GPU tests of [`gpu::Gpu`]: fixed scenes against golden PNGs
//! (`crates/client/tests/goldens/`) and the content-cache rebuild triggers. See `headless.rs`
//! for the device, the tolerance and `XTT_UPDATE_GOLDENS`. Each test returns early (passes)
//! without a GPU adapter, except under `CI`.

use super::headless::{self, Headless, TOLERANCE, check_golden, decode_png};
use super::paths::REFINE_PER_FRAME;
use super::tokens::{BLUE, GREEN, RED, VIOLET, YELLOW};
use super::*;
use uuid::Uuid;
use xtt_doc::{Arrowheads, ElementKind, StrokeStyle, Transform};

const W: u32 = 256;
const H: u32 = 192;

fn id(n: u128) -> ElementId {
    ElementId(Uuid::from_u128(n))
}

fn el(n: u128, kind: ElementKind, x: f32, y: f32, w: f32, h: f32) -> Element {
    let mut e = Element::new(id(n), kind);
    e.transform = Transform { x, y, w, h, rotation: 0.0 };
    e
}

fn pts(p: &[(f32, f32)]) -> Vec<Point> {
    p.iter().map(|&(x, y)| Point { x, y }).collect()
}

/// One of every element kind, with fills, dash styles, labels, opacity and rotation.
fn board() -> Vec<Element> {
    let mut rect = el(1, ElementKind::Rectangle, 8.0, 8.0, 64.0, 44.0);
    rect.fill_color = BLUE.get(200);
    rect.stroke_color = BLUE.get(600);
    let mut rounded = el(2, ElementKind::RoundedRectangle, 84.0, 8.0, 72.0, 44.0);
    rounded.stroke_style = StrokeStyle::Dashed;
    rounded.text = "label".into();
    rounded.font_size = 14.0;
    let mut ellipse = el(3, ElementKind::Ellipse, 168.0, 8.0, 76.0, 44.0);
    ellipse.stroke_style = StrokeStyle::Dotted;
    ellipse.fill_color = RED.get(200);
    ellipse.stroke_color = RED.get(600);
    ellipse.stroke_width = 3.0;
    let mut diamond = el(4, ElementKind::Diamond, 8.0, 62.0, 56.0, 48.0);
    diamond.fill_color = GREEN.get(200);
    let mut line = el(5, ElementKind::Line, 76.0, 64.0, 60.0, 40.0);
    line.points = pts(&[(0.0, 40.0), (60.0, 0.0)]);
    line.stroke_style = StrokeStyle::Dashed;
    let mut arrow = el(6, ElementKind::Arrow, 148.0, 64.0, 96.0, 40.0);
    arrow.points = pts(&[(0.0, 0.0), (48.0, 40.0), (96.0, 8.0)]);
    arrow.arrowheads = Arrowheads::BOTH;
    arrow.stroke_color = VIOLET.get(600);
    let mut free = el(7, ElementKind::Freehand, 8.0, 124.0, 100.0, 40.0);
    free.points = (0..50).map(|i| Point { x: i as f32 * 2.0, y: 20.0 + (i as f32 * 0.25).sin() * 16.0 }).collect();
    free.stroke_width = 3.0;
    let mut text = el(8, ElementKind::Text, 112.0, 120.0, 0.0, 24.0);
    text.text = "Hello, xtt".into();
    text.font_size = 18.0;
    let mut sticky = el(9, ElementKind::Sticky, 180.0, 116.0, 68.0, 68.0);
    sticky.text = "note".into();
    sticky.font_size = 14.0;
    sticky.fill_color = YELLOW.get(200);
    let mut ghost = el(10, ElementKind::Rectangle, 112.0, 150.0, 56.0, 28.0);
    ghost.fill_color = Color::BLACK;
    ghost.opacity = 0.4;
    ghost.transform.rotation = 0.3;
    vec![rect, rounded, ellipse, diamond, line, arrow, free, text, sticky, ghost]
}

fn cam(zoom: f32) -> Camera {
    Camera { x: 0.0, y: 0.0, zoom, width: W as f32, height: H as f32, dpr: 1.0 }
}

/// Render `els` (unversioned, so never from cached content) and read the pixels back.
fn render_once(h: &mut Headless, els: &[Element], camera: &Camera, ov: &Overlay) -> Vec<u8> {
    let refs: Vec<&Element> = els.iter().collect();
    let src = SliceSource::new(&refs);
    h.render(&Scene { camera, source: &src, overlay: ov, background: ov.theme.background() });
    h.read()
}

fn golden(name: &str, els: &[Element], ov: &Overlay) {
    let Some(mut h) = Headless::new(W, H) else {
        return;
    };
    let px = render_once(&mut h, els, &cam(1.0), ov);
    check_golden(name, &px, W, H, TOLERANCE);
}

#[test]
fn golden_board_light() {
    golden("board_light", &board(), &Overlay { show_grid: true, ..Default::default() });
}

#[test]
fn golden_board_dark() {
    golden("board_dark", &board(), &Overlay { show_grid: true, theme: Theme::Dark, ..Default::default() });
}

/// Selection (single with handles, rotated, group), marquee, hover, remote selections and
/// cursors, the live pen stroke (replacing its store copy), eraser dimming and the text
/// being edited (hidden).
fn overlay_scene() -> Overlay {
    let els = board();
    let rect = &els[0];
    let ghost = &els[9];
    let mut live = el(7, ElementKind::Freehand, 0.0, 0.0, 0.0, 0.0);
    live.points =
        (0..40).map(|i| Point { x: 20.0 + i as f32 * 2.0, y: 150.0 - (i as f32 * 0.3).cos() * 20.0 }).collect();
    live.stroke_color = RED.get(600);
    live.stroke_width = 4.0;
    let r = |e: &Element| Rect { x: e.transform.x, y: e.transform.y, w: e.transform.w, h: e.transform.h };
    Overlay {
        selection: vec![
            SelectionBox { id: Some(rect.id), rect: r(rect), rotation: 0.0, show_handles: true },
            SelectionBox { id: Some(ghost.id), rect: r(ghost), rotation: ghost.transform.rotation, show_handles: true },
            SelectionBox {
                id: None,
                rect: Rect { x: 4.0, y: 58.0, w: 136.0, h: 56.0 },
                rotation: 0.0,
                show_handles: false,
            },
        ],
        // Dragged up and to the left: negative size.
        marquee: Some(Rect { x: 160.0, y: 110.0, w: -44.0, h: -40.0 }),
        preview: Some(live),
        hover: Some(id(3)),
        remote_cursors: vec![
            RemoteCursor { world: Point { x: 196.0, y: 70.0 }, color: GREEN.get(600), name: "Ada".into() },
            RemoteCursor { world: Point { x: 60.0, y: 100.0 }, color: YELLOW.get(300), name: String::new() },
        ],
        remote_selections: vec![(id(6), RED.get(600)), (id(404), RED.get(600))],
        editing_text: Some(id(8)),
        show_grid: false,
        erasing: vec![id(9)],
        theme: Theme::Light,
    }
}

#[test]
fn golden_overlay() {
    golden("overlay", &board(), &overlay_scene());
}

/// Without MSAA (a device or format without 4× support) the pass draws straight into the target.
#[test]
fn golden_board_no_msaa() {
    let Some(mut h) = Headless::with_samples(W, H, Some(1)) else {
        return;
    };
    let px = render_once(&mut h, &board(), &cam(1.0), &Overlay { show_grid: true, ..Default::default() });
    check_golden("board_light_no_msaa", &px, W, H, TOLERANCE);
}

#[test]
fn golden_export_dark() {
    let Some(mut h) = Headless::new(16, 16) else {
        return;
    };
    let els = board();
    let refs: Vec<&Element> = els.iter().collect();
    let bounds = content_bounds(&refs, 4.0).unwrap();
    let png = pollster::block_on(h.gpu.export_png(&refs, bounds, 0.75, Theme::Dark)).unwrap();
    let (px, w, hh) = decode_png(&png);
    assert_eq!((w, hh), ((bounds.w * 0.75).ceil() as u32, (bounds.h * 0.75).ceil() as u32));
    check_golden("export_dark", &px, w, hh, TOLERANCE);
}

/// The golden tolerance still sees a small change: one shape label gone.
#[test]
fn tolerance_catches_a_missing_label() {
    let Some(mut h) = Headless::new(W, H) else {
        return;
    };
    let Some((want, ..)) = headless::load_golden("board_light") else {
        return;
    };
    let mut els = board();
    els[1].text.clear();
    let px = render_once(&mut h, &els, &cam(1.0), &Overlay { show_grid: true, ..Default::default() });
    let d = headless::diff(&px, &want, TOLERANCE.channel);
    assert!(!TOLERANCE.allows(&d, (W * H) as usize), "{d:?}");
}

/// Same device, same work: the pixels must match exactly.
fn assert_same(a: &[u8], b: &[u8], what: &str) {
    let d = headless::diff(a, b, 0);
    assert_eq!(d.differing, 0, "{what}: {} px differ (max delta {})", d.differing, d.max_delta);
}

/// A frame drawn from cached content (camera-only) looks like one built from scratch.
#[test]
fn camera_only_frames_reuse_content() {
    let Some(mut h) = Headless::new(W, H) else {
        return;
    };
    let els = board();
    let refs: Vec<&Element> = els.iter().collect();
    let src = SliceSource { elements: &refs, version: Some(1) };
    let ov = Overlay::default();
    let frame = |h: &mut Headless, x: f32| {
        let c = Camera { x, ..cam(1.0) };
        h.render(&Scene { camera: &c, source: &src, overlay: &ov, background: ov.theme.background() });
        h.gpu.stats.clone()
    };
    let s = frame(&mut h, 0.0);
    assert!(s.rebuilt && s.total_rebuilds == 1 && s.text_prepared > 0, "{s:?}");
    assert_eq!(s.elements, 10);
    let s = frame(&mut h, 0.0);
    assert!(!s.rebuilt && s.text_prepared == 0, "unchanged frame skips text prepare too: {s:?}");
    // Inside the overscan (half a view on each side): kept; the text moves with the view.
    let s = frame(&mut h, 100.0);
    assert!(!s.rebuilt && s.text_prepared > 0, "{s:?}");
    let panned = h.read();
    // Leaving the overscanned rect rebuilds.
    let s = frame(&mut h, 200.0);
    assert!(s.rebuilt && s.total_rebuilds == 2, "{s:?}");

    let Some(mut fresh) = Headless::new(W, H) else {
        return;
    };
    frame(&mut fresh, 100.0);
    assert_same(&panned, &fresh.read(), "cached vs fresh");
}

/// Every part of the content key rebuilds; repeating the frame doesn't.
#[test]
fn content_key_changes_rebuild() {
    let Some(mut h) = Headless::new(W, H) else {
        return;
    };
    let els = board();
    let refs: Vec<&Element> = els.iter().collect();
    let c = cam(1.0);
    // Two frames of `ov`: the first rebuilds iff `changed`, the second only without a version.
    let mut step = |version: Option<u64>, ov: &Overlay, changed: bool, what: &str| {
        let src = SliceSource { elements: &refs, version };
        for (i, want) in [(0, changed), (1, version.is_none())] {
            h.render(&Scene { camera: &c, source: &src, overlay: ov, background: ov.theme.background() });
            assert_eq!(h.gpu.stats.rebuilt, want, "{what}, frame {i}");
        }
    };
    let base = Overlay::default();
    step(Some(1), &base, true, "first frame");
    step(Some(2), &base, true, "document version");
    // The overlay itself (selection, cursors…) isn't content.
    step(Some(2), &Overlay { selection: overlay_scene().selection, ..Default::default() }, false, "selection");
    step(Some(2), &Overlay { theme: Theme::Dark, ..Default::default() }, true, "theme");
    step(Some(2), &Overlay { erasing: vec![id(1)], ..Default::default() }, true, "eraser preview");
    step(Some(2), &Overlay { erasing: vec![id(2)], ..Default::default() }, true, "other eraser preview");
    step(Some(2), &Overlay { editing_text: Some(id(8)), ..Default::default() }, true, "edited text");
    let live = Element { points: pts(&[(0.0, 0.0), (5.0, 5.0)]), ..el(7, ElementKind::Freehand, 0.0, 0.0, 0.0, 0.0) };
    step(Some(2), &Overlay { preview: Some(live), ..Default::default() }, true, "preview id");
    step(None, &base, true, "unversioned source");
}

#[test]
fn zoom_bucket_and_dpr_rebuild() {
    let Some(mut h) = Headless::new(W, H) else {
        return;
    };
    let els = board();
    let refs: Vec<&Element> = els.iter().collect();
    let src = SliceSource { elements: &refs, version: Some(1) };
    let ov = Overlay::default();
    let mut frame = |zoom: f32, dpr: f32| {
        let c = Camera { dpr, ..cam(zoom) };
        h.render(&Scene { camera: &c, source: &src, overlay: &ov, background: ov.theme.background() });
        h.gpu.stats.rebuilt
    };
    assert!(frame(1.0, 1.0));
    // Same tolerance bucket (ceil(log2(zoom·dpr)) = 0) and still inside the overscan.
    assert!(!frame(0.8, 1.0));
    assert!(frame(0.4, 1.0), "zoom bucket");
    assert!(frame(0.75, 1.0));
    assert!(frame(0.75, 1.25), "dpr (same bucket)");
    assert!(!frame(0.75, 1.25));
}

/// After crossing several zoom buckets, path meshes are refined `REFINE_PER_FRAME` per
/// frame; meanwhile the renderer asks for more frames.
#[test]
fn path_refinement_is_budgeted() {
    let Some(mut h) = Headless::new(W, H) else {
        return;
    };
    let n = REFINE_PER_FRAME as usize * 2 + 4;
    let els: Vec<Element> = (0..n)
        .map(|i| {
            let mut e =
                el(100 + i as u128, ElementKind::Freehand, (i % 10) as f32 * 24.0, (i / 10) as f32 * 18.0, 16.0, 12.0);
            e.points = pts(&[(0.0, 0.0), (8.0, 12.0), (16.0, 2.0)]);
            e
        })
        .collect();
    let refs: Vec<&Element> = els.iter().collect();
    let src = SliceSource { elements: &refs, version: Some(1) };
    let ov = Overlay::default();
    let mut frame = |zoom: f32| {
        let c = cam(zoom);
        h.render(&Scene { camera: &c, source: &src, overlay: &ov, background: ov.theme.background() });
        (h.gpu.stats.clone(), h.gpu.needs_redraw())
    };
    let (s, more) = frame(1.0);
    assert_eq!((s.retessellated as usize, s.pending_paths, more), (n, 0, false), "first sight is never budgeted");
    // 3 buckets coarser than the cached meshes (zooming out more than MAX_FINER_BUCKETS).
    let (s, more) = frame(0.1);
    assert_eq!(
        (s.rebuilt, s.retessellated, s.pending_paths as usize, more),
        (true, REFINE_PER_FRAME, n - REFINE_PER_FRAME as usize, true)
    );
    let (s, more) = frame(0.1);
    assert_eq!(
        (s.rebuilt, s.retessellated, s.pending_paths, more),
        (true, REFINE_PER_FRAME, 4, true),
        "same key, incomplete"
    );
    let (s, _) = frame(0.1);
    assert_eq!((s.rebuilt, s.retessellated, s.pending_paths), (true, 4, 0));
    let (s, _) = frame(0.1);
    assert!(!s.rebuilt, "complete content is kept");
    assert_eq!(s.total_retessellated as usize, n * 2);
}

/// While zooming, text is drawn at a snapped raster scale; once the zoom has been still for
/// `ZOOM_SETTLE_MS` the renderer asks for one more frame, which draws it exactly.
#[test]
fn snapped_text_settles() {
    let Some(mut h) = Headless::new(W, H) else {
        return;
    };
    let els = board();
    let refs: Vec<&Element> = els.iter().collect();
    let src = SliceSource { elements: &refs, version: Some(1) };
    let ov = Overlay::default();
    let c1 = cam(1.0);
    let c2 = cam(1.1);
    let frame = |h: &mut Headless, c: &Camera| {
        h.render(&Scene { camera: c, source: &src, overlay: &ov, background: ov.theme.background() });
        h.gpu.stats.clone()
    };
    frame(&mut h, &c1);
    assert!(!h.gpu.needs_redraw());
    frame(&mut h, &c2);
    assert!(!h.gpu.needs_redraw(), "zoom just changed");
    let provisional = h.read();
    std::thread::sleep(std::time::Duration::from_millis(170));
    assert!(h.gpu.needs_redraw(), "zoom settled");
    let s = frame(&mut h, &c2);
    assert!(!s.rebuilt && s.text_prepared > 0, "{s:?}");
    assert!(!h.gpu.needs_redraw());
    let settled = h.read();
    assert!(headless::diff(&provisional, &settled, 0).differing > 0, "the snapped text looked different");

    // Same as a renderer that never zoomed.
    let Some(mut fresh) = Headless::new(W, H) else {
        return;
    };
    frame(&mut fresh, &c2);
    assert_same(&settled, &fresh.read(), "settled vs fresh");
}

/// Moving a remote cursor re-prepares only the overlay's text.
#[test]
fn overlay_text_alone_is_reprepared() {
    let Some(mut h) = Headless::new(W, H) else {
        return;
    };
    let els = board();
    let refs: Vec<&Element> = els.iter().collect();
    let src = SliceSource { elements: &refs, version: Some(1) };
    let c = cam(1.0);
    let mut frame = |x: f32| {
        let ov = Overlay {
            remote_cursors: vec![RemoteCursor { world: Point { x, y: 40.0 }, color: BLUE.get(600), name: "Bo".into() }],
            ..Default::default()
        };
        h.render(&Scene { camera: &c, source: &src, overlay: &ov, background: ov.theme.background() });
        h.gpu.stats.clone()
    };
    let first = frame(10.0);
    assert!(first.text_prepared > 1, "content layers + overlay: {first:?}");
    let s = frame(10.0);
    assert_eq!(s.text_prepared, 0);
    let s = frame(30.0);
    assert_eq!((s.rebuilt, s.text_prepared), (false, 1));
}

/// Growing a GPU buffer for the overlay while the content is cached re-uploads the content
/// (a new buffer starts empty).
#[test]
fn buffer_growth_reuploads_cached_content() {
    let Some(mut h) = Headless::new(W, H) else {
        return;
    };
    let els = board();
    let refs: Vec<&Element> = els.iter().collect();
    let src = SliceSource { elements: &refs, version: Some(1) };
    let c = cam(1.0);
    // ~1700 overlay shape instances: past the initial 64 KiB shape buffer.
    let many = Overlay {
        selection: (0..150)
            .map(|i| SelectionBox {
                id: None,
                rect: Rect { x: (i % 15) as f32 * 17.0, y: (i / 15) as f32 * 19.0, w: 8.0, h: 8.0 },
                rotation: 0.0,
                show_handles: true,
            })
            .collect(),
        ..Default::default()
    };
    let small = Overlay::default();
    for ov in [&small, &many] {
        h.render(&Scene { camera: &c, source: &src, overlay: ov, background: ov.theme.background() });
    }
    assert!(!h.gpu.stats.rebuilt);
    assert!(h.gpu.stats.shape_instances as usize * std::mem::size_of::<frame::ShapeInstance>() > 64 * 1024);
    let grown = h.read();
    let Some(mut fresh) = Headless::new(W, H) else {
        return;
    };
    assert_same(&grown, &render_once(&mut fresh, &els, &c, &many), "after growth vs fresh");
}

/// Export renders exactly and leaves the screen renderer's cache and stats as they were
/// (apart from forcing the next screen frame to rebuild).
#[test]
fn export_between_frames() {
    let Some(mut h) = Headless::new(W, H) else {
        return;
    };
    let els = board();
    let refs: Vec<&Element> = els.iter().collect();
    let src = SliceSource { elements: &refs, version: Some(1) };
    let c = cam(1.0);
    let ov = Overlay::default();
    h.render(&Scene { camera: &c, source: &src, overlay: &ov, background: ov.theme.background() });
    let before = h.read();
    let stats = h.gpu.stats.clone();
    let png =
        pollster::block_on(h.gpu.export_png(&refs[..3], content_bounds(&refs[..3], 2.0).unwrap(), 2.0, Theme::Light))
            .unwrap();
    assert_eq!(&png[1..4], b"PNG");
    assert_eq!(h.gpu.stats, stats);
    h.render(&Scene { camera: &c, source: &src, overlay: &ov, background: ov.theme.background() });
    assert!(h.gpu.stats.rebuilt);
    assert_same(&before, &h.read(), "screen frame after export");
}

/// The MSAA texture follows the target size; dpr only changes how many pixels a world unit
/// covers: zoom 0.5 at dpr 2 looks like zoom 1 at dpr 1.
#[test]
fn resize_and_dpr() {
    let Some(mut h) = Headless::new(W, H) else {
        return;
    };
    let els = board();
    let ov = Overlay::default();
    let base = render_once(&mut h, &els, &cam(1.0), &ov);
    h.resize(W / 2, H / 2);
    let small = render_once(&mut h, &els, &cam(1.0), &ov);
    assert_eq!(small.len() as u32, (W / 2) * (H / 2) * 4);
    h.resize(W, H);
    let hidpi = Camera { width: W as f32 / 2.0, height: H as f32 / 2.0, zoom: 0.5, dpr: 2.0, ..Default::default() };
    let px = render_once(&mut h, &els, &hidpi, &ov);
    let d = headless::diff(&base, &px, TOLERANCE.channel);
    assert!(d.differing as f64 / (W * H) as f64 <= TOLERANCE.max_fraction, "{d:?}");
}
