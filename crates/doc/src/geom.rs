//! Element geometry shared by client (hit-testing, culling, tools) and server (export).

use crate::shapes::{self, SectionLook, Band, Label, Rect, ShapeDef};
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
        if def.sections.is_some() {
            return Some(sections_box(el));
        }
        if let Some(cells) = def.cells {
            return cells_box(def, cells, el);
        }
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

/// Line height of text with sections, in font sizes (the renderer's and thumbnails').
pub const SECTION_LINE_HEIGHT: f32 = 1.25;
/// Space above and below each section's lines (world units).
pub const SECTION_PAD: f32 = 6.0;
/// How far below the top of its line an underline's middle is, and how thick it is, in font
/// sizes.
pub const UNDERLINE_OFFSET: f32 = 1.1;
pub const UNDERLINE_WIDTH: f32 = 1.0 / 16.0;

/// Whether `line` splits a text into sections: `---`, with or without trailing spaces.
pub fn is_divider(line: &str) -> bool {
    line.trim_end_matches(' ') == "---"
}

/// The lines of each section of `text`: at least one section, and each may have no lines.
pub fn split_sections(text: &str) -> Vec<Vec<&str>> {
    let mut sections = vec![Vec::new()];
    for line in text.split('\n') {
        if is_divider(line) {
            sections.push(Vec::new());
        } else if let Some(last) = sections.last_mut() {
            last.push(line);
        }
    }
    sections
}

/// One section of a [`SectionLayout`].
#[derive(Clone, Debug, PartialEq)]
pub struct TextSection<'a> {
    /// Never empty: an empty section is one blank line.
    pub lines: Vec<&'a str>,
    /// World y of the first line's top.
    pub top: f32,
    pub align: LabelAlign,
    /// Added to the anchor of a left-aligned section: past a table's key column.
    pub indent: f32,
    /// A table's key for each of `lines` (empty where a row has none); empty elsewhere.
    pub keys: Vec<&'a str>,
}

/// Where a shape with sections draws its text and dividers. Everything is upright, and what
/// falls outside `bx` is cut off.
#[derive(Clone, Debug, PartialEq)]
pub struct SectionLayout<'a> {
    /// The element's box.
    pub bx: Rect,
    /// Gap between the box's sides and the text.
    pub pad_x: f32,
    pub line_height: f32,
    /// Those that start inside the box.
    pub sections: Vec<TextSection<'a>>,
    /// World y of each divider inside the box: they span its full width.
    pub dividers: Vec<f32>,
    /// World x of a table's line between keys and names, which runs from the first divider
    /// to the bottom of the box.
    pub column: Option<f32>,
    /// The right and bottom edges of a fragment's operator tab, from the box's left edge to
    /// its top.
    pub tab: Option<[Point; 4]>,
}

impl SectionLayout<'_> {
    /// World x a line aligned `align` is anchored at: its left end, middle or right end.
    pub fn anchor_x(&self, align: LabelAlign) -> f32 {
        match align {
            LabelAlign::Start => self.bx.x + self.pad_x,
            LabelAlign::Middle => self.bx.x + self.bx.w / 2.0,
            LabelAlign::End => self.bx.x + self.bx.w - self.pad_x,
        }
    }

    /// Every straight line it draws besides the outline: the dividers, a table's column and
    /// a fragment's tab, each a polyline.
    pub fn rules(&self) -> Vec<Vec<Point>> {
        let (x0, x1) = (self.bx.x, self.bx.x + self.bx.w);
        let mut rules: Vec<Vec<Point>> =
            self.dividers.iter().map(|&y| vec![Point { x: x0, y }, Point { x: x1, y }]).collect();
        if let (Some(x), Some(&y)) = (self.column.filter(|x| *x < x1), self.dividers.first()) {
            rules.push(vec![Point { x, y }, Point { x, y: self.bx.y + self.bx.h }]);
        }
        rules
    }

    /// The fragment's tab, cut to the box: stroked solid, unlike its dividers.
    pub fn tab_rule(&self) -> Option<Vec<Point>> {
        let (x1, y1) = (self.bx.x + self.bx.w, self.bx.y + self.bx.h);
        self.tab.map(|t| t.iter().map(|p| Point { x: p.x.min(x1), y: p.y.min(y1) }).collect())
    }
}

/// A table's key column is this many font sizes wide.
pub const KEY_COLUMN: f32 = 3.2;
/// A composite state's title band is at least this tall.
pub const TITLE_BAND: f32 = 28.0;
/// A fragment's tab is at least this wide, and its slanted corner this big.
const TAB_WIDTH: f32 = 44.0;
const TAB_SLANT: f32 = 10.0;

/// A table row's key and name: `PK`, `FK` or `PK,FK` and a space puts that in the key column.
pub fn table_row(line: &str) -> (&str, &str) {
    ["PK,FK", "PK", "FK"]
        .iter()
        .find_map(|key| line.strip_prefix(key)?.strip_prefix(' ').map(|name| (&line[..key.len()], name)))
        .unwrap_or(("", line))
}

/// Whether blank lines at the end of `el`'s text are part of it (rows of a table, space in a
/// fragment), so that saving must not trim them.
pub fn keeps_blank_lines(el: &Element) -> bool {
    shapes::of(el).is_some_and(|d| matches!(d.section_look, SectionLook::Table | SectionLook::Fragment))
}

fn section_pad_x(el: &Element) -> f32 {
    LABEL_PADDING + el.stroke_width.max(0.0) / 2.0
}

/// The sections of a library shape that has them; `None` for any other element. Positions
/// come from line counts alone. A text without `---` is a title, centred in the box.
pub fn section_layout(el: &Element) -> Option<SectionLayout<'_>> {
    let def = shapes::of(el)?;
    let style = def.sections?;
    let t = &el.transform;
    let bx = Rect { x: t.x.min(t.x + t.w), y: t.y.min(t.y + t.h), w: t.w.abs(), h: t.h.abs() };
    let lh = el.font_size.max(0.1) * SECTION_LINE_HEIGHT;
    if ![bx.x, bx.y, bx.w, bx.h, lh].iter().all(|v| v.is_finite()) {
        return None;
    }
    let split = split_sections(&el.text);
    let title_only = split.len() == 1;
    let bottom = bx.y + bx.h;
    let fs = el.font_size.max(0.1);
    let look = def.section_look;
    let mut layout = SectionLayout {
        bx,
        pad_x: section_pad_x(el),
        line_height: lh,
        sections: Vec::new(),
        dividers: Vec::new(),
        column: (look == SectionLook::Table && !title_only).then_some(bx.x + KEY_COLUMN * fs),
        tab: None,
    };
    let mut y = bx.y;
    for (i, mut lines) in split.into_iter().enumerate() {
        if i > 0 {
            if y >= bottom {
                break;
            }
            layout.dividers.push(y);
        }
        if lines.is_empty() {
            lines.push("");
        }
        let block = lines.len() as f32 * lh;
        let banded = look == SectionLook::Banded && i == 0;
        let height = if banded { (block + 2.0 * SECTION_PAD).max(TITLE_BAND) } else { block + 2.0 * SECTION_PAD };
        let top = match look {
            _ if banded => y + (height - block) / 2.0,
            SectionLook::Fragment => y + SECTION_PAD,
            _ if title_only => bx.y + ((bx.h - block) / 2.0).max(0.0),
            _ => y + SECTION_PAD,
        };
        if look == SectionLook::Fragment && i == 0 {
            let right = bx.x + fragment_tab_width(el, lines[0]);
            let foot = bx.y + SECTION_PAD + lh;
            layout.tab = Some([
                Point { x: right, y: bx.y },
                Point { x: right, y: foot - TAB_SLANT },
                Point { x: right - TAB_SLANT, y: foot },
                Point { x: bx.x, y: foot },
            ]);
        }
        y += height;
        // A composite state has its band's divider whatever follows.
        if banded && title_only && y < bottom {
            layout.dividers.push(y);
        }
        if top < bottom {
            let align = if i == 0 { style.first } else { style.rest };
            let mut section = TextSection { lines, top, align, indent: 0.0, keys: Vec::new() };
            if i > 0 && layout.column.is_some() {
                section.indent = KEY_COLUMN * fs;
                (section.keys, section.lines) = section.lines.iter().map(|l| table_row(l)).unzip();
            }
            layout.sections.push(section);
        }
    }
    Some(layout)
}

/// The box that shows all of `el`'s sections whole, when its longest line is `widest` wide in
/// the board's font: `(width, height)`.
pub fn sections_size(el: &Element, widest: f32) -> Point {
    let lh = el.font_size.max(0.1) * SECTION_LINE_HEIGHT;
    let banded = shapes::of(el).is_some_and(|d| d.section_look == SectionLook::Banded);
    let height = split_sections(&el.text)
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let h = s.len().max(1) as f32 * lh + 2.0 * SECTION_PAD;
            if banded && i == 0 { h.max(TITLE_BAND) } else { h }
        })
        .sum();
    // The slack is for rounding when the line is drawn.
    Point { x: widest.max(0.0) + 2.0 * section_pad_x(el) + 1.0, y: height }
}

/// The width of a fragment's tab around its operator, by estimate.
fn fragment_tab_width(el: &Element, operator: &str) -> f32 {
    let op = text_width(operator) * el.font_size.max(0.1);
    (op + 2.0 * section_pad_x(el) + TAB_SLANT).max(TAB_WIDTH)
}

/// The strings `el`'s sections draw and how far from the left padding each starts, for
/// measuring how wide the box must be. `column` entries are a table's names.
pub fn section_lines(el: &Element) -> Vec<(&str, f32)> {
    let Some(def) = shapes::of(el) else { return Vec::new() };
    let split = split_sections(&el.text);
    let table = def.section_look == SectionLook::Table && split.len() > 1;
    let column = KEY_COLUMN * el.font_size.max(0.1);
    split
        .into_iter()
        .enumerate()
        .flat_map(|(i, lines)| {
            lines.into_iter().enumerate().map(move |(j, line)| match def.section_look {
                _ if table && i > 0 => (table_row(line).1, column),
                // The tab's slant follows the operator.
                SectionLook::Fragment if i == 0 && j == 0 => (line, TAB_SLANT),
                _ => (line, 0.0),
            })
        })
        .collect()
}

/// [`label_box`] of a shape with sections: the box less its padding, where the text is edited.
fn sections_box(el: &Element) -> (Point, Point) {
    let t = &el.transform;
    let pad = section_pad_x(el);
    let size = Point { x: (t.w.abs() - 2.0 * pad).max(1.0), y: (t.h.abs() - 2.0 * SECTION_PAD).max(1.0) };
    let origin = Point { x: t.x.min(t.x + t.w) + pad, y: t.y.min(t.y + t.h) + SECTION_PAD };
    (origin, size)
}

/// [`label_box`] of a shape with cells, where its text is edited: upright, centred on the
/// cells and as wide as the shape.
fn cells_box(def: &ShapeDef, cells: shapes::Cells, el: &Element) -> Option<(Point, Point)> {
    let t = Rect::from(&el.transform);
    let a = Rect { y: cells.area.y, h: cells.area.h, x: 0.0, w: def.width };
    let k = t.h.abs() / def.height;
    let area = Rect { x: t.x.min(t.x + t.w), y: t.y.min(t.y + t.h) + a.y * k, w: t.w.abs(), h: a.h * k };
    [area.x, area.y, area.w, area.h]
        .iter()
        .all(|v| v.is_finite())
        .then(|| upright(el, area, Point { x: area.w.max(1.0), y: area.h.max(1.0) }))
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

pub(crate) fn text_width(line: &str) -> f32 {
    line.chars().map(advance).sum()
}

/// `line` broken to at most `max` wide (in font sizes): between words, or within a word that
/// is wider than that on its own. Whitespace that would not fit is dropped.
fn wrap_line(line: &str, max: f32, out: &mut Vec<String>) {
    let mut current = String::new();
    let mut width = 0.0;
    // Whether `current` holds more than whitespace (a flag: rescanning it is quadratic).
    let mut has_word = false;
    for word in line.split_inclusive(' ') {
        if word.chars().all(char::is_whitespace) {
            let w = text_width(word);
            if width + w <= max {
                current.push_str(word);
                width += w;
            }
            continue;
        }
        let w = text_width(word.trim_end_matches(' '));
        if width + w > max {
            // Leading whitespace goes rather than making a line of its own.
            if has_word {
                out.push(current.trim_end().to_string());
            }
            current.clear();
            width = 0.0;
        }
        has_word = true;
        if width + w <= max {
            current.push_str(word);
            width += text_width(word);
            continue;
        }
        for c in word.chars() {
            if width + advance(c) > max && !current.is_empty() && c != ' ' {
                out.push(current.trim_end().to_string());
                current.clear();
                width = 0.0;
            }
            current.push(c);
            width += advance(c);
        }
    }
    out.push(current.trim_end().to_string());
}

/// `text` as lines about `max` font sizes wide, typed line breaks kept, never breaking a word:
/// a word wider than `max` widens the lines instead.
/// For text whose widths are only estimated, where a break inside a word may be a wrong one.
pub fn wrap_words(text: &str, max: f32) -> Vec<String> {
    wrap_text(text, text.split_whitespace().map(text_width).fold(max, f32::max))
}

/// `text` as lines at most `max` font sizes wide, typed line breaks kept.
fn wrap_text(text: &str, max: f32) -> Vec<String> {
    let mut lines = Vec::new();
    for line in text.split('\n') {
        wrap_line(line.trim_end_matches('\r'), max, &mut lines);
    }
    lines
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
        lines = wrap_text(&el.text, ARROW_LABEL_WRAP / fs);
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
    let drawn = arrow_heads(&path, el.routing == Routing::Elbow, el.arrowheads, sw);
    let [first, second] = drawn;
    let heads: Vec<Vec<Point>> = [
        (first, path.get(1), path.first()),
        (second, path.len().checked_sub(2).and_then(|i| path.get(i)), path.last()),
    ]
    .into_iter()
    .filter_map(|(head, from, tip)| {
        let head = head?;
        if head.is_new() { head_box(&head, *from?) } else { head_triangle(*from?, *tip?, sw).map(Vec::from) }
    })
    .collect();
    let clear = |origin: Point| {
        let near = Point { x: origin.x - sw / 2.0, y: origin.y - sw / 2.0 };
        let far = Point { x: origin.x + size.x + sw / 2.0, y: origin.y + size.y + sw / 2.0 };
        let segments = path.windows(2).enumerate().filter(|&(i, _)| i != longest);
        !segments.into_iter().any(|(_, w)| segment_in_box(w[0], w[1], near, far))
            && !heads.iter().any(|h| {
                let box_mid = Point { x: (near.x + far.x) / 2.0, y: (near.y + far.y) / 2.0 };
                point_in_polygon(box_mid, h) || (0..h.len()).any(|i| segment_in_box(h[i], h[(i + 1) % h.len()], near, far))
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

/// The area of a new head: the rectangle from its tip back its length, as wide as it is.
/// `from` is the other end of its segment.
fn head_box(head: &Head, from: Point) -> Option<Vec<Point>> {
    if distance(from, head.tip) <= SAME_POINT {
        return None;
    }
    let u = unit(from, head.tip);
    let off = |p: &Point| ((p.y - head.tip.y) * u.x - (p.x - head.tip.x) * u.y).abs();
    let points = head.outline.iter().chain(head.lines.iter().flatten()).map(off);
    let half = points.chain(head.circle.map(|c| c.1)).fold(0.0, f32::max);
    let at = |back: f32, side: f32| Point {
        x: head.tip.x - u.x * back - u.y * side,
        y: head.tip.y - u.y * back + u.x * side,
    };
    Some(vec![at(0.0, half), at(head.length, half), at(head.length, -half), at(0.0, -half)])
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
            // A tight area takes no padding at all.
            let inset = if def.band == Band::Tight { 0.0 } else { 2.0 * LABEL_PADDING + sw };
            // A turned title is edited in an upright box as long as its band.
            if def.label_turned {
                return Some(upright(el, area, Point { x: (area.h - inset).max(1.0), y: area.w.max(1.0) }));
            }
            // A band has no padding above or below its one line.
            let inset_y = if def.band == Band::None { inset } else { 0.0 };
            let size = Point { x: (area.w - inset).max(1.0), y: (area.h - inset_y).max(1.0) };
            Some(upright(el, area, size))
        }
    }
}

/// An upright box of `size` centred where the centre of `area` turns to.
pub(crate) fn upright(el: &Element, area: Rect, size: Point) -> (Point, Point) {
    let mid = Point { x: area.x + area.w / 2.0, y: area.y + area.h / 2.0 };
    let mid = rotate(mid, el.center(), el.transform.rotation);
    (Point { x: mid.x - size.x / 2.0, y: mid.y - size.y / 2.0 }, size)
}

/// The whole label area of a library shape that can be clicked even when empty, because it is
/// outside the outline: upright like the text in it, `(top_left, size)`.
pub fn outside_label_area(el: &Element) -> Option<(Point, Point)> {
    let def = shapes::of(el).filter(|d| d.label_outside_outline)?;
    let area = def.label_area(Rect::from(&el.transform))?;
    Some(upright(el, area, Point { x: area.w, y: area.h }))
}

/// Whether world point `p` is on the title band of `el`, turned with it: false for a shape
/// without one.
pub fn on_title_band(el: &Element, p: Point) -> bool {
    let t = &el.transform;
    let Some(def) = shapes::of(el) else { return false };
    let Some(a) = def.title_band(Rect { x: 0.0, y: 0.0, w: t.w, h: t.h }) else { return false };
    let l = el.world_to_local(p);
    // The local point is from (x, y); the area from the normalised box's corner.
    let l = Point { x: l.x - t.w.min(0.0), y: l.y - t.h.min(0.0) };
    (a.x..=a.x + a.w).contains(&l.x) && (a.y..=a.y + a.h).contains(&l.y)
}

/// A fixed band's text as it is drawn: one line, typed line breaks as spaces.
pub fn one_line(text: &str) -> String {
    text.replace("\r\n", " ").replace(['\n', '\r'], " ")
}

/// The estimated width of a line of text, in font sizes.
pub fn estimated_width(line: &str) -> f32 {
    text_width(line)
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
/// library shape whose label doesn't size it (below, none, a band, an area that keeps its
/// height, or its own rule) keeps its height.
pub fn height_for_label(el: &Element, label_h: f32) -> f32 {
    if let Some(def) = shapes::of(el) {
        if def.sections.is_some() {
            return label_h + 2.0 * SECTION_PAD;
        }
        if def.cells.is_some() {
            return el.transform.h.abs();
        }
        let area_h = label_h + 2.0 * LABEL_PADDING + el.stroke_width.max(0.0);
        let sized = if def.own_label_sizing || def.band != Band::None { None } else { def.height_for_area(area_h) };
        return sized.unwrap_or(el.transform.h.abs());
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
            ElementKind::Arrow => {
                sw / 2.0 + head_pad(self.arrowheads.start, sw).max(head_pad(self.arrowheads.end, sw))
            }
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

    /// Zero-or-many reaches further back and to the side than the open arrow: a label that
    /// would sit on it goes to the other side.
    #[test]
    fn a_label_moves_to_the_side_clear_of_a_long_head() {
        // The arrow comes back down just right of the label of its long first segment, to a
        // head ending beside it: clear of the open arrow's wings (7 out), not of zero-or-many
        // (9 out).
        let (o, size) = label_box(&arrow(&[(0.0, 0.0), (200.0, 0.0)], "label")).unwrap();
        let x = o.x + size.x + 9.0;
        let mut e = arrow(&[(0.0, 0.0), (200.0, 0.0), (200.0, -100.0), (x, -100.0), (x, -20.0)], "label");
        e.arrowheads = Arrowheads { start: Arrowhead::None, end: Arrowhead::Arrow };
        assert!(arrow_label(&e).unwrap().origin.y < 0.0);
        e.arrowheads.end = Arrowhead::ZeroOrMany;
        let moved = arrow_label(&e).unwrap();
        assert!(moved.origin.y > 0.0, "{moved:?}");
    }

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
    fn whitespace_never_widens_a_label() {
        let lines = |text: &str| {
            let l = arrow_label(&arrow(&[(0.0, 0.0), (300.0, 0.0)], text)).unwrap();
            assert!(l.size.x <= ARROW_LABEL_WRAP, "{}", l.size.x);
            l.lines
        };
        let pad = " ".repeat(19_999);
        assert_eq!(lines(&format!("{pad}x")), ["x"]);
        assert_eq!(lines(&format!("a\n{pad}\nb")), ["a", "", "b"]);
        assert_eq!(lines(&format!("a{pad}b")), ["a", "b"]);
        assert_eq!(lines(&format!("{} x", "\t".repeat(500))), ["x"]);
        assert_eq!(lines("  x"), ["  x"], "indentation that fits stays");
        let long = lines(&format!("{pad}{}", "W".repeat(30)));
        assert_eq!(long.concat(), "W".repeat(30));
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

#[cfg(test)]
mod section_tests {
    use super::*;
    use crate::{ElementId, Transform};

    fn class(text: &str, w: f32, h: f32) -> Element {
        let mut e = Element::new(ElementId::new(), ElementKind::Shape);
        e.shape = "uml.class".into();
        e.transform = Transform { x: 10.0, y: 20.0, w, h, rotation: 0.0 };
        e.text = text.into();
        e.font_size = 20.0;
        e.stroke_width = 2.0;
        e
    }

    /// `(lines, top)` of each section, and the dividers.
    fn laid(e: &Element) -> (Vec<(Vec<String>, f32)>, Vec<f32>) {
        let l = section_layout(e).unwrap();
        let s = l.sections.iter().map(|s| (s.lines.iter().map(|l| l.to_string()).collect(), s.top)).collect();
        (s, l.dividers)
    }

    fn lines(e: &Element) -> Vec<Vec<String>> {
        laid(e).0.into_iter().map(|s| s.0).collect()
    }

    #[test]
    fn only_three_dashes_and_trailing_spaces_split() {
        for yes in ["---", "---  "] {
            assert!(is_divider(yes), "{yes:?}");
        }
        for no in ["----", " ---", "--- x", "--", "", "---x", "---\t"] {
            assert!(!is_divider(no), "{no:?}");
        }
    }

    #[test]
    fn one_two_three_and_more_sections() {
        // A title only: centred, no divider.
        let (s, d) = laid(&class("Order", 160.0, 112.0));
        assert_eq!((s.len(), s[0].1, d), (1, 20.0 + (112.0 - 25.0) / 2.0, vec![]));
        let (s, d) = laid(&class("Order\n---\nid", 160.0, 112.0));
        assert_eq!((s.len(), s[0].1, s[1].1, d), (2, 26.0, 63.0, vec![57.0]));
        let (s, d) = laid(&class("Order\n--- \nid\n---\nplace()", 160.0, 112.0));
        assert_eq!((s.len(), s[2].1, d), (3, 100.0, vec![57.0, 94.0]));
        let (s, d) = laid(&class("a\n---\nb\n---\nc\n---\nd\n---\ne", 160.0, 200.0));
        assert_eq!((s.len(), d.len()), (5, 4));
    }

    #[test]
    fn empty_leading_and_trailing_sections_are_a_blank_line() {
        let blank = vec![String::new()];
        let a = vec!["a".to_string()];
        assert_eq!(lines(&class("---\na", 100.0, 200.0)), [blank.clone(), a.clone()]);
        assert_eq!(lines(&class("a\n---", 100.0, 200.0)), [a.clone(), blank.clone()]);
        assert_eq!(lines(&class("a\n---\n---\na", 100.0, 200.0)), [a.clone(), blank.clone(), a.clone()]);
        // Each is as tall as one line.
        assert_eq!(laid(&class("---\n---", 100.0, 200.0)).1, [57.0, 94.0]);
        assert_eq!(lines(&class("----\n ---\n--- x", 100.0, 200.0)).len(), 1);
    }

    #[test]
    fn a_box_too_small_keeps_only_what_starts_inside_it() {
        let (s, d) = laid(&class("Order\n---\nid\ntotal\n---\nplace()", 160.0, 60.0));
        assert_eq!((s.len(), d), (2, vec![57.0]));
        // Its lines are all kept: they are cut off where they're drawn.
        assert_eq!(s[1].0.len(), 2);
    }

    #[test]
    fn order_has_a_centred_title_two_left_sections_and_two_dividers() {
        let e = class("Order\n---\n+ id\n+ total\n---\n+ place()\n+ cancel()", 160.0, 180.0);
        let l = section_layout(&e).unwrap();
        let aligns: Vec<_> = l.sections.iter().map(|s| s.align).collect();
        assert_eq!(aligns, [LabelAlign::Middle, LabelAlign::Start, LabelAlign::Start]);
        assert_eq!(l.dividers.len(), 2);
        assert_eq!((l.anchor_x(aligns[0]), l.anchor_x(aligns[1])), (90.0, 10.0 + 9.0));
        assert_eq!(label_box(&e).unwrap().0, Point { x: 19.0, y: 26.0 });
    }

    #[test]
    fn the_fitted_size_grows_with_lines_length_and_font() {
        let mut e = class("A\n---\nb", 160.0, 112.0);
        assert_eq!(sections_size(&e, 100.0), Point { x: 119.0, y: 74.0 });
        e.text.push_str("\nc");
        assert_eq!(sections_size(&e, 100.0).y, 99.0);
        e.font_size = 40.0;
        assert_eq!(sections_size(&e, 100.0).y, 174.0);
    }

    #[test]
    fn other_shapes_have_no_sections() {
        let mut e = class("a\n---\nb", 160.0, 112.0);
        e.shape = "flow.process".into();
        assert!(section_layout(&e).is_none());
    }
}
