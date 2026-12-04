//! Native GPU benchmark. The full runs need a real GPU adapter and a release build, so they're
//! `#[ignore]`d; `bench_smoke` runs the same code at a tiny size with the normal tests.
//! Run: `cargo test -p xtt-client --release render::bench -- --ignored --nocapture`

use super::headless::Headless;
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
            e.transform = Transform {
                x: (i % cols) as f32 * spacing,
                y: (i / cols) as f32 * spacing,
                w: 70.0,
                h: 60.0,
                rotation: (i % 7) as f32 * 0.05,
            };
            e.fill_color = if i % 3 == 0 { Color([255, 220, 180, 255]) } else { Color::TRANSPARENT };
            e.stroke_style = [StrokeStyle::Solid, StrokeStyle::Solid, StrokeStyle::Dashed, StrokeStyle::Dotted][i % 4];
            match k {
                ElementKind::Arrow | ElementKind::Line => {
                    e.points = vec![Point { x: 0.0, y: 60.0 }, Point { x: 70.0, y: 0.0 }]
                }
                ElementKind::Freehand => {
                    e.stroke_style = StrokeStyle::Solid;
                    e.points = (0..40)
                        .map(|j| Point { x: j as f32 * 1.75, y: 30.0 + (j as f32 * 0.4 + i as f32).sin() * 25.0 })
                        .collect()
                }
                ElementKind::Text => e.text = format!("item {i}"),
                ElementKind::Sticky => e.text = format!("note {i}"),
                _ => {}
            }
            e
        })
        .collect()
}

/// Render `frames` frames of `n` stress elements, panning and zooming slightly every frame
/// (the whole board stays visible and in one tolerance bucket). Returns the average frame
/// time in ms, or None without a GPU adapter.
fn run(n: usize, frames: usize, (w, h): (u32, u32), spacing: f32, label: &str) -> Option<f64> {
    let mut hl = Headless::new(w, h)?;
    let els = stress(n, spacing);
    let refs: Vec<&Element> = els.iter().collect();
    // Unchanging document: the renderer may keep its content across camera-only frames.
    let source = SliceSource { elements: &refs, version: Some(1) };
    let side = (n as f32).sqrt().ceil() * spacing;
    let ov = Overlay { show_grid: true, ..Default::default() };
    let (css_w, css_h) = (w as f32 / 2.0, h as f32 / 2.0);
    let warmup = frames / 12;
    let mut times = Vec::new();
    let (mut build_sum, mut build_max, mut rebuilds) = (0.0f64, 0.0f32, 0u32);
    for f in 0..frames {
        let zoom = css_h / side * (1.0 + 0.05 * (f as f32 * 0.1).sin());
        let cam = Camera { x: (f as f32).sin() * 20.0, y: 0.0, zoom, width: css_w, height: css_h, dpr: 2.0 };
        let scene = Scene { camera: &cam, source: &source, overlay: &ov, background: Color([250, 250, 248, 255]) };
        let t = std::time::Instant::now();
        hl.render(&scene);
        if f >= warmup {
            times.push(t.elapsed().as_secs_f64() * 1000.0);
            let s = &hl.gpu.stats;
            build_sum += s.build_ms as f64;
            build_max = build_max.max(s.build_ms);
            rebuilds += s.rebuilt as u32;
        }
    }
    let m = times.len();
    times.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let avg = times.iter().sum::<f64>() / m as f64;
    let s = &hl.gpu.stats;
    eprintln!(
        "[{label}] {n} elements @{w}x{h} msaa{}: avg {avg:.2} ms, p50 {:.2}, p95 {:.2} (CPU encode {:.2} ms, build avg {:.3} max {:.2} ms, {rebuilds}/{m} rebuilds) layers {} draws {} shapes {} tris {} texts {}",
        hl.gpu.samples,
        times[m / 2],
        times[m * 95 / 100],
        s.cpu_ms,
        build_sum / m as f64,
        build_max,
        s.layers,
        s.draw_calls,
        s.shape_instances,
        s.path_triangles,
        s.text_items
    );
    assert_eq!(s.elements as usize, n, "every element is in view");
    Some(avg)
}

/// The benchmark at a tiny size, so it runs (and keeps compiling) with the normal tests.
#[test]
fn bench_smoke() {
    run(48, 12, (256, 160), 45.0, "smoke");
}

#[test]
#[ignore]
fn bench_5000_sparse() {
    if let Some(avg) = run(5000, 120, (2560, 1600), 90.0, "sparse") {
        assert!(avg < 16.7, "should hit 60fps");
    }
}

#[test]
#[ignore]
fn bench_5000_overlapping() {
    // spacing < size → heavy overlap → many layers (worst case for batching)
    if let Some(avg) = run(5000, 120, (2560, 1600), 45.0, "overlapping") {
        assert!(avg < 16.7, "should hit 60fps");
    }
}
