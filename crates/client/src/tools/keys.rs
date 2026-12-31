//! Working on the selected arrow from the keyboard. Tab chooses its start, each segment of an
//! elbow path, then its end. The arrow keys move what is chosen, Backspace steps it back and
//! Escape lets go of it. Enter on an end picks a shape to attach it to.

use super::geom::*;
use super::router::{BEND_COST, End, route};
use super::segments::{AUTOMATIC_AGAIN, SQUARE_EPS, orientation};
use super::*;
use super::bends;
use super::ends::{EndPath, NewEnd, path_and_shapes};
use crate::ui::format::element_label;
use xtt_doc::validate::MAX_WAYPOINTS;

/// How far inside the view (screen px) an off-screen handle is brought.
const SHOW_MARGIN_PX: f32 = 48.0;

/// What Tab has chosen on the selected arrow, in order: the start, the segments, the end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PathItem {
    /// 0 for the first point, 1 for the last.
    End(usize),
    /// A segment, counted from the start of the path from 0, zero-length ones left out.
    Segment(usize),
}

impl PathItem {
    /// Its place in the Tab order of an arrow with `segments` segments.
    fn place(self, segments: usize) -> usize {
        match self {
            PathItem::End(end) => end * (segments + 1),
            PathItem::Segment(n) => n + 1,
        }
    }
    fn in_place(place: usize, segments: usize) -> PathItem {
        match place {
            0 => PathItem::End(0),
            n if n > segments => PathItem::End(1),
            n => PathItem::Segment(n - 1),
        }
    }
}

/// The shapes Enter offers an end, and the one shown.
#[derive(Clone, Debug)]
pub(crate) struct Pick {
    shapes: Vec<ElementId>,
    at: usize,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Chosen {
    arrow: ElementId,
    item: PathItem,
    /// The segment count and the segment's direction when last seen: the number only means
    /// the same segment while both hold.
    count: usize,
    horizontal: bool,
}

#[derive(Clone, Copy)]
pub(crate) struct Segment {
    /// Index of the first point in the arrow's path.
    index: usize,
    horizontal: bool,
    pub(crate) ends: [Point; 2],
}

/// End `end` of `arrow`, now at `at`, attached to `shape` without a pin.
fn picked_end(arrow: &Element, end: usize, at: Point, shape: ElementId) -> NewEnd {
    let (mut bindings, mut anchors) = (arrow.bindings, arrow.anchors);
    *(if end == 0 { &mut bindings.start } else { &mut bindings.end }) = Some(shape);
    *(if end == 0 { &mut anchors.start } else { &mut anchors.end }) = None;
    NewEnd { end, to: at, bindings, anchors }
}

fn path_of(arrow: &Element) -> Vec<Point> {
    arrow.points.iter().map(|p| arrow.local_to_world(*p)).collect()
}

/// The horizontal and vertical segments of `path`; those of no length have neither.
fn segments(path: &[Point]) -> Vec<Segment> {
    path.windows(2)
        .enumerate()
        .filter_map(|(index, w)| {
            orientation(w[0], w[1]).map(|horizontal| Segment { index, horizontal, ends: [w[0], w[1]] })
        })
        .collect()
}

fn middle([a, b]: [Point; 2]) -> Point {
    pt((a.x + b.x) / 2.0, (a.y + b.y) / 2.0)
}

/// The two paths are drawn alike, whatever pieces of no length or in one line they have.
fn alike(a: &[Point], b: &[Point]) -> bool {
    let (a, b) = (bends::tidy(a), bends::tidy(b));
    a.len() == b.len() && a.iter().zip(&b).all(|(a, b)| bends::near(*a, *b))
}

/// What the router charges for a path: its length and its bends.
fn cost(path: &[Point]) -> f32 {
    let length: f32 = path.windows(2).map(|w| dist(w[0], w[1])).sum();
    length + BEND_COST * path.len().saturating_sub(2) as f32
}

/// A coordinate as announced.
fn coordinate(v: f32) -> String {
    format!("{}", (v * 100.0).round() / 100.0 + 0.0)
}

/// What Tab has to step through on the focused canvas. The frame keeps a copy for the key
/// listener, which must decide at once whether the browser may move focus and never borrows
/// the app to find out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TabStops {
    /// The place of what is chosen.
    pub chosen: Option<usize>,
    /// How many there are: none without an arrow to work on.
    pub count: usize,
    /// Picking a shape: Tab steps through those and never leaves.
    pub picking: bool,
}

impl TabStops {
    /// Tab (`back`: Shift+Tab): the place it chooses, or none when focus should move on.
    pub fn step(&mut self, back: bool) -> Option<usize> {
        if self.picking {
            return Some(self.chosen.unwrap_or(0));
        }
        let next = match self.chosen {
            None if back => None,
            None => Some(0),
            Some(n) if back => n.checked_sub(1),
            Some(n) => Some(n + 1),
        };
        self.chosen = next.filter(|n| *n < self.count);
        self.chosen
    }
}

impl Tools {
    /// What a Tab pressed now would step through.
    pub fn tab_stops(&self, store: &Store) -> TabStops {
        let idle = self.is_idle() && self.editing.is_none();
        let Some(arrow) = self.end_arrow(store).filter(|_| idle) else { return TabStops::default() };
        let n = self.segments_of(store).len();
        let stands = |c: &Chosen| c.arrow == arrow.id && (matches!(c.item, PathItem::End(_)) || c.count == n);
        let chosen = self.chosen.filter(stands).map(|c| c.item.place(n));
        TabStops { chosen, count: n + 2, picking: self.pick.is_some() }
    }

    /// The segments Tab goes through: none for a straight or turned arrow.
    fn segments_of(&self, store: &Store) -> Vec<Segment> {
        self.segment_arrow(store).map_or_else(Vec::new, |a| segments(&path_of(a)))
    }

    /// The item Tab has chosen.
    pub fn chosen(&self) -> Option<PathItem> {
        self.chosen.map(|c| c.item)
    }

    /// Let go of what is chosen, if anything, leaving pick mode too.
    pub fn drop_chosen(&mut self) {
        self.pick = None;
        if self.chosen.take().is_some() {
            self.touch();
        }
    }

    /// Let go of a choice that no longer stands: its arrow is no longer the one selected or
    /// is locked (silently), or, for a segment, the arrow is straight or turned now
    /// (silently), or an undo or a re-route changed how many segments there are or which way
    /// this one runs (announced).
    pub(crate) fn sync_chosen(&mut self, store: &Store) {
        let Some(c) = self.chosen else { return };
        if self.end_arrow(store).is_none_or(|a| a.id != c.arrow) {
            self.drop_chosen();
            return;
        }
        let PathItem::Segment(n) = c.item else { return };
        if self.segment_arrow(store).is_none() {
            self.drop_chosen();
            return;
        }
        let now = self.segments_of(store);
        if now.len() != c.count || now.get(n).is_none_or(|s| s.horizontal != c.horizontal) {
            self.drop_chosen();
            self.announce("Arrow selected");
        }
    }

    pub(crate) fn chosen_segment(&self, store: &Store) -> Option<Segment> {
        let c = self.chosen?;
        let PathItem::Segment(n) = c.item else { return None };
        self.segment_arrow(store).filter(|a| a.id == c.arrow)?;
        self.segments_of(store).get(n).copied()
    }

    /// Pan `at` (world) into view if it is outside it.
    fn show(at: Point, camera: &mut Camera) {
        let at = camera.world_to_screen(at);
        let back = |v: f32, len: f32| {
            let margin = SHOW_MARGIN_PX.min(len / 2.0);
            if v < 0.0 || v > len { v.clamp(margin, len - margin) - v } else { 0.0 }
        };
        camera.pan(back(at.x, camera.width), back(at.y, camera.height));
    }

    /// Choose segment `n` of `of`, and pan its handle into view if it is outside it.
    fn choose(&mut self, arrow: ElementId, n: usize, of: &[Segment], camera: &mut Camera) {
        let s = of[n];
        self.chosen = Some(Chosen { arrow, item: PathItem::Segment(n), count: of.len(), horizontal: s.horizontal });
        Self::show(middle(s.ends), camera);
        self.touch();
    }

    /// Choose end `end` of the selected arrow, and pan it into view.
    fn choose_end(&mut self, end: usize, ctx: &mut Ctx) {
        let count = self.segments_of(ctx.store).len();
        let Some(arrow) = self.end_arrow(ctx.store) else { return };
        let Some(ends) = arrows::path_ends(arrow) else { return };
        self.chosen = Some(Chosen { arrow: arrow.id, item: PathItem::End(end), count, horizontal: false });
        Self::show(ends[end], ctx.camera);
        self.touch();
    }

    /// Tab (`back`: Shift+Tab) on the focused canvas. False when focus should move on.
    pub(crate) fn tab(&mut self, back: bool, ctx: &mut Ctx) -> bool {
        if self.pick.is_some() {
            self.pick_step(back, ctx);
            return true;
        }
        self.sync_chosen(ctx.store);
        let Some(id) = self.end_arrow(ctx.store).map(|a| a.id) else { return false };
        let of = self.segments_of(ctx.store);
        let chosen = self.chosen().map(|item| item.place(of.len()));
        let Some(place) = (TabStops { chosen, count: of.len() + 2, picking: false }).step(back) else {
            self.drop_chosen();
            return false;
        };
        match PathItem::in_place(place, of.len()) {
            PathItem::Segment(n) => {
                self.choose(id, n, &of, ctx.camera);
                let way = if of[n].horizontal { "horizontal" } else { "vertical" };
                self.announce(format!("Segment {} of {}, {way}", n + 1, of.len()));
            }
            PathItem::End(end) => {
                self.choose_end(end, ctx);
                if let Some(said) = self.describe(ctx.store, end) {
                    self.announce(said);
                }
            }
        }
        true
    }

    /// The name of end `end` and what `shape` it is attached to.
    fn end_name(store: &Store, end: usize, shape: Option<ElementId>) -> String {
        let name = if end == 0 { "Arrow start" } else { "Arrow end" };
        match shape.and_then(|id| store.doc.get_live(id)) {
            Some(s) => {
                let text = s.text.split_whitespace().collect::<Vec<_>>().join(" ");
                let text = if text.is_empty() { text } else { format!(" \"{text}\"") };
                format!("{name}, attached to {}{text}", element_label(s))
            }
            None => format!("{name}, free"),
        }
    }

    fn describe(&self, store: &Store, end: usize) -> Option<String> {
        let b = self.end_arrow(store)?.bindings;
        Some(Self::end_name(store, end, [b.start, b.end][end]))
    }

    /// A key that acts on what is chosen. False when nothing is, or the key means something
    /// else.
    pub(crate) fn path_key(&mut self, key: &str, mods: Modifiers, repeat: bool, ctx: &mut Ctx) -> bool {
        let Some(item) = self.chosen() else { return false };
        if mods.cmd() || mods.alt {
            return false;
        }
        let step = if mods.shift { 10.0 } else { 1.0 };
        let (way, word) = match key {
            "ArrowLeft" => (pt(-1.0, 0.0), "left"),
            "ArrowRight" => (pt(1.0, 0.0), "right"),
            "ArrowUp" => (pt(0.0, -1.0), "up"),
            "ArrowDown" => (pt(0.0, 1.0), "down"),
            "Backspace" => {
                if !repeat {
                    match item {
                        PathItem::Segment(_) => self.reset_chosen(ctx),
                        PathItem::End(end) => self.step_back(end, ctx),
                    }
                }
                return true;
            }
            "Enter" if matches!(item, PathItem::End(_)) => {
                if let (PathItem::End(end), false) = (item, repeat) {
                    self.start_pick(end, ctx);
                }
                return true;
            }
            _ => return false,
        };
        match item {
            PathItem::Segment(_) => self.move_chosen(pt(way.x * step, way.y * step), ctx),
            PathItem::End(end) => self.move_chosen_end(end, way, step, word, ctx),
        }
        true
    }

    /// The selected arrow, ready for a change to one of its ends.
    fn arrow_to_change(&mut self, ctx: &mut Ctx) -> Option<Element> {
        self.flush_routes(ctx);
        self.sync_chosen(ctx.store);
        self.end_arrow(ctx.store).cloned()
    }

    /// Write `arrow` with its new end as one undo step, and keep the end chosen.
    fn put_end(&mut self, arrow: &Element, new: NewEnd, ctx: &mut Ctx) {
        let (path, shapes) = path_and_shapes(ctx.store, arrow);
        let written = EndPath::at(ctx.store, arrow, &path, shapes, new, arrows::RELEASE_OBSTACLE_LIMIT);
        self.editor.begin();
        written.write(&mut self.editor, ctx.store, arrow.id);
        if self.editor.tx_is_noop() {
            self.editor.discard();
        } else {
            self.editor.commit();
        }
        self.choose_end(new.end, ctx);
    }

    /// An arrow key on end `end`: a free end moves over the board, an attached one slides
    /// along its shape's outline, pinned from then on.
    fn move_chosen_end(&mut self, end: usize, way: Point, step: f32, word: &str, ctx: &mut Ctx) {
        let Some(arrow) = self.arrow_to_change(ctx) else { return };
        let Some(ends) = arrows::path_ends(&arrow) else { return };
        let (mut bindings, mut anchors) = (arrow.bindings, arrow.anchors);
        let mut to = ends[end];
        let bound = if end == 0 { &mut bindings.start } else { &mut bindings.end };
        let shape = bound.and_then(|id| ctx.store.doc.get_live(id));
        let said = match shape {
            None => {
                *bound = None;
                to = pt(to.x + way.x * step, to.y + way.y * step);
                format!("Moved {word} {step}")
            }
            Some(s) if pins::pinnable(s.kind) => {
                let pinned = arrows::pins_of(ctx.store, &arrow)[end];
                // An end that picks its own side is pinned where it is now.
                let from = pinned.or_else(|| pins::anchor_at(s, &s.transform, to, f32::MIN_POSITIVE));
                let slid = from.and_then(|from| pins::slide(s, &s.transform, from, way, step));
                let Some(anchor) = slid else { return };
                *(if end == 0 { &mut anchors.start } else { &mut anchors.end }) = Some(anchor);
                let side = pins::side_name(s, &s.transform, anchor);
                if pinned.is_some() { side } else { format!("End pinned. {side}") }
            }
            // Takes no pin.
            Some(_) => return,
        };
        self.put_end(&arrow, NewEnd { end, to, bindings, anchors }, ctx);
        self.announce(said);
    }

    /// Backspace on end `end`: a pinned end goes back to choosing its side, one that does is
    /// detached where it is, and a free one is left.
    fn step_back(&mut self, end: usize, ctx: &mut Ctx) {
        let Some(arrow) = self.arrow_to_change(ctx) else { return };
        let Some(ends) = arrows::path_ends(&arrow) else { return };
        let (mut bindings, mut anchors) = (arrow.bindings, arrow.anchors);
        let pinned = arrows::pins_of(ctx.store, &arrow)[end].is_some();
        let bound = if end == 0 { &mut bindings.start } else { &mut bindings.end };
        if bound.is_none_or(|id| ctx.store.doc.get_live(id).is_none()) {
            return;
        }
        let said = if pinned {
            *(if end == 0 { &mut anchors.start } else { &mut anchors.end }) = None;
            "End unpinned"
        } else {
            *bound = None;
            "Detached"
        };
        self.put_end(&arrow, NewEnd { end, to: ends[end], bindings, anchors }, ctx);
        self.announce(said);
    }

    /// Enter on end `end`: offer the shapes in view, nearest first.
    fn start_pick(&mut self, end: usize, ctx: &mut Ctx) {
        let Some(arrow) = self.arrow_to_change(ctx) else { return };
        let Some(ends) = arrows::path_ends(&arrow) else { return };
        let from = ends[end];
        let bound = [arrow.bindings.start, arrow.bindings.end];
        let elbow = arrows::is_elbow(&arrow);
        let mut near: Vec<(f32, ElementId)> = ctx
            .store
            .query(ctx.camera.view_rect())
            .into_iter()
            // A straight arrow can't have both ends on one shape.
            .filter(|e| !is_path_kind(e.kind) && bound[end] != Some(e.id) && (elbow || bound[1 - end] != Some(e.id)))
            .map(|e| {
                let r = transform_aabb(&e.transform);
                let inside = pt(from.x.clamp(r.x, r.x + r.w.max(0.0)), from.y.clamp(r.y, r.y + r.h.max(0.0)));
                (dist(from, inside), e.id)
            })
            .collect();
        if near.is_empty() {
            self.announce("No shapes in view");
            return;
        }
        near.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        self.pick = Some(Pick { shapes: near.into_iter().map(|n| n.1).collect(), at: 0 });
        self.say_pick(end, ctx.store);
    }

    fn say_pick(&mut self, end: usize, store: &Store) {
        let Some(p) = &self.pick else { return };
        let (at, of) = (p.at, p.shapes.len());
        let name = Self::end_name(store, end, p.shapes.get(at).copied());
        self.announce(format!("{name}, {} of {of}", at + 1));
        self.touch();
    }

    fn pick_step(&mut self, back: bool, ctx: &mut Ctx) {
        let Some(PathItem::End(end)) = self.chosen() else { return };
        let Some(p) = &mut self.pick else { return };
        p.shapes.retain(|id| ctx.store.doc.get_live(*id).is_some());
        let of = p.shapes.len();
        if of == 0 {
            self.cancel_pick(ctx);
            return;
        }
        p.at = (p.at + if back { of - 1 } else { 1 }) % of;
        let shape = p.shapes[p.at];
        if let Some(s) = ctx.store.doc.get_live(shape) {
            Self::show(center(&s.transform), ctx.camera);
        }
        self.say_pick(end, ctx.store);
    }

    fn cancel_pick(&mut self, ctx: &mut Ctx) {
        self.pick = None;
        if let Some(PathItem::End(end)) = self.chosen()
            && let Some(said) = self.describe(ctx.store, end)
        {
            self.announce(said);
        }
        self.touch();
    }

    /// Enter in pick mode: attach the end, choosing its own side.
    fn attach_picked(&mut self, ctx: &mut Ctx) {
        let Some(PathItem::End(end)) = self.chosen() else { return };
        let Some(shape) = self.pick.as_ref().and_then(|p| p.shapes.get(p.at).copied()) else { return };
        let Some(arrow) = self.arrow_to_change(ctx) else { return };
        self.pick = None;
        if ctx.store.doc.get_live(shape).is_none() {
            return;
        }
        let Some(ends) = arrows::path_ends(&arrow) else { return };
        let new = picked_end(&arrow, end, ends[end], shape);
        self.put_end(&arrow, new, ctx);
        self.announce(Self::end_name(ctx.store, end, Some(shape)));
    }

    /// The keys of pick mode. None of them is left for anything else but Delete and the
    /// shortcuts, which leave the mode first.
    pub(crate) fn pick_key(&mut self, key: &str, mods: Modifiers, repeat: bool, ctx: &mut Ctx) -> bool {
        if self.pick.is_none() {
            return false;
        }
        match key {
            "Escape" => self.cancel_pick(ctx),
            "Enter" if !repeat => self.attach_picked(ctx),
            "Tab" if !mods.cmd() && !mods.alt => self.pick_step(mods.shift, ctx),
            "Enter" | "Backspace" | "ArrowLeft" | "ArrowRight" | "ArrowUp" | "ArrowDown" => {}
            "Shift" | "Control" | "Alt" | "Meta" => {}
            _ => {
                self.pick = None;
                self.touch();
                return false;
            }
        }
        true
    }

    /// The arrow as it would be with the shape pick mode is on, and that shape.
    pub(crate) fn pick_preview(&self, store: &Store) -> Option<(Element, ElementId)> {
        let Some(PathItem::End(end)) = self.chosen() else { return None };
        let shape = self.pick.as_ref().and_then(|p| p.shapes.get(p.at).copied())?;
        let arrow = self.end_arrow(store)?;
        store.doc.get_live(shape)?;
        let new = picked_end(arrow, end, arrows::path_ends(arrow)?[end], shape);
        let (path, shapes) = path_and_shapes(store, arrow);
        let p = EndPath::at(store, arrow, &path, shapes, new, arrows::DRAG_OBSTACLE_LIMIT);
        let mut preview = arrow.clone();
        (preview.transform, preview.points, preview.waypoints) = (p.t, p.points, p.waypoints);
        (preview.bindings, preview.anchors) = (p.bindings, p.anchors);
        Some((preview, shape))
    }

    /// Move the chosen segment sideways by `by`, as one undo step. Unlike a drag it merges
    /// nothing, so the same piece can be moved on, or back.
    fn move_chosen(&mut self, by: Point, ctx: &mut Ctx) {
        self.flush_routes(ctx);
        self.sync_chosen(ctx.store);
        let Some(s) = self.chosen_segment(ctx.store) else { return };
        let Some(arrow) = self.segment_arrow(ctx.store) else { return };
        let across = |p: Point| if s.horizontal { p.y } else { p.x };
        // Along the segment: nothing to do.
        if across(by) == 0.0 {
            return;
        }
        let (id, path) = (arrow.id, path_of(arrow));
        let attached = [arrow.bindings.start, arrow.bindings.end]
            .map(|id| id.is_some_and(|id| ctx.store.doc.get_live(id).is_some()));
        let to = across(path[s.index]) + across(by);
        let (moved, j) = bends::shift_segment(&path, s.index, to, attached, None);
        if moved.len() > MAX_WAYPOINTS + 2 || alike(&moved, &path) {
            self.announce("Segment can't move further");
            return;
        }
        self.editor.begin();
        let (t, points) = path_from_abs(&moved, 0.0);
        arrows::write_path(&mut self.editor, ctx.store, id, t, points, bends::corners(&moved));
        // The bends stay unless the path is exactly the automatic one again.
        let back = ctx.store.doc.get_live(id).and_then(|a| arrows::back_on_automatic(ctx.store, a, SQUARE_EPS));
        let automatic = back.is_some();
        if let Some((t, points)) = back {
            arrows::write_route(&mut self.editor, ctx.store, id, t, points);
        }
        self.editor.commit();
        let Some(now) = ctx.store.doc.get_live(id).map(path_of) else { return };
        let of = segments(&now);
        let mid = middle([moved[j], moved[j + 1]]);
        // The same piece, whatever its number is now.
        let n = if automatic {
            let off = |i: &usize| dist_to_segment(mid, of[*i].ends[0], of[*i].ends[1]);
            (0..of.len()).filter(|&i| of[i].horizontal == s.horizontal).min_by(|a, b| off(a).total_cmp(&off(b)))
        } else {
            of.iter().position(|o| o.index == j)
        };
        let Some(n) = n else {
            self.drop_chosen();
            return;
        };
        self.choose(id, n, &of, ctx.camera);
        if automatic {
            self.announce(AUTOMATIC_AGAIN);
        } else {
            let axis = if s.horizontal { "y" } else { "x" };
            let at = coordinate(across(moved[j]));
            self.announce(format!("Segment {} of {} moved to {axis} {at}", n + 1, of.len()));
        }
    }

    /// Drop the bends at the two ends of the chosen segment and have the router join what is
    /// left on each side, as one undo step. With no bends left the arrow is automatic again.
    fn reset_chosen(&mut self, ctx: &mut Ctx) {
        self.flush_routes(ctx);
        self.sync_chosen(ctx.store);
        let Some(PathItem::Segment(n)) = self.chosen() else { return };
        let Some(s) = self.chosen_segment(ctx.store) else { return };
        let Some(arrow) = self.segment_arrow(ctx.store).cloned() else { return };
        let path = path_of(&arrow);
        let [a, b] = s.ends;
        let kept: Vec<Point> =
            arrow.waypoints.iter().copied().filter(|w| !bends::near(*w, a) && !bends::near(*w, b)).collect();
        if kept.len() == arrow.waypoints.len() {
            self.announce("Nothing to reset");
            return;
        }
        let joined = (!kept.is_empty()).then(|| {
            // The nearest points on each side that are still bends, or the arrow's ends.
            let stays = |i: &usize| kept.iter().any(|k| bends::near(*k, path[*i]));
            let last = path.len() - 1;
            let from = (1..=s.index).rev().find(stays).unwrap_or(0);
            let to = (s.index + 1..last).find(stays).unwrap_or(last);
            let end = |i: usize, bound: Option<ElementId>| {
                match bound.filter(|_| i == 0 || i == last).and_then(|id| ctx.store.doc.get_live(id)) {
                    Some(e) => {
                        pins::end_of(e, if i == 0 { arrow.anchors.start } else { arrow.anchors.end })
                    }
                    None => End::Free(path[i]),
                }
            };
            let join = |gap: Vec<Point>| {
                let mut joined = path[..from].to_vec();
                joined.extend(gap);
                joined.extend_from_slice(&path[to + 1..]);
                bends::tidy(&joined)
            };
            let mut ends = [end(from, arrow.bindings.start), end(to, arrow.bindings.end)];
            super::lifelines::orient(&mut ends);
            let [first, second] = ends;
            match (first, second) {
                // Two points: the router's two ways cost it the same, so the one that makes
                // the better path with what is left (never the old one, on a tie) wins.
                (End::Free(p), End::Free(q)) => {
                    let ways = [pt(q.x, p.y), pt(p.x, q.y)].map(|corner| join(vec![p, corner, q]));
                    let rank = |way: &Vec<Point>| (cost(way), alike(way, &path));
                    let [a, b] = ways;
                    if rank(&b).partial_cmp(&rank(&a)).is_some_and(|o| o.is_lt()) { b } else { a }
                }
                (start, end) => join(route(start, end, false)),
            }
        });
        let written = match joined.filter(|p| p.len() > 2) {
            Some(joined) if alike(&joined, &path) => {
                self.announce("Nothing to reset");
                return;
            }
            Some(joined) => Some((path_from_abs(&joined, 0.0), bends::corners(&joined))),
            None => arrows::automatic(ctx.store, &arrow).map(|route| (route, Vec::new())),
        };
        let Some(((t, points), waypoints)) = written else { return };
        self.editor.begin();
        arrows::write_path(&mut self.editor, ctx.store, arrow.id, t, points, waypoints);
        self.editor.commit();
        let Some(now) = ctx.store.doc.get_live(arrow.id).map(path_of) else { return };
        let of = segments(&now);
        if of.is_empty() {
            self.drop_chosen();
            return;
        }
        self.choose(arrow.id, n.min(of.len() - 1), &of, ctx.camera);
        let s = if of.len() == 1 { "" } else { "s" };
        self.announce(format!("Segment {} reset, {} segment{s}", n + 1, of.len()));
    }
}
