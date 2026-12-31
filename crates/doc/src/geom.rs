//! Element geometry shared by client (hit-testing, culling, tools) and server (export).

use crate::shapes::{self, Label, Rect, ShapeDef};
use crate::{Arrowhead, Element, ElementKind, Point, Routing};
use std::borrow::Cow;

/// Extra padding around arrows for the arrowhead (world units, plus a stroke-width multiple).
pub fn arrowhead_pad(stroke_width: f32) -> f32 {
    8.0 + stroke_width * 3.0
}

pub fn rotate(p: Point, c: Point, angle: f32) -> Point {
    if angle == 0.0 {
        return p;
    }
    let (s, co) = angle.sin_cos();
    let (dx, dy) = (p.x - c.x, p.y - c.y);
    Point { x: c.x + dx * co - dy * s, y: c.y + dx * s + dy * co }
}

/// Distance from `p` to segment `a`-`b`.
pub fn dist_to_segment(p: Point, a: Point, b: Point) -> f32 {
    let (vx, vy) = (b.x - a.x, b.y - a.y);
    let len2 = vx * vx + vy * vy;
    let t = if len2 > 0.0 { (((p.x - a.x) * vx + (p.y - a.y) * vy) / len2).clamp(0.0, 1.0) } else { 0.0 };
    let (qx, qy) = (a.x + t * vx, a.y + t * vy);
    ((p.x - qx).powi(2) + (p.y - qy).powi(2)).sqrt()
}

/// Distance from `p` to an open polyline (a single point counts as a dot).
pub fn dist_to_polyline(p: Point, pts: &[Point]) -> f32 {
    match pts {
        [] => f32::INFINITY,
        [a] => ((p.x - a.x).powi(2) + (p.y - a.y).powi(2)).sqrt(),
        _ => pts.windows(2).map(|w| dist_to_segment(p, w[0], w[1])).fold(f32::INFINITY, f32::min),
    }
}

/// Even-odd point-in-polygon.
pub fn point_in_polygon(p: Point, poly: &[Point]) -> bool {
    let mut inside = false;
    let n = poly.len();
    let mut j = n.wrapping_sub(1);
    for i in 0..n {
        let (a, b) = (poly[i], poly[j]);
        if (a.y > p.y) != (b.y > p.y) && p.x < (b.x - a.x) * (p.y - a.y) / (b.y - a.y) + a.x {
            inside = !inside;
        }
        j = i;
    }
    inside
}

/// Approximate distance from `p` to the boundary of the axis-aligned ellipse centred at
/// the origin with semi-axes `a`, `b` (Newton iterations on the parametric angle).
pub fn dist_to_ellipse(p: Point, a: f32, b: f32) -> f32 {
    let (a, b) = (a.abs(), b.abs());
    if a < 1e-4 || b < 1e-4 {
        // degenerate: a line segment
        let (ea, eb) = if a < 1e-4 {
            (Point { x: 0.0, y: -b }, Point { x: 0.0, y: b })
        } else {
            (Point { x: -a, y: 0.0 }, Point { x: a, y: 0.0 })
        };
        return dist_to_segment(p, ea, eb);
    }
    // Work in the first quadrant (symmetry).
    let (px, py) = (p.x.abs(), p.y.abs());
    let starts = [(a * py).atan2(b * px), 0.0, std::f32::consts::FRAC_PI_4, std::f32::consts::FRAC_PI_2];
    starts
        .into_iter()
        .map(|t0| {
            let mut t = t0;
            for _ in 0..8 {
                let (s, c) = t.sin_cos();
                // f(t) = d/dt |(a cos t, b sin t) - p|^2 / 2
                let f = (b * b - a * a) * s * c + a * px * s - b * py * c;
                let df = (b * b - a * a) * (c * c - s * s) + a * px * c + b * py * s;
                if df.abs() < 1e-9 {
                    break;
                }
                t = (t - f / df).clamp(0.0, std::f32::consts::FRAC_PI_2);
            }
            let (s, c) = t.sin_cos();
            ((a * c - px).powi(2) + (b * s - py).powi(2)).sqrt()
        })
        .fold(f32::INFINITY, f32::min)
}

/// Radius of an elbow arrow's bends (world units).
pub const ELBOW_RADIUS: f32 = 14.0;

/// Points closer than this are one point, for [`corners`].
const SAME_POINT: f32 = 1e-3;

fn distance(a: Point, b: Point) -> f32 {
    (b.x - a.x).hypot(b.y - a.y)
}

/// Unit vector from `a` towards `b` (which must differ).
fn unit(a: Point, b: Point) -> Point {
    let d = distance(a, b);
    Point { x: (b.x - a.x) / d, y: (b.y - a.y) / d }
}

/// The ends and real turns of a polyline: repeated points and points on a straight run are
/// dropped. A point where the line doubles back is kept.
pub fn corners(pts: &[Point]) -> Vec<Point> {
    let mut out: Vec<Point> = Vec::with_capacity(pts.len());
    for &p in pts {
        if out.last().is_some_and(|&q| distance(p, q) <= SAME_POINT) {
            continue;
        }
        if let [.., a, b] = out[..] {
            let (u, v) = (unit(a, b), unit(b, p));
            if (u.x * v.y - u.y * v.x).abs() < 1e-3 && u.x * v.x + u.y * v.y > 0.0 {
                out.pop();
            }
        }
        out.push(p);
    }
    out
}

/// `pts` with each turn replaced by a circular arc, flattened to within `tol`. The arc
/// starts and ends `radius` from the corner along both segments, or half of the shorter
/// segment if that is less, so neighbouring arcs never overlap. At a right angle that
/// distance is the arc's radius.
pub fn round_corners(pts: &[Point], radius: f32, tol: f32) -> Vec<Point> {
    let c = corners(pts);
    if c.len() < 3 {
        return c;
    }
    let mut out = vec![c[0]];
    let mut push = |p: Point| {
        if out.last().is_none_or(|&q| distance(p, q) > SAME_POINT) {
            out.push(p);
        }
    };
    for w in c.windows(3) {
        let (a, b, next) = (w[0], w[1], w[2]);
        let (u, v) = (unit(b, a), unit(b, next));
        let cross = u.x * v.y - u.y * v.x;
        // Doubling back: there is no arc to draw.
        if cross.abs() < 1e-3 {
            push(b);
            continue;
        }
        let cut = radius.min(distance(a, b) * 0.5).min(distance(b, next) * 0.5);
        // Half the angle between the two segments.
        let half = cross.abs().atan2(u.x * v.x + u.y * v.y) * 0.5;
        let r = cut * half.tan();
        let from = Point { x: b.x + u.x * cut, y: b.y + u.y * cut };
        let to = Point { x: b.x + v.x * cut, y: b.y + v.y * cut };
        let mid = unit(Point::default(), Point { x: u.x + v.x, y: u.y + v.y });
        let k = cut / half.cos();
        let centre = Point { x: b.x + mid.x * k, y: b.y + mid.y * k };
        let sweep = (std::f32::consts::PI - 2.0 * half).copysign(-cross);
        let step = 2.0 * (1.0 - tol / r).clamp(-1.0, 1.0).acos();
        let n = ((sweep.abs() / step).ceil() as usize).clamp(2, 64);
        push(from);
        for i in 1..n {
            push(rotate(from, centre, sweep * i as f32 / n as f32));
        }
        push(to);
    }
    push(c[c.len() - 1]);
    out
}

/// The line `el` is drawn and hit along, given its points (`el.points`, or those mapped into
/// another frame): elbow arrows have rounded bends, everything else is the points themselves.
pub fn drawn_points<'a>(el: &Element, pts: &'a [Point], tol: f32) -> Cow<'a, [Point]> {
    if el.kind == ElementKind::Arrow && el.routing == Routing::Elbow {
        Cow::Owned(round_corners(pts, ELBOW_RADIUS, tol))
    } else {
        Cow::Borrowed(pts)
    }
}

/// Cap on [`round_rect_radius`] (world units).
pub const ROUND_RECT_MAX_RADIUS: f32 = 32.0;

/// Corner radius of a `RoundedRectangle` with size `w`×`h`: a quarter of the short side,
/// capped at [`ROUND_RECT_MAX_RADIUS`]. Shared by the renderer, hit testing and arrow binding.
pub fn round_rect_radius(w: f32, h: f32) -> f32 {
    let short = w.abs().min(h.abs());
    if short.is_finite() { (short * 0.25).min(ROUND_RECT_MAX_RADIUS) } else { 0.0 }
}

/// Signed distance from `p` to the rounded box centred at the origin with half-size `half`
/// and corner radius `r` (negative inside). `r` is clamped to the short half side.
pub fn sd_round_box(p: Point, half: Point, r: f32) -> f32 {
    let (hx, hy) = (half.x.abs(), half.y.abs());
    let r = r.clamp(0.0, hx.min(hy));
    let qx = p.x.abs() - hx + r;
    let qy = p.y.abs() - hy + r;
    let outside = qx.max(0.0).hypot(qy.max(0.0));
    outside + qx.max(qy).min(0.0) - r
}

/// Gap between a shape's outline and its label's box (world units, plus half the stroke).
pub const LABEL_PADDING: f32 = 8.0;

impl ElementKind {
    /// Shapes that can hold a text label (stored in the element's `text` field).
    pub fn has_label(self) -> bool {
        matches!(
            self,
            ElementKind::Rectangle
                | ElementKind::RoundedRectangle
                | ElementKind::Ellipse
                | ElementKind::Diamond
                | ElementKind::Shape
        )
    }
}

/// Fractions of a shape's width and height its label box spans: a rectangle inscribed in the
/// ellipse or diamond, wider than tall (text runs horizontally, and overflows vertically).
fn label_fractions(kind: ElementKind) -> (f32, f32) {
    match kind {
        // On the ellipse: 0.8² + 0.6² = 1.
        ElementKind::Ellipse => (0.8, 0.6),
        // On the diamond's edges: 0.6 + 0.4 = 1.
        ElementKind::Diamond => (0.6, 0.4),
        _ => (1.0, 1.0),
    }
}

/// World-space box an element's label is drawn in: `(top_left, size)`, unrotated (labels stay
/// upright). Built-in shapes centre it on themselves, ellipses and diamonds with a rectangle
/// inscribed in them; a library shape uses its catalogue label area (see [`ShapeDef::label`]),
/// whose centre turns with the shape; for an arrow it is [`arrow_label`]'s box (one line high
/// when there is no text). `None` for kinds and library shapes without labels.
pub fn label_box(el: &Element) -> Option<(Point, Point)> {
    if el.kind == ElementKind::Arrow {
        return arrow_label(el).map(|l| (l.origin, l.size));
    }
    if !el.kind.has_label() {
        return None;
    }
    if let Some(def) = shapes::of(el) {
        return shape_label_box(def, el);
    }
    let t = &el.transform;
    let (w, h) = (t.w.abs(), t.h.abs());
    let (fw, fh) = label_fractions(el.kind);
    let inset = 2.0 * LABEL_PADDING + el.stroke_width.max(0.0);
    let size = Point { x: (w * fw - inset).max(1.0), y: (h * fh - inset).max(1.0) };
    let c = el.center();
    Some((Point { x: c.x - size.x / 2.0, y: c.y - size.y / 2.0 }, size))
}

/// Width at which an arrow's label wraps (world units, whatever the font size).
pub const ARROW_LABEL_WRAP: f32 = 200.0;
/// Gap between an arrow's line and its label, plus half the stroke width.
pub const ARROW_LABEL_GAP: f32 = 6.0;
/// Line height of an arrow's label, in font sizes (the renderer's and thumbnails').
pub const ARROW_LABEL_LINE_HEIGHT: f32 = 1.25;

/// Segments whose lengths differ by less than this are equally long.
const SAME_LENGTH: f32 = 0.5;

/// Advance widths of ASCII ' '..='~' in the board's font (Inter), in hundredths of the size.
#[rustfmt::skip]
const ADVANCE: [u8; 95] = [
    29, 29, 47, 64, 65, 99, 65, 30, 37, 37, 51, 67, 29, 46, 29, 37, 64, 41, 61, 62, 65, 60, 63, 57,
    62, 63, 29, 31, 67, 67, 67, 52, 97, 69, 66, 74, 73, 61, 60, 75, 75, 27, 58, 68, 57, 91, 76, 77,
    64, 77, 65, 65, 65, 75, 69, 99, 69, 68, 63, 37, 37, 37, 48, 46, 33, 57, 62, 58, 62, 59, 38, 62,
    60, 25, 25, 55, 25, 88, 60, 60, 62, 62, 38, 53, 33, 60, 57, 82, 55, 57, 56, 43, 34, 43, 67,
];

/// Estimated advance of `c` in font sizes, erring wide: there are no font metrics here, and
/// the board, hit testing, the text editor and thumbnails must all agree on one box.
fn advance(c: char) -> f32 {
    let em = match c {
        ' '..='~' => f32::from(ADVANCE[c as usize - 32]) / 100.0,
        '\t' => 2.4,
        c if c.is_control() => 0.0,
        '\u{ab}' | '\u{bb}' => 0.7,
        // Accented Latin letters; the widest are Æ, Œ and the like.
        '\u{c0}'..='\u{17f}' => 1.05,
        // Everything else: symbols, other scripts and emoji.
        _ => 1.4,
    };
    em * 1.03
}

fn text_width(line: &str) -> f32 {
    line.chars().map(advance).sum()
}

/// `line` broken to at most `max` wide (in font sizes): between words, or within a word that
/// is wider than that on its own.
fn wrap_line(line: &str, max: f32, out: &mut Vec<String>) {
    let mut current = String::new();
    let mut width = 0.0;
    for word in line.split_inclusive(' ') {
        let w = text_width(word.trim_end_matches(' '));
        if width + w > max && !current.trim().is_empty() {
            out.push(current.trim_end().to_string());
            current.clear();
            width = 0.0;
        }
        if width + w <= max {
            current.push_str(word);
            width += text_width(word);
            continue;
        }
        for c in word.chars() {
            if width + advance(c) > max && !current.is_empty() && c != ' ' {
                out.push(std::mem::take(&mut current));
                width = 0.0;
            }
            current.push(c);
            width += advance(c);
        }
    }
    out.push(current.trim_end().to_string());
}

/// Which side of its box a label's lines are aligned to (towards the arrow).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LabelAlign {
    Start,
    Middle,
    End,
}

impl LabelAlign {
    /// 0, ½ or 1: where along the box the aligned side is.
    pub fn fraction(self) -> f32 {
        match self {
            LabelAlign::Start => 0.0,
            LabelAlign::Middle => 0.5,
            LabelAlign::End => 1.0,
        }
    }
}

/// Where an arrow's label goes, in world space, and its text as wrapped lines.
#[derive(Clone, Debug, PartialEq)]
pub struct ArrowLabel {
    /// Top-left of the box.
    pub origin: Point,
    pub size: Point,
    /// Left, centre or right.
    pub align_x: LabelAlign,
    /// Top, middle or bottom: the side that stays put as the text grows.
    pub align_y: LabelAlign,
    /// A single empty line when there is no text (whitespace only).
    pub lines: Vec<String>,
}

/// Where the label of arrow `el` goes: beside the middle of its longest segment (above a
/// horizontal one, right of a vertical one, above a sloped one), clear of the line, or on the
/// other side if only that one is clear of the rest of the arrow and its heads. `None` for
/// other kinds and arrows without points.
pub fn arrow_label(el: &Element) -> Option<ArrowLabel> {
    if el.kind != ElementKind::Arrow || el.points.is_empty() {
        return None;
    }
    let world: Vec<Point> = el.points.iter().map(|&p| el.local_to_world(p)).collect();
    let path = corners(&world);
    let fs = if el.font_size.is_finite() { el.font_size.max(0.1) } else { 0.1 };

    let mut lines = Vec::new();
    if el.text.trim().is_empty() {
        lines.push(String::new());
    } else {
        for line in el.text.split('\n') {
            wrap_line(line.trim_end_matches('\r'), ARROW_LABEL_WRAP / fs, &mut lines);
        }
    }
    let widest = lines.iter().map(|l| text_width(l)).fold(0.0, f32::max);
    let size = Point {
        x: if widest > 0.0 { widest * fs } else { fs },
        y: lines.len() as f32 * fs * ARROW_LABEL_LINE_HEIGHT,
    };

    let (a, b, longest) = longest_segment(&path);
    let mid = Point { x: (a.x + b.x) / 2.0, y: (a.y + b.y) / 2.0 };
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let len = dx.hypot(dy);
    let slack = 1f32.to_radians().sin();
    let horizontal = len <= SAME_POINT || dy.abs() <= len * slack;
    let vertical = !horizontal && dx.abs() <= len * slack;
    // The unit normal on the preferred side: rightwards of a vertical segment, else upwards.
    let mut n = if len <= SAME_POINT { Point { x: 0.0, y: -1.0 } } else { Point { x: -dy / len, y: dx / len } };
    if if vertical { n.x < 0.0 } else { n.y > 0.0 } {
        n = Point { x: -n.x, y: -n.y };
    }

    let sw = el.stroke_width.max(0.0);
    let gap = ARROW_LABEL_GAP + sw / 2.0;
    let place = |n: Point| {
        let out = gap + (n.x.abs() * size.x + n.y.abs() * size.y) / 2.0;
        let origin = Point { x: mid.x + n.x * out - size.x / 2.0, y: mid.y + n.y * out - size.y / 2.0 };
        let toward = |v: f32| if v > 0.0 { LabelAlign::Start } else { LabelAlign::End };
        let align_x = if horizontal { LabelAlign::Middle } else { toward(n.x) };
        let align_y = if vertical { LabelAlign::Middle } else { toward(n.y) };
        (origin, align_x, align_y)
    };
    let heads = [
        (el.arrowheads.start, path.get(1), path.first()),
        (el.arrowheads.end, path.len().checked_sub(2).and_then(|i| path.get(i)), path.last()),
    ];
    let heads: Vec<[Point; 3]> = heads
        .into_iter()
        .filter_map(|(head, from, tip)| {
            (head != Arrowhead::None).then(|| head_triangle(*from?, *tip?, sw)).flatten()
        })
        .collect();
    let clear = |origin: Point| {
        let near = Point { x: origin.x - sw / 2.0, y: origin.y - sw / 2.0 };
        let far = Point { x: origin.x + size.x + sw / 2.0, y: origin.y + size.y + sw / 2.0 };
        let segments = path.windows(2).enumerate().filter(|&(i, _)| i != longest);
        !segments.into_iter().any(|(_, w)| segment_in_box(w[0], w[1], near, far))
            && !heads.iter().any(|h| {
                let box_mid = Point { x: (near.x + far.x) / 2.0, y: (near.y + far.y) / 2.0 };
                point_in_polygon(box_mid, h) || (0..3).any(|i| segment_in_box(h[i], h[(i + 1) % 3], near, far))
            })
    };
    let mut at = place(n);
    if !clear(at.0) {
        let other = place(Point { x: -n.x, y: -n.y });
        if clear(other.0) {
            at = other;
        }
    }
    let (origin, align_x, align_y) = at;
    Some(ArrowLabel { origin, size, align_x, align_y, lines })
}

/// The ends and index of the longest segment of `path` (not empty). Of equally long ones,
/// the nearest the middle of the path, then the earlier.
fn longest_segment(path: &[Point]) -> (Point, Point, usize) {
    let lengths: Vec<f32> = path.windows(2).map(|w| distance(w[0], w[1])).collect();
    let max = lengths.iter().copied().fold(0.0, f32::max);
    let half = lengths.iter().sum::<f32>() / 2.0;
    let mut at = 0.0;
    let mut best: Option<(usize, f32)> = None;
    for (i, &len) in lengths.iter().enumerate() {
        let off = (at + len / 2.0 - half).abs();
        at += len;
        if max - len <= SAME_LENGTH && best.is_none_or(|(_, b)| off < b - 1e-3) {
            best = Some((i, off));
        }
    }
    match best {
        Some((i, _)) => (path[i], path[i + 1], i),
        None => (path[0], path[0], 0),
    }
}

/// The area of the arrowhead at `tip`, coming from `from`, as the label keeps clear of it.
/// The renderer's open head: two strokes about 26° either side of the line.
fn head_triangle(from: Point, tip: Point, stroke_width: f32) -> Option<[Point; 3]> {
    let d = distance(from, tip);
    if d <= SAME_POINT {
        return None;
    }
    let u = unit(from, tip);
    let len = (4.0 * stroke_width + 8.0).min(d * 0.6).max(stroke_width * 2.0);
    let (s, c) = 0.45f32.sin_cos();
    let wing = |s: f32| Point { x: tip.x - len * (u.x * c - u.y * s), y: tip.y - len * (u.x * s + u.y * c) };
    Some([wing(s), tip, wing(-s)])
}

/// Whether segment `a`-`b` meets the box from `min` to `max`.
fn segment_in_box(a: Point, b: Point, min: Point, max: Point) -> bool {
    let (mut from, mut to) = (0.0f32, 1.0f32);
    for (p, d, lo, hi) in [(a.x, b.x - a.x, min.x, max.x), (a.y, b.y - a.y, min.y, max.y)] {
        if d == 0.0 {
            if p < lo || p > hi {
                return false;
            }
            continue;
        }
        let (t0, t1) = ((lo - p) / d, (hi - p) / d);
        from = from.max(t0.min(t1));
        to = to.min(t0.max(t1));
    }
    from <= to
}

/// Gap between a shape and a label below it (world units, plus half the stroke).
const BELOW_GAP: f32 = LABEL_PADDING / 2.0;

fn shape_label_box(def: &ShapeDef, el: &Element) -> Option<(Point, Point)> {
    let t = &el.transform;
    let c = el.center();
    let sw = el.stroke_width.max(0.0);
    match def.label {
        Label::None => None,
        // Upright, centred under the upright box around the turned shape.
        Label::Below => {
            let (s, co) = t.rotation.sin_cos();
            let half_h = (t.w.abs() * s.abs() + t.h.abs() * co.abs()) / 2.0;
            let size = Point { x: shapes::LABEL_BELOW_WIDTH, y: below_height(el) };
            let origin = Point { x: c.x - size.x / 2.0, y: c.y + half_h + sw / 2.0 + BELOW_GAP };
            [origin.x, origin.y].iter().all(|v| v.is_finite()).then_some((origin, size))
        }
        Label::Centred(_) | Label::TopLeft(_) => {
            let area = def.label_area(Rect::from(t))?;
            let inset = 2.0 * LABEL_PADDING + sw;
            let size = Point { x: (area.w - inset).max(1.0), y: (area.h - inset).max(1.0) };
            let mid = rotate(Point { x: area.x + area.w / 2.0, y: area.y + area.h / 2.0 }, c, t.rotation);
            Some((Point { x: mid.x - size.x / 2.0, y: mid.y - size.y / 2.0 }, size))
        }
    }
}

/// Estimated height of a label below a shape, wrapped at [`shapes::LABEL_BELOW_WIDTH`]
/// (there is no font here): at least one line.
fn below_height(el: &Element) -> f32 {
    let fs = el.font_size.max(0.1);
    let lines: f32 = el
        .text
        .split('\n')
        .map(|l| (l.chars().count() as f32 * fs * 0.55 / shapes::LABEL_BELOW_WIDTH).ceil().max(1.0))
        .sum();
    lines * fs * 1.25
}

/// Shape height whose [`label_box`] is `label_h` tall (the inverse of its height rule). A
/// library shape whose label doesn't size it (below, none, or its own rule) keeps its height.
pub fn height_for_label(el: &Element, label_h: f32) -> f32 {
    if let Some(def) = shapes::of(el) {
        return match def.label {
            Label::Centred(a) | Label::TopLeft(a) if !def.own_label_sizing => {
                (label_h + 2.0 * LABEL_PADDING + el.stroke_width.max(0.0)) * def.height / a.h
            }
            _ => el.transform.h.abs(),
        };
    }
    (label_h + 2.0 * LABEL_PADDING + el.stroke_width.max(0.0)) / label_fractions(el.kind).1
}

impl Element {
    /// Centre of the (unrotated) box; rotation is about this point.
    pub fn center(&self) -> Point {
        let t = &self.transform;
        Point { x: t.x + t.w / 2.0, y: t.y + t.h / 2.0 }
    }

    /// World point → element-local point (rotation removed, relative to (x, y)),
    /// i.e. the same space as `points` for Line/Arrow/Freehand.
    pub fn world_to_local(&self, p: Point) -> Point {
        let q = rotate(p, self.center(), -self.transform.rotation);
        Point { x: q.x - self.transform.x, y: q.y - self.transform.y }
    }

    /// Element-local point → world point.
    pub fn local_to_world(&self, p: Point) -> Point {
        let q = Point { x: p.x + self.transform.x, y: p.y + self.transform.y };
        rotate(q, self.center(), self.transform.rotation)
    }

    /// Half the stroke width plus kind-specific decoration (arrowheads).
    pub fn stroke_pad(&self) -> f32 {
        let sw = self.stroke_width.max(0.0);
        match self.kind {
            ElementKind::Arrow => sw / 2.0 + arrowhead_pad(sw),
            ElementKind::Text => 0.0,
            _ => sw / 2.0,
        }
    }

    /// World-space axis-aligned bounding box `(min, max)` including rotation, stroke and an
    /// arrow's label.
    /// Non-finite geometry yields a degenerate box at the origin.
    pub fn bounds(&self) -> (Point, Point) {
        let t = &self.transform;
        let c = self.center();
        let mut min = Point { x: f32::INFINITY, y: f32::INFINITY };
        let mut max = Point { x: f32::NEG_INFINITY, y: f32::NEG_INFINITY };
        let mut add = |p: Point| {
            min.x = min.x.min(p.x);
            min.y = min.y.min(p.y);
            max.x = max.x.max(p.x);
            max.y = max.y.max(p.y);
        };
        let polyline = matches!(self.kind, ElementKind::Line | ElementKind::Arrow | ElementKind::Freehand);
        if polyline && !self.points.is_empty() {
            for p in &self.points {
                add(self.local_to_world(*p));
            }
        } else if self.kind == ElementKind::Ellipse && t.rotation != 0.0 {
            let (a, b) = (t.w.abs() / 2.0, t.h.abs() / 2.0);
            let (s, co) = t.rotation.sin_cos();
            let ex = ((a * co).powi(2) + (b * s).powi(2)).sqrt();
            let ey = ((a * s).powi(2) + (b * co).powi(2)).sqrt();
            add(Point { x: c.x - ex, y: c.y - ey });
            add(Point { x: c.x + ex, y: c.y + ey });
        } else {
            for (lx, ly) in [(0.0, 0.0), (t.w, 0.0), (0.0, t.h), (t.w, t.h)] {
                add(self.local_to_world(Point { x: lx, y: ly }));
            }
        }
        let pad = self.stroke_pad();
        if !(min.x.is_finite() && min.y.is_finite() && max.x.is_finite() && max.y.is_finite()) {
            return (Point::default(), Point::default());
        }
        let (mut min, mut max) = (Point { x: min.x - pad, y: min.y - pad }, Point { x: max.x + pad, y: max.y + pad });
        // An arrow's label sits beside its line.
        if self.kind == ElementKind::Arrow
            && !self.text.trim().is_empty()
            && let Some((o, s)) = label_box(self)
            && (o.x + s.x).is_finite()
            && (o.y + s.y).is_finite()
        {
            min = Point { x: min.x.min(o.x), y: min.y.min(o.y) };
            max = Point { x: max.x.max(o.x + s.x), y: max.y.max(o.y + s.y) };
        }
        (min, max)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ElementId, Transform};

    fn el(kind: ElementKind, t: Transform) -> Element {
        let mut e = Element::new(ElementId::new(), kind);
        e.transform = t;
        e.stroke_width = 2.0;
        e
    }

    #[test]
    fn rect_bounds_rotated() {
        let e = el(ElementKind::Rectangle, Transform { x: 0.0, y: 0.0, w: 10.0, h: 10.0, rotation: 0.0 });
        let (a, b) = e.bounds();
        assert_eq!((a.x, a.y, b.x, b.y), (-1.0, -1.0, 11.0, 11.0));
        let mut r = e.clone();
        r.transform.rotation = std::f32::consts::FRAC_PI_4;
        let (a, b) = r.bounds();
        let half = 50f32.sqrt();
        assert!((a.x - (5.0 - half - 1.0)).abs() < 1e-3 && (b.y - (5.0 + half + 1.0)).abs() < 1e-3);
    }

    #[test]
    fn ellipse_bounds_rotated_90() {
        let mut e = el(ElementKind::Ellipse, Transform { x: 0.0, y: 0.0, w: 20.0, h: 10.0, rotation: 0.0 });
        e.transform.rotation = std::f32::consts::FRAC_PI_2;
        let (a, b) = e.bounds();
        assert!((a.x - 4.0).abs() < 1e-3 && (b.x - 16.0).abs() < 1e-3);
        assert!((a.y - -6.0).abs() < 1e-3 && (b.y - 16.0).abs() < 1e-3);
    }

    #[test]
    fn negative_size_and_points() {
        let e = el(ElementKind::Rectangle, Transform { x: 10.0, y: 10.0, w: -10.0, h: -5.0, rotation: 0.0 });
        let (a, b) = e.bounds();
        assert_eq!((a.x, a.y, b.x, b.y), (-1.0, 4.0, 11.0, 11.0));
        let mut l = el(ElementKind::Line, Transform { x: 100.0, y: 0.0, w: 10.0, h: 10.0, rotation: 0.0 });
        l.points = vec![Point { x: 0.0, y: 0.0 }, Point { x: 10.0, y: 10.0 }];
        let (a, b) = l.bounds();
        assert_eq!((a.x, b.x), (99.0, 111.0));
    }

    #[test]
    fn ellipse_distance() {
        assert!((dist_to_ellipse(Point { x: 0.0, y: 0.0 }, 10.0, 5.0) - 5.0).abs() < 1e-3);
        assert!((dist_to_ellipse(Point { x: 12.0, y: 0.0 }, 10.0, 5.0) - 2.0).abs() < 1e-3);
        assert!((dist_to_ellipse(Point { x: 0.0, y: -7.0 }, 10.0, 5.0) - 2.0).abs() < 1e-3);
        assert!(dist_to_ellipse(Point { x: 7.07, y: 3.535 }, 10.0, 5.0) < 0.05);
    }

    #[test]
    fn round_rect_radius_scales_and_caps() {
        assert_eq!(round_rect_radius(40.0, 100.0), 10.0);
        assert_eq!(round_rect_radius(-40.0, 100.0), 10.0);
        assert_eq!(round_rect_radius(1000.0, 500.0), ROUND_RECT_MAX_RADIUS);
        assert_eq!(round_rect_radius(f32::NAN, f32::NAN), 0.0);
    }

    #[test]
    fn round_box_distance() {
        let half = Point { x: 50.0, y: 30.0 };
        let p = |x, y| Point { x, y };
        // Straight edges behave like a box.
        assert!((sd_round_box(p(0.0, -30.0), half, 10.0)).abs() < 1e-4);
        assert!((sd_round_box(p(60.0, 0.0), half, 10.0) - 10.0).abs() < 1e-4);
        assert!((sd_round_box(p(0.0, 0.0), half, 10.0) + 30.0).abs() < 1e-4);
        // The box corner is outside the rounded corner by r(√2 − 1).
        let d = sd_round_box(p(50.0, 30.0), half, 10.0);
        assert!((d - 10.0 * (2f32.sqrt() - 1.0)).abs() < 1e-3, "{d}");
        // r = 0 is a plain box.
        assert!(sd_round_box(p(50.0, 30.0), half, 0.0).abs() < 1e-4);
    }

    #[test]
    fn polygon() {
        let sq = [
            Point { x: 0.0, y: 0.0 },
            Point { x: 1.0, y: 0.0 },
            Point { x: 1.0, y: 1.0 },
            Point { x: 0.0, y: 1.0 },
        ];
        assert!(point_in_polygon(Point { x: 0.5, y: 0.5 }, &sq));
        assert!(!point_in_polygon(Point { x: 1.5, y: 0.5 }, &sq));
    }

    #[test]
    fn label_box_is_centred_and_inset() {
        // Moved, negative-size and rotated boxes all keep the label on the shape's centre.
        for t in [
            Transform { x: 0.0, y: 0.0, w: 200.0, h: 100.0, rotation: 0.0 },
            Transform { x: 500.0, y: -40.0, w: 200.0, h: 100.0, rotation: 1.2 },
            Transform { x: 200.0, y: 100.0, w: -200.0, h: -100.0, rotation: 0.0 },
        ] {
            let e = el(ElementKind::Rectangle, t);
            let (o, s) = label_box(&e).unwrap();
            let c = e.center();
            assert!((o.x + s.x / 2.0 - c.x).abs() < 1e-3 && (o.y + s.y / 2.0 - c.y).abs() < 1e-3);
            assert_eq!((s.x, s.y), (200.0 - 18.0, 100.0 - 18.0));
        }
        let t = Transform { x: 0.0, y: 0.0, w: 200.0, h: 100.0, rotation: 0.0 };
        let (_, d) = label_box(&el(ElementKind::Diamond, t)).unwrap();
        assert!((d.x - 102.0).abs() < 1e-3 && (d.y - 22.0).abs() < 1e-3, "{d:?}");
        let ell = el(ElementKind::Ellipse, t);
        let (_, s) = label_box(&ell).unwrap();
        assert!((s.x - 142.0).abs() < 1e-3 && (s.y - 42.0).abs() < 1e-3, "{s:?}");
        assert!((height_for_label(&ell, s.y) - 100.0).abs() < 1e-3);
        assert!(label_box(&el(ElementKind::Text, t)).is_none());
        assert!(label_box(&el(ElementKind::Sticky, t)).is_none());
    }

    fn points(p: &[(f32, f32)]) -> Vec<Point> {
        p.iter().map(|&(x, y)| Point { x, y }).collect()
    }

    /// Every point of the arc round (100, 0) is `r` from `centre`.
    fn assert_arc(path: &[Point], centre: (f32, f32), r: f32) {
        let arc = &path[1..path.len() - 1];
        assert!(arc.len() >= 3, "{path:?}");
        for p in arc {
            assert!(((p.x - centre.0).hypot(p.y - centre.1) - r).abs() < 1e-3, "{p:?}");
        }
    }

    #[test]
    fn a_bend_is_rounded_with_radius_14() {
        let path = round_corners(&points(&[(0.0, 0.0), (100.0, 0.0), (100.0, 100.0)]), ELBOW_RADIUS, 0.05);
        assert_eq!((path[0], path[path.len() - 1]), (Point { x: 0.0, y: 0.0 }, Point { x: 100.0, y: 100.0 }));
        assert_eq!(path[1], Point { x: 86.0, y: 0.0 });
        assert!(distance(path[path.len() - 2], Point { x: 100.0, y: 14.0 }) < 1e-3);
        assert_arc(&path, (86.0, 14.0), 14.0);
        // Flat to within the tolerance.
        for w in path[1..path.len() - 1].windows(2) {
            let m = Point { x: (w[0].x + w[1].x) / 2.0, y: (w[0].y + w[1].y) / 2.0 };
            assert!(14.0 - (m.x - 86.0).hypot(m.y - 14.0) <= 0.05 + 1e-4);
        }
    }

    #[test]
    fn short_segments_shrink_the_bend_and_curves_do_not_overlap() {
        // The middle segment is 10 long: each of its bends takes 5.
        let pts = points(&[(0.0, 0.0), (100.0, 0.0), (100.0, 10.0), (200.0, 10.0)]);
        let path = round_corners(&pts, ELBOW_RADIUS, 0.01);
        assert_eq!(path[1], Point { x: 95.0, y: 0.0 });
        assert!(path.iter().any(|&p| distance(p, Point { x: 100.0, y: 5.0 }) < 1e-3), "{path:?}");
        // Never turns back on itself, and no point is doubled where the two curves meet.
        for w in path.windows(2) {
            assert!(w[1].x >= w[0].x - 1e-3 && w[1].y >= w[0].y - 1e-3 && distance(w[0], w[1]) > SAME_POINT, "{w:?}");
        }
    }

    #[test]
    fn repeated_and_straight_through_points_and_other_angles() {
        let plain = round_corners(&points(&[(0.0, 0.0), (100.0, 0.0), (100.0, 100.0)]), ELBOW_RADIUS, 0.05);
        let noisy = points(&[(0.0, 0.0), (0.0, 0.0), (99.0, 0.0), (100.0, 0.0), (100.0, 0.0), (100.0, 50.0), (100.0, 100.0)]);
        assert_eq!(round_corners(&noisy, ELBOW_RADIUS, 0.05), plain);
        // A 45 degree turn is cut 14 back along both segments.
        let d = 100.0 * std::f32::consts::FRAC_1_SQRT_2;
        let path = round_corners(&points(&[(0.0, 0.0), (100.0, 0.0), (100.0 + d, d)]), ELBOW_RADIUS, 0.01);
        assert_eq!(path[1], Point { x: 86.0, y: 0.0 });
        let cut = 14.0 * std::f32::consts::FRAC_1_SQRT_2;
        assert!(distance(path[path.len() - 2], Point { x: 100.0 + cut, y: cut }) < 1e-3);
        let r = 14.0 * (3.0 * std::f32::consts::PI / 8.0).tan();
        assert_arc(&path, (86.0, r), r);
        // Doubling back and degenerate input are left alone.
        let back = points(&[(0.0, 0.0), (100.0, 0.0), (50.0, 0.0)]);
        assert_eq!(round_corners(&back, ELBOW_RADIUS, 0.05), back);
        assert_eq!(round_corners(&points(&[(1.0, 1.0), (1.0, 1.0)]), ELBOW_RADIUS, 0.05), points(&[(1.0, 1.0)]));
        assert!(round_corners(&[], ELBOW_RADIUS, 0.05).is_empty());
    }

    fn arrow(points: &[(f32, f32)], text: &str) -> Element {
        let mut e = el(ElementKind::Arrow, Transform::default());
        e.points = points.iter().map(|&(x, y)| Point { x, y }).collect();
        e.text = text.into();
        e
    }

    /// The gap a default-width (2) arrow keeps: 6 plus half the stroke.
    const GAP: f32 = ARROW_LABEL_GAP + 1.0;

    /// How far the box is from the line through `a` and `b`, all of it on one side.
    fn clearance(l: &ArrowLabel, a: (f32, f32), b: (f32, f32)) -> f32 {
        let len = (b.0 - a.0).hypot(b.1 - a.1);
        let (nx, ny) = (-(b.1 - a.1) / len, (b.0 - a.0) / len);
        let (o, s) = (l.origin, l.size);
        let d = [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)]
            .map(|(x, y)| (o.x + x * s.x - a.0) * nx + (o.y + y * s.y - a.1) * ny);
        assert!(d.iter().all(|v| *v > 0.0) || d.iter().all(|v| *v < 0.0), "the box crosses the line");
        d.iter().fold(f32::INFINITY, |m, v| m.min(v.abs()))
    }

    fn centre(l: &ArrowLabel) -> (f32, f32) {
        (l.origin.x + l.size.x / 2.0, l.origin.y + l.size.y / 2.0)
    }

    #[track_caller]
    fn near(a: f32, b: f32) {
        assert!((a - b).abs() < 1e-2, "{a} != {b}");
    }

    use LabelAlign::{End, Middle, Start};

    #[test]
    fn labels_sit_above_horizontal_and_right_of_vertical_segments_either_way_round() {
        for pts in [[(0.0, 0.0), (300.0, 0.0)], [(300.0, 0.0), (0.0, 0.0)]] {
            let l = arrow_label(&arrow(&pts, "no")).unwrap();
            near(clearance(&l, pts[0], pts[1]), GAP);
            near(centre(&l).0, 150.0);
            near(l.origin.y + l.size.y, -GAP);
            assert_eq!((l.align_x, l.align_y), (Middle, End));
            assert_eq!((l.size.y, l.lines.clone()), (25.0, vec!["no".to_string()]));
        }
        for pts in [[(0.0, 0.0), (0.0, 300.0)], [(0.0, 300.0), (0.0, 0.0)]] {
            let l = arrow_label(&arrow(&pts, "yes")).unwrap();
            near(l.origin.x, GAP);
            near(centre(&l).1, 150.0);
            assert_eq!((l.align_x, l.align_y), (Start, Middle));
        }
    }

    #[test]
    fn sloped_segments_use_the_upper_side_aligned_to_the_nearest_corner() {
        let down = [(0.0, 0.0), (300.0, 200.0)];
        let l = arrow_label(&arrow(&down, "label")).unwrap();
        near(clearance(&l, down[0], down[1]), GAP);
        assert!(centre(&l).1 < 100.0 && centre(&l).0 > 150.0);
        assert_eq!((l.align_x, l.align_y), (Start, End));
        let up = [(0.0, 200.0), (300.0, 0.0)];
        let l = arrow_label(&arrow(&up, "label")).unwrap();
        near(clearance(&l, up[0], up[1]), GAP);
        assert!(centre(&l).1 < 100.0 && centre(&l).0 < 150.0);
        assert_eq!((l.align_x, l.align_y), (End, End));
    }

    #[test]
    fn within_a_degree_of_vertical_counts_as_vertical_and_a_zero_length_arrow_as_horizontal() {
        // tan 0.9° ≈ 0.0157, tan 2° ≈ 0.035.
        let l = arrow_label(&arrow(&[(0.0, 0.0), (4.7, 300.0)], "x")).unwrap();
        assert_eq!((l.align_x, l.align_y), (Start, Middle));
        near(clearance(&l, (0.0, 0.0), (4.7, 300.0)), GAP);
        let l = arrow_label(&arrow(&[(0.0, 0.0), (10.5, 300.0)], "x")).unwrap();
        assert_eq!(l.align_y, End, "sloped");
        let l = arrow_label(&arrow(&[(50.0, 50.0), (50.0, 50.0)], "dot")).unwrap();
        assert_eq!((l.align_x, l.align_y), (Middle, End));
        near(centre(&l).0, 50.0);
        near(l.origin.y + l.size.y, 50.0 - GAP);
    }

    #[test]
    fn labels_take_the_longest_segment_and_ties_the_one_nearest_the_middle() {
        let bends = [(0.0, 0.0), (40.0, 0.0), (40.0, 200.0), (100.0, 200.0), (100.0, 260.0)];
        let l = arrow_label(&arrow(&bends, "x")).unwrap();
        near(l.origin.x, 40.0 + GAP);
        near(centre(&l).1, 100.0);
        // Two equally long, as near the middle as each other: the earlier one.
        let l = arrow_label(&arrow(&[(0.0, 0.0), (100.0, 0.0), (100.0, 100.0)], "x")).unwrap();
        near(centre(&l).0, 50.0);
        // Three: the middle one, though 0.4 shorter than the first.
        let l = arrow_label(&arrow(&[(0.0, 0.0), (100.4, 0.0), (100.4, 100.0), (200.4, 100.0)], "x")).unwrap();
        near(centre(&l).1, 50.0);
        // A very short arrow still shows the whole label, clear of it.
        let short = [(0.0, 0.0), (3.0, 0.0)];
        let l = arrow_label(&arrow(&short, "a long label")).unwrap();
        near(clearance(&l, short[0], short[1]), GAP);
        assert!(l.size.x > 100.0 && l.lines == ["a long label"]);
    }

    #[test]
    fn a_label_moves_to_the_other_side_only_when_that_one_is_clear() {
        // A tight U: the arms stand above the bottom, where the label would go.
        let u = [(0.0, -40.0), (0.0, 0.0), (60.0, 0.0), (60.0, -40.0)];
        let l = arrow_label(&arrow(&u, "hello world")).unwrap();
        near(l.origin.y, GAP);
        assert_eq!(l.align_y, Start);
        // Arms on both sides: it stays above.
        let z = [(0.0, -40.0), (0.0, 0.0), (60.0, 0.0), (60.0, 40.0)];
        let l = arrow_label(&arrow(&z, "hello world")).unwrap();
        near(l.origin.y + l.size.y, -GAP);
    }

    #[test]
    fn labels_wrap_at_200_units_keeping_typed_breaks() {
        let l = arrow_label(&arrow(&[(0.0, 0.0), (300.0, 0.0)], "the quick brown fox jumps over the lazy dog\n\nend")).unwrap();
        assert!(l.lines.len() > 3 && l.size.x <= ARROW_LABEL_WRAP, "{:?}", l.lines);
        assert_eq!(l.lines[l.lines.len() - 2..], ["".to_string(), "end".to_string()]);
        near(l.size.y, l.lines.len() as f32 * 25.0);
        let l = arrow_label(&arrow(&[(0.0, 0.0), (300.0, 0.0)], &"W".repeat(30))).unwrap();
        assert!(l.lines.len() > 2 && l.size.x <= ARROW_LABEL_WRAP);
        assert_eq!(l.lines.concat(), "W".repeat(30));
    }

    #[test]
    fn blank_text_has_a_one_line_box_but_no_effect_on_bounds() {
        let plain = arrow(&[(0.0, 0.0), (300.0, 0.0)], "");
        let (_, size) = label_box(&plain).unwrap();
        assert_eq!(size.y, 25.0);
        let blank = arrow(&[(0.0, 0.0), (300.0, 0.0)], " \n ");
        assert_eq!(plain.bounds(), blank.bounds());
        let labelled = arrow(&[(0.0, 0.0), (0.0, 300.0)], "sideways");
        let (o, s) = label_box(&labelled).unwrap();
        near(labelled.bounds().1.x, o.x + s.x);
        let mut line = labelled.clone();
        line.kind = ElementKind::Line;
        assert!(label_box(&line).is_none() && arrow_label(&line).is_none());
        assert!(!ElementKind::Arrow.has_label());
    }
}
