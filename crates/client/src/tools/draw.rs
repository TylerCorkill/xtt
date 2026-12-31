//! Creation tools: shapes, line/arrow, pen, text, sticky, eraser.
//!
//! Live collaboration: elements are created as soon as a drag starts and then
//! grown with Set Transform/Points ops (coalesced per frame by the editor/app),
//! so peers watch shapes being drawn.

use super::geom::*;
use super::pins;
use super::*;
use xtt_doc::{Anchors, Bindings, Color, Routing};

/// Live freehand strokes are re-simplified once they reach this many points (BUG-2).
const LIVE_POINT_BUDGET: usize = xtt_doc::validate::MAX_POINTS / 2;
/// Minimum time between live updates of a freehand stroke sent to peers.
pub const LIVE_STROKE_SYNC_MS: f64 = 150.0;

/// Simplified copy of a freehand stroke, written to the store (and so to peers) at most
/// every [`LIVE_STROKE_SYNC_MS`]. Built incrementally: only points added since the last
/// sync are simplified, so each sync costs O(new points) plus the op itself.
#[derive(Clone, Debug, Default)]
pub(crate) struct LiveSync {
    last_ms: f64,
    /// Simplified `abs[..upto]` (its last point is always `abs[upto - 1]`).
    points: Vec<Point>,
    upto: usize,
}

impl LiveSync {
    fn new(now_ms: f64) -> Self {
        Self { last_ms: now_ms, ..Default::default() }
    }

    /// Extend the simplified copy with `abs[upto..]`.
    fn update(&mut self, abs: &[Point], epsilon: f32) {
        if self.upto == 0 {
            self.points = simplify(abs, epsilon);
        } else if abs.len() > self.upto {
            let seg = simplify(&abs[self.upto - 1..], epsilon);
            self.points.extend_from_slice(&seg[1..]);
        }
        self.upto = abs.len();
        if self.points.len() > LIVE_POINT_BUDGET {
            self.points = simplify_to_cap(&self.points, epsilon * 2.0, LIVE_POINT_BUDGET / 2);
        }
    }
}

/// Bindings of an arrow being drawn, its free end at `end`. Marks the shapes of `from` the
/// pointer is now more than `tol` outside of; a start shape never left takes neither end.
fn drawn_bindings(store: &Store, from: &mut [(ElementId, bool)], end: Point, tol: f32) -> Bindings {
    for (id, left) in from.iter_mut() {
        *left = *left || !store.doc.get_live(*id).is_some_and(|e| hit_element(e, end, tol));
    }
    let start = from.first().filter(|(_, left)| *left).map(|(id, _)| *id);
    let end = arrows::bind_target(store, end, tol, None).filter(|t| !from.contains(&(*t, false)));
    Bindings { start, end }
}

/// The pins of an arrow being drawn between `ends`, the first where the pointer went down.
/// An end that snapped to an attachment point (`snapped`) is pinned there.
fn drawn_anchors(
    store: &Store,
    bindings: Bindings,
    ends: [Point; 2],
    snapped: [Option<Point>; 2],
    zoom: f32,
) -> Anchors {
    let at = |id: Option<ElementId>, i: usize| {
        let s = store.doc.get_live(id?)?;
        snapped[i].or_else(|| pins::anchor_at(s, &s.transform, ends[i], zoom))
    };
    Anchors { start: at(bindings.start, 0), end: at(bindings.end, 1) }
}

fn is_loop(store: &Store, id: ElementId) -> bool {
    store.doc.get(id).is_some_and(|e| e.bindings.start.is_some() && e.bindings.start == e.bindings.end)
}

/// RDP-simplify with `epsilon`, or with the smallest larger epsilon (found by doubling, then
/// bisecting) whose result fits in `cap` points.
fn simplify_to_cap(points: &[Point], epsilon: f32, cap: usize) -> Vec<Point> {
    let mut eps = epsilon.max(1e-4);
    let mut out = simplify(points, eps);
    if out.len() <= cap || out.len() <= 2 {
        return out;
    }
    let mut lo = eps; // too many points
    loop {
        eps *= 2.0;
        out = simplify(points, eps);
        if out.len() <= cap || out.len() <= 2 {
            break;
        }
        lo = eps;
    }
    // Doubling can overshoot badly (a zigzag collapses at once): bisect towards `cap`.
    let mut hi = eps;
    for _ in 0..8 {
        let mid = (lo + hi) * 0.5;
        let m = simplify(points, mid);
        if m.len() <= cap {
            hi = mid;
            out = m;
        } else {
            lo = mid;
        }
    }
    out
}

const SNAP_STEP: f32 = std::f32::consts::PI / 12.0;

impl Tools {
    fn new_z(store: &Store) -> String {
        xtt_doc::zindex::between(store.doc.top_z(), None)
    }

    /// The box of a `kind` placed by a click at `c`: a library shape at its catalogue size.
    pub(crate) fn default_box(&self, kind: ElementKind, c: Point) -> Transform {
        let (w, h) = match kind {
            ElementKind::Sticky => (STICKY_SIZE, STICKY_SIZE),
            ElementKind::Shape => self.library_size(),
            _ => (DEFAULT_SHAPE_SIZE, DEFAULT_SHAPE_SIZE),
        };
        Transform { x: c.x - w / 2.0, y: c.y - h / 2.0, w, h, rotation: 0.0 }
    }

    fn base_fields(&self, store: &Store, kind: ElementKind) -> Vec<Field> {
        let mut f = self.style.fields(kind);
        f.push(Field::Z(Self::new_z(store)));
        f
    }

    /// Initial fields for a box-like element of `kind` placed at `t`.
    pub(crate) fn shape_fields(&self, store: &Store, kind: ElementKind, t: Transform) -> Vec<Field> {
        let mut fields = self.base_fields(store, kind);
        if kind == ElementKind::Sticky {
            let fill = if is_sticky_color(self.style.fill_color) { self.style.fill_color } else { STICKY_FILL };
            fields.retain(|f| !matches!(f, Field::FillColor(_) | Field::StrokeWidth(_) | Field::StrokeColor(_)));
            fields.push(Field::FillColor(fill));
            fields.push(Field::StrokeWidth(0.0));
            fields.push(Field::StrokeColor(Color::BLACK));
            fields.push(Field::Text(String::new()));
        }
        if kind == ElementKind::Shape {
            self.library_fields(&mut fields);
        }
        fields.push(Field::Transform(t));
        fields
    }

    pub(crate) fn path_down(&mut self, p: PointerInfo, ctx: &mut Ctx) {
        let kind = match self.tool {
            Tool::Line => ElementKind::Line,
            Tool::Arrow | Tool::DoubleArrow => ElementKind::Arrow,
            _ => ElementKind::Freehand,
        };
        let mut start = self.snap(p.world);
        let mut pin = None;
        let mut from = Vec::new();
        if kind == ElementKind::Arrow {
            let zoom = ctx.camera.zoom;
            let under = arrows::bind_targets(ctx.store, start, BIND_DISTANCE_PX / zoom);
            from = under.into_iter().map(|id| (id, false)).collect();
            let hint = self.attach_at(ctx.store, start, zoom, p.is_touch, |_| true);
            if let Some((shape, i)) = hint.and_then(|h| ctx.store.doc.get_live(h.id).zip(h.snap)) {
                pin = pins::dot_anchors(shape).get(i).copied();
                start = pin.map_or(start, |a| pins::point(&shape.transform, a));
            }
        }
        let mut abs = vec![start];
        if kind != ElementKind::Freehand {
            abs.push(start);
        }
        let id = ElementId::new();
        let (t, rel) = path_from_abs(&abs, 0.0);
        let mut fields = self.base_fields(ctx.store, kind);
        fields.push(Field::Transform(t));
        fields.push(Field::Points(rel));
        if kind == ElementKind::Arrow {
            fields.push(Field::Routing(Routing::Elbow));
        }
        if let Some(heads) = self.tool.arrowheads() {
            fields.push(Field::Arrowheads(heads));
        }
        self.editor.begin();
        self.editor.create(ctx.store, id, kind, fields);
        let live = LiveSync::new(p.time_ms);
        self.state = State::DrawPath { kind, id, abs, from, live, press: p.world, pin };
        self.touch();
    }

    pub(crate) fn draw_drag(&mut self, p: PointerInfo, ctx: &mut Ctx) {
        let state = std::mem::replace(&mut self.state, State::Idle);
        self.state = match state {
            State::DrawShape { kind, start, start_screen, mut id } => {
                if id.is_none() && dist(start_screen, p.screen) >= DRAG_THRESHOLD_PX {
                    let nid = ElementId::new();
                    let t0 = Transform { x: start.x, y: start.y, w: 0.0, h: 0.0, rotation: 0.0 };
                    let fields = self.shape_fields(ctx.store, kind, t0);
                    self.editor.begin();
                    self.editor.create(ctx.store, nid, kind, fields);
                    id = Some(nid);
                }
                if let Some(id) = id {
                    let t = shape_rect(start, self.snap(p.world), p.mods.shift, p.mods.alt);
                    self.editor.set(ctx.store, id, Field::Transform(t));
                }
                State::DrawShape { kind, start, start_screen, id }
            }
            State::DrawPath { kind, id, mut abs, mut from, mut live, press, pin } => {
                let zoom = ctx.camera.zoom;
                if kind == ElementKind::Freehand {
                    let last = *abs.last().expect("points");
                    // Skip sub-pixel jitter; simplification happens on commit.
                    if dist(last, p.world) * zoom >= 1.0 {
                        // O(1): the stroke stays in tool state and is drawn as the overlay
                        // preview. Peers get a throttled, simplified copy.
                        abs.push(p.world);
                        self.touch();
                        if p.time_ms - live.last_ms >= LIVE_STROKE_SYNC_MS {
                            live.last_ms = p.time_ms;
                            live.update(&abs, 1.0 / zoom);
                            let (t, rel) = path_from_abs(&live.points, 0.0);
                            self.editor.set(ctx.store, id, Field::Transform(t));
                            self.editor.set(ctx.store, id, Field::Points(rel));
                        }
                    }
                } else {
                    let mut end = self.snap(p.world);
                    // Shift snaps a line's angle; an elbow arrow has none to snap.
                    if p.mods.shift && kind == ElementKind::Line {
                        end = add(abs[0], snap_angle(sub(end, abs[0]), SNAP_STEP));
                    }
                    abs[1] = end;
                    let (mut t, mut rel) = path_from_abs(&abs, 0.0);
                    if kind == ElementKind::Arrow
                        && let Some(mut el) = ctx.store.doc.get(id).cloned()
                    {
                        el.bindings = drawn_bindings(ctx.store, &mut from, end, BIND_DISTANCE_PX / zoom);
                        // The end jumps to an attachment point in reach.
                        let hint = el.bindings.end.and_then(|b| {
                            self.attach_at(ctx.store, end, zoom, p.is_touch, |id| id == b)
                        });
                        let dot = hint.and_then(|h| {
                            let shape = ctx.store.doc.get_live(h.id)?;
                            pins::dot_anchors(shape).get(h.snap?).copied()
                        });
                        if let Some((shape, anchor)) = el.bindings.end.and_then(|b| ctx.store.doc.get_live(b)).zip(dot) {
                            abs[1] = pins::point(&shape.transform, anchor);
                            (t, rel) = path_from_abs(&abs, 0.0);
                        }
                        self.set_hint(hint);
                        el.anchors = drawn_anchors(ctx.store, el.bindings, [abs[0], abs[1]], [pin, dot], zoom);
                        (el.transform, el.points) = (t, rel);
                        (t, rel) = arrows::elbow(ctx.store, &el, arrows::DRAG_OBSTACLE_LIMIT)
                            .unwrap_or((el.transform, el.points.clone()));
                        arrows::attach(&mut self.editor, ctx.store, id, el.bindings, el.anchors);
                    }
                    arrows::write_route(&mut self.editor, ctx.store, id, t, rel);
                }
                State::DrawPath { kind, id, abs, from, live, press, pin }
            }
            other => other,
        };
    }

    pub(crate) fn draw_up(&mut self, p: PointerInfo, ctx: &mut Ctx) {
        let zoom = ctx.camera.zoom;
        let state = std::mem::replace(&mut self.state, State::Idle);
        match state {
            State::DrawShape { kind, start, id, .. } => {
                let small = |e: &Element| e.transform.w * zoom < 8.0 && e.transform.h * zoom < 8.0;
                let id = match id {
                    // Click without drag → default-size element centred on the click (DESIGN.md §3).
                    Some(id) if !ctx.store.doc.get(id).is_some_and(|e| !small(e)) => {
                        let t = self.default_box(kind, start);
                        self.editor.set(ctx.store, id, Field::Transform(t));
                        id
                    }
                    Some(id) => id,
                    None => {
                        let t = self.default_box(kind, start);
                        let nid = ElementId::new();
                        let fields = self.shape_fields(ctx.store, kind, t);
                        self.editor.begin();
                        self.editor.create(ctx.store, nid, kind, fields);
                        nid
                    }
                };
                self.release(ctx, &[id]);
                self.editor.commit();
                self.after_create(id);
                if kind == ElementKind::Sticky {
                    self.edit_element(ctx.store, id);
                }
            }
            State::DrawPath { kind, id, abs, press, .. } => {
                if kind == ElementKind::Freehand {
                    let mut abs = abs;
                    if dist(*abs.last().expect("pts"), p.world) * zoom >= 1.0 {
                        abs.push(p.world);
                    }
                    let simplified = simplify_to_cap(&abs, 0.5 / zoom, xtt_doc::validate::MAX_POINTS);
                    let (t, rel) = path_from_abs(&simplified, 0.0);
                    self.editor.set(ctx.store, id, Field::Transform(t));
                    self.editor.set(ctx.store, id, Field::Points(rel));
                    self.editor.commit();
                    self.after_create(id);
                } else if dist(abs[0], abs[1]).min(dist(press, p.world)) * zoom < 2.0 && !is_loop(ctx.store, id) {
                    // A slip. A loop may end where it began: getting out and back is travel.
                    self.editor.set(ctx.store, id, Field::Deleted(true));
                    self.editor.discard();
                } else {
                    let arrow = ctx.store.doc.get_live(id).filter(|e| arrows::is_elbow(e));
                    if let Some((t, pts)) =
                        arrow.and_then(|a| arrows::elbow(ctx.store, a, arrows::RELEASE_OBSTACLE_LIMIT))
                    {
                        arrows::write_route(&mut self.editor, ctx.store, id, t, pts);
                    }
                    self.editor.commit();
                    self.after_create(id);
                }
            }
            _ => {}
        }
        self.touch();
    }

    pub(crate) fn text_tool_down(&mut self, p: PointerInfo, ctx: &mut Ctx) {
        let tol = HIT_TOLERANCE_PX / ctx.camera.zoom;
        // Clicking text, a sticky, an arrow or a shape (inside it, filled or not) edits its
        // text/label.
        if let Some(id) = self.hit(ctx.store, p.world, tol).or_else(|| ctx.store.shape_at(p.world))
            && Self::is_editable_text(ctx.store, id)
        {
            self.edit_element(ctx.store, id);
        } else {
            self.new_text_at(p.world);
        }
        if !self.tool_lock {
            self.tool = Tool::Select;
        }
    }

    pub(crate) fn erase_hits(&self, store: &Store, camera: &Camera, a: Point, b: Point, already: &[ElementId]) -> Vec<ElementId> {
        let tol = HIT_TOLERANCE_PX / camera.zoom;
        let r = rect_union(rect_from_points(a, b), Rect { x: a.x, y: a.y, w: 0.0, h: 0.0 });
        let r = Rect { x: r.x - tol, y: r.y - tol, w: r.w + 2.0 * tol, h: r.h + 2.0 * tol };
        let mut out = already.to_vec();
        let mut seen: std::collections::HashSet<ElementId> = already.iter().copied().collect();
        for e in store.query(r) {
            if !e.locked && !seen.contains(&e.id) && segment_hits(e, a, b, tol) {
                seen.insert(e.id);
                out.push(e.id);
            }
        }
        out
    }

    pub(crate) fn erase_drag(&mut self, p: PointerInfo, ctx: &mut Ctx) {
        if let State::Erasing { last, hits } = &self.state {
            let new_hits = self.erase_hits(ctx.store, ctx.camera, *last, p.world, hits);
            let changed = new_hits.len() != hits.len();
            self.state = State::Erasing { last: p.world, hits: new_hits };
            if changed {
                self.touch();
            }
        }
    }

    pub(crate) fn erase_up(&mut self, ctx: &mut Ctx) {
        if let State::Erasing { hits, .. } = std::mem::replace(&mut self.state, State::Idle) {
            if !hits.is_empty() {
                self.editor.begin();
                for id in &hits {
                    self.editor.set(ctx.store, *id, Field::Deleted(true));
                }
                self.editor.commit();
                let hits: std::collections::HashSet<ElementId> = hits.into_iter().collect();
                self.selection.retain(|s| !hits.contains(s));
            }
            self.touch();
        }
    }
}

/// Rectangle for a shape drag from `start` to `cur`. shift = square, alt = from center.
pub fn shape_rect(start: Point, cur: Point, square: bool, from_center: bool) -> Transform {
    let mut d = sub(cur, start);
    if square {
        let m = d.x.abs().max(d.y.abs());
        d = pt(m * if d.x < 0.0 { -1.0 } else { 1.0 }, m * if d.y < 0.0 { -1.0 } else { 1.0 });
    }
    let (a, b) = if from_center { (sub(start, d), add(start, d)) } else { (start, add(start, d)) };
    let r = rect_from_points(a, b);
    Transform { x: r.x, y: r.y, w: r.w, h: r.h, rotation: 0.0 }
}

/// Does the segment a→b pass within `tol` of the element (precise store hit test)?
fn segment_hits(e: &Element, a: Point, b: Point, tol: f32) -> bool {
    let steps = ((dist(a, b) / tol.max(0.5)).ceil() as usize).clamp(1, 256);
    (0..=steps).any(|i| {
        let f = i as f32 / steps as f32;
        crate::store::hit_element(e, pt(a.x + (b.x - a.x) * f, a.y + (b.y - a.y) * f), tol)
    })
}

/// Is `c` one of the sticky colours (DESIGN.md §9.4), current or from before the OKLCH palette?
pub fn is_sticky_color(c: Color) -> bool {
    use crate::render::tokens::{LEGACY_STICKY, STICKY_PALETTE};
    STICKY_PALETTE.iter().any(|(_, s)| *s == c) || LEGACY_STICKY.contains(&c)
}
