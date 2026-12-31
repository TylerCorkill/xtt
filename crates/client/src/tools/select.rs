//! Select tool: click / shift-click, marquee, move, 8-handle resize, rotate, double-click edit.

use super::bends;
use super::geom::*;
use super::*;
use xtt_doc::shapes;

const SNAP_STEP: f32 = std::f32::consts::PI / 12.0; // 15°

impl Tools {
    pub(crate) fn select_down(&mut self, p: PointerInfo, ctx: &mut Ctx) {
        let zoom = ctx.camera.zoom;
        // Double-click → edit text / sticky, or new text on empty canvas.
        let dbl = self
            .last_click
            .is_some_and(|(t, s)| p.time_ms - t <= DOUBLE_CLICK_MS && dist(s, p.screen) <= 6.0);
        self.last_click = Some((p.time_ms, p.screen));
        let tol = HIT_TOLERANCE_PX / zoom;
        if dbl {
            self.last_click = None;
            // A handle of the selected arrow is the arrow, whatever lies under it.
            if let Some(id) = self.end_arrow(ctx.store).map(|a| a.id)
                && (self.end_at(ctx.store, ctx.camera, p.world, p.is_touch).is_some()
                    || self.segment_at(ctx.store, ctx.camera, p.world, p.is_touch).is_some())
            {
                self.edit_element(ctx.store, id);
                return;
            }
            // Inside an unfilled shape counts as the shape (to label it), not empty canvas.
            match ctx.store.text_target(p.world, tol) {
                Some(id) => {
                    if Self::is_editable_text(ctx.store, id) {
                        self.edit_element(ctx.store, id);
                        return;
                    }
                }
                None if self.segment_at(ctx.store, ctx.camera, p.world, p.is_touch).is_none()
                    && self.end_at(ctx.store, ctx.camera, p.world, p.is_touch).is_none() =>
                {
                    self.new_text_at(p.world);
                    return;
                }
                None => {}
            }
        }

        // An end wins over a segment handle in the same place.
        if let Some(end) = self.end_at(ctx.store, ctx.camera, p.world, p.is_touch) {
            self.end_down(end, p, ctx.store);
            return;
        }

        if let Some(segment) = self.segment_at(ctx.store, ctx.camera, p.world, p.is_touch)
            && (segment.dot || self.handle_at(ctx.store, ctx.camera, p.world, p.is_touch).is_none())
        {
            self.segment_down(segment, p, ctx.store);
            return;
        }

        if let Some((handle, frame)) = self.handle_at(ctx.store, ctx.camera, p.world, p.is_touch) {
            let origins: Vec<Element> = self.selected_elements(ctx.store).into_iter().cloned().collect();
            self.editor.begin();
            if handle == Handle::Rotate {
                let v = sub(p.world, frame.c);
                self.state = State::Rotating { frame, start_angle: v.y.atan2(v.x), origins };
            } else {
                let keep_aspect = origins.iter().any(|e| e.kind == ElementKind::Text);
                self.state = State::Resizing { handle, frame, origins, keep_aspect };
            }
            self.touch();
            return;
        }

        self.press(p, ctx);
    }

    /// The part of a press that picks and selects elements, or starts a marquee.
    pub(crate) fn press(&mut self, p: PointerInfo, ctx: &mut Ctx) {
        let tol = HIT_TOLERANCE_PX / ctx.camera.zoom;
        let hit = self.hit(ctx.store, p.world, tol);
        let mut select_on_up = None;
        match hit {
            Some(id) => {
                if p.mods.shift {
                    if let Some(i) = self.selection.iter().position(|s| *s == id) {
                        self.selection.remove(i);
                    } else {
                        self.selection.push(id);
                    }
                } else if !self.selection.contains(&id) {
                    self.selection = vec![id];
                } else {
                    // Clicking inside a multi-selection: narrow to this element on click-without-drag.
                    select_on_up = Some(id);
                }
            }
            None => {
                // Dragging from inside the current selection's frame moves it (lets you grab
                // an unfilled shape by its interior once selected).
                let inside_sel = !p.mods.shift && self.inside_selection(ctx.store, p.world);
                if !inside_sel {
                    let base = if p.mods.shift { self.selection.clone() } else { Vec::new() };
                    self.selection = base.clone();
                    self.state = State::Marquee { start: p.world, base, touching: p.mods.alt };
                    self.touch();
                    return;
                }
            }
        }
        self.state = State::Pressing { start: p.world, start_screen: p.screen, hit, select_on_up };
        self.touch();
    }

    pub(crate) fn select_drag(&mut self, p: PointerInfo, ctx: &mut Ctx) {
        let state = std::mem::replace(&mut self.state, State::Idle);
        self.state = match state {
            State::Pressing { start, start_screen, hit, select_on_up } => {
                if dist(start_screen, p.screen) < DRAG_THRESHOLD_PX {
                    State::Pressing { start, start_screen, hit, select_on_up }
                } else {
                    let origins: Vec<(ElementId, Transform)> = self
                        .selected_elements(ctx.store)
                        .into_iter()
                        .filter(|e| !e.locked)
                        .map(|e| (e.id, e.transform))
                        .collect();
                    if origins.is_empty() {
                        State::Idle
                    } else {
                        self.editor.begin();
                        self.unbind_detached_arrows(ctx, &origins);
                        let st = State::Moving { start, origins };
                        self.state = st;
                        self.move_to(p, ctx);
                        std::mem::replace(&mut self.state, State::Idle)
                    }
                }
            }
            st @ State::Moving { .. } => {
                self.state = st;
                self.move_to(p, ctx);
                std::mem::replace(&mut self.state, State::Idle)
            }
            State::Marquee { start, base, touching } => {
                let r = rect_from_points(start, p.world);
                // Fully-contained by default; alt = touching (DESIGN.md §3).
                let found = if touching || p.mods.alt {
                    ctx.store.query_intersecting(r)
                } else {
                    ctx.store.query_contained(r)
                };
                // Set membership, not `Vec::contains`: a big marquee selects thousands of
                // elements and runs on every pointer move, so this must stay O(n).
                let mut seen: std::collections::HashSet<ElementId> = base.iter().copied().collect();
                let mut sel = base.clone();
                sel.reserve(found.len());
                for e in found {
                    if !e.locked && seen.insert(e.id) {
                        sel.push(e.id);
                    }
                }
                if sel != self.selection {
                    self.selection = sel;
                }
                // Always: the marquee rect follows the pointer even when the selection is
                // unchanged (otherwise nothing re-renders and the box lags / jumps).
                self.touch();
                State::Marquee { start, base, touching }
            }
            State::Resizing { handle, frame, origins, keep_aspect } => {
                let shift = p.mods.shift || keep_aspect;
                resize_elements(self, ctx, handle, &frame, &origins, p.world, shift, p.mods.alt);
                State::Resizing { handle, frame, origins, keep_aspect }
            }
            State::Rotating { frame, start_angle, origins } => {
                let v = sub(p.world, frame.c);
                let mut delta = v.y.atan2(v.x) - start_angle;
                if p.mods.shift {
                    let target = ((frame.rot + delta) / SNAP_STEP).round() * SNAP_STEP;
                    delta = target - frame.rot;
                }
                rotate_elements(self, ctx, &frame, &origins, delta);
                State::Rotating { frame, start_angle, origins }
            }
            State::Segment(mut drag) => {
                self.segment_drag(&mut drag, p, ctx);
                State::Segment(drag)
            }
            State::DragEnd(mut drag) => {
                if self.end_drag(&mut drag, p, ctx) { State::DragEnd(drag) } else { State::Idle }
            }
            other => other,
        };
    }

    fn move_to(&mut self, p: PointerInfo, ctx: &mut Ctx) {
        let State::Moving { start, origins } = &self.state else { return };
        let mut d = sub(p.world, *start);
        if p.mods.shift {
            if d.x.abs() > d.y.abs() {
                d.y = 0.0;
            } else {
                d.x = 0.0;
            }
        }
        let writes: Vec<(ElementId, Transform)> = origins
            .iter()
            .map(|(id, t)| (*id, Transform { x: t.x + d.x, y: t.y + d.y, ..*t }))
            .collect();
        for (id, t) in writes {
            arrows::carry(&mut self.editor, ctx.store, id, t);
        }
    }

    /// Arrows dragged without their bound targets lose those bindings.
    pub(crate) fn unbind_detached_arrows(&mut self, ctx: &mut Ctx, moving: &[(ElementId, Transform)]) {
        let ids: std::collections::HashSet<ElementId> = moving.iter().map(|(id, _)| *id).collect();
        for (id, _) in moving {
            let Some(e) = ctx.store.doc.get(*id) else { continue };
            if e.kind != ElementKind::Arrow {
                continue;
            }
            let mut b = e.bindings;
            if b.start.is_some_and(|s| !ids.contains(&s)) {
                b.start = None;
            }
            if b.end.is_some_and(|s| !ids.contains(&s)) {
                b.end = None;
            }
            if b != e.bindings {
                let anchors = e.anchors;
                arrows::attach(&mut self.editor, ctx.store, *id, b, anchors);
            }
        }
    }

    pub(crate) fn select_up(&mut self, p: PointerInfo, ctx: &mut Ctx) {
        let state = std::mem::replace(&mut self.state, State::Idle);
        match state {
            State::Pressing { select_on_up: Some(id), .. } => {
                self.selection = vec![id];
            }
            State::Segment(drag) => self.segment_up(drag, p, ctx),
            State::DragEnd(drag) => self.end_up(drag, p, ctx),
            State::Moving { origins, .. } => {
                let changed: Vec<ElementId> = origins.into_iter().map(|(id, _)| id).collect();
                self.routes.defer();
                self.release(ctx, &changed);
                self.commit_release(ctx);
            }
            State::Resizing { origins, .. } | State::Rotating { origins, .. } => {
                let changed: Vec<ElementId> = origins.iter().map(|e| e.id).collect();
                self.routes.defer();
                self.release(ctx, &changed);
                // Attached arrows are done; a reshaped one with both ends free is not.
                for e in origins.iter().filter(|e| arrows::is_elbow(e)) {
                    if arrows::is_hand_placed(e) {
                        arrows::merge_bends(&mut self.editor, ctx.store, e.id);
                    } else {
                        self.route_free_arrow(ctx, e.id);
                    }
                }
                self.commit_release(ctx);
            }
            _ => {}
        }
        self.touch();
    }

    /// Route an elbow arrow with both ends free, with the release limit.
    pub(crate) fn route_free_arrow(&mut self, ctx: &mut Ctx, id: ElementId) {
        if self.routes.deferring() {
            self.routes.queue(budget::Job::Free(id));
            return;
        }
        let arrow = ctx.store.doc.get_live(id).filter(|a| a.bindings == Default::default() && a.waypoints.is_empty());
        if self.editor.tx_changed()
            && let Some((t, pts)) = arrow.and_then(|a| arrows::elbow(ctx.store, a, arrows::RELEASE_OBSTACLE_LIMIT))
        {
            arrows::write_route(&mut self.editor, ctx.store, id, t, pts);
        }
    }

    pub(crate) fn new_text_at(&mut self, world: Point) {
        let fs = self.style.font_size;
        self.begin_text_edit(TextEdit {
            id: ElementId::new(),
            kind: ElementKind::Text,
            is_new: true,
            origin: pt(world.x, world.y - fs * 0.625),
            size: pt(fs * 0.6, fs * 1.25),
            rotation: 0.0,
            font_size: fs,
            color: self.style.stroke_color,
            text: String::new(),
            one_line: false,
            cells: false,
            align: CENTRED,
            sections: false,
        });
    }
}

/// Map from the frame's local space: q' = anchor + (q - anchor) * s.
#[derive(Clone, Copy, Debug)]
pub struct ScaleMap {
    pub anchor: Point,
    pub sx: f32,
    pub sy: f32,
}

impl ScaleMap {
    pub fn apply(&self, q: Point) -> Point {
        pt(self.anchor.x + (q.x - self.anchor.x) * self.sx, self.anchor.y + (q.y - self.anchor.y) * self.sy)
    }
}

/// Compute the local scale map for dragging `handle` of `frame` to world point `p`.
pub fn resize_map(frame: &Frame, handle: Handle, p: Point, keep_aspect: bool, from_center: bool) -> ScaleMap {
    let q = rotate(sub(p, frame.c), -frame.rot);
    let (hx, hy) = handle.dir();
    let a = frame.w / 2.0;
    let b = frame.h / 2.0;
    let anchor = if from_center { pt(0.0, 0.0) } else { pt(-hx * a, -hy * b) };
    let scale = |hd: f32, qv: f32, half: f32, an: f32| -> f32 {
        if hd == 0.0 || half < 1e-4 {
            return 1.0;
        }
        let span = if from_center { hd * half } else { hd * 2.0 * half };
        (qv - an) / span
    };
    let mut sx = scale(hx, q.x, a, anchor.x);
    let mut sy = scale(hy, q.y, b, anchor.y);
    if keep_aspect {
        if handle.is_corner() {
            let m = sx.abs().max(sy.abs());
            sx = m * sx.signum();
            sy = m * sy.signum();
        } else if hx != 0.0 {
            sy = sx.abs();
        } else {
            sx = sy.abs();
        }
    }
    ScaleMap { anchor, sx, sy }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn resize_elements(
    tools: &mut Tools,
    ctx: &mut Ctx,
    handle: Handle,
    frame: &Frame,
    origins: &[Element],
    p: Point,
    keep_aspect: bool,
    from_center: bool,
) {
    let map = resize_map(frame, handle, p, keep_aspect, from_center);
    detach_straight(tools, ctx, origins);
    for e in origins.iter().filter(|e| !arrows::is_elbow(e)) {
        let (t, pts) = resized(e, frame, &map);
        tools.editor.set(ctx.store, e.id, Field::Transform(t));
        if let Some(pts) = pts {
            tools.editor.set(ctx.store, e.id, Field::Points(pts));
        }
        if e.kind == ElementKind::Text {
            tools.editor.set(ctx.store, e.id, Field::FontSize((e.font_size * map.sy.abs()).max(1.0)));
        }
    }
    tools.keep_levels(ctx, origins);
    // Bends scale by the same rule as points.
    let scaled = |p: Point| add(frame.c, rotate(map.apply(rotate(sub(p, frame.c), -frame.rot)), frame.rot));
    let selected = origins.iter().map(|e| e.id).collect();
    for e in origins.iter().filter(|e| arrows::is_hand_placed(e)) {
        let path: Vec<Point> = e.points.iter().map(|p| scaled(e.local_to_world(*p))).collect();
        let bends = e.waypoints.iter().map(|p| scaled(*p)).collect();
        arrows::place_bends(tools, ctx, e, &selected, &path, bends);
    }
    reshape_elbows(tools, ctx, origins, |e| {
        let (transform, points) = resized(e, frame, &map);
        let points = points.unwrap_or_default();
        arrows::path_ends(&Element { transform, points, ..e.clone() })
    });
}

/// Elbow arrows aren't scaled or turned: they are routed again between where `ends` puts
/// their ends. Runs after the other elements, so the shapes they stay on are up to date.
fn reshape_elbows(
    tools: &mut Tools,
    ctx: &mut Ctx,
    origins: &[Element],
    ends: impl Fn(&Element) -> Option<[Point; 2]>,
) {
    let automatic = |e: &&Element| arrows::is_elbow(e) && !arrows::is_hand_placed(e);
    if !origins.iter().any(|e| automatic(&e)) {
        return;
    }
    let selected = origins.iter().map(|e| e.id).collect();
    for e in origins.iter().filter(automatic) {
        if let Some(ends) = ends(e) {
            arrows::reshape_elbow(tools, ctx, e, &selected, ends);
        }
    }
}

/// New transform (and points for path elements) of `e` under `map` in `frame`'s local space.
pub fn resized(e: &Element, frame: &Frame, map: &ScaleMap) -> (Transform, Option<Vec<Point>>) {
    let t = e.transform;
    let aligned = (t.rotation - frame.rot).abs() < 1e-5;
    let to_local = |w: Point| sub(w, frame.c);
    let to_world = |l: Point| add(frame.c, rotate(l, frame.rot));
    if !aligned {
        // Rotated element inside an axis-aligned group: move its center, scale its size.
        let c = to_world(map.apply(rotate(to_local(center(&t)), -frame.rot)));
        let w = t.w * map.sx.abs();
        let h = t.h * map.sy.abs();
        let pts = is_path_kind(e.kind)
            .then(|| e.points.iter().map(|p| pt(p.x * map.sx.abs(), p.y * map.sy.abs())).collect());
        return (Transform { x: c.x - w / 2.0, y: c.y - h / 2.0, w, h, rotation: t.rotation }, pts);
    }
    // Aligned: the element's unrotated geometry, relative to the frame center, *is* local space
    // (single selection: frame == element; group: rotation is 0 for both).
    let unrot_local = |w: Point| sub(w, frame.c);
    if is_path_kind(e.kind) {
        let local: Vec<Point> = abs_points(e).into_iter().map(|q| map.apply(unrot_local(q))).collect();
        let (lt, rel) = path_from_abs(&local, t.rotation);
        let lc = pt(lt.x + lt.w / 2.0, lt.y + lt.h / 2.0);
        let wc = to_world(lc);
        (Transform { x: wc.x - lt.w / 2.0, y: wc.y - lt.h / 2.0, w: lt.w, h: lt.h, rotation: t.rotation }, Some(rel))
    } else {
        let a = map.apply(unrot_local(pt(t.x, t.y)));
        let b = map.apply(unrot_local(pt(t.x + t.w, t.y + t.h)));
        let r = rect_from_points(a, b);
        let wc = to_world(pt(r.x + r.w / 2.0, r.y + r.h / 2.0));
        (Transform { x: wc.x - r.w / 2.0, y: wc.y - r.h / 2.0, w: r.w, h: r.h, rotation: t.rotation }, None)
    }
}

fn detach_straight(tools: &mut Tools, ctx: &mut Ctx, origins: &[Element]) {
    let straight = |e: &&Element| e.kind == ElementKind::Arrow && !arrows::is_elbow(e);
    if !origins.iter().any(|e| straight(&e)) {
        return;
    }
    let selected = origins.iter().map(|e| e.id).collect();
    for e in origins.iter().filter(straight) {
        arrows::keep_selected(tools, ctx, e, &selected);
    }
}

pub(crate) fn rotate_elements(tools: &mut Tools, ctx: &mut Ctx, frame: &Frame, origins: &[Element], delta: f32) {
    detach_straight(tools, ctx, origins);
    for e in origins.iter().filter(|e| !arrows::is_elbow(e)) {
        let t = e.transform;
        let c = rotate_about(center(&t), frame.c, delta);
        // Text in sections can't turn, so its shape only moves.
        let rotation = if shapes::has_sections(e) { t.rotation } else { normalize_angle(t.rotation + delta) };
        let nt = Transform { x: c.x - t.w / 2.0, y: c.y - t.h / 2.0, rotation, ..t };
        tools.editor.set(ctx.store, e.id, Field::Transform(nt));
        // A bound arrow is re-computed after each move, so turn the points it began with.
        if e.kind == ElementKind::Arrow && ctx.store.doc.get(e.id).is_some_and(|now| now.points != e.points) {
            tools.editor.set(ctx.store, e.id, Field::Points(e.points.clone()));
        }
    }
    // A hand-placed path stays square, and upright.
    let selected = origins.iter().map(|e| e.id).collect();
    for e in origins.iter().filter(|e| arrows::is_hand_placed(e)) {
        let path: Vec<Point> = e.points.iter().map(|p| e.local_to_world(*p)).collect();
        let (path, bends) = if normalize_angle(delta) == 0.0 {
            (path, e.waypoints.clone())
        } else {
            let turned = bends::turn(&path, frame.c, normalize_angle(delta));
            let bends = bends::corners(&turned);
            (turned, bends)
        };
        arrows::place_bends(tools, ctx, e, &selected, &path, bends);
    }
    reshape_elbows(tools, ctx, origins, |e| {
        arrows::path_ends(e).map(|ends| ends.map(|q| rotate_about(q, frame.c, delta)))
    });
}

pub fn normalize_angle(a: f32) -> f32 {
    let tau = std::f32::consts::TAU;
    let mut a = a.rem_euclid(tau);
    if a > std::f32::consts::PI {
        a -= tau;
    }
    if a.abs() < 1e-6 { 0.0 } else { a }
}
