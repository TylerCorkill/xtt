//! The values in the cells of a shape whose text fills them, as laid out by
//! [`xtt_doc::shapes::cell_values`]. Their boxes, dividers and dots are part of the mesh.

use super::frame::{Align, TextItem, TextSink};
use super::paths;
use super::style::Theme;
use super::text::text_sig;
use xtt_doc::Element;
use xtt_doc::shapes;

/// A centred line is laid out in a box this wide either side of its cell's middle, so that
/// it never wraps.
const UNWRAPPED: f32 = 5.0e4;

/// Shape and queue a text item for each value, centred in its cell and cut off at its edges.
pub(crate) fn texts(el: &Element, version: u64, theme: Theme, sink: &mut dyn TextSink, out: &mut Vec<TextItem>) {
    let color = paths::with_opacity(theme.color(el.stroke_color), el.opacity);
    for (i, value) in shapes::cell_values(el).into_iter().enumerate() {
        let clip = value.clip;
        let wrap = Some(2.0 * UNWRAPPED);
        let item = TextItem {
            // A key of its own for each cell.
            key: el.id.0.as_u128() ^ (i as u128 + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15_f39c_c060_5ced_c835),
            sig: text_sig(&value.text, version, value.font_size, wrap, Align::Center),
            x: clip.x + clip.w / 2.0 - UNWRAPPED,
            y: clip.y,
            font_size: value.font_size,
            wrap,
            align: Align::Center,
            vcenter: Some(clip.h),
            line: None,
            color,
            clip: Some([clip.x, clip.y, clip.w, clip.h]),
        };
        sink.shape(&item, &value.text);
        out.push(item);
    }
}
