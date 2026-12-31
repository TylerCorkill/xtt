//! Text with a line in each of its own areas (`xtt_doc::shape_text::line_boxes`), and the
//! dividers between a grid's columns.

use super::frame::{Align, TextItem, TextSink};
use super::paths::{self, Mesh};
use super::style::Theme;
use super::text::text_sig;
use xtt_doc::Element;
use xtt_doc::shape_text::{column_dividers, line_boxes};

/// Append the column dividers of `el` (nothing unless it has columns).
pub(super) fn dividers(mesh: &mut Mesh, el: &Element, theme: Theme, tol: f32) {
    for (a, b) in column_dividers(el) {
        paths::placed_rule(mesh, el, vec![a, b], el.stroke_style, theme, tol);
    }
}

/// Shape and queue a text item for each drawn line of `el`, cut off at its area.
pub(super) fn texts(el: &Element, version: u64, theme: Theme, sink: &mut dyn TextSink, out: &mut Vec<TextItem>) {
    let color = paths::with_opacity(theme.color(el.stroke_color), el.opacity);
    for b in line_boxes(el) {
        let item = TextItem {
            // A key of its own for each line.
            key: el.id.0.as_u128() ^ (b.line as u128 + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15_f39c_c060_5ced_c835),
            sig: text_sig(b.text, version, el.font_size, None, Align::Left),
            x: b.origin.x,
            y: b.origin.y,
            font_size: el.font_size,
            wrap: None,
            align: Align::Left,
            vcenter: Some(b.size.y),
            line: None,
            color,
            clip: Some([b.origin.x, b.origin.y, b.size.x, b.size.y]),
        };
        sink.shape(&item, b.text);
        out.push(item);
    }
}
