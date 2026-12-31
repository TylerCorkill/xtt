//! Board thumbnails: a small SVG drawn from the document on the server.
//!
//! SVG rather than a raster: the server has no GPU, and the client's WebGPU renderer only
//! runs in a browser, but the document maps straight onto SVG shapes. The result is a few
//! KB for a typical board and stays sharp at any card size.
//!
//! The SVG fits the board's content into a 16:10 box (the card's aspect). It is drawn
//! without a background, so the page's dotted canvas shows through, and the default ink
//! (`#1e1e1e`, which the client draws light on the dark theme) is a CSS class that a
//! `prefers-color-scheme: dark` rule flips: an SVG loaded as an `<img>` follows its
//! embedder's `color-scheme`, so it matches the page's theme.
//!
//! It is served as an image (`GET /api/boards/{id}/thumbnail`, `accounts/boards.rs`), never
//! inlined into a page, and carries no script, links or external references. Text is
//! escaped and stripped of characters XML can't hold.
//!
//! Library shapes are drawn from the shared catalogue (`xtt_doc::shapes`), flattened to
//! paths. The shape id is only used to look the entry up and is never written out.
//!
//! Arrowheads, where the line stops under them and an arrow's label come from the geometry
//! the board uses (`xtt_doc::geom`), sized from the thickened line width. Heads are solid on
//! dashed and dotted arrows; open ones have no fill, so what is behind shows through. The
//! label is upright in the shared box, with its wrapped lines. Points are used as saved: no
//! routes are worked out here.
//!
//! Fidelity is deliberately rough: freehand strokes are polylines without pressure, text
//! doesn't wrap (but for arrow labels and labels below a library shape), and elements too small to see at
//! thumbnail scale are skipped.

use std::fmt::Write;
use xtt_doc::geom::{
    Head, LabelAlign, arrow_heads, arrow_label, arrow_line, drawn_points, estimated_width, one_line, section_layout,
};
use xtt_doc::shapes::{self, Band, Label, Lettering, Path, Rect, SectionLook, ShapeDef};
use xtt_doc::{Color, Element, ElementKind, Point, Routing, StrokeStyle};

/// The SVG's coordinate box (16:10).
pub const WIDTH: f32 = 640.0;
pub const HEIGHT: f32 = 400.0;
/// Margin around the content, in thumbnail units.
const PAD: f32 = 24.0;
/// The smallest world extent the box covers, so one small shape isn't blown up huge.
const MIN_EXTENT: f32 = 480.0;
/// Output budget: elements past this many bytes are left out.
pub const MAX_BYTES: usize = 384 * 1024;
/// Elements smaller than this (thumbnail units) are skipped; polyline points closer than
/// this to the last kept one are dropped.
const MIN_FEATURE: f32 = 0.6;
/// Thinnest stroke, in thumbnail units. A card shows the 640-unit box about 280 CSS px
/// wide, so this keeps lines at least about 1 px there.
const MIN_STROKE: f32 = 2.5;
/// Lines of text drawn per element, and characters per line.
const MAX_LINES: usize = 24;
const MAX_LINE_CHARS: usize = 160;
/// How wide a character is taken to be, in font sizes, when wrapping: on the wide side, so a
/// wrapped line isn't wider than its area.
const CHAR_WIDTH: f32 = 0.6;

/// Default ink; drawn with the theme class instead of a literal color.
const DEFAULT_INK: [u8; 4] = [30, 30, 30, 255];
/// Sticky notes with a transparent fill (client `STICKY_DEFAULT`).
const STICKY_FILL: Color = Color([255, 224, 102, 255]);
const STICKY_PADDING: f32 = 16.0;
const STICKY_RADIUS: f32 = 6.0;

const HEAD: &str = concat!(
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 640 400" width="640" height="400">"#,
    "<style>.i{stroke:#1e1e1e}.t{fill:#1e1e1e}.m{stroke:#61666f}",
    "@media (prefers-color-scheme:dark){.i{stroke:#e9ecef}.t{fill:#e9ecef}.m{stroke:#afb4bd}}</style>",
);
const FOOT: &str = "</svg>";

/// The thumbnail for `elements` (live elements in paint order), or None when nothing is
/// drawn (an empty board).
pub fn render<'a>(elements: impl IntoIterator<Item = &'a Element> + Clone) -> Option<String> {
    let fit = Fit::new(elements.clone().into_iter())?;
    let mut out = String::with_capacity(4096);
    out.push_str(HEAD);
    write!(
        out,
        r#"<g transform="matrix({} 0 0 {} {} {})" stroke-linecap="round" stroke-linejoin="round" font-family="system-ui,-apple-system,Segoe UI,Roboto,sans-serif">"#,
        n(fit.s), n(fit.s), n(fit.dx), n(fit.dy)
    )
    .unwrap();
    let mut drawn = 0;
    for e in elements {
        let mark = out.len();
        if element(&mut out, e, &fit) {
            if out.len() + FOOT.len() + 4 > MAX_BYTES {
                out.truncate(mark);
                break;
            }
            drawn += 1;
        }
    }
    if drawn == 0 {
        return None;
    }
    out.push_str("</g>");
    out.push_str(FOOT);
    Some(out)
}

/// World → thumbnail: `t = w * s + (dx, dy)`.
struct Fit {
    s: f32,
    dx: f32,
    dy: f32,
}

impl Fit {
    fn new<'a>(elements: impl Iterator<Item = &'a Element>) -> Option<Self> {
        let (mut x0, mut y0, mut x1, mut y1) = (f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY);
        for e in elements {
            let (mut a, mut b) = e.bounds();
            if ![a.x, a.y, b.x, b.y].iter().all(|v| v.is_finite()) {
                continue;
            }
            // A label below its shape is outside the element's box.
            if let Some((r, lines)) = label_below(e) {
                let height = line_height(e.font_size) * lines.len() as f32;
                if (r.x + r.w + r.y + height).is_finite() {
                    (a.x, a.y) = (a.x.min(r.x), a.y.min(r.y));
                    (b.x, b.y) = (b.x.max(r.x + r.w), b.y.max(r.y + height));
                }
            }
            x0 = x0.min(a.x);
            y0 = y0.min(a.y);
            x1 = x1.max(b.x);
            y1 = y1.max(b.y);
        }
        if x0 > x1 || y0 > y1 {
            return None;
        }
        let (w, h) = ((x1 - x0).max(MIN_EXTENT), (y1 - y0).max(MIN_EXTENT * HEIGHT / WIDTH));
        let s = ((WIDTH - 2.0 * PAD) / w).min((HEIGHT - 2.0 * PAD) / h);
        if !s.is_finite() || s <= 0.0 {
            return None;
        }
        let (cx, cy) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
        Some(Fit {
            s,
            dx: WIDTH / 2.0 - cx * s,
            dy: HEIGHT / 2.0 - cy * s,
        })
    }

    /// A world length that is `px` thumbnail units long.
    fn world(&self, px: f32) -> f32 {
        px / self.s
    }
}

/// A number, short: at most 2 decimals, no trailing zeros, never NaN/inf.
fn n(v: f32) -> String {
    if !v.is_finite() {
        return "0".into();
    }
    let r = (v * 100.0).round() / 100.0;
    let s = format!("{r:.2}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" || s.is_empty() { "0".into() } else { s.into() }
}

fn hex(c: Color) -> String {
    format!("#{:02x}{:02x}{:02x}", c.0[0], c.0[1], c.0[2])
}

/// `fill="…"` (with `fill-opacity`) or `fill="none"`.
fn fill_attr(out: &mut String, c: Color) {
    if c.0[3] == 0 {
        out.push_str(r#" fill="none""#);
        return;
    }
    write!(out, r#" fill="{}""#, hex(c)).unwrap();
    if c.0[3] < 255 {
        write!(out, r#" fill-opacity="{}""#, n(c.0[3] as f32 / 255.0)).unwrap();
    }
}

/// The drawn stroke width: at least [`MIN_STROKE`], so thin lines stay visible.
fn stroke_width(e: &Element, fit: &Fit) -> f32 {
    e.stroke_width.max(0.0).max(fit.world(MIN_STROKE))
}

/// Stroke color, width and dash; `stroke="none"` for a transparent stroke.
fn stroke_attr(out: &mut String, e: &Element, fit: &Fit) {
    stroke_attr_wide(out, e, stroke_width(e, fit));
}

/// [`stroke_attr`] at `width`.
fn stroke_attr_wide(out: &mut String, e: &Element, width: f32) {
    paint_attr_wide(out, e, width);
    if e.stroke_color.0[3] > 0 {
        dash_attr(out, e.stroke_style, width);
    }
}

/// [`stroke_attr`] at `width` in another line style.
fn rule_attr(out: &mut String, e: &Element, style: StrokeStyle, width: f32) {
    paint_attr_wide(out, e, width);
    if e.stroke_color.0[3] > 0 {
        dash_attr(out, style, width);
    }
}

/// [`stroke_attr`] without the dash.
fn paint_attr(out: &mut String, e: &Element, fit: &Fit) {
    paint_attr_wide(out, e, stroke_width(e, fit));
}

fn paint_attr_wide(out: &mut String, e: &Element, width: f32) {
    let c = e.stroke_color;
    if c.0[3] == 0 {
        out.push_str(r#" stroke="none""#);
        return;
    }
    if c.0 == DEFAULT_INK {
        out.push_str(r#" class="i""#);
    } else {
        write!(out, r#" stroke="{}""#, hex(c)).unwrap();
        if c.0[3] < 255 {
            write!(out, r#" stroke-opacity="{}""#, n(c.0[3] as f32 / 255.0)).unwrap();
        }
    }
    write!(out, r#" stroke-width="{}""#, n(width)).unwrap();
}

fn dash_attr(out: &mut String, style: StrokeStyle, w: f32) {
    match style {
        StrokeStyle::Solid => {}
        StrokeStyle::Dashed => write!(out, r#" stroke-dasharray="{} {}""#, n(w * 4.0), n(w * 3.0)).unwrap(),
        StrokeStyle::Dotted => write!(out, r#" stroke-dasharray="0 {}""#, n(w * 2.5)).unwrap(),
    }
}

/// `opacity` and `transform="rotate(…)"` for the element, when they aren't the identity.
fn common_attrs(out: &mut String, e: &Element) {
    if e.opacity < 1.0 {
        write!(out, r#" opacity="{}""#, n(e.opacity.max(0.0))).unwrap();
    }
    let r = e.transform.rotation;
    if r != 0.0 && r.is_finite() {
        let c = e.center();
        write!(out, r#" transform="rotate({} {} {})""#, n(r.to_degrees()), n(c.x), n(c.y)).unwrap();
    }
}

/// The element's box with positive width and height.
fn rect(e: &Element) -> (f32, f32, f32, f32) {
    let t = &e.transform;
    (t.x.min(t.x + t.w), t.y.min(t.y + t.h), t.w.abs(), t.h.abs())
}

/// Append one element; false if it was skipped.
fn element(out: &mut String, e: &Element, fit: &Fit) -> bool {
    let (a, b) = e.bounds();
    if ![a.x, a.y, b.x, b.y].iter().all(|v| v.is_finite()) {
        return false;
    }
    let size = ((b.x - a.x).max(b.y - a.y)) * fit.s;
    if size < MIN_FEATURE && !matches!(e.kind, ElementKind::Text | ElementKind::Sticky) {
        return false;
    }
    let (x, y, w, h) = rect(e);
    let library = shapes::of(e).and_then(|def| {
        let geometry = def.geometry_with(Rect::from(&e.transform), fit.world(0.5), &e.text)?;
        Some((def, geometry))
    });
    match e.kind {
        ElementKind::Shape if let Some((_, g)) = &library => {
            write!(out, "<g{}>", group_attrs(e)).unwrap();
            // An outline that is filled but not fully stroked is two paths.
            if !g.outline.is_empty() && !library.as_ref().is_some_and(|l| l.0.unseen_outline) {
                path_start(out, &g.outline);
                fill_attr(out, e.fill_color);
                if g.edges.is_none() {
                    stroke_attr(out, e, fit);
                }
                out.push_str("/>");
            }
            if !g.boxes.is_empty() {
                path_start(out, &g.boxes);
                fill_attr(out, e.fill_color);
                stroke_attr(out, e, fit);
                out.push_str("/>");
            }
            let dashed = shapes::of(e).is_some_and(|d| d.dashed_lines);
            for (paths, dashed) in [(g.edges.as_deref().unwrap_or_default(), false), (&g.lines, dashed)] {
                if !paths.is_empty() {
                    path_start(out, paths);
                    out.push_str(r#" fill="none""#);
                    let style = if dashed { StrokeStyle::Dashed } else { e.stroke_style };
                    rule_attr(out, e, style, stroke_width(e, fit));
                    out.push_str("/>");
                }
            }
            if !g.heavy.is_empty() {
                path_start(out, &g.heavy);
                out.push_str(r#" fill="none""#);
                // Twice the width it is drawn at here, the minimum included.
                stroke_attr_wide(out, e, 2.0 * stroke_width(e, fit));
                out.push_str("/>");
            }
            if !g.details.is_empty() && e.stroke_color.0[3] > 0 {
                path_start(out, &g.details);
                ink_fill_attr(out, e.stroke_color);
                out.push_str("/>");
            }
            letters(out, e, &g.letters);
            section_dividers(out, e, fit);
            lines::dividers(out, e, fit);
            out.push_str("</g>");
        }
        ElementKind::Rectangle | ElementKind::RoundedRectangle | ElementKind::Shape => {
            write!(out, r#"<rect x="{}" y="{}" width="{}" height="{}""#, n(x), n(y), n(w), n(h)).unwrap();
            let rx = if e.kind == ElementKind::RoundedRectangle {
                xtt_doc::geom::round_rect_radius(w, h)
            } else {
                (w.min(h) * 0.08).min(16.0)
            };
            if rx > 0.0 {
                write!(out, r#" rx="{}""#, n(rx)).unwrap();
            }
            fill_attr(out, e.fill_color);
            stroke_attr(out, e, fit);
            common_attrs(out, e);
            out.push_str("/>");
        }
        ElementKind::Ellipse => {
            write!(
                out,
                r#"<ellipse cx="{}" cy="{}" rx="{}" ry="{}""#,
                n(x + w / 2.0), n(y + h / 2.0), n(w / 2.0), n(h / 2.0)
            )
            .unwrap();
            fill_attr(out, e.fill_color);
            stroke_attr(out, e, fit);
            common_attrs(out, e);
            out.push_str("/>");
        }
        ElementKind::Diamond => {
            let (cx, cy) = (x + w / 2.0, y + h / 2.0);
            write!(
                out,
                r#"<path d="M{} {}L{} {}L{} {}L{} {}Z""#,
                n(cx), n(y), n(x + w), n(cy), n(cx), n(y + h), n(x), n(cy)
            )
            .unwrap();
            fill_attr(out, e.fill_color);
            stroke_attr(out, e, fit);
            common_attrs(out, e);
            out.push_str("/>");
        }
        ElementKind::Line | ElementKind::Arrow | ElementKind::Freehand => {
            let pts = polyline(e, fit);
            if pts.len() < 2 {
                return false;
            }
            out.push_str(r#"<g fill="none""#);
            // An arrow dashes its line alone, so that its heads stay solid.
            if e.kind == ElementKind::Arrow {
                paint_attr(out, e, fit);
            } else {
                stroke_attr(out, e, fit);
            }
            if e.opacity < 1.0 {
                write!(out, r#" opacity="{}""#, n(e.opacity.max(0.0))).unwrap();
            }
            out.push('>');
            if e.kind == ElementKind::Arrow {
                arrow(out, e, fit, &pts);
            } else {
                line_path(out, &pts, None, 0.0);
            }
            out.push_str("</g>");
        }
        ElementKind::Sticky => {
            let fill = if e.fill_color.0[3] == 0 { STICKY_FILL } else { e.fill_color };
            write!(
                out,
                r#"<g{}><rect x="{}" y="{}" width="{}" height="{}" rx="{}""#,
                group_attrs(e),
                n(x), n(y), n(w), n(h),
                n(STICKY_RADIUS.min(w.min(h) * 0.25))
            )
            .unwrap();
            fill_attr(out, fill);
            out.push_str("/>");
            let inner = (x + STICKY_PADDING, y + STICKY_PADDING, (w - 2.0 * STICKY_PADDING).max(0.0), (h - 2.0 * STICKY_PADDING).max(0.0));
            text(out, e, fit, inner, Ink::Sticky);
            out.push_str("</g>");
        }
        ElementKind::Text => {
            let mark = out.len();
            write!(out, "<g{}>", group_attrs(e)).unwrap();
            if !text(out, e, fit, (x, y, w, h), Ink::Text) {
                out.truncate(mark);
                return false;
            }
            out.push_str("</g>");
        }
    }
    if shapes::has_sections(e) {
        section_text(out, e, fit);
        return true;
    }
    if library.as_ref().is_some_and(|l| l.0.cells.is_some()) {
        cell_text(out, e, fit);
        return true;
    }
    if shapes::of(e).is_some_and(|d| d.line_areas.is_some()) {
        lines::texts(out, e, fit);
        return true;
    }
    if shapes::of(e).is_some_and(|d| d.label_turned) {
        turned::title(out, e, fit);
        return true;
    }
    // A shape's label: upright (not rotated with the shape), in its label box, or below it.
    let area = match library.as_ref().map(|l| l.0) {
        None if e.kind == ElementKind::Arrow => {
            arrow_label(e).map(|l| ((l.origin.x, l.origin.y, l.size.x, l.size.y), Ink::Arrow(l.align_x)))
        }
        Some(ShapeDef { label: Label::Below, .. }) => label_below(e).map(|(r, _)| ((r.x, r.y, r.w, r.h), Ink::Below)),
        def => {
            // A top-left label reads like a Text element's.
            let ink = match def {
                Some(ShapeDef { label: Label::TopLeft(_), .. }) => Ink::Text,
                Some(ShapeDef { label_left: true, .. }) => Ink::Left,
                Some(ShapeDef { label_top: true, .. }) => Ink::Top,
                _ => Ink::Label,
            };
            xtt_doc::geom::label_box(e).map(|(o, sz)| ((o.x, o.y, sz.x, sz.y), ink))
        }
    };
    if !e.text.is_empty()
        && let Some((area, ink)) = area
    {
        let mark = out.len();
        out.push_str("<g");
        if e.opacity < 1.0 {
            write!(out, r#" opacity="{}""#, n(e.opacity.max(0.0))).unwrap();
        }
        out.push('>');
        if text(out, e, fit, area, ink) {
            out.push_str("</g>");
        } else {
            out.truncate(mark);
        }
    }
    true
}

/// A shape's fixed letters: solid lines in the stroke colour, or the theme's muted colour.
fn letters(out: &mut String, e: &Element, letters: &[Lettering]) {
    for l in letters {
        path_start(out, &l.paths);
        out.push_str(r#" fill="none""#);
        if l.muted {
            write!(out, r#" class="m" stroke-width="{}""#, n(l.width)).unwrap();
        } else {
            paint_attr_wide(out, e, l.width);
        }
        out.push_str("/>");
    }
}

/// The values of a shape with cells, where the board puts them, each cut off at its cell (a
/// nested `<svg>` clips without needing an id). Every cell is drawn, whatever [`MAX_LINES`].
fn cell_text(out: &mut String, e: &Element, fit: &Fit) {
    let values = shapes::cell_values(e);
    let mut drawn = values.iter().filter(|v| v.font_size * fit.s >= 0.5).peekable();
    if drawn.peek().is_none() {
        return;
    }
    out.push_str("<g");
    if e.opacity < 1.0 {
        write!(out, r#" opacity="{}""#, n(e.opacity.max(0.0))).unwrap();
    }
    out.push('>');
    for v in drawn {
        let c = v.clip;
        let (x, y, w, h) = (n(c.x), n(c.y), n(c.w), n(c.h));
        write!(out, r#"<svg x="{x}" y="{y}" width="{w}" height="{h}" viewBox="{x} {y} {w} {h}" overflow="hidden">"#).unwrap();
        // The baseline puts the middle of a line 1.25 high on the cell's.
        let (tx, ty) = (n(c.x + c.w / 2.0), n(c.y + c.h / 2.0 + v.font_size * 0.325));
        write!(out, r#"<text x="{tx}" y="{ty}" font-size="{}" text-anchor="middle" xml:space="preserve""#, n(v.font_size))
            .unwrap();
        ink_fill_attr(out, e.stroke_color);
        out.push('>');
        escape(out, &clean(&v.text));
        out.push_str("</text></svg>");
    }
    out.push_str("</g>");
}

/// The dividers of a shape with sections, stroked like its outline.
fn section_dividers(out: &mut String, e: &Element, fit: &Fit) {
    let Some(layout) = section_layout(e) else { return };
    let fragment = shapes::of(e).is_some_and(|d| d.section_look == SectionLook::Fragment);
    let dividers = if fragment { StrokeStyle::Dashed } else { e.stroke_style };
    let tab: Vec<_> = layout.tab_rule().into_iter().collect();
    for (rules, style) in [(layout.rules(), dividers), (tab, e.stroke_style)] {
        if rules.is_empty() {
            continue;
        }
        out.push_str("<path d=\"");
        for points in &rules {
            points_d(out, points);
        }
        out.push_str(r#"" fill="none""#);
        rule_attr(out, e, style, stroke_width(e, fit));
        out.push_str("/>");
    }
}

/// The text of a shape with sections: each line where the board puts it, unwrapped, and cut
/// off at the shape's box (a nested `<svg>` clips without needing an id).
fn section_text(out: &mut String, e: &Element, fit: &Fit) {
    let fs = e.font_size;
    if e.text.is_empty() || !(fs.is_finite() && fs > 0.0) || fs * fit.s < 0.5 {
        return;
    }
    let Some(layout) = section_layout(e) else { return };
    let underline = shapes::of(e).is_some_and(|d| d.underline);
    let bx = layout.bx;
    let (x, y, w, h) = (n(bx.x), n(bx.y), n(bx.w), n(bx.h));
    write!(out, r#"<svg x="{x}" y="{y}" width="{w}" height="{h}" viewBox="{x} {y} {w} {h}""#).unwrap();
    if e.opacity < 1.0 {
        write!(out, r#" opacity="{}""#, n(e.opacity.max(0.0))).unwrap();
    }
    out.push('>');
    let mut left = MAX_LINES * 4;
    for (i, section) in layout.sections.iter().enumerate() {
        let anchor = match section.align {
            LabelAlign::Start => "",
            LabelAlign::Middle => r#" text-anchor="middle""#,
            LabelAlign::End => r#" text-anchor="end""#,
        };
        // A table's keys, centred in their column.
        if let Some(column) = layout.column.filter(|_| section.keys.iter().any(|k| !k.is_empty())) {
            write!(out, r#"<text font-size="{}" text-anchor="middle""#, n(fs)).unwrap();
            ink_fill_attr(out, e.stroke_color);
            out.push('>');
            for (j, key) in section.keys.iter().enumerate().take(left) {
                let top = section.top + layout.line_height * j as f32;
                if !key.is_empty() && top < bx.y + bx.h {
                    write!(out, r#"<tspan x="{}" y="{}">{key}</tspan>"#, n((bx.x + column) / 2.0), n(top + fs * 0.95)).unwrap();
                }
            }
            out.push_str("</text>");
        }
        write!(out, r#"<text font-size="{}" xml:space="preserve"{anchor}"#, n(fs)).unwrap();
        ink_fill_attr(out, e.stroke_color);
        out.push('>');
        let tx = n(layout.anchor_x(section.align) + section.indent);
        for (j, line) in section.lines.iter().take(left).enumerate() {
            let top = section.top + layout.line_height * j as f32;
            if top >= bx.y + bx.h {
                break;
            }
            write!(out, r#"<tspan x="{tx}" y="{}""#, n(top + fs * 0.95)).unwrap();
            if underline && i == 0 && j + 1 == section.lines.len() {
                out.push_str(r#" text-decoration="underline""#);
            }
            out.push('>');
            escape(out, &clean(line));
            out.push_str("</tspan>");
        }
        left = left.saturating_sub(section.lines.len());
        out.push_str("</text>");
    }
    out.push_str("</svg>");
}

/// An arrow's line along `path` (its drawn path), stopped and gapped for its heads, then the
/// heads themselves. Heads are placed from the saved points.
fn arrow(out: &mut String, e: &Element, fit: &Fit, path: &[Point]) {
    let width = stroke_width(e, fit);
    let heads = arrow_heads(&world_points(e), e.routing == Routing::Elbow, e.arrowheads, width);
    let split = e.stroke_style != StrokeStyle::Solid;
    for part in arrow_line(path, &heads, width, split) {
        let dash = (!part.solid && e.stroke_color.0[3] > 0).then_some(e.stroke_style);
        line_path(out, &part.pts, dash, width);
    }
    for head in heads.iter().flatten() {
        draw_head(out, head, e.stroke_color);
    }
}

fn line_path(out: &mut String, pts: &[Point], dash: Option<StrokeStyle>, width: f32) {
    out.push_str("<path d=\"");
    points_d(out, pts);
    out.push('"');
    if let Some(style) = dash {
        dash_attr(out, style, width);
    }
    out.push_str("/>");
}

/// One head, in the stroke of the group around it. Only a filled head's outline is filled.
fn draw_head(out: &mut String, head: &Head, color: Color) {
    if !head.lines.is_empty() {
        out.push_str("<path d=\"");
        for l in &head.lines {
            points_d(out, l);
        }
        out.push_str("\"/>");
    }
    if !head.outline.is_empty() {
        out.push_str("<path d=\"");
        points_d(out, &head.outline);
        out.push_str("Z\"");
        if head.filled {
            ink_fill_attr(out, color);
        }
        out.push_str("/>");
    }
    if let Some((c, r)) = head.circle {
        write!(out, r#"<circle cx="{}" cy="{}" r="{}"/>"#, n(c.x), n(c.y), n(r)).unwrap();
    }
}

/// How [`text`] places and colours its lines.
#[derive(Clone, Copy, PartialEq)]
enum Ink {
    /// Text element: left-aligned from the top, in its stroke colour.
    Text,
    /// Sticky note: centred, dark ink, never above the note's top.
    Sticky,
    /// Shape label: centred (overflowing evenly), in the shape's stroke colour.
    Label,
    /// Shape label centred across its area, from the top.
    Top,
    /// Left-aligned shape label, centred from top to bottom.
    Left,
    /// Label below a library shape: centred, wrapped, growing down.
    Below,
    /// Arrow label: the shared wrapped lines, aligned towards the arrow, in its stroke colour.
    Arrow(LabelAlign),
}

/// The area of the label below a library shape (placed as [`xtt_doc::geom::label_box`] places
/// it on the board) and its wrapped lines. `None` for any other element.
fn label_below(e: &Element) -> Option<(Rect, Vec<String>)> {
    shapes::of(e).filter(|d| d.label == Label::Below)?;
    let fs = e.font_size;
    if e.text.trim().is_empty() || !(fs.is_finite() && fs > 0.0) {
        return None;
    }
    let (o, size) = xtt_doc::geom::label_box(e)?;
    let area = Rect { x: o.x, y: o.y, w: size.x, h: 0.0 };
    let per_line = ((area.w / (fs * CHAR_WIDTH)) as usize).max(1);
    Some((area, wrap(&e.text, per_line)))
}

/// Greedy word wrap to `per_line` characters, a longer word broken, at most [`MAX_LINES`].
fn wrap(text: &str, per_line: usize) -> Vec<String> {
    let mut lines = Vec::new();
    for source in text.lines().take(MAX_LINES) {
        let source = source.chars().take(MAX_LINES * MAX_LINE_CHARS).collect::<String>();
        let mut line = String::new();
        let mut len = 0;
        for word in source.split_whitespace() {
            let mut word: Vec<char> = clean(word).chars().collect();
            if len > 0 && len + 1 + word.len() > per_line {
                lines.push(std::mem::take(&mut line));
                len = 0;
            }
            while word.len() > per_line {
                lines.push(word.drain(..per_line).collect());
            }
            if len > 0 {
                line.push(' ');
                len += 1;
            }
            len += word.len();
            line.extend(word);
        }
        lines.push(line);
        if lines.len() >= MAX_LINES {
            break;
        }
    }
    lines.truncate(MAX_LINES);
    lines
}

fn line_height(font_size: f32) -> f32 {
    font_size * 1.25
}

/// `<path d="…"` with each subpath as `M…L…`, closed ones ending in `Z`.
fn path_start(out: &mut String, paths: &[Path]) {
    out.push_str("<path d=\"");
    for p in paths {
        points_d(out, &p.points);
        if p.closed {
            out.push('Z');
        }
    }
    out.push('"');
}

/// The fill for something drawn in the stroke colour: the theme's ink for the default.
fn ink_fill_attr(out: &mut String, c: Color) {
    if c.0 == DEFAULT_INK {
        out.push_str(r#" class="t""#);
    } else {
        fill_attr(out, c);
    }
}

/// `common_attrs` as a string (for a `<g>` wrapping several children).
fn group_attrs(e: &Element) -> String {
    let mut s = String::new();
    common_attrs(&mut s, e);
    s
}

/// Text lines for a Text (left, from the top), or a Sticky or shape label (centred in `area`).
/// False when there's nothing to draw or it would be too small to see.
fn text(out: &mut String, e: &Element, fit: &Fit, area: (f32, f32, f32, f32), ink: Ink) -> bool {
    let fs = e.font_size;
    if !(fs.is_finite() && fs > 0.0) || fs * fit.s < 0.5 {
        return false;
    }
    // A band's label is one line; a fixed one is cut at the band's end.
    let style = shapes::of(e).map_or(Band::None, |d| d.band);
    let (band, cut) = (style != Band::None, !matches!(style, Band::None | Band::Tight));
    let lines: Vec<String> = match ink {
        Ink::Below => label_below(e).map(|l| l.1).unwrap_or_default(),
        Ink::Arrow(_) => arrow_label(e).map(|l| l.lines.iter().take(MAX_LINES).map(|s| clean(s)).collect()).unwrap_or_default(),
        // A library shape's label wraps between words to its area, as on the board.
        _ if band => vec![clean(&one_line(&e.text))],
        _ if shapes::of(e).is_some_and(|d| d.lifeline) => e.text.split('\n').take(MAX_LINES).map(clean).collect(),
        Ink::Label | Ink::Left | Ink::Text | Ink::Top if shapes::of(e).is_some() => {
            let source: String = e.text.chars().take(MAX_LINES * MAX_LINE_CHARS).collect();
            xtt_doc::geom::wrap_words(&source, area.2 / fs).iter().take(MAX_LINES).map(|l| clean(l)).collect()
        }
        _ => e.text.lines().take(MAX_LINES).map(clean).collect(),
    };
    if lines.iter().all(|l| l.trim().is_empty()) {
        return false;
    }
    let lh = line_height(fs);
    let (x, y, w, h) = area;
    let block = lh * lines.len() as f32;
    let (tx, anchor, top) = match ink {
        Ink::Text => (x, "", y),
        Ink::Sticky => (x + w / 2.0, r#" text-anchor="middle""#, y + ((h - block) / 2.0).max(0.0)),
        // A line too long for its band starts at the band's beginning.
        Ink::Label if cut && estimated_width(&lines[0]) * fs > w => (x, "", y + (h - block) / 2.0),
        Ink::Label => (x + w / 2.0, r#" text-anchor="middle""#, y + (h - block) / 2.0),
        Ink::Left => (x, "", y + (h - block) / 2.0),
        Ink::Below | Ink::Top => (x + w / 2.0, r#" text-anchor="middle""#, y),
        Ink::Arrow(align) => {
            let anchor = match align {
                LabelAlign::Start => "",
                LabelAlign::Middle => r#" text-anchor="middle""#,
                LabelAlign::End => r#" text-anchor="end""#,
            };
            (x + w * align.fraction(), anchor, y)
        }
    };
    // A viewport of its own cuts a band's line at the sides; a font size above and below is room.
    if cut {
        let (cy, ch) = (n(y - fs), n(h + 2.0 * fs));
        write!(out, r#"<svg x="{0}" y="{cy}" width="{1}" height="{ch}" viewBox="{0} {cy} {1} {ch}" overflow="hidden">"#, n(x), n(w)).unwrap();
    }
    write!(out, r#"<text font-size="{}"{anchor}"#, n(fs)).unwrap();
    if shapes::of(e).is_some_and(|d| d.underline) {
        out.push_str(r#" text-decoration="underline""#);
    }
    if ink == Ink::Sticky {
        out.push_str(r##" fill="#1e1e1e""##);
    } else {
        ink_fill_attr(out, e.stroke_color);
    }
    out.push('>');
    for (i, line) in lines.iter().enumerate() {
        // Baseline just under one em into each line.
        let by = top + lh * i as f32 + fs * 0.95;
        write!(out, r#"<tspan x="{}" y="{}">"#, n(tx), n(by)).unwrap();
        escape(out, line);
        out.push_str("</tspan>");
    }
    out.push_str("</text>");
    if cut {
        out.push_str("</svg>");
    }
    true
}

/// One line, cut to [`MAX_LINE_CHARS`], with characters XML 1.0 can't carry removed.
fn clean(line: &str) -> String {
    line.chars()
        .filter(|&c| {
            matches!(c, '\t' | '\u{20}'..='\u{D7FF}' | '\u{E000}'..='\u{FFFD}' | '\u{10000}'..='\u{10FFFF}')
        })
        .take(MAX_LINE_CHARS)
        .collect()
}

fn escape(out: &mut String, s: &str) {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c => out.push(c),
        }
    }
}

/// The finite points of a Line/Arrow/Freehand in world space.
fn world_points(e: &Element) -> Vec<Point> {
    e.points.iter().map(|p| e.local_to_world(*p)).filter(|p| p.x.is_finite() && p.y.is_finite()).collect()
}

/// The drawn line of a Line/Arrow/Freehand in world space, dropping points too close to the
/// last kept one to matter at thumbnail scale (the last point is always kept).
fn polyline(e: &Element, fit: &Fit) -> Vec<Point> {
    let min = fit.world(MIN_FEATURE);
    let world = world_points(e);
    let path = drawn_points(e, &world, fit.world(0.25));
    let mut v: Vec<Point> = Vec::with_capacity(path.len().min(1024));
    let last = path.len().saturating_sub(1);
    for (i, &w) in path.iter().enumerate() {
        match v.last() {
            Some(q) if i != last && (w.x - q.x).hypot(w.y - q.y) < min => {}
            _ => v.push(w),
        }
    }
    v
}

fn points_d(out: &mut String, pts: &[Point]) {
    for (i, p) in pts.iter().enumerate() {
        out.push(if i == 0 { 'M' } else { 'L' });
        out.push_str(&n(p.x));
        out.push(' ');
        out.push_str(&n(p.y));
    }
}

mod lines;
mod turned;
#[cfg(test)]
mod turned_tests;
#[cfg(test)]
mod process_tests;
#[cfg(test)]
mod option_tests;
#[cfg(test)]
mod tests {
    use super::*;
    use xtt_doc::{Arrowhead, Arrowheads, ElementId, Transform};

    fn el(kind: ElementKind, x: f32, y: f32, w: f32, h: f32) -> Element {
        let mut e = Element::new(ElementId::new(), kind);
        e.transform = Transform { x, y, w, h, rotation: 0.0 };
        e
    }

    #[test]
    fn a_label_below_a_library_shape_is_in_the_picture() {
        let mut e = el(ElementKind::Shape, 0.0, 0.0, 1000.0, 700.0);
        e.shape = "test.below".into();
        let elements = [e.clone()];
        let plain = Fit::new(elements.iter()).unwrap();
        e.text = "one\ntwo\nthree\nfour".into();
        let elements = [e.clone()];
        let fit = Fit::new(elements.iter()).unwrap();
        let (o, sz) = xtt_doc::geom::label_box(&e).unwrap();
        assert!(fit.s < plain.s);
        assert!((o.y + sz.y) * fit.s + fit.dy <= HEIGHT && o.x * fit.s + fit.dx >= 0.0);
        assert!(render(&elements).unwrap().contains(">four<"));
    }

    #[test]
    fn empty_board_has_no_thumbnail() {
        assert_eq!(render(&[] as &[Element]), None);
    }

    #[test]
    fn draws_each_kind() {
        let mut els = vec![
            el(ElementKind::Rectangle, 0.0, 0.0, 100.0, 60.0),
            el(ElementKind::Ellipse, 200.0, 0.0, 80.0, 80.0),
            el(ElementKind::Diamond, 400.0, 0.0, 80.0, 80.0),
            el(ElementKind::Sticky, 0.0, 200.0, 200.0, 200.0),
            el(ElementKind::Text, 300.0, 200.0, 0.0, 0.0),
        ];
        els[0].fill_color = Color([255, 0, 0, 128]);
        els[3].text = "note".into();
        els[4].text = "hello\nworld".into();
        let mut arrow = el(ElementKind::Arrow, 0.0, 500.0, 300.0, 0.0);
        arrow.points = vec![Point { x: 0.0, y: 0.0 }, Point { x: 300.0, y: 0.0 }];
        els.push(arrow);
        let svg = render(&els).unwrap();
        assert!(svg.starts_with("<svg"), "{svg}");
        assert!(svg.ends_with("</svg>"));
        for needle in ["<rect", "<ellipse", "<path d=\"M", "fill=\"#ff0000\" fill-opacity=\"0.5\"", "fill=\"#ffe066\"", ">note<", ">world<", "class=\"i\"", "class=\"t\""] {
            assert!(svg.contains(needle), "missing {needle}: {svg}");
        }
        // Arrow: the line plus its head.
        assert_eq!(svg.matches("<path").count(), 3, "{svg}");
    }

    #[test]
    fn shape_labels_are_centred_and_upright() {
        let mut r = el(ElementKind::Rectangle, 0.0, 0.0, 200.0, 100.0);
        r.text = "in a box".into();
        r.transform.rotation = 0.5;
        r.stroke_color = Color([200, 0, 0, 255]);
        let svg = render(&[r, el(ElementKind::Diamond, 300.0, 0.0, 100.0, 100.0)]).unwrap();
        assert_eq!(svg.matches("<text").count(), 1, "{svg}");
        assert!(svg.contains(r##"text-anchor="middle" fill="#c80000">"##), "{svg}");
        assert!(svg.contains(r#"<tspan x="100""#), "{svg}");
        // The label's group isn't rotated (only the shape is).
        assert_eq!(svg.matches("rotate(").count(), 1, "{svg}");
        assert!(svg.contains(">in a box<"));
    }

    #[test]
    fn arrowheads_at_either_end() {
        let heads = |a: Arrowheads| {
            let mut e = el(ElementKind::Arrow, 0.0, 0.0, 300.0, 0.0);
            e.points = vec![Point { x: 0.0, y: 0.0 }, Point { x: 300.0, y: 0.0 }];
            e.arrowheads = a;
            render(&[e]).unwrap().matches("<path").count() - 1
        };
        assert_eq!(heads(Arrowheads::END), 1);
        assert_eq!(heads(Arrowheads::START), 1);
        assert_eq!(heads(Arrowheads::BOTH), 2);
        assert_eq!(heads(Arrowheads::NONE), 0);
        // The start head points back at the first point (its tip is the leftmost x).
        let mut e = el(ElementKind::Arrow, 0.0, 0.0, 300.0, 0.0);
        e.points = vec![Point { x: 0.0, y: 0.0 }, Point { x: 300.0, y: 0.0 }];
        e.arrowheads = Arrowheads::START;
        let start = render(&[e.clone()]).unwrap();
        e.arrowheads = Arrowheads::END;
        let end = render(&[e]).unwrap();
        assert_ne!(start, end);
    }

    #[test]
    fn rounded_rectangle_uses_the_shared_radius() {
        // 100×60: a quarter of the short side, as the client draws it.
        let svg = render(&[el(ElementKind::RoundedRectangle, 0.0, 0.0, 100.0, 60.0)]).unwrap();
        assert!(svg.contains(r#"<rect x="0" y="0" width="100" height="60" rx="15""#), "{svg}");
    }

    #[test]
    fn text_is_escaped_and_cleaned() {
        let mut t = el(ElementKind::Text, 0.0, 0.0, 0.0, 0.0);
        t.text = "<script>alert(\"x\")</script> & \u{1}\u{FFFE}ok".into();
        let svg = render(std::slice::from_ref(&t)).unwrap();
        assert!(!svg.contains("<script"), "{svg}");
        assert!(svg.contains("&lt;script&gt;alert(&quot;x&quot;)&lt;/script&gt; &amp; ok"), "{svg}");
        assert!(!svg.contains('\u{1}') && !svg.contains('\u{FFFE}'));
    }

    #[test]
    fn content_is_fit_into_the_box() {
        let els = [el(ElementKind::Rectangle, 10_000.0, -5_000.0, 4_000.0, 2_000.0)];
        let fit = Fit::new(els.iter()).unwrap();
        let map = |x: f32, y: f32| (x * fit.s + fit.dx, y * fit.s + fit.dy);
        let (ax, ay) = map(10_000.0, -5_000.0);
        let (bx, by) = map(14_000.0, -3_000.0);
        for (x, y) in [(ax, ay), (bx, by)] {
            assert!((0.0..=WIDTH).contains(&x) && (0.0..=HEIGHT).contains(&y), "{x},{y}");
        }
        // 16:10 content fills the width (minus padding).
        assert!((bx - ax - (WIDTH - 2.0 * PAD)).abs() < 0.5);
    }

    #[test]
    fn huge_boards_stay_under_budget() {
        let mut els = Vec::new();
        for i in 0..20_000 {
            let mut f = el(ElementKind::Freehand, (i % 100) as f32 * 50.0, (i / 100) as f32 * 50.0, 40.0, 40.0);
            f.points = (0..200).map(|k| Point { x: (k % 40) as f32, y: (k / 5) as f32 }).collect();
            f.stroke_color = Color([12, 34, 56, 255]);
            els.push(f);
        }
        let svg = render(&els).unwrap();
        assert!(svg.len() <= MAX_BYTES, "{}", svg.len());
        assert!(svg.ends_with("</g></svg>"));
    }

    #[test]
    fn numbers_are_short() {
        assert_eq!(n(1.0), "1");
        assert_eq!(n(-0.001), "0");
        assert_eq!(n(2.345), "2.35");
        assert_eq!(n(f32::NAN), "0");
        assert_eq!(n(10.5), "10.5");
    }

    #[test]
    fn unknown_shape_draws_as_a_rectangle() {
        for id in ["test.unknown", ""] {
            for text in ["", "in a box"] {
                let mut r = el(ElementKind::Rectangle, 0.0, 0.0, 200.0, 100.0);
                r.text = text.into();
                r.fill_color = Color([255, 0, 0, 128]);
                let mut s = r.clone();
                s.kind = ElementKind::Shape;
                s.shape = id.into();
                let svg = render(&[s]).unwrap();
                assert_eq!(svg, render(&[r]).unwrap());
                assert_eq!(svg.matches("<text").count(), usize::from(!text.is_empty()));
            }
        }
    }

    fn library(id: &str, w: f32, h: f32) -> Element {
        let mut e = el(ElementKind::Shape, 10.0, 20.0, w, h);
        e.shape = id.into();
        e
    }

    fn d_of(paths: &[Path]) -> String {
        paths
            .iter()
            .map(|p| {
                let points: Vec<String> = p.points.iter().map(|q| format!("{} {}", n(q.x), n(q.y))).collect();
                format!("M{}{}", points.join("L"), if p.closed { "Z" } else { "" })
            })
            .collect()
    }

    #[test]
    fn every_library_shape_draws_its_outline_and_lines() {
        for def in shapes::all() {
            for (w, h, turn) in [(1.0, 1.0, 0.0), (1.0, 1.0, 0.7), (-1.0, 1.0, 0.0), (1.0, -1.0, 0.0)] {
                let mut e = library(def.id, def.width * w, def.height * h);
                e.transform.rotation = turn;
                e.fill_color = Color([255, 0, 0, 255]);
                let fit = Fit::new(std::iter::once(&e)).unwrap();
                let g = def.geometry_with(Rect::from(&e.transform), fit.world(0.5), &e.text).unwrap();
                let svg = render(std::slice::from_ref(&e)).unwrap();
                // With its own edges, such as Data store, the outline is filled without a stroke.
                let stroke = if g.edges.is_none() { r#" class="i""# } else { "/>" };
                let outline = format!(r##"<path d="{}" fill="#ff0000"{stroke}"##, d_of(&g.outline));
                // A shape made only of lines, such as Ground, has nothing to fill.
                assert_eq!(svg.contains(&outline), !g.outline.is_empty() && !def.unseen_outline, "{} {w} {h}: {svg}", def.id);
                if !g.lines.is_empty() {
                    let lines = format!(r#"<path d="{}" fill="none" class="i""#, d_of(&g.lines));
                    assert!(svg.contains(&lines), "{}: {svg}", def.id);
                }
                assert!(!svg.contains("NaN") && !svg.contains("inf") && !svg.contains("<rect"), "{svg}");
                assert!(!svg.contains(def.id), "{svg}");
                assert_eq!(svg.matches("rotate(").count(), usize::from(turn != 0.0));
            }
        }
    }

    #[test]
    fn one_group_fades_and_turns_a_library_shape() {
        let mut e = library("flow.predefined", 144.0, 80.0);
        e.opacity = 0.5;
        e.transform.rotation = std::f32::consts::FRAC_PI_2;
        e.stroke_style = StrokeStyle::Dashed;
        let svg = render(&[e]).unwrap();
        assert!(svg.contains(r#"<g opacity="0.5" transform="rotate(90 82 60)"><path "#), "{svg}");
        assert_eq!(svg.matches("opacity=").count(), 1, "{svg}");
        assert_eq!(svg.matches("stroke-dasharray").count(), 2, "{svg}");
    }

    #[test]
    fn the_database_lid_has_no_fill_and_its_label_is_below_it() {
        let mut e = library("flow.database", 104.0, 100.0);
        e.transform = Transform { x: 0.0, y: 0.0, w: 104.0, h: 100.0, rotation: 0.0 };
        e.fill_color = Color([255, 0, 0, 255]);
        e.text = "users".into();
        let fit = Fit::new(std::iter::once(&e)).unwrap();
        let g = xtt_doc::shapes::get("flow.database").unwrap().geometry(Rect::from(&e.transform), fit.world(0.5)).unwrap();
        let lid = g.lines.iter().flat_map(|l| &l.points).map(|p| p.y).fold(0.0, f32::max);
        let svg = render(&[e]).unwrap();
        assert_eq!(svg.matches("#ff0000").count(), 1, "{svg}");
        assert!(svg.contains(&format!(r#"<path d="{}" fill="none""#, d_of(&g.lines))), "{svg}");
        let baseline: f32 = svg.split(r#"<tspan x=""#).nth(1).unwrap().split('"').nth(2).unwrap().parse().unwrap();
        // The top of the line of text, 20 units high.
        assert!(baseline - 19.0 > lid, "{baseline} {lid}");
    }

    #[test]
    fn details_and_open_edges() {
        let mut e = library("test.details", 80.0, 40.0);
        e.stroke_color = Color([0, 128, 0, 255]);
        let svg = render(&[e]).unwrap();
        assert!(svg.contains(r##"Z" fill="#008000"/></g>"##), "{svg}");
        let mut e = library("test.open-sides", 80.0, 40.0);
        e.fill_color = Color([255, 0, 0, 255]);
        let svg = render(&[e]).unwrap();
        // Filled whole and unstroked, then the two edges alone.
        assert!(svg.contains(r##"Z" fill="#ff0000"/><path d="M"##), "{svg}");
        assert_eq!(svg.matches(r#"class="i""#).count(), 1, "{svg}");
    }

    #[test]
    fn a_shape_with_only_lines_has_no_fill_and_a_gate_takes_no_label() {
        let mut e = library("hw.ground", 48.0, 48.0);
        e.fill_color = Color([255, 0, 0, 255]);
        let svg = render(&[e]).unwrap();
        assert!(!svg.contains("#ff0000") && svg.contains(r#"fill="none""#), "{svg}");
        let mut e = library("hw.and", 96.0, 64.0);
        e.fill_color = Color([255, 0, 0, 255]);
        e.text = "typed".into();
        let svg = render(&[e]).unwrap();
        // The body filled, the leads not, and no text.
        assert_eq!(svg.matches("#ff0000").count(), 1, "{svg}");
        assert!(svg.contains(r#"fill="none""#) && !svg.contains("typed"), "{svg}");
    }

    #[test]
    fn a_thumbnail_draws_every_systems_and_networks_shape() {
        let defs: Vec<_> = shapes::all().filter(|d| d.id.starts_with("sys.") || d.id.starts_with("net.")).collect();
        assert_eq!(defs.len(), 38);
        let els: Vec<Element> = defs
            .iter()
            .enumerate()
            .map(|(i, d)| {
                let mut e = library(d.id, d.width, d.height);
                e.transform.x = (i % 8) as f32 * 400.0;
                e.transform.y = (i / 8) as f32 * 300.0;
                e.text = format!("n{i}");
                e
            })
            .collect();
        let svg = render(&els).unwrap();
        let fit = Fit::new(els.iter()).unwrap();
        for (i, (def, e)) in defs.iter().zip(&els).enumerate() {
            let g = def.geometry(Rect::from(&e.transform), fit.world(0.5)).unwrap();
            assert!(svg.contains(&format!(r#"<path d="{}""#, d_of(&g.outline))), "{}: {svg}", def.id);
            assert!(svg.contains(&format!(">n{i}<")), "{} label", def.id);
        }
    }

    #[test]
    fn a_label_below_wraps_and_is_never_cut_off() {
        for turn in [0.0, 1.0] {
            let mut e = library("test.below", 80.0, 60.0);
            e.transform.rotation = turn;
            e.text = "a fairly long label that has to wrap onto several lines ".repeat(6)
                + "and-one-very-long-word-without-any-space-in-it";
            let (area, lines) = label_below(&e).unwrap();
            assert_eq!(area.w, 160.0);
            assert!(area.y >= e.bounds().1.y && lines.len() > 3);
            let per_line = (160.0 / (e.font_size * CHAR_WIDTH)) as usize;
            assert!(lines.iter().all(|l| l.chars().count() <= per_line), "{lines:?}");
            let fit = Fit::new(std::iter::once(&e)).unwrap();
            let bottom = area.y + line_height(e.font_size) * lines.len() as f32;
            for (x, y) in [(area.x, area.y), (area.x + area.w, bottom)] {
                let (x, y) = (x * fit.s + fit.dx, y * fit.s + fit.dy);
                assert!((0.0..=WIDTH).contains(&x) && (0.0..=HEIGHT).contains(&y), "{x},{y}");
            }
            let svg = render(&[e]).unwrap();
            assert_eq!(svg.matches("<tspan").count(), lines.len(), "{svg}");
        }
    }

    #[test]
    fn unknown_ids_are_the_rectangle_and_never_written() {
        for id in ["test.unknown", "", "\"><script>"] {
            let svg = render(&[library(id, 100.0, 60.0)]).unwrap();
            assert!(svg.contains(r#"<rect x="10" y="20" width="100" height="60" rx="4.8""#), "{svg}");
            assert!(!svg.contains("script") && !svg.contains("unknown"), "{svg}");
        }
    }

    #[test]
    fn many_library_shapes_stay_under_budget() {
        let defs: Vec<_> = shapes::all().collect();
        let els: Vec<Element> = (0..20_000)
            .map(|i| {
                let mut e = library(defs[i % defs.len()].id, 80.0, 60.0);
                e.transform.x = (i % 100) as f32 * 90.0;
                e.transform.y = (i / 100) as f32 * 70.0;
                e
            })
            .collect();
        let svg = render(&els).unwrap();
        assert!(svg.len() <= MAX_BYTES, "{}", svg.len());
        let drawn = svg.matches("<g>").count();
        assert!(drawn > 0 && drawn < els.len(), "{drawn}");
        assert!(svg.starts_with("<svg") && svg.ends_with("</g></svg>"));
    }

    /// An arrow right, down, then right, with a head at each end.
    fn stepped() -> Element {
        let mut e = el(ElementKind::Arrow, 0.0, 0.0, 300.0, 120.0);
        e.points = [(0.0, 0.0), (150.0, 0.0), (150.0, 120.0), (300.0, 120.0)].map(|(x, y)| Point { x, y }).to_vec();
        e.arrowheads = Arrowheads::BOTH;
        e
    }

    #[test]
    fn straight_arrow_svg_is_unchanged() {
        // As drawn before elbow bends were rounded.
        let want = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 640 400" width="640" height="400"><style>.i{stroke:#1e1e1e}.t{fill:#1e1e1e}.m{stroke:#61666f}@media (prefers-color-scheme:dark){.i{stroke:#e9ecef}.t{fill:#e9ecef}.m{stroke:#afb4bd}}</style><g transform="matrix(1.17 0 0 1.17 144 129.6)" stroke-linecap="round" stroke-linejoin="round" font-family="system-ui,-apple-system,Segoe UI,Roboto,sans-serif"><g fill="none" class="i" stroke-width="2.13"><path d="M0 0L150 0L150 120L300 120"/><path d="M14.88 7.19L0 0L14.88 -7.19"/><path d="M285.12 112.81L300 120L285.12 127.19"/></g></g></svg>"##;
        assert_eq!(render(&[stepped()]).unwrap(), want);
    }

    #[test]
    fn elbow_arrow_has_rounded_bends_and_aimed_heads() {
        let mut e = stepped();
        e.routing = Routing::Elbow;
        let svg = render(&[e]).unwrap();
        // The line stops short of each corner and curves round it.
        assert!(svg.contains(r#"<path d="M0 0L136 0L"#), "{svg}");
        assert!(svg.contains("L150 14L150 106L"), "{svg}");
        assert!(!svg.contains("L150 0L") && !svg.contains("L150 120L"), "{svg}");
        assert!(svg.contains(r#"<path d="M14.88 7.19L0 0L14.88 -7.19"/>"#), "{svg}");
        assert!(svg.contains(r#"<path d="M285.12 112.81L300 120L285.12 127.19"/>"#), "{svg}");
    }

    #[test]
    fn solid_arrows_with_todays_heads_are_unchanged() {
        // Captured before thumbnails drew the shared heads.
        let want = [
            r##"<g transform="matrix(1.17 0 0 1.17 144 129.6)" stroke-linecap="round" stroke-linejoin="round" font-family="system-ui,-apple-system,Segoe UI,Roboto,sans-serif"><g fill="none" stroke="#c80000" stroke-opacity="0.5" stroke-width="6" opacity="0.5"><path d="M0 0L200 120L300 20"/><path d="M17.55 26.76L0 0L31.87 2.89"/><path d="M269.78 30.53L300 20L289.47 50.22"/></g></g></svg>"##,
            r##"<g transform="matrix(1.17 0 0 1.17 144 129.6)" stroke-linecap="round" stroke-linejoin="round" font-family="system-ui,-apple-system,Segoe UI,Roboto,sans-serif"><g fill="none" class="i" stroke-width="2.13"><path d="M0 0L136 0L140.33 0.69L144.23 2.67L147.33 5.77L149.31 9.67L150 14L150 106L150.69 110.33L152.67 114.23L155.77 117.33L159.67 119.31L164 120L300 120"/><path d="M285.12 112.81L300 120L285.12 127.19"/></g></g></svg>"##,
            r##"<g transform="matrix(0.1 0 0 0.1 25.13 155.77)" stroke-linecap="round" stroke-linejoin="round" font-family="system-ui,-apple-system,Segoe UI,Roboto,sans-serif"><g fill="none" class="i" stroke-width="25.43"><path d="M0 0L6000 900"/><path d="M90.64 61.86L0 0L104.8 -32.55"/></g></g></svg>"##,
            r##"<g transform="matrix(1.17 0 0 1.17 144 200)" stroke-linecap="round" stroke-linejoin="round" font-family="system-ui,-apple-system,Segoe UI,Roboto,sans-serif"><g fill="none" class="i" stroke-width="2.13"><path d="M0 0L300 0"/></g></g></svg>"##,
        ];
        for (els, want) in plain_arrows().iter().zip(want) {
            assert_eq!(render(els).unwrap(), format!("{HEAD}{want}"));
        }
    }

    /// A level arrow `len` long from the origin with `head` at both ends.
    fn headed(len: f32, head: Arrowhead) -> Element {
        let mut e = el(ElementKind::Arrow, 0.0, 0.0, len, 0.0);
        e.points = vec![Point { x: 0.0, y: 0.0 }, Point { x: len, y: 0.0 }];
        e.arrowheads = Arrowheads { start: head, end: head };
        e
    }

    /// The `d` of each path without a fill class or `Z`, in order.
    fn paths_of(svg: &str) -> Vec<&str> {
        svg.split(r#"<path d=""#).skip(1).map(|p| p.split('"').next().unwrap()).collect()
    }

    fn new_heads() -> &'static [Arrowhead] {
        let new = &Arrowhead::ALL[2..];
        assert_eq!(new.len(), 10);
        new
    }

    #[test]
    fn every_new_head_is_drawn_at_both_ends() {
        use Arrowhead::*;
        for &head in new_heads() {
            let e = headed(300.0, head);
            let svg = render(std::slice::from_ref(&e)).unwrap();
            let fit = Fit::new(std::iter::once(&e)).unwrap();
            let heads = arrow_heads(&e.points, false, e.arrowheads, stroke_width(&e, &fit));
            for h in heads.iter().map(|h| h.as_ref().unwrap()) {
                let mut want = String::new();
                draw_head(&mut want, h, e.stroke_color);
                assert!(svg.contains(&want), "{head:?}: {want} not in {svg}");
            }
            // Where the line runs, at stroke width 2.13 (MIN_STROKE at this scale) and so a
            // head scale of 1.033.
            let line = paths_of(&svg).into_iter().take_while(|d| d.ends_with(" 0") && d.matches('L').count() == 1);
            let line: Vec<&str> = line.filter(|d| !d.starts_with("M-")).collect();
            let want: &[&str] = match head {
                FilledTriangle => &["M15.53 0L284.47 0"],
                OpenTriangle => &["M16.56 0L283.44 0"],
                FilledDiamond => &["M25.86 0L274.14 0"],
                OpenDiamond => &["M26.89 0L273.11 0"],
                Circle => &["M14.5 0L285.5 0"],
                // Nothing to stop for.
                Bar | ExactlyOne | OneOrMany => &["M0 0L300 0"],
                // Stops nowhere, but has a gap where each circle sits.
                ZeroOrOne => &["M0 0L12.37 0", "M26.89 0L273.11 0", "M287.63 0L300 0"],
                ZeroOrMany => &["M0 0L13.4 0", "M27.93 0L272.07 0", "M286.6 0L300 0"],
                None | Arrow => unreachable!(),
            };
            // Coordinates within rounding of `want`.
            let numbers = |d: &str| d[1..].split(['L', ' ']).map(|v| v.parse().unwrap()).collect::<Vec<f32>>();
            assert_eq!(line.len(), want.len(), "{head:?}: {svg}");
            for (got, want) in line.iter().zip(want) {
                let near = numbers(got).iter().zip(numbers(want)).all(|(a, b)| (a - b).abs() < 0.05);
                assert!(near, "{head:?}: {got} is not {want}: {svg}");
            }
            assert!(!svg.contains("NaN"), "{svg}");
        }
    }

    #[test]
    fn heads_and_stops_scale_with_the_thickened_width() {
        let mut e = headed(4000.0, Arrowhead::FilledTriangle);
        e.stroke_width = 1.0;
        let svg = render(&[e]).unwrap();
        // The arrow fills the box's width, less a margin.
        let s = (WIDTH - 2.0 * PAD) / 4001.0f32.max(4000.0);
        let scale: f32 = svg.split("matrix(").nth(1).unwrap().split(' ').next().unwrap().parse().unwrap();
        assert!((scale - s).abs() < 0.01, "{scale}");
        let width: f32 = svg.split(r#"stroke-width=""#).nth(1).unwrap().split('"').next().unwrap().parse().unwrap();
        assert!(width > 16.0, "{width}");
        let k = (4.0 * width + 8.0) / 16.0;
        let start: f32 = paths_of(&svg)[0][1..].split(' ').next().unwrap().parse().unwrap();
        // Stopped at the outline's outer edge: the head's length and half the width.
        assert!((start - (14.0 * k + width / 2.0)).abs() < 0.2, "{start} {width}");
        let back = format!("M{} ", paths_of(&svg)[1][1..].split(' ').next().unwrap());
        assert!((back[1..back.len() - 1].parse::<f32>().unwrap() - 14.0 * k).abs() < 0.2, "{back} {k}");
    }

    #[test]
    fn only_filled_heads_are_filled() {
        use Arrowhead::*;
        for &head in new_heads() {
            let mut e = headed(300.0, head);
            let svg = render(std::slice::from_ref(&e)).unwrap();
            let filled = matches!(head, FilledTriangle | FilledDiamond);
            assert_eq!(svg.matches(r#"Z" class="t"/>"#).count(), if filled { 2 } else { 0 }, "{head:?}: {svg}");
            let body = &svg[svg.find("<g ").unwrap()..];
            assert_eq!(body.matches(r#"class="t""#).count(), if filled { 2 } else { 0 }, "{head:?}: {svg}");
            // Everything else inherits the group's `fill="none"`.
            assert_eq!(body.matches("fill=").count(), 1, "{head:?}: {svg}");
            e.stroke_color = Color([200, 0, 0, 128]);
            e.opacity = 0.5;
            let svg = render(&[e]).unwrap();
            assert_eq!(svg.matches(r##"Z" fill="#c80000" fill-opacity="0.5"/>"##).count(), if filled { 2 } else { 0 }, "{svg}");
            assert!(svg.contains(r#"opacity="0.5""#), "{svg}");
        }
    }

    #[test]
    fn heads_are_solid_on_dashed_and_dotted_arrows() {
        for style in [StrokeStyle::Dashed, StrokeStyle::Dotted] {
            for &head in &Arrowhead::ALL[1..] {
                let mut e = headed(300.0, head);
                e.stroke_style = style;
                let svg = render(std::slice::from_ref(&e)).unwrap();
                let body = &svg[svg.find("<g fill").unwrap()..];
                // Not on the group, where the heads would inherit it.
                assert!(!body.split('>').next().unwrap().contains("dasharray"), "{svg}");
                let fit = Fit::new(std::iter::once(&e)).unwrap();
                let heads = arrow_heads(&e.points, false, e.arrowheads, stroke_width(&e, &fit));
                for h in heads.iter().flatten() {
                    let mut want = String::new();
                    draw_head(&mut want, h, e.stroke_color);
                    assert!(!want.contains("dasharray") && svg.contains(&want), "{head:?}: {svg}");
                }
                // The line between the heads is still dashed.
                assert!(svg.contains("stroke-dasharray"), "{head:?}: {svg}");
            }
        }
    }

    /// The labelled arrow's SVG and its shared label, checked to be drawn as its lines, inside
    /// the picture.
    fn labelled(points: &[(f32, f32)], text: &str) -> (String, xtt_doc::geom::ArrowLabel) {
        let mut e = headed(1.0, Arrowhead::None);
        e.points = points.iter().map(|&(x, y)| Point { x, y }).collect();
        e.transform.w = points.iter().map(|p| p.0).fold(0.0, f32::max);
        e.transform.h = points.iter().map(|p| p.1).fold(0.0, f32::max);
        e.text = text.into();
        e.stroke_color = Color([200, 0, 0, 255]);
        let l = arrow_label(&e).unwrap();
        let fit = Fit::new(std::iter::once(&e)).unwrap();
        for (x, y) in [(l.origin.x, l.origin.y), (l.origin.x + l.size.x, l.origin.y + l.size.y)] {
            let (x, y) = (x * fit.s + fit.dx, y * fit.s + fit.dy);
            assert!((0.0..=WIDTH).contains(&x) && (0.0..=HEIGHT).contains(&y), "{x},{y}");
        }
        let svg = render(&[e]).unwrap();
        assert_eq!(svg.matches("<tspan").count(), l.lines.len(), "{svg}");
        assert!(svg.contains(r##" fill="#c80000"><tspan "##), "{svg}");
        assert!(!svg.contains("rotate("), "{svg}");
        let x = n(l.origin.x + l.size.x * l.align_x.fraction());
        let y = n(l.origin.y + 20.0 * 0.95);
        assert!(svg.contains(&format!(r#"<tspan x="{x}" y="{y}">"#)), "{x} {y}: {svg}");
        (svg, l)
    }

    #[test]
    fn labels_on_horizontal_vertical_and_bent_arrows() {
        let (svg, l) = labelled(&[(0.0, 0.0), (300.0, 0.0)], "level");
        assert!(svg.contains(r#"text-anchor="middle""#) && svg.contains(">level<"), "{svg}");
        assert!(l.origin.y + l.size.y < 0.0, "above the line");
        let (svg, l) = labelled(&[(0.0, 0.0), (0.0, 300.0)], "upright");
        assert!(!svg.contains("text-anchor") && svg.contains(">upright<"), "{svg}");
        assert!(l.origin.x > 0.0, "right of the line");
        let (svg, l) = labelled(&[(0.0, 0.0), (100.0, 0.0), (100.0, 300.0), (160.0, 300.0)], "bent");
        assert!(svg.contains(">bent<"), "{svg}");
        assert!(l.origin.x > 100.0 && l.origin.y > 0.0, "beside the longest segment: {l:?}");
    }

    #[test]
    fn labels_past_the_arrow_wrap_into_the_shared_lines() {
        // A short arrow, far narrower than its label.
        let (svg, l) = labelled(&[(0.0, 0.0), (20.0, 0.0)], "wider than its arrow");
        assert!(l.origin.x < 0.0 && l.origin.x + l.size.x > 20.0);
        assert!(svg.contains(">wider than its arrow<") || l.lines.len() > 1, "{svg}");
        let text = "a long label that has to wrap over several lines of the shared box ".repeat(3);
        let (svg, l) = labelled(&[(0.0, 0.0), (300.0, 0.0)], &text);
        assert!(l.lines.len() > 3, "{l:?}");
        for line in &l.lines {
            assert!(svg.contains(&format!(">{line}</tspan>")), "{line}: {svg}");
        }
    }

    /// XTT-69: a library shape's label wraps in the thumbnail, between words only.
    #[test]
    fn a_library_shapes_label_wraps_in_its_area() {
        let mut e = el(ElementKind::Shape, 0.0, 0.0, 144.0, 80.0);
        e.shape = "flow.process".into();
        e.text = "Wait for delivery".into();
        let svg = render(std::slice::from_ref(&e)).unwrap();
        assert!(svg.contains(">Wait for</tspan>") && svg.contains(">delivery</tspan>"), "{svg}");
        e.text = "Check stock".into();
        assert!(render(std::slice::from_ref(&e)).unwrap().contains(">Check stock</tspan>"));
        e.text = "Internationalisation".into();
        assert!(render(&[e]).unwrap().contains(">Internationalisation</tspan>"));
    }

    /// XTT-68: the composition of tests/e2e/specs/labels.spec.ts, before and after its second
    /// rectangle moves. The label box meets no line, head or rectangle, and the thumbnail's
    /// text is in it.
    #[test]
    fn a_compositions_label_is_clear_of_its_lines_heads_and_shapes() {
        // Each layout: the arrow's path, and where the second rectangle is.
        type Layout<'a> = (&'a [(f32, f32)], (f32, f32));
        let layouts: [Layout; 2] = [
            (&[(400.0, 190.0), (525.0, 190.0), (525.0, 230.0), (650.0, 230.0)], (650.0, 190.0)),
            (&[(350.0, 230.0), (350.0, 460.0), (450.0, 460.0)], (450.0, 420.0)),
        ];
        for (path, (x, y)) in layouts {
            let rects = [el(ElementKind::Rectangle, 300.0, 150.0, 100.0, 80.0), el(ElementKind::Rectangle, x, y, 100.0, 80.0)];
            let (x0, y0) = path.iter().fold((f32::MAX, f32::MAX), |(x, y), p| (x.min(p.0), y.min(p.1)));
            let (x1, y1) = path.iter().fold((0f32, 0f32), |(x, y), p| (x.max(p.0), y.max(p.1)));
            let mut arrow = el(ElementKind::Arrow, x0, y0, x1 - x0, y1 - y0);
            arrow.points = path.iter().map(|p| Point { x: p.0 - x0, y: p.1 - y0 }).collect();
            arrow.routing = Routing::Elbow;
            arrow.arrowheads = Arrowheads { start: Arrowhead::FilledDiamond, end: Arrowhead::None };
            arrow.text = "1..*".into();
            let (o, size) = xtt_doc::geom::label_box(&arrow).unwrap();
            // Every segment is level or upright, so its box is the segment itself.
            let meets = |a: Point, b: Point| {
                a.x.max(b.x) >= o.x && a.x.min(b.x) <= o.x + size.x && a.y.max(b.y) >= o.y && a.y.min(b.y) <= o.y + size.y
            };
            let world = world_points(&arrow);
            assert!(!world.windows(2).any(|s| meets(s[0], s[1])), "a line: {o:?} {size:?}");
            let heads = arrow_heads(&world, true, arrow.arrowheads, arrow.stroke_width);
            assert!(heads[0].is_some() && heads[1].is_none());
            let outline = &heads[0].as_ref().unwrap().outline;
            let fold = |f: fn(f32, f32) -> f32, i: f32| outline.iter().fold(Point { x: i, y: i }, |m, p| Point { x: f(m.x, p.x), y: f(m.y, p.y) });
            assert!(!meets(fold(f32::min, f32::MAX), fold(f32::max, f32::MIN)), "the head");
            for r in &rects {
                let t = r.transform;
                assert!(!meets(Point { x: t.x, y: t.y }, Point { x: t.x + t.w, y: t.y + t.h }), "a rectangle");
            }
            let l = arrow_label(&arrow).unwrap();
            let svg = render(&[rects[0].clone(), rects[1].clone(), arrow.clone()]).unwrap();
            let at = format!(r#"<tspan x="{}" y="{}">1..*</tspan>"#, n(o.x + size.x * l.align_x.fraction()), n(o.y + arrow.font_size * 0.95));
            assert!(svg.contains(&at), "{at}: {svg}");
        }
    }

    #[test]
    fn labels_are_escaped() {
        let (svg, _) = labelled(&[(0.0, 0.0), (300.0, 0.0)], "a<b & \"c\"\u{1}");
        assert!(svg.contains(">a&lt;b &amp; &quot;c&quot;</tspan>"), "{svg}");
    }

    #[test]
    fn a_cardinality_label_is_readable_on_a_card() {
        let mut e = headed(560.0, Arrowhead::ZeroOrMany);
        e.text = "1..*".into();
        // A frame that makes the content 600 × 355.
        let (a, _) = e.bounds();
        let frame = el(ElementKind::Rectangle, a.x + 1.0, a.y + 1.0, 598.0, 353.0);
        let els = [e.clone(), frame];
        let (lo, hi) = els.iter().map(Element::bounds).reduce(|p, q| {
            (Point { x: p.0.x.min(q.0.x), y: p.0.y.min(q.0.y) }, Point { x: p.1.x.max(q.1.x), y: p.1.y.max(q.1.y) })
        }).unwrap();
        assert!((hi.x - lo.x - 600.0).abs() < 0.1 && (hi.y - lo.y - 355.0).abs() < 0.1, "{lo:?} {hi:?}");
        let svg = render(&els).unwrap();
        assert!(svg.contains(">1..*</tspan>"), "{svg}");
        let fit = Fit::new(els.iter()).unwrap();
        assert!(e.font_size == 20.0 && e.font_size * fit.s * 280.0 / WIDTH >= 8.0, "{}", fit.s);
        // Its box is clear of the line and of both heads, at the widths the thumbnail draws.
        let l = arrow_label(&e).unwrap();
        let width = stroke_width(&e, &fit);
        assert!(l.origin.y + l.size.y < -width / 2.0, "{l:?}");
        for h in arrow_heads(&e.points, false, e.arrowheads, width).iter().flatten() {
            let (a, b) = (h.tip.x.min(h.tip.x - h.length), h.tip.x.max(h.tip.x + h.length));
            assert!(l.origin.x > b || l.origin.x + l.size.x < a, "{l:?} {h:?}");
        }
    }

    /// Solid arrows with no label, long last segments and the heads there were before the UML
    /// and database ones.
    fn plain_arrows() -> Vec<Vec<Element>> {
        let arrow = |pts: &[(f32, f32)], heads| {
            let mut e = el(ElementKind::Arrow, 0.0, 0.0, 300.0, 120.0);
            e.points = pts.iter().map(|&(x, y)| Point { x, y }).collect();
            e.arrowheads = heads;
            e
        };
        let mut faded = arrow(&[(0.0, 0.0), (200.0, 120.0), (300.0, 20.0)], Arrowheads::BOTH);
        faded.stroke_color = Color([200, 0, 0, 128]);
        faded.stroke_width = 6.0;
        faded.opacity = 0.5;
        let mut elbow = arrow(&[(0.0, 0.0), (150.0, 0.0), (150.0, 120.0), (300.0, 120.0)], Arrowheads::END);
        elbow.routing = Routing::Elbow;
        let mut wide = arrow(&[(0.0, 0.0), (6000.0, 900.0)], Arrowheads::START);
        wide.stroke_width = 1.0;
        vec![vec![faded], vec![elbow], vec![wide], vec![arrow(&[(0.0, 0.0), (300.0, 0.0)], Arrowheads::NONE)]]
    }

    fn sectioned(id: &str, text: &str, w: f32, h: f32) -> Element {
        let mut e = Element::new(ElementId::new(), ElementKind::Shape);
        e.shape = id.into();
        e.transform = Transform { x: 100.0, y: 100.0, w, h, rotation: 0.0 };
        e.text = text.into();
        e.stroke_width = 2.0;
        e.font_size = 20.0;
        e
    }

    #[test]
    fn sections_and_dividers_are_where_the_layout_puts_them() {
        let e = sectioned("uml.class", "Order\n---\n+ id\n+ total\n---\n+ place()", 160.0, 180.0);
        let svg = render([&e]).unwrap();
        // Dividers across the box, at 37 and 99 below its top.
        assert!(svg.contains("M100 137L260 137M100 199L260 199"), "{svg}");
        for line in [
            r#"<tspan x="180" y="125">Order</tspan>"#,
            r#"<tspan x="109" y="162">+ id</tspan>"#,
            r#"<tspan x="109" y="187">+ total</tspan>"#,
            r#"<tspan x="109" y="224">+ place()</tspan>"#,
        ] {
            assert!(svg.contains(line), "{line} {svg}");
        }
        assert!(svg.contains(r#"<svg x="100" y="100" width="160" height="180" viewBox="100 100 160 180">"#), "{svg}");
        assert!(!svg.contains("underline") && !svg.contains("---"));
    }

    #[test]
    fn a_box_too_small_cuts_sections_off() {
        let e = sectioned("uml.class", "Order\n---\n+ a long line of a method\n---\nhidden", 60.0, 60.0);
        let svg = render([&e]).unwrap();
        assert!(svg.contains(r#"<svg x="100" y="100" width="60" height="60" viewBox="100 100 60 60">"#), "{svg}");
        assert!(svg.contains("M100 137L160 137") && !svg.contains("M100 174"), "{svg}");
        assert!(svg.contains("+ a long line of a method") && !svg.contains("hidden"), "{svg}");
    }

    #[test]
    fn a_table_has_keys_in_a_column_beside_its_names() {
        let e = sectioned("db.table", "orders\n---\nPK id\nFK customer\n\ntotal", 176.0, 160.0);
        let svg = render([&e]).unwrap();
        // The divider, and the column from it to the bottom.
        assert!(svg.contains("M100 137L276 137M164 137L164 260"), "{svg}");
        for part in [
            r#"<tspan x="188" y="125">orders</tspan>"#,
            r#"<tspan x="132" y="162">PK</tspan>"#,
            r#"<tspan x="132" y="187">FK</tspan>"#,
            r#"<tspan x="173" y="162">id</tspan>"#,
            r#"<tspan x="173" y="187">customer</tspan>"#,
            r#"<tspan x="173" y="237">total</tspan>"#,
        ] {
            assert!(svg.contains(part), "{part} {svg}");
        }
    }

    #[test]
    fn fragments_and_lifelines_are_dashed_where_uml_is() {
        let fragment = sectioned("uml.fragment", "alt\n[a]\n---\n[else]", 320.0, 240.0);
        let svg = render([&fragment]).unwrap();
        // The divider is dashed; the tab is not.
        assert!(svg.contains(r#"M100 162L420 162" fill="none" class="i" stroke-width="2.13" stroke-dasharray"#), "{svg}");
        assert!(svg.contains(r#"M151.69 100L151.69 121L141.69 131L100 131" fill="none" class="i" stroke-width="2.13"/>"#), "{svg}");
        assert!(svg.contains(r#"<tspan x="109" y="125">alt</tspan>"#) && svg.contains(">[else]</tspan>"), "{svg}");
        let lifeline = sectioned("uml.lifeline", "a_very_long_name_that_would_wrap_in_the_head", 160.0, 320.0);
        let svg = render([&lifeline]).unwrap();
        assert!(svg.contains(r#"M180 144L180 420" fill="none" class="i" stroke-width="2.29" stroke-dasharray"#), "{svg}");
        // The head's text never wraps.
        assert!(svg.contains(">a_very_long_name_that_would_wrap_in_the_head</tspan>"), "{svg}");
    }

    #[test]
    fn every_uml_and_database_shape_is_drawn_with_its_label_or_text() {
        for def in xtt_doc::shapes::all().filter(|d| d.id.starts_with("uml.") || d.id.starts_with("db.")) {
            let mut e = sectioned(def.id, def.starting_text, def.width, def.height);
            if def.starting_text.is_empty() && def.label != Label::None {
                e.text = "label".into();
            }
            let svg = render([&e]).unwrap();
            assert!(svg.contains("<path d=\""), "{}", def.id);
            assert_eq!(svg.contains("<tspan"), !e.text.is_empty(), "{}: {svg}", def.id);
            // The object's name and the key attribute's label are underlined.
            assert_eq!(svg.contains("underline"), def.underline, "{}: {svg}", def.id);
            // A label below the figure is below its box.
            if def.label == Label::Below {
                let y: f32 = svg.split("<tspan").nth(1).unwrap().split("y=\"").nth(1).unwrap().split('"').next().unwrap().parse().unwrap();
                assert!(y > 100.0 + def.height, "{}: {y}", def.id);
            }
        }
    }

    #[test]
    fn underlining_entries_are_underlined() {
        let label = sectioned("test.underline", "key", 120.0, 60.0);
        let svg = render([&label]).unwrap();
        assert!(svg.contains(r#"text-decoration="underline""#), "{svg}");
        let titled = sectioned("test.underlined-title", "one\ntwo\n---\nthree", 120.0, 120.0);
        let svg = render([&titled]).unwrap();
        assert_eq!(svg.matches("underline").count(), 1, "{svg}");
        assert!(svg.contains(r#"text-decoration="underline">two</tspan>"#), "{svg}");
    }
}
#[cfg(test)]
mod theory_tests {
    use super::*;
    use xtt_doc::{ElementId, Transform};

    fn library(id: &str, w: f32, h: f32, text: &str) -> Element {
        let mut e = Element::new(ElementId::new(), ElementKind::Shape);
        e.transform = Transform { x: 10.0, y: 20.0, w, h, rotation: 0.0 };
        e.shape = id.into();
        e.text = text.into();
        e
    }

    #[test]
    fn a_neurons_letters_are_drawn_as_lines_whatever_the_stroke() {
        let mut e = library("th.neuron", 112.0, 72.0, "");
        e.stroke_style = StrokeStyle::Dashed;
        let svg = render(std::slice::from_ref(&e)).unwrap();
        assert!(!svg.contains("<text"), "{svg}");
        let def = shapes::get("th.neuron").unwrap();
        let fit_free = def.geometry(Rect::from(&e.transform), 0.5).unwrap();
        assert_eq!(fit_free.letters.len(), 2);
        // Σ and f: two undashed paths with the pen's own width and no class of the theme's ink.
        let pens = svg.split("<path").filter(|p| p.contains(&format!(r#"stroke-width="{}""#, n(fit_free.letters[0].width))));
        assert_eq!(pens.filter(|p| !p.contains("dasharray")).count(), 2, "{svg}");
    }

    #[test]
    fn cell_values_are_centred_and_cut_where_the_board_puts_them() {
        let text: Vec<String> = (0..33).map(|i| format!("v{i}")).collect();
        let e = library("th.array", 640.0, 60.0, &text.join("\n"));
        let svg = render(std::slice::from_ref(&e)).unwrap();
        let values = shapes::cell_values(&e);
        assert_eq!(values.len(), 32);
        for v in &values {
            let c = v.clip;
            let clip = format!(r#"<svg x="{}" y="{}" width="{}" height="{}""#, n(c.x), n(c.y), n(c.w), n(c.h));
            assert!(svg.contains(&clip), "{clip}");
            assert!(svg.contains(&format!(">{}</text>", v.text)), "{}", v.text);
        }
        assert!(svg.contains(">…</text>") && !svg.contains(">v31</text>"));
        // Muted indexes.
        assert!(svg.contains(r#"class="m""#));
    }

    #[test]
    fn a_stacks_outline_is_not_drawn() {
        let svg = render(&[library("th.stack", 84.0, 104.0, "a")]).unwrap();
        assert!(!svg.contains("M10 20L94 20L94 124L10 124Z"), "{svg}");
    }

    #[test]
    fn a_tight_label_runs_on_centred() {
        let svg = render(&[library("hw.bus", 152.0, 40.0, "a name far too long for the shaft of a bus")]).unwrap();
        assert!(svg.contains(">a name far too long for the shaft of a bus</tspan>") || svg.contains("shaft of a bus"), "{svg}");
        assert!(svg.contains(r#"text-anchor="middle""#) && !svg.contains("<svg x="), "{svg}");
    }
}
