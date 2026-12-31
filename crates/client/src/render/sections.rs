//! Shapes with sections (`xtt_doc::geom::section_layout`) and underlined labels: the parts of
//! a frame that need the layout or the font, on top of the shape's mesh.

use super::frame::{Align, TextItem, TextSink};
use super::paths::{self, Mesh};
use super::style::Theme;
use super::text::text_sig;
use xtt_doc::geom::{LabelAlign, SECTION_LINE_HEIGHT, UNDERLINE_OFFSET, UNDERLINE_WIDTH, section_layout};
use xtt_doc::shapes;
use xtt_doc::shapes::SectionLook;
use xtt_doc::{Element, Point, StrokeStyle};

/// A centred or right-aligned line is laid out in a box this wide either side of its anchor,
/// so that it never wraps.
const UNWRAPPED: f32 = 5.0e4;

/// Append the dividers of `el` (nothing unless it has sections).
pub(crate) fn dividers(mesh: &mut Mesh, el: &Element, theme: Theme, tol: f32) {
    let Some(layout) = section_layout(el) else { return };
    let fragment = shapes::of(el).is_some_and(|d| d.section_look == SectionLook::Fragment);
    let style = if fragment { StrokeStyle::Dashed } else { el.stroke_style };
    for points in layout.rules() {
        paths::rule(mesh, el, points, style, theme, tol);
    }
    if let Some(points) = layout.tab_rule() {
        paths::rule(mesh, el, points, el.stroke_style, theme, tol);
    }
}

/// Shape and queue a text item for each section of `el`, cut off at its box, and the
/// underline if its entry has one.
pub(crate) fn texts(
    el: &Element,
    version: u64,
    theme: Theme,
    sink: &mut dyn TextSink,
    out: &mut Vec<TextItem>,
    mesh: &mut Mesh,
) {
    let (Some(layout), Some(def)) = (section_layout(el), shapes::of(el)) else { return };
    let bx = layout.bx;
    let clip = Some([bx.x, bx.y, bx.w, bx.h]);
    let color = paths::with_opacity(theme.color(el.stroke_color), el.opacity);
    for (i, section) in layout.sections.iter().enumerate() {
        let anchor = layout.anchor_x(section.align) + section.indent;
        let (x, wrap, align) = match section.align {
            LabelAlign::Start => (anchor, None, Align::Left),
            LabelAlign::Middle => (anchor - UNWRAPPED, Some(2.0 * UNWRAPPED), Align::Center),
            LabelAlign::End => (anchor - UNWRAPPED, Some(UNWRAPPED), Align::Right),
        };
        let text = section.lines.join("\n");
        let item = TextItem {
            // A key of its own for each section.
            key: el.id.0.as_u128() ^ (i as u128).wrapping_mul(0x9e37_79b9_7f4a_7c15_f39c_c060_5ced_c835),
            sig: text_sig(&text, version, el.font_size, wrap, align),
            x,
            y: section.top,
            font_size: el.font_size,
            wrap,
            align,
            vcenter: None,
            line: None,
            color,
            clip,
        };
        sink.shape(&item, &text);
        // A table's keys, centred in their column.
        if section.keys.iter().any(|k| !k.is_empty())
            && let Some(column) = layout.column
        {
            let keys = section.keys.join("\n");
            let (wrap, align) = (Some(2.0 * UNWRAPPED), Align::Center);
            let item = TextItem {
                key: item.key ^ 1,
                sig: text_sig(&keys, version, el.font_size, wrap, align),
                x: (bx.x + column) / 2.0 - UNWRAPPED,
                wrap,
                align,
                ..item
            };
            sink.shape(&item, &keys);
            out.push(item);
        }
        if i == 0
            && def.underline
            && let Some(&span) = sink.line_spans(&item, &text).last()
        {
            let line = section.lines.len() - 1;
            underline(mesh, &item, span, item.y + line as f32 * layout.line_height, clip);
        }
        out.push(item);
    }
}

/// Underline every line of the label `item` (already shaped) if `el`'s entry says so.
pub(crate) fn underline_label(el: &Element, item: &TextItem, drawn: &str, sink: &mut dyn TextSink, mesh: &mut Mesh) {
    if !shapes::of(el).is_some_and(|d| d.underline) {
        return;
    }
    let spans = sink.line_spans(item, drawn);
    let lh = item.font_size * SECTION_LINE_HEIGHT;
    let top = item.y + item.vcenter.map_or(0.0, |h| (h - lh * spans.len() as f32) / 2.0);
    for (i, &span) in spans.iter().enumerate() {
        underline(mesh, item, span, top + i as f32 * lh, item.clip);
    }
}

/// A rule under the line whose top is `line_top`, within `clip`.
fn underline(mesh: &mut Mesh, item: &TextItem, (left, width): (f32, f32), line_top: f32, clip: Option<[f32; 4]>) {
    let half = item.font_size * UNDERLINE_WIDTH / 2.0;
    let y = line_top + item.font_size * UNDERLINE_OFFSET;
    let (mut x0, mut x1, mut y0, mut y1) = (item.x + left, item.x + left + width, y - half, y + half);
    if let Some([cx, cy, cw, ch]) = clip {
        (x0, x1) = (x0.max(cx), x1.min(cx + cw));
        (y0, y1) = (y0.max(cy), y1.min(cy + ch));
    }
    if x1 > x0 && y1 > y0 {
        let corners = [(x0, y0), (x1, y0), (x1, y1), (x0, y1)].map(|(x, y)| Point { x, y });
        paths::fill_polygon(mesh, &corners, false, item.color, half.max(0.01));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::camera::Camera;
    use crate::render::frame::{EstimateText, FrameData, build_frame};
    use crate::render::paths::PathCache;
    use crate::render::{Overlay, Scene, SliceSource};
    use xtt_doc::{Color, ElementId, ElementKind, Transform};

    const STROKE: Color = Color([200, 10, 40, 255]);

    fn shape(id: &str, text: &str, w: f32, h: f32) -> Element {
        let mut e = Element::new(ElementId::new(), ElementKind::Shape);
        e.shape = id.into();
        e.transform = Transform { x: 100.0, y: 100.0, w, h, rotation: 0.0 };
        e.text = text.into();
        e.stroke_color = STROKE;
        e.fill_color = Color::TRANSPARENT;
        e.stroke_width = 2.0;
        e.font_size = 20.0;
        e
    }

    fn build(e: &Element, overlay: &Overlay) -> FrameData {
        let refs = [e];
        let source = SliceSource::new(&refs);
        let camera = Camera { width: 1000.0, height: 800.0, ..Default::default() };
        let scene = Scene { camera: &camera, source: &source, overlay, background: Color([255; 4]) };
        let mut cache = PathCache::default();
        cache.begin_frame();
        let mut out = FrameData::default();
        build_frame(&scene, &mut cache, &mut EstimateText, &mut out);
        out
    }

    /// Whether something is drawn across the middle of the box's width at `y` (the outline's
    /// sides are at its edges).
    fn rule_at(f: &FrameData, e: &Element, y: f32) -> bool {
        let t = e.transform;
        let m = &f.content.mesh;
        m.indices.chunks(3).any(|tri| {
            let p = [0, 1, 2].map(|i| m.verts[tri[i] as usize].pos);
            let span = |a: usize| p.iter().map(|p| p[a]).fold((f32::MAX, f32::MIN), |r, v| (r.0.min(v), r.1.max(v)));
            let ((x0, x1), (y0, y1)) = (span(0), span(1));
            x0 < t.x + t.w * 0.75 && x1 > t.x + t.w * 0.25 && y0 <= y && y <= y1
        })
    }

    const ORDER: &str = "Order\n---\n+ id\n+ total\n---\n+ place()\n+ cancel()";

    #[test]
    fn a_centred_title_two_left_sections_and_two_dividers() {
        let e = shape("uml.class", ORDER, 160.0, 180.0);
        let f = build(&e, &Overlay::default());
        let t = &f.content.texts;
        assert_eq!(t.len(), 3);
        assert_eq!((t[0].align, t[0].x + t[0].wrap.unwrap() / 2.0, t[0].y), (Align::Center, 180.0, 106.0));
        for (item, y) in [(&t[1], 143.0), (&t[2], 205.0)] {
            assert_eq!((item.align, item.x, item.y, item.wrap), (Align::Left, 109.0, y, None));
        }
        assert!(t.iter().all(|t| t.clip == Some([100.0, 100.0, 160.0, 180.0])));
        assert_eq!(t.iter().map(|t| t.key).collect::<std::collections::HashSet<_>>().len(), 3);
        for y in [137.0, 199.0] {
            assert!(rule_at(&f, &e, y), "{y}");
        }
        assert!(!rule_at(&f, &e, 170.0));
    }

    #[test]
    fn dividers_take_the_line_style_and_hide_while_editing() {
        let mut e = shape("uml.class", ORDER, 160.0, 180.0);
        let solid = build(&e, &Overlay::default()).content.mesh.indices.len();
        e.stroke_style = StrokeStyle::Dashed;
        assert_ne!(build(&e, &Overlay::default()).content.mesh.indices.len(), solid);
        let editing = build(&e, &Overlay { editing_text: Some(e.id), ..Default::default() });
        assert!(editing.content.texts.is_empty());
        assert!(!rule_at(&editing, &e, 137.0));
    }

    #[test]
    fn a_box_too_small_cuts_text_and_dividers_off() {
        let e = shape("uml.class", ORDER, 60.0, 60.0);
        let f = build(&e, &Overlay::default());
        // The second divider and the third section start below the box.
        assert_eq!(f.content.texts.len(), 2);
        assert!(f.content.texts.iter().all(|t| t.clip == Some([100.0, 100.0, 60.0, 60.0])));
        assert!(rule_at(&f, &e, 137.0));
        assert!(f.content.mesh.verts.iter().all(|v| v.pos[1] <= 162.0));
    }

    #[test]
    fn an_underlining_entry_underlines_every_line_or_the_titles_last() {
        // Estimated widths: 0.55 of the size a character, so "abcd" is 44 wide.
        let label = shape("test.underline", "abcd\nab", 120.0, 60.0);
        let f = build(&label, &Overlay::default());
        // Two lines of 25, centred on the box's middle.
        let tops = [130.0 - 25.0, 130.0];
        for top in tops {
            assert!(rule_at(&f, &label, top + 22.0), "{top}");
        }
        assert!(!rule_at(&f, &label, 130.0 + 10.0));
        let plain = shape("test.below", "abcd\nab", 120.0, 60.0);
        assert!(!rule_at(&build(&plain, &Overlay::default()), &plain, tops[0] + 22.0));

        let titled = shape("test.underlined-title", "one\ntwo\n---\nthree", 120.0, 120.0);
        let f = build(&titled, &Overlay::default());
        assert!(!rule_at(&f, &titled, 106.0 + 22.0), "not the first line");
        assert!(rule_at(&f, &titled, 106.0 + 25.0 + 22.0), "the title's last");
        assert!(!rule_at(&f, &titled, 168.0 + 22.0), "not below the divider");
    }
}
