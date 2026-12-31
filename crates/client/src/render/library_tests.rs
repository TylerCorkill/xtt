//! Library shapes in a frame: the catalogue paths through the path pipeline.

use super::frame::*;
use super::paths::{self, PathCache, PathVertex};
use super::style::Theme;
use super::{AttachHint, Overlay, Scene, SliceSource};
use crate::camera::Camera;
use xtt_doc::geom::{label_box, rotate};
use xtt_doc::shapes::{self, ShapeDef, testing};
use xtt_doc::{Color, Element, ElementId, ElementKind, Point, StrokeStyle, Transform};

const FILL: Color = Color([10, 200, 30, 255]);
const STROKE: Color = Color([200, 10, 40, 255]);

/// Every released entry and every test-only one.
fn entries() -> impl Iterator<Item = &'static ShapeDef> {
    shapes::all().chain(testing::SHAPES)
}

fn shape(id: &str, t: Transform) -> Element {
    let mut e = Element::new(ElementId::new(), ElementKind::Shape);
    e.shape = id.into();
    e.transform = t;
    e.fill_color = FILL;
    e.stroke_color = STROKE;
    e.stroke_width = 2.0;
    e
}

fn at(x: f32, y: f32, w: f32, h: f32, rotation: f32) -> Transform {
    Transform { x, y, w, h, rotation }
}

fn cam() -> Camera {
    Camera { width: 1000.0, height: 800.0, ..Default::default() }
}

fn build(els: &[Element], ov: &Overlay) -> FrameData {
    let refs: Vec<&Element> = els.iter().collect();
    let src = SliceSource::new(&refs);
    let c = cam();
    let scene = Scene { camera: &c, source: &src, overlay: ov, background: Color([255; 4]) };
    let mut cache = PathCache::default();
    cache.begin_frame();
    let mut out = FrameData::default();
    build_frame(&scene, &mut cache, &mut EstimateText, &mut out);
    out
}

fn of_color(verts: &[PathVertex], c: Color) -> Vec<Point> {
    let c = Theme::Light.color(c).0;
    verts.iter().filter(|v| v.color == c).map(|v| Point { x: v.pos[0], y: v.pos[1] }).collect()
}

fn mesh(e: &Element) -> paths::Mesh {
    paths::tessellate_element(e, 0.1, Theme::Light)
}

#[test]
fn every_entry_fills_and_strokes_inside_its_box() {
    for def in entries() {
        for (w, h) in [(def.width, def.height), (900.0, 30.0), (30.0, 900.0)] {
            for rotation in [0.0, std::f32::consts::FRAC_PI_6] {
                let e = shape(def.id, at(10.0, 20.0, w, h, rotation));
                assert_eq!(pipe_of(&e), Pipe::Path);
                let f = build(std::slice::from_ref(&e), &Overlay::default());
                assert!(f.content.shapes.is_empty(), "{}", def.id);
                let m = &f.content.mesh;
                assert_eq!(m.indices.len() % 3, 0);
                let (fill, stroke) = (of_color(&m.verts, FILL), of_color(&m.verts, STROKE));
                assert_eq!(fill.is_empty(), def.outline.is_empty(), "{}: fill", def.id);
                assert!(!stroke.is_empty(), "{}: stroke", def.id);
                let r = element_aabb(&e);
                for p in fill.iter().chain(&stroke) {
                    assert!(
                        p.x >= r.x && p.y >= r.y && p.x <= r.x + r.w && p.y <= r.y + r.h,
                        "{} {w}x{h} at {rotation}: {p:?} outside {r:?}",
                        def.id
                    );
                }
            }
        }
    }
}

#[test]
fn every_entry_survives_a_one_by_one_box() {
    for def in entries() {
        for style in [StrokeStyle::Solid, StrokeStyle::Dashed, StrokeStyle::Dotted] {
            let mut e = shape(def.id, at(0.0, 0.0, 1.0, 1.0, 0.3));
            e.stroke_style = style;
            assert!(mesh(&e).verts.iter().all(|v| v.pos[0].is_finite() && v.pos[1].is_finite()), "{}", def.id);
        }
    }
}

#[test]
fn stroke_width_zero_fills_without_stroking() {
    let mut e = shape("flow.predefined", at(0.0, 0.0, 144.0, 80.0, 0.0));
    e.stroke_width = 0.0;
    let m = mesh(&e);
    assert!(!of_color(&m.verts, FILL).is_empty());
    assert!(of_color(&m.verts, STROKE).is_empty());
}

#[test]
fn extra_lines_partial_edges_and_details_are_drawn() {
    // The database's lid line reaches below the top arc's chord, inside the body.
    let db = mesh(&shape("flow.database", at(0.0, 0.0, 104.0, 100.0, 0.0)));
    assert!(of_color(&db.verts, STROKE).iter().any(|p| (p.x - 52.0).abs() < 8.0 && (p.y - 28.0).abs() < 2.0));
    // Open sides: nothing is stroked down the middle of the left edge.
    let open = mesh(&shape("test.open-sides", at(0.0, 0.0, 80.0, 40.0, 0.0)));
    assert!(!of_color(&open.verts, FILL).is_empty());
    assert!(of_color(&open.verts, STROKE).iter().all(|p| p.y < 2.0 || p.y > 38.0));
    // The details are filled in the stroke colour, inside the outline.
    let mut dots = shape("test.details", at(0.0, 0.0, 80.0, 40.0, 0.0));
    dots.stroke_width = 0.0;
    let dots = of_color(&mesh(&dots).verts, STROKE);
    assert!(!dots.is_empty() && dots.iter().all(|p| (16.0..=24.0).contains(&p.y)));
}

#[test]
fn dashes_and_dots_go_evenly_round_a_closed_contour() {
    for style in [StrokeStyle::Dashed, StrokeStyle::Dotted] {
        let mut e = shape("flow.process", at(0.0, 0.0, 137.0, 83.0, 0.0));
        e.stroke_style = style;
        let solid = {
            let mut s = e.clone();
            s.stroke_style = StrokeStyle::Solid;
            mesh(&s)
        };
        let m = mesh(&e);
        assert_ne!(m.verts.len(), solid.verts.len());
    }
}

#[test]
fn mesh_is_rebuilt_for_id_size_colour_and_theme_only() {
    let base = shape("flow.process", at(0.0, 0.0, 144.0, 80.0, 0.0));
    let mut cache = PathCache::default();
    let (bucket, _) = paths::tolerance_for_zoom(1.0);
    let mut misses = |e: &Element, theme| {
        cache.begin_frame();
        cache.get(e, 0, bucket, theme);
        cache.misses
    };
    assert_eq!(misses(&base, Theme::Light), 1);
    // A camera move within the zoom bucket changes nothing about the element.
    assert_eq!(misses(&base, Theme::Light), 0);
    let mut other = base.clone();
    other.shape = "flow.decision".into();
    assert_eq!(misses(&other, Theme::Light), 1);
    other.transform.w = 200.0;
    assert_eq!(misses(&other, Theme::Light), 1);
    other.fill_color = Color([1, 2, 3, 255]);
    assert_eq!(misses(&other, Theme::Light), 1);
    assert_eq!(misses(&other, Theme::Dark), 1);
    assert_eq!(misses(&other, Theme::Dark), 0);
}

#[test]
fn geometry_key_includes_the_shape_id() {
    let a = shape("flow.process", at(0.0, 0.0, 144.0, 80.0, 0.0));
    let mut b = a.clone();
    b.shape = "flow.predefined".into();
    assert_ne!(paths::geometry_key(&a, Theme::Light), paths::geometry_key(&b, Theme::Light));
}

#[test]
fn an_unversioned_mesh_follows_the_text_of_a_shape_with_cells() {
    let mut e = shape("th.array", at(0.0, 0.0, 240.0, 40.0, 0.0));
    e.text = "1\n2".into();
    let mut cache = PathCache::default();
    cache.begin_frame();
    let two = cache.get(&e, 0, 0, Theme::Light).verts.len();
    e.text = "1\n2\n3\n4".into();
    let four = cache.get(&e, 0, 0, Theme::Light).verts.len();
    assert_ne!(two, four, "cells of the old text");
    assert_eq!(four, paths::tessellate_element(&e, 0.2, Theme::Light).verts.len());
}

#[test]
fn hover_and_remote_outlines_follow_the_shape_and_leave_the_content_alone() {
    let e = shape("flow.decision", at(100.0, 100.0, 144.0, 96.0, 0.0));
    let plain = build(std::slice::from_ref(&e), &Overlay::default());
    for ov in [
        Overlay { hover: Some(e.id), ..Default::default() },
        Overlay { remote_selections: vec![(e.id, Color([0, 0, 255, 255]))], ..Default::default() },
    ] {
        let f = build(std::slice::from_ref(&e), &ov);
        assert_eq!(f.content.mesh.verts, plain.content.mesh.verts);
        assert!(f.overlay.shapes.is_empty(), "no built-in outline");
        assert!(!f.overlay.mesh.is_empty());
        // Along the diamond, a little outside: never in the box's empty corners.
        for v in &f.overlay.mesh.verts {
            let (dx, dy) = ((v.pos[0] - 172.0).abs() / 72.0, (v.pos[1] - 148.0).abs() / 48.0);
            assert!((0.95..1.25).contains(&(dx + dy)), "{:?}", v.pos);
        }
    }
}

#[test]
fn many_or_offscreen_remote_outlines_are_cheap() {
    let blue = Color([0, 0, 255, 255]);
    let over = MAX_SHAPE_OUTLINES + 5;
    let mut els: Vec<Element> = (0..over).map(|_| shape("flow.decision", at(100.0, 100.0, 144.0, 96.0, 0.0))).collect();
    let off = shape("flow.decision", at(5000.0, 100.0, 144.0, 96.0, 0.0));
    els.push(off.clone());
    let selected = |ids: &[Element]| Overlay { remote_selections: ids.iter().map(|e| (e.id, blue)).collect(), ..Default::default() };

    let f = build(&els, &selected(std::slice::from_ref(&off)));
    assert!(f.overlay.shapes.is_empty() && f.overlay.mesh.is_empty(), "out of view");

    let f = build(&els, &selected(&els));
    assert_eq!(f.overlay.shapes.len(), 5, "boxes past the cap");
    let capped = build(&els, &selected(&els[..MAX_SHAPE_OUTLINES]));
    assert!(capped.overlay.shapes.is_empty());
    assert_eq!(f.overlay.mesh.indices.len(), capped.overlay.mesh.indices.len());
}

#[test]
fn a_live_preview_is_drawn_as_the_shape() {
    let e = shape("flow.delay", at(0.0, 0.0, 144.0, 76.0, 0.0));
    let f = build(&[], &Overlay { preview: Some(e.clone()), ..Default::default() });
    assert!(f.overlay.shapes.is_empty());
    let (bucket, tol) = paths::tolerance_for_zoom(cam().zoom * cam().dpr);
    let _ = bucket;
    assert_eq!(f.overlay.mesh.verts, paths::tessellate_element(&e, tol, Theme::Light).verts);
}

#[test]
fn paint_order_holds_between_library_shapes_and_the_rest() {
    let lib = shape("flow.process", at(0.0, 0.0, 144.0, 80.0, 0.0));
    let mut rect = Element::new(ElementId::new(), ElementKind::Rectangle);
    rect.transform = at(20.0, 20.0, 60.0, 40.0, 0.0);
    let mut text = Element::new(ElementId::new(), ElementKind::Text);
    text.transform = at(10.0, 10.0, 60.0, 25.0, 0.0);
    text.text = "under".into();
    let mut arrow = Element::new(ElementId::new(), ElementKind::Arrow);
    arrow.points = vec![Point { x: 0.0, y: 0.0 }, Point { x: 100.0, y: 60.0 }];

    // Painted later means a later layer whenever the pipeline would otherwise draw it first.
    let layer_of_shape = |f: &FrameData| f.content.layers.iter().position(|l| !l.shapes.is_empty()).unwrap();
    let layer_of_mesh = |f: &FrameData| f.content.layers.iter().position(|l| !l.indices.is_empty()).unwrap();
    let f = build(&[lib.clone(), rect.clone()], &Overlay::default());
    assert!(layer_of_shape(&f) > layer_of_mesh(&f), "a rectangle over a library shape");
    let f = build(&[rect.clone(), lib.clone()], &Overlay::default());
    assert_eq!(f.content.layers.len(), 1, "shapes are drawn before paths");
    let f = build(&[text, lib.clone()], &Overlay::default());
    assert!(layer_of_mesh(&f) > 0, "a library shape over text");
    let f = build(&[lib, arrow], &Overlay::default());
    assert_eq!(f.content.layers.len(), 1, "both are paths, in paint order");
}

#[test]
fn labels_sit_in_the_label_area() {
    let mut db = shape("flow.database", at(0.0, 0.0, 104.0, 100.0, 0.0));
    db.text = "users".into();
    for (rotation, centre) in [(0.0, (52.0, 59.0)), (90f32.to_radians(), (43.0, 50.0)), (180f32.to_radians(), (52.0, 41.0))] {
        db.transform.rotation = rotation;
        let (o, s) = label_box(&db).unwrap();
        assert!((s.x - 74.0).abs() < 1e-3 && (s.y - 40.0).abs() < 1e-3, "{s:?}");
        assert!((o.x + 37.0 - centre.0).abs() < 1e-3 && (o.y + 20.0 - centre.1).abs() < 1e-3, "{o:?}");
        let t = &build(std::slice::from_ref(&db), &Overlay::default()).content.texts[0];
        assert_eq!((t.x, t.y, t.vcenter, t.align), (o.x, o.y, Some(s.y), Align::Center));
    }
    let mut tl = shape("test.open-sides", at(0.0, 0.0, 80.0, 40.0, 0.0));
    tl.text = "title".into();
    let t = &build(std::slice::from_ref(&tl), &Overlay::default()).content.texts[0];
    assert_eq!((t.x, t.y, t.vcenter, t.align), (9.0, 9.0, None, Align::Left));
}

#[test]
fn a_label_below_is_upright_centred_under_the_shape_and_never_cut_off() {
    let mut e = shape("test.below", at(100.0, 100.0, 80.0, 60.0, 0.0));
    for text in ["ab", "a much longer label that has to wrap over several lines of the label box"] {
        e.text = text.into();
        for degrees in [0f32, 30.0, 90.0, 180.0] {
            e.transform.rotation = degrees.to_radians();
            let (o, s) = label_box(&e).unwrap();
            assert_eq!(s.x, shapes::LABEL_BELOW_WIDTH);
            assert!((o.x + s.x / 2.0 - 140.0).abs() < 1e-3, "centred: {o:?}");
            let corners = [(100.0, 100.0), (180.0, 100.0), (100.0, 160.0), (180.0, 160.0)];
            let bottom = corners
                .map(|(x, y)| rotate(Point { x, y }, e.center(), e.transform.rotation).y)
                .into_iter()
                .fold(f32::MIN, f32::max);
            assert!(o.y >= bottom, "below at {degrees}: {o:?}");
            let lr = label_rect(&e).unwrap();
            assert_eq!(lr.y, o.y, "grows down only");
            assert!(contains(&element_aabb(&e), &lr));
            let out = super::content_bounds(&[&e], 0.0).unwrap();
            assert!(contains(&out, &lr), "in the PNG export");
            let t = &build(std::slice::from_ref(&e), &Overlay::default()).content.texts[0];
            assert_eq!((t.x, t.y, t.wrap, t.vcenter, t.align), (o.x, o.y, Some(s.x), None, Align::Center));
        }
    }
}

#[test]
fn every_entry_keeps_its_label_box_inside_its_box() {
    // A turned title's label box is its editor's, longer than the band is wide.
    for def in entries().filter(|d| !matches!(d.label, shapes::Label::None | shapes::Label::Below) && !d.label_turned) {
        for (w, h) in [(def.width, def.height), (900.0, 40.0), (40.0, 900.0)] {
            let e = shape(def.id, at(10.0, 20.0, w, h, 0.0));
            let (o, s) = label_box(&e).unwrap();
            assert!(o.x >= 10.0 && o.y >= 20.0 && o.x + s.x <= 10.0 + w && o.y + s.y <= 20.0 + h, "{}: {o:?} {s:?}", def.id);
            // And the height rule is the inverse of the box.
            if !def.own_label_sizing && def.band == shapes::Band::None && def.cells.is_none() {
                let mut grown = e.clone();
                grown.transform.h = xtt_doc::geom::height_for_label(&e, 1000.0);
                assert!((label_box(&grown).unwrap().1.y - 1000.0).abs() < 1e-2, "{}", def.id);
            }
        }
    }
}

#[test]
fn attach_dots_sit_on_the_catalogue_points_above_the_outline() {
    let e = shape("flow.decision", at(100.0, 100.0, 144.0, 96.0, 0.0));
    let hint = AttachHint { id: e.id, dots: true, snap: None };
    let f = build(std::slice::from_ref(&e), &Overlay { attach: Some(hint), ..Default::default() });
    // The outline's mesh is drawn before the overlay's shapes, which the dots are among.
    assert!(!f.overlay.mesh.indices.is_empty());
    assert_eq!(f.overlay.mesh_under as usize, f.overlay.mesh.indices.len());
    let dots: Vec<[f32; 2]> = f.overlay.shapes.iter().map(|s| s.center).collect();
    assert_eq!(dots, vec![[172.0, 100.0], [244.0, 148.0], [172.0, 196.0], [100.0, 148.0]]);
}

#[test]
fn fixed_letters_are_drawn_solid_in_the_stroke_colour_whatever_the_stroke() {
    let mut e = shape("th.neuron", at(0.0, 0.0, 112.0, 72.0, 0.0));
    e.fill_color = Color::TRANSPARENT;
    e.stroke_width = 0.0;
    let verts = of_color(&mesh(&e).verts, STROKE);
    // Σ left of the line down the middle, f right of it.
    assert!(!verts.is_empty());
    assert!(verts.iter().any(|p| p.x < 58.0) && verts.iter().any(|p| p.x > 58.0));
    assert!(verts.iter().all(|p| p.x > 37.0 && p.x < 80.0 && p.y > 28.0 && p.y < 48.0), "{verts:?}");
}

#[test]
fn an_arrays_indexes_are_muted_and_follow_the_theme() {
    let mut e = shape("th.array", at(0.0, 0.0, 160.0, 60.0, 0.0));
    e.text = "a\nb".into();
    for theme in [Theme::Light, Theme::Dark] {
        let m = paths::tessellate_element(&e, 0.1, theme);
        let muted = theme.palette().muted.0;
        let below: Vec<_> = m.verts.iter().filter(|v| v.color == muted).collect();
        assert!(!below.is_empty() && below.iter().all(|v| v.pos[1] > 41.0));
    }
}

#[test]
fn every_cell_value_is_placed_and_cut_where_the_shared_layout_says() {
    let mut e = shape("th.array", at(10.0, 20.0, 640.0, 60.0, 0.3));
    e.text = (0..33).map(|i| i.to_string()).collect::<Vec<_>>().join("\n");
    let f = build(std::slice::from_ref(&e), &Overlay::default());
    let values = shapes::cell_values(&e);
    assert_eq!((f.content.texts.len(), values.len()), (32, 32));
    for (t, v) in f.content.texts.iter().zip(values) {
        let c = v.clip;
        assert_eq!(t.clip, Some([c.x, c.y, c.w, c.h]));
        assert_eq!((t.y, t.vcenter, t.font_size, t.align), (c.y, Some(c.h), v.font_size, Align::Center));
    }
    let keys: std::collections::HashSet<_> = f.content.texts.iter().map(|t| t.key).collect();
    assert_eq!(keys.len(), 32);
    let editing = build(std::slice::from_ref(&e), &Overlay { editing_text: Some(e.id), ..Default::default() });
    assert!(editing.content.texts.is_empty());
}

#[test]
fn a_tight_label_runs_on_centred() {
    let mut e = shape("hw.bus", at(0.0, 0.0, 152.0, 40.0, 0.0));
    e.text = "a name far too long for the shaft of a bus".into();
    e.font_size = 20.0;
    let f = build(std::slice::from_ref(&e), &Overlay::default());
    let t = &f.content.texts[0];
    assert_eq!((t.line, t.clip, t.align), (None, None, Align::Center));
    assert_eq!(t.x + t.wrap.unwrap() / 2.0, 76.0);
    let lr = label_rect(&e).unwrap();
    assert!(lr.w > 152.0 && (lr.x + lr.w / 2.0 - 76.0).abs() < 1e-3);
    assert!(contains(&element_aabb(&e), &lr));
}
