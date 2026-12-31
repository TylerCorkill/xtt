//! Element geometry shared by client (hit-testing, culling, tools) and server (export).

use crate::{Arrowhead, Arrowheads, Element, ElementKind, Point, Routing};
use std::borrow::Cow;

/// Extra padding around arrows for the arrowhead (world units, plus a stroke-width multiple).
/// This is the open arrow's; [`head_pad`] depends on the head.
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

// ---------------------------------------------------------------------------------------------
// Arrowheads
// ---------------------------------------------------------------------------------------------
//
// Every head's geometry, for the board and thumbnails. The ten UML and database heads are
// tabled at stroke width 2, with the tip at (0, 0) and the arrow pointing along +x; every size
// and distance scales by [`head_scale`]. See DESIGN.md "Arrowheads".

/// A head as drawn at width 2, in the tip's frame.
struct Table {
    lines: &'static [&'static [(f32, f32)]],
    /// Closed outline (triangles and diamonds).
    outline: &'static [(f32, f32)],
    /// Centre's x and radius of a circle on the axis.
    circle: Option<(f32, f32)>,
    filled: bool,
    /// Full length back from the tip.
    length: f32,
    /// How far from the tip the arrow's line stops.
    stop: f32,
    /// Stretch of the line, as distances from the tip, left out where a circle sits.
    gap: Option<(f32, f32)>,
    /// Half the height across the line.
    half: f32,
}

const EMPTY: Table = Table {
    lines: &[],
    outline: &[],
    circle: None,
    filled: false,
    length: 0.0,
    stop: 0.0,
    gap: None,
    half: 0.0,
};

const TRIANGLE: &[(f32, f32)] = &[(-14.0, -8.0), (0.0, 0.0), (-14.0, 8.0)];
const OPEN_TRIANGLE: &[(f32, f32)] = &[(-15.0, -9.0), (-1.0, 0.0), (-15.0, 9.0)];
const DIAMOND: &[(f32, f32)] = &[(-24.0, 0.0), (-12.0, -7.0), (0.0, 0.0), (-12.0, 7.0)];
const OPEN_DIAMOND: &[(f32, f32)] = &[(-25.0, 0.0), (-13.0, -7.0), (-1.0, 0.0), (-13.0, 7.0)];
const FOOT: &[(f32, f32)] = &[(0.0, -9.0), (-14.0, 0.0), (0.0, 9.0)];

/// The table of a new head; `None` for no head and the open arrow, which follow the arrow's
/// own rules ([`open_arrowhead`]).
fn table(head: Arrowhead) -> Option<Table> {
    Some(match head {
        Arrowhead::None | Arrowhead::Arrow => return None,
        Arrowhead::FilledTriangle => {
            Table { outline: TRIANGLE, filled: true, length: 14.0, stop: 13.0, half: 8.0, ..EMPTY }
        }
        Arrowhead::OpenTriangle => Table { outline: OPEN_TRIANGLE, length: 15.0, stop: 15.0, half: 9.0, ..EMPTY },
        Arrowhead::FilledDiamond => {
            Table { outline: DIAMOND, filled: true, length: 24.0, stop: 23.0, half: 7.0, ..EMPTY }
        }
        Arrowhead::OpenDiamond => Table { outline: OPEN_DIAMOND, length: 25.0, stop: 25.0, half: 7.0, ..EMPTY },
        Arrowhead::Circle => Table { circle: Some((-7.0, 6.0)), length: 13.0, stop: 13.0, half: 6.0, ..EMPTY },
        Arrowhead::Bar => Table { lines: &[&[(-9.0, -8.0), (-9.0, 8.0)]], length: 9.0, half: 8.0, ..EMPTY },
        Arrowhead::ExactlyOne => Table {
            lines: &[&[(-8.0, -8.0), (-8.0, 8.0)], &[(-15.0, -8.0), (-15.0, 8.0)]],
            length: 15.0,
            half: 8.0,
            ..EMPTY
        },
        Arrowhead::ZeroOrOne => Table {
            lines: &[&[(-8.0, -8.0), (-8.0, 8.0)]],
            circle: Some((-19.0, 6.0)),
            length: 25.0,
            gap: Some((13.0, 25.0)),
            half: 8.0,
            ..EMPTY
        },
        Arrowhead::OneOrMany => {
            Table { lines: &[FOOT, &[(-20.0, -8.0), (-20.0, 8.0)]], length: 20.0, half: 9.0, ..EMPTY }
        }
        Arrowhead::ZeroOrMany => Table {
            lines: &[FOOT],
            circle: Some((-20.0, 6.0)),
            length: 26.0,
            gap: Some((14.0, 26.0)),
            half: 9.0,
            ..EMPTY
        },
    })
}

/// How much a new head is scaled at a stroke width: 1 at width 2.
pub fn head_scale(stroke_width: f32) -> f32 {
    (4.0 * stroke_width + 8.0) / 16.0
}

/// A head's full-size length back from the tip, for keeping things (labels) clear of it.
/// The open arrow's is its length on a long segment.
pub fn head_length(head: Arrowhead, stroke_width: f32) -> f32 {
    match table(head) {
        Some(t) => t.length * head_scale(stroke_width),
        None if head == Arrowhead::Arrow => 4.0 * stroke_width + 8.0,
        None => 0.0,
    }
}

/// Padding kept around an arrow's points for `head`, beyond half the stroke. A new head lies
/// along its segment, so this covers its height, and what overhangs a segment too short for
/// it even at half size.
pub fn head_pad(head: Arrowhead, stroke_width: f32) -> f32 {
    let open = arrowhead_pad(stroke_width);
    table(head).map_or(open, |t| open.max(t.half.max(t.length * 0.5) * head_scale(stroke_width)))
}

/// A head placed on an arrow, in the frame of the points it was made from.
#[derive(Clone, Debug, PartialEq)]
pub struct Head {
    pub kind: Arrowhead,
    pub tip: Point,
    /// Open strokes, drawn solid with round caps and joins.
    pub lines: Vec<Vec<Point>>,
    /// Closed outline of a triangle or diamond; empty otherwise.
    pub outline: Vec<Point>,
    /// Centre and radius.
    pub circle: Option<(Point, f32)>,
    /// Fill `outline` as well as stroking it.
    pub filled: bool,
    /// Scaled length back from the tip; 0 for the open arrow.
    pub length: f32,
    /// How far from the tip the line stops.
    pub stop: f32,
    /// Distances from the tip between which the line is left out.
    pub gap: Option<(f32, f32)>,
}

impl Head {
    /// Whether this is one of the ten heads that trim the line and keep it solid.
    pub fn is_new(&self) -> bool {
        self.kind != Arrowhead::Arrow
    }
}

/// `head` with its tip at `tip`, pointing away from `from`, scaled by `scale`. `None` for no
/// head and the open arrow, or when `from` is the tip.
pub fn head_shape(head: Arrowhead, tip: Point, from: Point, scale: f32) -> Option<Head> {
    let t = table(head)?;
    if distance(from, tip) <= SAME_POINT {
        return None;
    }
    let u = unit(from, tip);
    let at = |&(x, y): &(f32, f32)| Point {
        x: tip.x + (u.x * x - u.y * y) * scale,
        y: tip.y + (u.y * x + u.x * y) * scale,
    };
    Some(Head {
        kind: head,
        tip,
        lines: t.lines.iter().map(|l| l.iter().map(at).collect()).collect(),
        outline: t.outline.iter().map(at).collect(),
        circle: t.circle.map(|(x, r)| (at(&(x, 0.0)), r * scale)),
        filled: t.filled,
        length: t.length * scale,
        stop: t.stop * scale,
        gap: t.gap.map(|(a, b)| (a * scale, b * scale)),
    })
}

/// The open arrow's two lines ending at `tip`, pointing along `from → tip`, on a segment
/// `seg_len` long.
pub fn open_arrowhead(from: Point, tip: Point, stroke_width: f32, seg_len: f32) -> Option<[Point; 3]> {
    let d = ((from.x - tip.x).powi(2) + (from.y - tip.y).powi(2)).sqrt();
    if d < 1e-4 {
        return None;
    }
    let (ux, uy) = ((tip.x - from.x) / d, (tip.y - from.y) / d);
    let len = (4.0 * stroke_width + 8.0).min(seg_len * 0.6).max(stroke_width * 2.0);
    let ang = 0.45f32; // ~26°
    let (s, c) = ang.sin_cos();
    let rot = |x: f32, y: f32, s: f32| Point { x: tip.x - len * (x * c - y * s), y: tip.y - len * (x * s + y * c) };
    Some([rot(ux, uy, s), tip, rot(ux, uy, -s)])
}

/// The open arrow at the last of `pts`.
fn open_head(pts: &[Point], elbow: bool, stroke_width: f32) -> Option<Head> {
    let len = |a: Point, b: Point| ((a.x - b.x).powi(2) + (a.y - b.y).powi(2)).sqrt();
    let [.., before, tip] = *pts else { return None };
    // Use the last point that's meaningfully far from the tip for direction. An elbow head
    // follows its end segment however short.
    let near = if elbow { 0.0 } else { stroke_width };
    let from = pts.iter().rev().skip(1).find(|p| len(**p, tip) > near).copied().unwrap_or(pts[0]);
    let lines = open_arrowhead(from, tip, stroke_width, len(before, tip).max(len(from, tip)))?;
    Some(Head {
        kind: Arrowhead::Arrow,
        tip,
        lines: vec![lines.to_vec()],
        outline: Vec::new(),
        circle: None,
        filled: false,
        length: 0.0,
        stop: 0.0,
        gap: None,
    })
}

/// The heads of an arrow through the saved points `pts` (never the rounded line), as
/// `[start, end]`. A new head points along the segment at its end, and shrinks to fit it,
/// down to half size; two heads on one segment get half of it each.
pub fn arrow_heads(pts: &[Point], elbow: bool, heads: Arrowheads, stroke_width: f32) -> [Option<Head>; 2] {
    if pts.len() < 2 {
        return [None, None];
    }
    let turns = corners(pts);
    // The open arrow reads an elbow's corners, a straight arrow's points.
    let aim: &[Point] = if elbow { &turns } else { pts };
    let shared = turns.len() == 2 && heads.start != Arrowhead::None && heads.end != Arrowhead::None;
    let place = |kind: Arrowhead, start: bool| -> Option<Head> {
        if kind == Arrowhead::None {
            return None;
        }
        if kind == Arrowhead::Arrow {
            return if start {
                let rev: Vec<Point> = aim.iter().rev().copied().collect();
                open_head(&rev, elbow, stroke_width)
            } else {
                open_head(aim, elbow, stroke_width)
            };
        }
        let n = turns.len();
        if n < 2 {
            return None;
        }
        let (tip, from) = if start { (turns[0], turns[1]) } else { (turns[n - 1], turns[n - 2]) };
        let room = distance(from, tip) * if shared { 0.5 } else { 1.0 };
        let full = head_scale(stroke_width);
        let fit = (room / (table(kind)?.length * full)).clamp(0.5, 1.0);
        head_shape(kind, tip, from, full * fit)
    };
    [place(heads.start, true), place(heads.end, false)]
}

/// A stretch of an arrow's line, as [`arrow_line`] cuts it up.
#[derive(Clone, Debug, PartialEq)]
pub struct LinePart {
    pub pts: Vec<Point>,
    /// Drawn without dashes: it's under a new head.
    pub solid: bool,
    /// Whether each end is an end of the arrow (round cap) rather than a cut (butt cap).
    pub caps: (bool, bool),
}

/// The part of `path` between arc lengths `a` and `b`.
fn slice(path: &[Point], a: f32, b: f32) -> Vec<Point> {
    let mut out = Vec::new();
    let mut s = 0.0;
    for w in path.windows(2) {
        let l = distance(w[0], w[1]);
        let at = |d: f32| {
            let t = if l > 0.0 { ((d - s) / l).clamp(0.0, 1.0) } else { 0.0 };
            Point { x: w[0].x + (w[1].x - w[0].x) * t, y: w[0].y + (w[1].y - w[0].y) * t }
        };
        if s + l > a && s < b {
            if out.is_empty() {
                out.push(at(a));
            }
            out.push(if s + l <= b { w[1] } else { at(b) });
        }
        s += l;
    }
    out
}

/// The arrow's line along `path` (its drawn path), given its `heads`: stopped short of the new
/// heads' outlines and gapped where their circles sit, measured along the path, so a trim can
/// run past a bend. Nothing is left when the two trims meet. With `split` (dashed and dotted
/// arrows), the stretches under new heads come out as solid parts of their own, each running a
/// little past its head so the dashes can't leave it floating. Without new heads it's the
/// whole path.
pub fn arrow_line(path: &[Point], heads: &[Option<Head>; 2], stroke_width: f32, split: bool) -> Vec<LinePart> {
    let new: [Option<&Head>; 2] = [0, 1].map(|i| heads[i].as_ref().filter(|h| h.is_new()));
    if new.iter().all(Option::is_none) {
        return vec![LinePart { pts: path.to_vec(), solid: false, caps: (true, true) }];
    }
    let total: f32 = path.windows(2).map(|w| distance(w[0], w[1])).sum();
    let half = stroke_width / 2.0;
    // Per end, as distances from its tip: the cut, the gap and the end of the solid stretch.
    let [start, end] = new.map(|h| {
        let Some(h) = h else { return (0.0, None, 0.0) };
        // A closed head is met at the outer edge of its outline.
        let cut = if h.stop > 0.0 { h.length + half } else { 0.0 };
        let gap = h.gap.map(|(a, b)| (a - half, b + half));
        let solid = (h.length + half).max(gap.map_or(0.0, |g| g.1)) + 2.0 * stroke_width;
        (cut, gap, solid)
    });
    let mut visible = vec![(start.0, total - end.0)];
    let gaps = [start.1, end.1.map(|(a, b)| (total - b, total - a))];
    for (a, b) in gaps.into_iter().flatten() {
        visible = visible.into_iter().flat_map(|(x, y)| [(x, y.min(a)), (x.max(b), y)]).collect();
    }
    // Where solid and dashed stretches meet.
    let (lead, tail) = (start.2, total - end.2);
    let mut out = Vec::new();
    for (a, b) in visible.into_iter().filter(|(a, b)| b - a > SAME_POINT) {
        let mut marks = vec![a, b];
        if split {
            marks.extend([lead, tail].into_iter().filter(|m| *m > a && *m < b));
            marks.sort_by(f32::total_cmp);
        }
        for w in marks.windows(2) {
            let mid = (w[0] + w[1]) * 0.5;
            let solid = split && (mid < lead || mid > tail);
            let pts = slice(path, w[0], w[1]);
            if pts.len() >= 2 {
                out.push(LinePart { pts, solid, caps: (w[0] <= 0.0, w[1] >= total - SAME_POINT) });
            }
        }
    }
    out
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

/// World-space box a shape's label wraps and centers in: `(top_left, size)`, unrotated and
/// centred on the shape (the label stays upright when the shape rotates). Ellipses and
/// diamonds use a rectangle inscribed in them. `None` for kinds without labels.
pub fn label_box(el: &Element) -> Option<(Point, Point)> {
    if !el.kind.has_label() {
        return None;
    }
    let t = &el.transform;
    let (w, h) = (t.w.abs(), t.h.abs());
    let (fw, fh) = label_fractions(el.kind);
    let inset = 2.0 * LABEL_PADDING + el.stroke_width.max(0.0);
    let size = Point { x: (w * fw - inset).max(1.0), y: (h * fh - inset).max(1.0) };
    let c = el.center();
    Some((Point { x: c.x - size.x / 2.0, y: c.y - size.y / 2.0 }, size))
}

/// Shape height whose [`label_box`] is `label_h` tall (the inverse of its height rule).
pub fn height_for_label(el: &Element, label_h: f32) -> f32 {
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
            ElementKind::Arrow => {
                sw / 2.0 + head_pad(self.arrowheads.start, sw).max(head_pad(self.arrowheads.end, sw))
            }
            ElementKind::Text => 0.0,
            _ => sw / 2.0,
        }
    }

    /// World-space axis-aligned bounding box `(min, max)` including rotation and stroke.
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
        (Point { x: min.x - pad, y: min.y - pad }, Point { x: max.x + pad, y: max.y + pad })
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

    fn pt(x: f32, y: f32) -> Point {
        Point { x, y }
    }

    /// The ten new heads.
    fn new_heads() -> &'static [Arrowhead] {
        &Arrowhead::ALL[2..]
    }

    fn close(got: &[Point], want: &[(f32, f32)]) {
        assert_eq!(got.len(), want.len(), "{got:?} {want:?}");
        for (g, w) in got.iter().zip(want) {
            assert!(distance(*g, pt(w.0, w.1)) < 1e-3, "{got:?} {want:?}");
        }
    }

    /// The mock's table, at width 2 with the tip at (0, 0) and the arrow pointing right.
    #[test]
    fn head_shapes_match_the_table() {
        use Arrowhead::{
            Arrow, Bar, Circle, ExactlyOne, FilledDiamond, FilledTriangle, OneOrMany, OpenDiamond, OpenTriangle,
            ZeroOrMany, ZeroOrOne,
        };
        let shape = |h| head_shape(h, pt(0.0, 0.0), pt(-100.0, 0.0), head_scale(2.0)).unwrap();
        type Row = (Arrowhead, &'static [(f32, f32)], &'static [&'static [(f32, f32)]], Option<(f32, f32)>, f32, Option<(f32, f32)>);
        let rows: [Row; 10] = [
            (FilledTriangle, &[(-14.0, -8.0), (0.0, 0.0), (-14.0, 8.0)], &[], None, 13.0, None),
            (OpenTriangle, &[(-15.0, -9.0), (-1.0, 0.0), (-15.0, 9.0)], &[], None, 15.0, None),
            (FilledDiamond, &[(-24.0, 0.0), (-12.0, -7.0), (0.0, 0.0), (-12.0, 7.0)], &[], None, 23.0, None),
            (OpenDiamond, &[(-25.0, 0.0), (-13.0, -7.0), (-1.0, 0.0), (-13.0, 7.0)], &[], None, 25.0, None),
            (Circle, &[], &[], Some((-7.0, 6.0)), 13.0, None),
            (Bar, &[], &[&[(-9.0, -8.0), (-9.0, 8.0)]], None, 0.0, None),
            (ExactlyOne, &[], &[&[(-8.0, -8.0), (-8.0, 8.0)], &[(-15.0, -8.0), (-15.0, 8.0)]], None, 0.0, None),
            (ZeroOrOne, &[], &[&[(-8.0, -8.0), (-8.0, 8.0)]], Some((-19.0, 6.0)), 0.0, Some((13.0, 25.0))),
            (
                OneOrMany,
                &[],
                &[&[(0.0, -9.0), (-14.0, 0.0), (0.0, 9.0)], &[(-20.0, -8.0), (-20.0, 8.0)]],
                None,
                0.0,
                None,
            ),
            (ZeroOrMany, &[], &[&[(0.0, -9.0), (-14.0, 0.0), (0.0, 9.0)]], Some((-20.0, 6.0)), 0.0, Some((14.0, 26.0))),
        ];
        for (kind, outline, lines, circle, stop, gap) in rows {
            let h = shape(kind);
            close(&h.outline, outline);
            assert_eq!(h.lines.len(), lines.len(), "{kind:?}");
            for (got, want) in h.lines.iter().zip(lines) {
                close(got, want);
            }
            assert_eq!(h.circle, circle.map(|(x, r)| (pt(x, 0.0), r)), "{kind:?}");
            assert_eq!((h.stop, h.gap), (stop, gap), "{kind:?}");
            assert_eq!(h.filled, matches!(kind, FilledTriangle | FilledDiamond), "{kind:?}");
        }
        assert!(head_shape(Arrowhead::None, pt(0.0, 0.0), pt(-1.0, 0.0), 1.0).is_none());
        assert!(head_shape(Arrow, pt(0.0, 0.0), pt(-1.0, 0.0), 1.0).is_none());
        assert!(head_shape(Bar, pt(0.0, 0.0), pt(0.0, 0.0), 1.0).is_none());
    }

    #[test]
    fn sizes_and_stops_scale_with_the_width() {
        for width in [1.0, 4.0] {
            let k = (4.0 * width + 8.0) / 16.0;
            for &kind in new_heads() {
                let base = head_shape(kind, pt(0.0, 0.0), pt(-1.0, 0.0), 1.0).unwrap();
                let [_, end] = arrow_heads(&[pt(-500.0, 0.0), pt(0.0, 0.0)], false, Arrowheads { start: Arrowhead::None, end: kind }, width);
                let end = end.unwrap();
                let scaled = |p: &Point| (p.x * k, p.y * k);
                close(&end.outline, &base.outline.iter().map(scaled).collect::<Vec<_>>());
                for (got, want) in end.lines.iter().zip(&base.lines) {
                    close(got, &want.iter().map(scaled).collect::<Vec<_>>());
                }
                if let (Some((c, r)), Some((c0, r0))) = (end.circle, base.circle) {
                    assert!((c.x - c0.x * k).abs() < 1e-3 && (r - r0 * k).abs() < 1e-3);
                }
                assert!((end.stop - base.stop * k).abs() < 1e-3 && (end.length - base.length * k).abs() < 1e-3);
                assert_eq!(end.gap, base.gap.map(|(a, b)| (a * k, b * k)));
                assert!((head_length(kind, width) - end.length).abs() < 1e-3);
            }
        }
    }

    /// Where a head's furthest-back point is, from its tip, as a vector.
    fn back(h: &Head) -> Point {
        let circle = h.circle.map(|c| c.0);
        let far = h.lines.iter().flatten().chain(&h.outline).copied().chain(circle);
        let far = far.max_by(|a, b| distance(*a, h.tip).total_cmp(&distance(*b, h.tip))).unwrap();
        unit(h.tip, far)
    }

    #[test]
    fn each_end_points_along_its_own_segment() {
        let heads = Arrowheads { start: Arrowhead::FilledTriangle, end: Arrowhead::Circle };
        // A straight diagonal arrow.
        let [a, b] = arrow_heads(&[pt(0.0, 0.0), pt(100.0, 100.0)], false, heads, 2.0);
        let (a, b) = (a.unwrap(), b.unwrap());
        assert_eq!((a.tip, b.tip), (pt(0.0, 0.0), pt(100.0, 100.0)));
        assert!(b.circle.unwrap().0.x < 100.0 && b.circle.unwrap().0.y < 100.0);
        assert!(a.outline[0].x + a.outline[2].x > 0.0 && a.outline[0].y + a.outline[2].y > 0.0);
        // A real elbow with rounded bends, and repeated points at its ends: the start runs
        // down, the end runs right.
        let pts = [pt(0.0, 0.0), pt(0.0, 0.0), pt(0.0, 100.0), pt(100.0, 100.0), pt(100.0, 200.0), pt(200.0, 200.0), pt(200.0, 200.0)];
        let [a, b] = arrow_heads(&pts, true, heads, 2.0);
        let (a, b) = (a.unwrap(), b.unwrap());
        let mid = |p: Point, q: Point| pt((p.x + q.x) / 2.0, (p.y + q.y) / 2.0);
        assert!(distance(mid(a.outline[0], a.outline[2]), pt(0.0, 14.0)) < 1e-3, "{:?}", a.outline);
        assert!(distance(b.circle.unwrap().0, pt(193.0, 200.0)) < 1e-3);
        for &kind in new_heads() {
            let [a, b] = arrow_heads(&pts, true, Arrowheads { start: kind, end: kind }, 2.0);
            for (h, along) in [(a.unwrap(), pt(0.0, 1.0)), (b.unwrap(), pt(-1.0, 0.0))] {
                let v = back(&h);
                assert!(v.x * along.x + v.y * along.y > 0.6, "{kind:?} {v:?}");
            }
        }
    }

    fn line_of(pts: &[Point], heads: Arrowheads, split: bool) -> Vec<LinePart> {
        let drawn = round_corners(pts, ELBOW_RADIUS, 0.01);
        arrow_line(&drawn, &arrow_heads(pts, true, heads, 2.0), 2.0, split)
    }

    #[test]
    fn a_head_shrinks_to_a_short_segment_down_to_half_size() {
        let end = |len: f32| {
            let heads = Arrowheads { start: Arrowhead::None, end: Arrowhead::FilledDiamond };
            arrow_heads(&[pt(0.0, 0.0), pt(len, 0.0)], false, heads, 2.0)[1].take().unwrap()
        };
        assert_eq!((end(100.0).length, end(100.0).stop), (24.0, 23.0));
        assert_eq!((end(18.0).length, end(18.0).stop), (18.0, 23.0 * 0.75));
        assert_eq!((end(4.0).length, end(4.0).stop), (12.0, 11.5));
        // Two heads on one segment get half each.
        let both = Arrowheads { start: Arrowhead::FilledDiamond, end: Arrowhead::FilledDiamond };
        let two = |len: f32| arrow_heads(&[pt(0.0, 0.0), pt(len, 0.0)], false, both, 2.0);
        for h in two(36.0) {
            assert_eq!(h.unwrap().length, 18.0);
        }
        for h in two(10.0) {
            assert_eq!(h.unwrap().length, 12.0);
        }
        // Also when the other end is the open arrow.
        let mixed = Arrowheads { start: Arrowhead::Arrow, end: Arrowhead::FilledDiamond };
        assert_eq!(arrow_heads(&[pt(0.0, 0.0), pt(36.0, 0.0)], false, mixed, 2.0)[1].as_ref().unwrap().length, 18.0);
    }

    #[test]
    fn the_line_is_trimmed_past_a_bend_and_goes_when_the_trims_meet() {
        let end = |kind| Arrowheads { start: Arrowhead::None, end: kind };
        // The last segment is 6 long, the trim 13 (half-size diamond: 12 + 1).
        let pts = [pt(0.0, 0.0), pt(100.0, 0.0), pt(100.0, 6.0)];
        let parts = line_of(&pts, end(Arrowhead::FilledDiamond), false);
        assert_eq!(parts.len(), 1);
        let last = *parts[0].pts.last().unwrap();
        assert!(last.x < 100.0 && last.y < 3.0, "past the bend: {last:?}");
        assert_eq!(parts[0].caps, (true, false));
        // Both trims (filled triangles: 7.5 + 1 each on a half-size fit) meet on a short arrow.
        let both = Arrowheads { start: Arrowhead::FilledTriangle, end: Arrowhead::FilledTriangle };
        assert!(line_of(&[pt(0.0, 0.0), pt(15.0, 0.0)], both, false).is_empty());
        assert!(line_of(&[pt(0.0, 0.0), pt(15.0, 0.0)], both, true).is_empty());
        // No new head: the whole path, untouched.
        let whole = line_of(&pts, Arrowheads::BOTH, true);
        assert_eq!(whole, vec![LinePart { pts: round_corners(&pts, ELBOW_RADIUS, 0.01), solid: false, caps: (true, true) }]);
    }

    #[test]
    fn the_line_stops_and_gaps_for_each_head_and_stays_solid_under_it() {
        let spans = |kind, split| -> Vec<(f32, f32, bool)> {
            let heads = Arrowheads { start: Arrowhead::None, end: kind };
            line_of(&[pt(0.0, 0.0), pt(200.0, 0.0)], heads, split)
                .iter()
                .map(|p| (p.pts[0].x, p.pts[p.pts.len() - 1].x, p.solid))
                .collect()
        };
        // Outline edges: length + half the width; gaps widened by the same.
        assert_eq!(spans(Arrowhead::FilledTriangle, false), [(0.0, 185.0, false)]);
        assert_eq!(spans(Arrowhead::OpenDiamond, false), [(0.0, 174.0, false)]);
        assert_eq!(spans(Arrowhead::Bar, false), [(0.0, 200.0, false)]);
        assert_eq!(spans(Arrowhead::ZeroOrOne, false), [(0.0, 174.0, false), (188.0, 200.0, false)]);
        assert_eq!(spans(Arrowhead::ZeroOrMany, false), [(0.0, 173.0, false), (187.0, 200.0, false)]);
        assert_eq!(spans(Arrowhead::OneOrMany, true), [(0.0, 175.0, false), (175.0, 200.0, true)]);
        assert_eq!(spans(Arrowhead::ZeroOrOne, true), [(0.0, 170.0, false), (170.0, 174.0, true), (188.0, 200.0, true)]);
        assert_eq!(spans(Arrowhead::FilledTriangle, true), [(0.0, 181.0, false), (181.0, 185.0, true)]);
    }

    #[test]
    fn bounds_cover_new_heads_and_leave_old_ones_alone() {
        for width in [0.0, 1.0, 2.0, 4.0, 1000.0] {
            assert_eq!(head_pad(Arrowhead::None, width), 8.0 + 3.0 * width);
            assert_eq!(head_pad(Arrowhead::Arrow, width), 8.0 + 3.0 * width);
            for &kind in new_heads() {
                for len in [0.0, 3.0, 40.0, 5000.0] {
                    let mut e = el(ElementKind::Arrow, Transform { x: 0.0, y: 0.0, w: len, h: 0.0, rotation: 0.0 });
                    e.points = vec![pt(0.0, 0.0), pt(len, 0.0)];
                    e.stroke_width = width;
                    e.arrowheads = Arrowheads { start: kind, end: kind };
                    let (min, max) = e.bounds();
                    assert!([min.x, min.y, max.x, max.y].iter().all(|v| v.is_finite()), "{kind:?} {width}");
                    let heads = arrow_heads(&e.points, false, e.arrowheads, width.max(0.1));
                    for h in heads.iter().flatten() {
                        let circle = h.circle.map(|(c, r)| [pt(c.x - r, c.y - r), pt(c.x + r, c.y + r)]);
                        for p in h.lines.iter().flatten().chain(&h.outline).chain(circle.iter().flatten()) {
                            assert!(p.x.is_finite() && p.y.is_finite());
                            if width >= 1.0 {
                                assert!(p.x >= min.x && p.x <= max.x && p.y >= min.y && p.y <= max.y, "{kind:?} {width} {len} {p:?}");
                            }
                        }
                    }
                    let line = arrow_line(&e.points, &heads, width.max(0.1), true);
                    assert!(line.iter().flat_map(|p| &p.pts).all(|p| p.x.is_finite() && p.y.is_finite()));
                }
            }
        }
    }
}
