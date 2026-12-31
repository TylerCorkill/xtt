//! A turned title (`xtt_doc::shape_text::turned_title`): SVG turns the line, and a viewport of
//! the band's length and thickness cuts it off.

use super::{Fit, clean, escape, ink_fill_attr, n};
use std::fmt::Write;
use xtt_doc::Element;
use xtt_doc::geom::{estimated_width, one_line};
use xtt_doc::shape_text::turned_title;

pub(super) fn title(out: &mut String, e: &Element, fit: &Fit) {
    let fs = e.font_size;
    if !(fs.is_finite() && fs > 0.0) || fs * fit.s < 0.5 {
        return;
    }
    let Some(t) = turned_title(e) else { return };
    let line = clean(&one_line(&e.text));
    if line.trim().is_empty() {
        return;
    }
    let degrees = t.angle.to_degrees();
    write!(out, r#"<g transform="translate({} {}) rotate({})""#, n(t.origin.x), n(t.origin.y), n(degrees)).unwrap();
    if e.opacity < 1.0 {
        write!(out, r#" opacity="{}""#, n(e.opacity.max(0.0))).unwrap();
    }
    write!(out, r#"><svg width="{}" height="{}" overflow="hidden">"#, n(t.length), n(t.thickness)).unwrap();
    // Centred; one too long for the band starts at its beginning.
    let fits = estimated_width(&line) * fs <= t.length;
    let (x, anchor) = if fits { (t.length / 2.0, r#" text-anchor="middle""#) } else { (0.0, "") };
    let baseline = (t.thickness - super::line_height(fs)) / 2.0 + fs * 0.95;
    write!(out, r#"<text x="{}" y="{}" font-size="{}" xml:space="preserve"{anchor}"#, n(x), n(baseline), n(fs)).unwrap();
    ink_fill_attr(out, e.stroke_color);
    out.push('>');
    escape(out, &line);
    out.push_str("</text></svg></g>");
}
