//! Turned titles in a frame, shaped with the board's font.

use super::frame::*;
use super::paths::PathCache;
use super::text::TextLayout;
use super::{Overlay, Scene, SliceSource};
use crate::camera::Camera;
use xtt_doc::shape_text::turned_title;
use xtt_doc::{Color, Element, ElementId, ElementKind, Point, Transform};

const STROKE: Color = Color([200, 10, 40, 255]);

/// A pool-like shape with only its title drawn: no fill, no lines.
fn pool(h: f32, rotation: f32, text: &str) -> Element {
    let mut e = Element::new(ElementId::new(), ElementKind::Shape);
    e.shape = "test.turned".into();
    e.transform = Transform { x: 100.0, y: 100.0, w: 200.0, h, rotation };
    e.stroke_color = STROKE;
    e.fill_color = Color::TRANSPARENT;
    e.stroke_width = 0.0;
    e.font_size = 20.0;
    e.text = text.into();
    e
}

/// The title's vertices, as `(u, v)` along the title and down its letters.
fn title(e: &Element, zoom: f32, overlay: &Overlay) -> Vec<(f32, f32)> {
    let refs = [e];
    let source = SliceSource::new(&refs);
    let camera = Camera { zoom, width: 4000.0, height: 3200.0, ..Default::default() };
    let scene = Scene { camera: &camera, source: &source, overlay, background: Color([255; 4]) };
    let mut cache = PathCache::default();
    cache.begin_frame();
    let mut out = FrameData::default();
    build_frame(&scene, &mut cache, &mut TextLayout::new(), &mut out);
    assert!(out.content.texts.is_empty(), "no upright text");
    let frame = turned_title(e).unwrap();
    let (sin, cos) = frame.angle.sin_cos();
    let local = |p: [f32; 2]| {
        let d = Point { x: p[0] - frame.origin.x, y: p[1] - frame.origin.y };
        (d.x * cos + d.y * sin, d.y * cos - d.x * sin)
    };
    out.content.mesh.verts.iter().map(|v| local(v.pos)).collect()
}

/// `(least u, most u, least v, most v)`.
fn extent(points: &[(f32, f32)]) -> (f32, f32, f32, f32) {
    points.iter().fold((f32::MAX, f32::MIN, f32::MAX, f32::MIN), |r, &(u, v)| {
        (r.0.min(u), r.1.max(u), r.2.min(v), r.3.max(v))
    })
}

#[test]
fn a_short_title_is_centred_inside_its_band_at_every_zoom_and_turn() {
    for degrees in [0.0f32, 30.0, 180.0] {
        for zoom in [0.25, 1.0, 4.0] {
            let e = pool(300.0, degrees.to_radians(), "Sales");
            let (u0, u1, v0, v1) = extent(&title(&e, zoom, &Overlay::default()));
            let length = turned_title(&e).unwrap().length;
            assert!(u0 > 0.0 && u1 < length && v0 > 0.0 && v1 < 44.0, "{degrees} {zoom}: {u0} {u1} {v0} {v1}");
            assert!(u1 - u0 > 35.0 && v1 - v0 > 10.0, "{degrees} {zoom}");
            assert!(((u0 + u1) / 2.0 - length / 2.0).abs() < 3.0, "{degrees} {zoom}: {u0} {u1}");
        }
    }
}

#[test]
fn a_long_title_shows_its_start_and_is_cut_at_the_bands_end() {
    let long = "Iiiiiiii and a great deal more that will never fit in any band this short";
    let cut = |h: f32| {
        let e = pool(h, 0.0, long);
        let points = title(&e, 1.0, &Overlay::default());
        let (u0, u1, ..) = extent(&points);
        let length = turned_title(&e).unwrap().length;
        assert!(u0 < 4.0, "shows its start: {u0}");
        assert!(u1 <= length + 1e-3 && u1 > length - 16.0, "cut at the end: {u1} of {length}");
        points.len()
    };
    assert!(cut(300.0) > cut(100.0), "a longer band shows more");
    // Cut across a band thinner than the letters, too.
    let mut tall = pool(300.0, 0.0, "Sales");
    tall.font_size = 90.0;
    let (.., v0, v1) = extent(&title(&tall, 1.0, &Overlay::default()));
    assert!(v0 >= -1e-3 && v1 <= 44.0 + 1e-3, "{v0} {v1}");
}

#[test]
fn line_breaks_are_spaces_and_empty_titles_draw_nothing() {
    let width = |text: &str| {
        let (u0, u1, v0, v1) = extent(&title(&pool(400.0, 0.0, text), 1.0, &Overlay::default()));
        (u1 - u0, v1 - v0)
    };
    assert_eq!(width("one\ntwo"), width("one two"));
    assert!(title(&pool(400.0, 0.0, ""), 1.0, &Overlay::default()).is_empty());
}

#[test]
fn the_title_is_hidden_while_edited_and_back_afterwards() {
    let e = pool(300.0, 0.0, "Sales");
    assert!(!title(&e, 1.0, &Overlay::default()).is_empty());
    assert!(title(&e, 1.0, &Overlay { editing_text: Some(e.id), ..Default::default() }).is_empty());
}

#[test]
fn a_title_adds_nothing_outside_its_shape_to_cull_or_layer() {
    let e = pool(300.0, 0.0, "Sales");
    assert_eq!(label_rect(&e), None);
    assert_eq!(element_aabb(&e), element_aabb(&pool(300.0, 0.0, "")));
}

#[test]
fn the_cached_title_follows_the_text() {
    let mut cache = PathCache::default();
    let mut text = TextLayout::new();
    let mut verts = |e: &Element| {
        let refs = [e];
        let source = SliceSource::new(&refs);
        let camera = Camera { width: 1000.0, height: 800.0, ..Default::default() };
        let overlay = Overlay::default();
        let scene = Scene { camera: &camera, source: &source, overlay: &overlay, background: Color([255; 4]) };
        cache.begin_frame();
        let mut out = FrameData::default();
        build_frame(&scene, &mut cache, &mut text, &mut out);
        out.content.mesh.verts.len()
    };
    let mut e = pool(300.0, 0.0, "I");
    let short = verts(&e);
    e.text = "IIIII".into();
    assert!(verts(&e) > short);
}
