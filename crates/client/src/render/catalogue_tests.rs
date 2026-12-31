//! Catalogue options in a frame: left-aligned labels, one-line bands and heavy lines.

use super::frame::*;
use super::paths::{self, PathCache};
use super::style::Theme;
use super::{Overlay, Scene, SliceSource};
use crate::camera::Camera;
use xtt_doc::geom::label_box;
use xtt_doc::{Color, Element, ElementId, ElementKind, Transform};

const STROKE: Color = Color([200, 10, 40, 255]);

fn shape(id: &str, w: f32, h: f32, text: &str) -> Element {
    let mut e = Element::new(ElementId::new(), ElementKind::Shape);
    e.shape = id.into();
    e.transform = Transform { x: 100.0, y: 100.0, w, h, rotation: 0.0 };
    e.stroke_color = STROKE;
    e.stroke_width = 2.0;
    e.text = text.into();
    e
}

fn texts(e: &Element) -> Vec<TextItem> {
    let refs = [e];
    let src = SliceSource::new(&refs);
    let cam = Camera { width: 1000.0, height: 800.0, ..Default::default() };
    let overlay = Overlay::default();
    let scene = Scene { camera: &cam, source: &src, overlay: &overlay, background: Color([255; 4]) };
    let mut cache = PathCache::default();
    cache.begin_frame();
    let mut out = FrameData::default();
    build_frame(&scene, &mut cache, &mut EstimateText, &mut out);
    out.content.texts
}

#[test]
fn a_left_aligned_label_is_on_the_left() {
    for text in ["ok", "a long label that has to wrap over several lines of its area"] {
        let mut e = shape("test.checkbox", 180.0, 44.0, text);
        for rotation in [0.0, 1.0] {
            e.transform.rotation = rotation;
            let t = texts(&e).remove(0);
            let (o, s) = label_box(&e).unwrap();
            assert_eq!((t.x, t.y, t.align), (o.x, o.y, Align::Left), "{text} {rotation}");
            assert_eq!((t.wrap, t.line, t.vcenter), (Some(s.x), None, Some(s.y)), "{text} {rotation}");
        }
    }
    assert!(texts(&shape("test.checkbox", 180.0, 44.0, "")).is_empty());
}

#[test]
fn a_fixed_band_holds_one_line_cut_at_its_end() {
    let long = "a title much longer than its band\nand on a second line";
    let e = shape("test.title", 160.0, 100.0, long);
    let t = texts(&e).remove(0);
    // 136 wide less the padding, 32 high with none.
    assert_eq!((t.x, t.y, t.wrap, t.line, t.vcenter), (109.0, 100.0, None, Some(118.0), Some(32.0)));
    assert_eq!(t.align, Align::Left);
    // Long text doesn't widen or deepen what is culled or layered.
    assert_eq!(label_rect(&e), Some(xtt_protocol::Rect { x: 109.0, y: 100.0, w: 118.0, h: 32.0 }));
    assert_eq!(element_aabb(&e), element_aabb(&shape("test.title", 160.0, 100.0, "")));
}

#[test]
fn a_heavy_line_is_twice_the_stroke_width() {
    for width in [2.0, 6.0] {
        let mut e = shape("test.heavy", 80.0, 40.0, "");
        e.stroke_width = width;
        let mesh = paths::tessellate_element(&e, 0.05, Theme::Light);
        // The top of the outline, which only the heavy line strokes.
        let color = Theme::Light.color(STROKE).0;
        let top = mesh.verts.iter().filter(|v| v.color == color).map(|v| v.pos[1]).fold(f32::MAX, f32::min);
        assert!((100.0 - top - width).abs() < 0.1, "{width}: {top}");
        assert!(element_aabb(&e).y <= 100.0 - width);
    }
}

#[test]
fn an_empty_area_outside_the_outline_is_still_drawn_around() {
    let mut e = shape("test.checkbox", 180.0, 44.0, "");
    e.transform.rotation = std::f32::consts::FRAC_PI_2;
    let (o, s) = xtt_doc::geom::outside_label_area(&e).unwrap();
    let r = element_aabb(&e);
    assert!(r.x <= o.x && r.x + r.w >= o.x + s.x && r.y <= o.y && r.y + r.h >= o.y + s.y);
}
