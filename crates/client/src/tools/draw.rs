//! Creation tools: shapes, line/arrow, pen, text, sticky, eraser.
//!
//! Live collaboration: elements are created as soon as a drag starts and then
//! grown with Set Transform/Points ops (coalesced per frame by the editor/app),
//! so peers watch shapes being drawn.

use super::geom::*;
use super::*;
use xtt_doc::Color;

/// Live freehand strokes are re-simplified once they reach this many points (BUG-2).
const LIVE_POINT_BUDGET: usize = xtt_doc::validate::MAX_POINTS / 2;

/// RDP-simplify, doubling epsilon until the result fits in `cap` points.
fn simplify_to_cap(points: &[Point], epsilon: f32, cap: usize) -> Vec<Point> {
    let mut eps = epsilon.max(1e-4);
    loop {
        let out = simplify(points, eps);
        if out.len() <= cap || out.len() <= 2 {
            return out;
        }
        eps *= 2.0;
    }
}

const SNAP_STEP: f32 = std::f32::consts::PI / 12.0;

impl Tools {
    fn new_z(store: &Store) -> String {
        xtt_doc::zindex::between(store.doc.top_z(), None)
    }

    fn base_fields(&self, store: &Store) -> Vec<Field> {
        let mut f = self.style.fields();
        f.push(Field::Z(Self::new_z(store)));
        f
    }

    /// Initial fields for a box-like element of `kind` placed at `t`.
    fn shape_fields(&self, store: &Store, kind: ElementKind, t: Transform) -> Vec<Field> {
        let mut fields = self.base_fields(store);
        if kind == ElementKind::Sticky {
            let fill = if is_sticky_color(self.style.fill_color) { self.style.fill_color } else { STICKY_FILL };
            fields.retain(|f| !matches!(f, Field::FillColor(_) | Field::StrokeWidth(_) | Field::StrokeColor(_)));
            fields.push(Field::FillColor(fill));
            fields.push(Field::StrokeWidth(0.0));
            fields.push(Field::StrokeColor(Color::BLACK));
            fields.push(Field::Text(String::new()));
        }
        fields.push(Field::Transform(t));
        fields
    }

    pub(crate) fn path_down(&mut self, p: PointerInfo, ctx: &mut Ctx) {
        let kind = match self.tool {
            Tool::Line => ElementKind::Line,
            Tool::Arrow => ElementKind::Arrow,
            _ => ElementKind::Freehand,
        };
        let start = self.snap(p.world);
        let mut start_binding = None;
        let mut abs = vec![start];
        if kind != ElementKind::Freehand {
            abs.push(start);
            if kind == ElementKind::Arrow {
                start_binding = arrows::bind_target(ctx.store, start, BIND_DISTANCE_PX / ctx.camera.zoom, None);
            }
        }
        let id = ElementId::new();
        let (t, rel) = path_from_abs(&abs, 0.0);
        let mut fields = self.base_fields(ctx.store);
        fields.push(Field::Transform(t));
        fields.push(Field::Points(rel));
        if start_binding.is_some() {
            fields.push(Field::Bindings(xtt_doc::Bindings { start: start_binding, end: None }));
        }
        self.editor.begin();
        self.editor.create(ctx.store, id, kind, fields);
        self.state = State::DrawPath { kind, id, abs, start_binding };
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
            State::DrawPath { kind, id, mut abs, start_binding } => {
                let zoom = ctx.camera.zoom;
                if kind == ElementKind::Freehand {
                    let last = *abs.last().expect("points");
                    // Skip sub-pixel jitter; simplification happens on commit.
                    if dist(last, p.world) * zoom >= 1.0 {
                        abs.push(p.world);
                        // Keep the live stroke under the server's per-element point cap.
                        if abs.len() >= LIVE_POINT_BUDGET {
                            abs = simplify_to_cap(&abs, 0.5 / zoom, LIVE_POINT_BUDGET / 2);
                        }
                        let (t, rel) = path_from_abs(&abs, 0.0);
                        self.editor.set(ctx.store, id, Field::Transform(t));
                        self.editor.set(ctx.store, id, Field::Points(rel));
                    }
                } else {
                    let mut end = self.snap(p.world);
                    if p.mods.shift {
                        end = add(abs[0], snap_angle(sub(end, abs[0]), SNAP_STEP));
                    }
                    abs[1] = end;
                    let el = ctx.store.doc.get(id).cloned();
                    if kind == ElementKind::Arrow
                        && let Some(mut el) = el
                    {
                        let end_binding = arrows::bind_target(ctx.store, end, BIND_DISTANCE_PX / zoom, Some(id));
                        let b = xtt_doc::Bindings { start: start_binding, end: end_binding };
                        self.editor.set(ctx.store, id, Field::Bindings(b));
                        // Snap visual endpoints to bound outlines.
                        el.bindings = b;
                        let (t, rel) = path_from_abs(&abs, 0.0);
                        el.transform = t;
                        el.points = rel;
                        let (t, rel) = arrows::routed(ctx.store, &el).unwrap_or((t, el.points.clone()));
                        self.editor.set(ctx.store, id, Field::Transform(t));
                        self.editor.set(ctx.store, id, Field::Points(rel));
                    } else {
                        let (t, rel) = path_from_abs(&abs, 0.0);
                        self.editor.set(ctx.store, id, Field::Transform(t));
                        self.editor.set(ctx.store, id, Field::Points(rel));
                    }
                }
                State::DrawPath { kind, id, abs, start_binding }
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
                        let s = if kind == ElementKind::Sticky { STICKY_SIZE } else { DEFAULT_SHAPE_SIZE };
                        let t = Transform { x: start.x - s / 2.0, y: start.y - s / 2.0, w: s, h: s, rotation: 0.0 };
                        self.editor.set(ctx.store, id, Field::Transform(t));
                        id
                    }
                    Some(id) => id,
                    None => {
                        let s = if kind == ElementKind::Sticky { STICKY_SIZE } else { DEFAULT_SHAPE_SIZE };
                        let t = Transform { x: start.x - s / 2.0, y: start.y - s / 2.0, w: s, h: s, rotation: 0.0 };
                        let nid = ElementId::new();
                        let fields = self.shape_fields(ctx.store, kind, t);
                        self.editor.begin();
                        self.editor.create(ctx.store, nid, kind, fields);
                        nid
                    }
                };
                self.editor.commit();
                self.after_create(id);
                if kind == ElementKind::Sticky {
                    self.edit_element(ctx.store, id);
                }
            }
            State::DrawPath { kind, id, abs, .. } => {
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
                } else if dist(abs[0], abs[1]) * zoom < 2.0 {
                    self.editor.set(ctx.store, id, Field::Deleted(true));
                    self.editor.discard();
                } else {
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
        if let Some(id) = self.hit(ctx.store, p.world, tol)
            && ctx.store.doc.get(id).is_some_and(|e| matches!(e.kind, ElementKind::Text | ElementKind::Sticky))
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
        for e in store.query(r) {
            if !e.locked && !out.contains(&e.id) && segment_hits(e, a, b, tol) {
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

/// Is `c` one of the designer's sticky colours (DESIGN.md §9.4)?
pub fn is_sticky_color(c: Color) -> bool {
    const STICKY: [[u8; 4]; 6] = [
        [255, 224, 102, 255],
        [250, 162, 193, 255],
        [116, 192, 252, 255],
        [140, 233, 154, 255],
        [255, 192, 120, 255],
        [177, 151, 252, 255],
    ];
    STICKY.contains(&c.0)
}
