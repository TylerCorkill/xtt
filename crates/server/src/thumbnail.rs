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
//! Fidelity is deliberately rough: freehand strokes are polylines without pressure, text
//! doesn't wrap (but for a label below a library shape), and elements too small to see at
//! thumbnail scale are skipped.

use std::fmt::Write;
use xtt_doc::geom::{corners, drawn_points};
use xtt_doc::shapes::{self, Label, Path, Rect, ShapeDef};
use xtt_doc::{Arrowhead, Color, Element, ElementKind, Point, Routing, StrokeStyle};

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
    "<style>.i{stroke:#1e1e1e}.t{fill:#1e1e1e}",
    "@media (prefers-color-scheme:dark){.i{stroke:#e9ecef}.t{fill:#e9ecef}}</style>",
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

/// Stroke color, width (at least [`MIN_STROKE`], so thin lines stay visible) and
/// dash; `stroke="none"` for a transparent stroke.
fn stroke_attr(out: &mut String, e: &Element, fit: &Fit) {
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
    let w = e.stroke_width.max(0.0).max(fit.world(MIN_STROKE));
    write!(out, r#" stroke-width="{}""#, n(w)).unwrap();
    match e.stroke_style {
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
        let geometry = def.geometry(Rect::from(&e.transform), fit.world(0.5))?;
        Some((def, geometry))
    });
    match e.kind {
        ElementKind::Shape if let Some((_, g)) = &library => {
            write!(out, "<g{}>", group_attrs(e)).unwrap();
            // An outline that is filled but not fully stroked is two paths.
            if !g.outline.is_empty() {
                path_start(out, &g.outline);
                fill_attr(out, e.fill_color);
                if g.edges.is_none() {
                    stroke_attr(out, e, fit);
                }
                out.push_str("/>");
            }
            for paths in [g.edges.as_deref().unwrap_or_default(), &g.lines] {
                if !paths.is_empty() {
                    path_start(out, paths);
                    out.push_str(r#" fill="none""#);
                    stroke_attr(out, e, fit);
                    out.push_str("/>");
                }
            }
            if !g.details.is_empty() && e.stroke_color.0[3] > 0 {
                path_start(out, &g.details);
                ink_fill_attr(out, e.stroke_color);
                out.push_str("/>");
            }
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
            stroke_attr(out, e, fit);
            if e.opacity < 1.0 {
                write!(out, r#" opacity="{}""#, n(e.opacity.max(0.0))).unwrap();
            }
            out.push_str("><path d=\"");
            points_d(out, &pts);
            out.push_str("\"/>");
            if e.kind == ElementKind::Arrow {
                let sw = e.stroke_width.max(fit.world(MIN_STROKE));
                // Elbow heads are aimed from the saved corners, not the curve or the thinned line.
                let aim = if e.routing == Routing::Elbow { corners(&world_points(e)) } else { pts };
                if aim.len() >= 2 {
                    let ends = [
                        (e.arrowheads.start, aim[1], aim[0]),
                        (e.arrowheads.end, aim[aim.len() - 2], aim[aim.len() - 1]),
                    ];
                    for (head, from, tip) in ends {
                        if head == Arrowhead::None {
                            continue;
                        }
                        if let Some([l, t, r]) = arrowhead(from, tip, sw) {
                            out.push_str("<path d=\"");
                            points_d(out, &[l, t, r]);
                            out.push_str("\"/>");
                        }
                    }
                }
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
    // A shape's label: upright (not rotated with the shape), in its label box, or below it.
    let area = match library.as_ref().map(|l| l.0) {
        Some(ShapeDef { label: Label::Below, .. }) => label_below(e).map(|(r, _)| ((r.x, r.y, r.w, r.h), Ink::Below)),
        def => {
            // A top-left label reads like a Text element's.
            let ink = if matches!(def, Some(ShapeDef { label: Label::TopLeft(_), .. })) { Ink::Text } else { Ink::Label };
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

/// How [`text`] places and colours its lines.
#[derive(Clone, Copy, PartialEq)]
enum Ink {
    /// Text element: left-aligned from the top, in its stroke colour.
    Text,
    /// Sticky note: centred, dark ink, never above the note's top.
    Sticky,
    /// Shape label: centred (overflowing evenly), in the shape's stroke colour.
    Label,
    /// Label below a library shape: centred, wrapped, growing down.
    Below,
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
    let lines: Vec<String> = match ink {
        Ink::Below => label_below(e).map(|l| l.1).unwrap_or_default(),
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
        Ink::Label => (x + w / 2.0, r#" text-anchor="middle""#, y + (h - block) / 2.0),
        Ink::Below => (x + w / 2.0, r#" text-anchor="middle""#, y),
    };
    write!(out, r#"<text font-size="{}"{anchor}"#, n(fs)).unwrap();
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

/// Open arrowhead lines at `tip` (the client's `render::paths::arrowhead`).
fn arrowhead(from: Point, tip: Point, stroke_width: f32) -> Option<[Point; 3]> {
    let d = (tip.x - from.x).hypot(tip.y - from.y);
    if d < 1e-4 {
        return None;
    }
    let (ux, uy) = ((tip.x - from.x) / d, (tip.y - from.y) / d);
    let len = (4.0 * stroke_width + 8.0).min(d * 0.6).max(stroke_width * 2.0);
    let (s, c) = 0.45f32.sin_cos();
    let rot = |s: f32| Point { x: tip.x - len * (ux * c - uy * s), y: tip.y - len * (ux * s + uy * c) };
    Some([rot(s), tip, rot(-s)])
}

#[cfg(test)]
mod tests {
    use super::*;
    use xtt_doc::{ElementId, Transform};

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
        use xtt_doc::Arrowheads;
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

    /// Until thumbnails learn their shapes, the new heads draw as the open arrow.
    #[test]
    fn new_heads_draw_as_the_open_arrow() {
        use xtt_doc::{Arrowhead, Arrowheads};
        let mut e = el(ElementKind::Arrow, 0.0, 0.0, 300.0, 0.0);
        e.points = vec![Point { x: 0.0, y: 0.0 }, Point { x: 300.0, y: 0.0 }];
        let mut svg = |head| {
            e.arrowheads = Arrowheads { start: head, end: head };
            render(std::slice::from_ref(&e)).unwrap()
        };
        let open = svg(Arrowhead::Arrow);
        for head in &Arrowhead::ALL[2..] {
            assert_eq!(svg(*head), open, "{head:?}");
        }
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
                let g = def.geometry(Rect::from(&e.transform), fit.world(0.5)).unwrap();
                let svg = render(std::slice::from_ref(&e)).unwrap();
                let outline = format!(r##"<path d="{}" fill="#ff0000" class="i""##, d_of(&g.outline));
                assert!(svg.contains(&outline), "{} {w} {h}: {svg}", def.id);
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
        e.arrowheads = xtt_doc::Arrowheads::BOTH;
        e
    }

    #[test]
    fn straight_arrow_svg_is_unchanged() {
        // As drawn before elbow bends were rounded.
        let want = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 640 400" width="640" height="400"><style>.i{stroke:#1e1e1e}.t{fill:#1e1e1e}@media (prefers-color-scheme:dark){.i{stroke:#e9ecef}.t{fill:#e9ecef}}</style><g transform="matrix(1.17 0 0 1.17 144 129.6)" stroke-linecap="round" stroke-linejoin="round" font-family="system-ui,-apple-system,Segoe UI,Roboto,sans-serif"><g fill="none" class="i" stroke-width="2.13"><path d="M0 0L150 0L150 120L300 120"/><path d="M14.88 7.19L0 0L14.88 -7.19"/><path d="M285.12 112.81L300 120L285.12 127.19"/></g></g></svg>"##;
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
}
