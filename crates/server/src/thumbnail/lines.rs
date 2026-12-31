//! Text with a line in each of its own areas (`xtt_doc::shape_text::line_boxes`), and the
//! dividers between a grid's columns.

use super::{Fit, clean, escape, ink_fill_attr, line_height, n, points_d, stroke_attr};
use std::fmt::Write;
use xtt_doc::Element;
use xtt_doc::geom::rotate;
use xtt_doc::shape_text::{column_dividers, line_boxes};

/// The column dividers, stroked like the outline.
pub(super) fn dividers(out: &mut String, e: &Element, fit: &Fit) {
    let dividers = column_dividers(e);
    if dividers.is_empty() {
        return;
    }
    out.push_str("<path d=\"");
    // They come turned with the shape, and the group they are drawn in turns them again.
    let upright = |p| rotate(p, e.center(), -e.transform.rotation);
    for (a, b) in dividers {
        points_d(out, &[upright(a), upright(b)]);
    }
    out.push('"');
    stroke_attr(out, e, fit);
    out.push_str("/>");
}

/// Each line, unwrapped, in a nested `<svg>` that cuts it off at its area.
pub(super) fn texts(out: &mut String, e: &Element, fit: &Fit) {
    let fs = e.font_size;
    if !(fs.is_finite() && fs > 0.0) || fs * fit.s < 0.5 {
        return;
    }
    for b in line_boxes(e) {
        let (x, y, w, h) = (n(b.origin.x), n(b.origin.y), n(b.size.x), n(b.size.y));
        write!(out, r#"<svg x="{x}" y="{y}" width="{w}" height="{h}" viewBox="{x} {y} {w} {h}""#).unwrap();
        if e.opacity < 1.0 {
            write!(out, r#" opacity="{}""#, n(e.opacity.max(0.0))).unwrap();
        }
        let baseline = b.origin.y + (b.size.y - line_height(fs)) / 2.0 + fs * 0.95;
        write!(out, r#"><text x="{x}" y="{}" font-size="{}" xml:space="preserve""#, n(baseline), n(fs)).unwrap();
        ink_fill_attr(out, e.stroke_color);
        out.push('>');
        escape(out, &clean(b.text));
        out.push_str("</text></svg>");
    }
}
