//! The "Process and wireframe" shapes in a frame, measured with the board's font.

use super::frame::*;
use super::paths::PathCache;
use super::text::TextLayout;
use super::{Overlay, Scene, SliceSource};
use crate::camera::Camera;
use xtt_doc::shapes::{self, Label, ShapeDef};
use xtt_doc::{Color, Element, ElementId, ElementKind, Transform};

fn pack() -> &'static [ShapeDef] {
    shapes::PACKS.iter().find(|p| p.id == "bp").unwrap().shapes
}

/// `d` as placed: default size, 20 px text.
fn placed(d: &ShapeDef, text: &str) -> Element {
    let mut e = Element::new(ElementId::new(), ElementKind::Shape);
    e.shape = d.id.into();
    e.transform = Transform { x: 100.0, y: 100.0, w: d.width, h: d.height, rotation: 0.0 };
    e.stroke_width = 2.0;
    e.stroke_color = Color([0, 0, 0, 255]);
    e.font_size = 20.0;
    e.text = text.into();
    e
}

fn build(e: &Element, text: &mut TextLayout) -> FrameData {
    let refs = [e];
    let source = SliceSource::new(&refs);
    let camera = Camera { width: 1000.0, height: 800.0, ..Default::default() };
    let overlay = Overlay::default();
    let scene = Scene { camera: &camera, source: &source, overlay: &overlay, background: Color([255; 4]) };
    let mut cache = PathCache::default();
    cache.begin_frame();
    let mut out = FrameData::default();
    build_frame(&scene, &mut cache, text, &mut out);
    out
}

#[test]
fn starting_text_is_drawn_whole_at_20_px_in_its_default_size() {
    let mut layout = TextLayout::new();
    for d in pack().iter().filter(|d| !d.starting_text.is_empty()) {
        let e = placed(d, d.starting_text);
        let f = build(&e, &mut layout);
        // A menu draws one item a section, lines that have their own areas one a line.
        let items: Vec<String> = if d.sections.is_some() {
            d.starting_text.split("\n---\n").map(str::to_owned).collect()
        } else if d.line_areas.is_some() {
            d.starting_text.split('\n').map(str::to_owned).collect()
        } else {
            vec![d.starting_text.to_owned()]
        };
        assert_eq!(f.content.texts.len(), items.len(), "{}", d.id);
        for (item, text) in f.content.texts.iter().zip(&items) {
            let spans = layout.line_spans(item, text);
            assert_eq!(spans.len(), text.split('\n').count(), "{}: wrapped {text:?}", d.id);
            let [x, y, w, h] = item.clip.unwrap_or([100.0, 100.0, d.width, d.height]);
            for (left, width) in &spans {
                assert!(item.x + left >= x - 0.5 && item.x + left + width <= x + w + 0.5, "{}: {text:?} is cut", d.id);
            }
            assert!(item.y >= y - 0.5 && spans.len() as f32 * 25.0 <= h + 0.5, "{}: {text:?}", d.id);
        }
    }
}

#[test]
fn every_entry_draws_its_shape_and_text() {
    let mut layout = TextLayout::new();
    for d in pack() {
        let text = if d.starting_text.is_empty() { "Label" } else { d.starting_text };
        let e = placed(d, text);
        let f = build(&e, &mut layout);
        assert!(!f.content.mesh.indices.is_empty(), "{}", d.id);
        if d.label_turned {
            // The title is in the mesh, inside the band.
            assert!(f.content.texts.is_empty(), "{}", d.id);
            let bare = build(&placed(d, ""), &mut layout);
            let title = &f.content.mesh.verts[bare.content.mesh.verts.len()..];
            assert!(!title.is_empty(), "{}", d.id);
            assert!(title.iter().all(|v| (100.0..=144.0).contains(&v.pos[0])), "{}", d.id);
        } else {
            assert!(!f.content.texts.is_empty(), "{}", d.id);
        }
        if d.label == Label::Below {
            assert!(f.content.texts.iter().all(|t| t.y >= 100.0 + d.height), "{}", d.id);
        }
        if !d.heavy.is_empty() {
            // Heavy lines are drawn twice the width: their triangles reach a whole stroke out.
            let g = d.geometry(shapes::Rect { x: 100.0, y: 100.0, w: d.width, h: d.height }, 0.05).unwrap();
            let p = g.heavy[0].points[0];
            let reach = f.content.mesh.verts.iter().map(|v| (v.pos[0] - p.x).hypot(v.pos[1] - p.y));
            assert!(reach.filter(|r| *r < 3.0).any(|r| r > 1.8), "{}", d.id);
        }
    }
}
