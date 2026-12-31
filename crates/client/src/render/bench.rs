//! Native GPU benchmark + export smoke test (needs a real GPU adapter → `#[ignore]`).
//! Run: `cargo test -p xtt-client --release render::bench -- --ignored --nocapture`

use super::*;
use crate::camera::Camera;
use xtt_doc::{ElementKind, StrokeStyle, Transform};

fn stress(n: usize, spacing: f32) -> Vec<Element> {
    let kinds = [
        ElementKind::Rectangle,
        ElementKind::Ellipse,
        ElementKind::Diamond,
        ElementKind::Arrow,
        ElementKind::Freehand,
        ElementKind::Text,
        ElementKind::Sticky,
        ElementKind::Line,
    ];
    let cols = (n as f32).sqrt().ceil() as usize;
    (0..n)
        .map(|i| {
            let k = kinds[i % kinds.len()];
            let mut e = Element::new(ElementId::new(), k);
            e.transform = Transform { x: (i % cols) as f32 * spacing, y: (i / cols) as f32 * spacing, w: 70.0, h: 60.0, rotation: (i % 7) as f32 * 0.05 };
            e.fill_color = if i % 3 == 0 { Color([255, 220, 180, 255]) } else { Color::TRANSPARENT };
            e.stroke_style = [StrokeStyle::Solid, StrokeStyle::Solid, StrokeStyle::Dashed, StrokeStyle::Dotted][i % 4];
            match k {
                ElementKind::Arrow | ElementKind::Line => e.points = vec![Point { x: 0.0, y: 60.0 }, Point { x: 70.0, y: 0.0 }],
                ElementKind::Freehand => {
                    e.stroke_style = StrokeStyle::Solid;
                    e.points = (0..40).map(|j| Point { x: j as f32 * 1.75, y: 30.0 + (j as f32 * 0.4 + i as f32).sin() * 25.0 }).collect()
                }
                ElementKind::Text => e.text = format!("item {i}"),
                ElementKind::Sticky => e.text = format!("note {i}"),
                _ => {}
            }
            e
        })
        .collect()
}

/// [`stress`], every element a library shape: the catalogue in turn, without labels.
fn library(n: usize, spacing: f32) -> Vec<Element> {
    let defs: Vec<_> = xtt_doc::shapes::all().collect();
    let mut els = stress(n, spacing);
    for (i, e) in els.iter_mut().enumerate() {
        e.kind = ElementKind::Shape;
        e.shape = defs[i % defs.len()].id.into();
        e.stroke_style = [StrokeStyle::Solid, StrokeStyle::Solid, StrokeStyle::Dashed, StrokeStyle::Dotted][i % 4];
        e.points.clear();
        e.text.clear();
    }
    els
}

/// [`stress`], every eighth element a shape with a turned title.
fn turned(n: usize, spacing: f32) -> Vec<Element> {
    let mut els = stress(n, spacing);
    for (i, e) in els.iter_mut().enumerate().step_by(8) {
        e.kind = ElementKind::Shape;
        e.shape = "test.turned".into();
        e.text = format!("lane {i}");
        e.points.clear();
    }
    els
}

fn run(els: Vec<Element>, spacing: f32, label: &str) {
    let Ok(mut h) = pollster::block_on(Headless::new(2560, 1600)) else {
        eprintln!("no GPU adapter; skipping");
        return;
    };
    let refs: Vec<&Element> = els.iter().collect();
    // Unchanging document: the renderer may keep its content across camera-only frames.
    let source = SliceSource { elements: &refs, version: Some(1) };
    let side = (5000f32).sqrt().ceil() * spacing;
    let ov = Overlay { show_grid: true, ..Default::default() };
    let mut times = Vec::new();
    let (mut build_sum, mut build_max, mut rebuilds) = (0.0f64, 0.0f32, 0u32);
    for f in 0..120 {
        // pan/zoom every frame: whole board visible, tolerance bucket fixed
        let zoom = 800.0 / side * (1.0 + 0.05 * (f as f32 * 0.1).sin());
        let cam = Camera { x: (f as f32).sin() * 20.0, y: 0.0, zoom, width: 1280.0, height: 800.0, dpr: 2.0 };
        let scene = Scene { camera: &cam, source: &source, overlay: &ov, background: Color([250, 250, 248, 255]) };
        let t = std::time::Instant::now();
        h.render_sync(&scene);
        if f == 0 {
            eprintln!("[{label}] first frame: build {:.2} ms, whole {:.2} ms", h.gpu.stats.build_ms, t.elapsed().as_secs_f64() * 1000.0);
        }
        if f >= 10 {
            times.push(t.elapsed().as_secs_f64() * 1000.0);
            let s = &h.gpu.stats;
            build_sum += s.build_ms as f64;
            build_max = build_max.max(s.build_ms);
            rebuilds += s.rebuilt as u32;
        }
    }
    let n = times.len();
    times.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let avg = times.iter().sum::<f64>() / n as f64;
    let s = &h.gpu.stats;
    eprintln!(
        "[{label}] 5000 elements @2560x1600 msaa{}: avg {avg:.2} ms, p50 {:.2}, p95 {:.2} (CPU encode {:.2} ms, build avg {:.3} max {:.2} ms, {rebuilds}/{n} rebuilds) layers {} draws {} shapes {} tris {} texts {}",
        h.gpu.samples,
        times[n / 2],
        times[n * 95 / 100],
        s.cpu_ms,
        build_sum / n as f64,
        build_max,
        s.layers,
        s.draw_calls,
        s.shape_instances,
        s.path_triangles,
        s.text_items
    );
    assert!(avg < 16.7, "should hit 60fps");
}

#[test]
#[ignore]
fn bench_5000_sparse() {
    run(stress(5000, 90.0), 90.0, "sparse");
}

#[test]
#[ignore]
fn bench_5000_overlapping() {
    // spacing < size → heavy overlap → many layers (worst case for batching)
    run(stress(5000, 45.0), 45.0, "overlapping");
}

#[test]
#[ignore]
fn bench_5000_library_sparse() {
    run(library(5000, 90.0), 90.0, "library sparse");
}

#[test]
#[ignore]
fn bench_5000_library_overlapping() {
    run(library(5000, 45.0), 45.0, "library overlapping");
}

#[test]
#[ignore]
fn bench_5000_turned_titles() {
    run(turned(5000, 90.0), 90.0, "turned titles");
}

#[test]
#[ignore]
fn export_png_native() {
    let Ok(mut h) = pollster::block_on(Headless::new(64, 64)) else { return };
    let els = stress(64, 90.0);
    let refs: Vec<&Element> = els.iter().collect();
    let b = content_bounds(&refs, 20.0).unwrap();
    let png = pollster::block_on(h.gpu.export_png(&refs, b, 2.0, Theme::Light)).unwrap();
    assert_eq!(&png[1..4], b"PNG");
    let out = std::env::temp_dir().join("xtt-export-test.png");
    std::fs::write(&out, &png).unwrap();
    eprintln!("wrote {} ({} bytes)", out.display(), png.len());
}
