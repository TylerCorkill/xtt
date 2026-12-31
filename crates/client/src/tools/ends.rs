//! End handles: a single selected, unlocked arrow has a handle at its first and last point
//! instead of the resize box.

use super::bends;
use super::edit::Editor;
use super::geom::*;
use super::pins;
use super::*;
use xtt_doc::{Anchors, Bindings};

const SNAP_STEP: f32 = std::f32::consts::PI / 12.0; // 15°
/// A drop that leaves the arrow shorter than this on screen puts the original back.
const MIN_ARROW_PX: f32 = 2.0;

/// Distance within which a finger finds an end (screen px). Mouse and pen: [`HANDLE_HIT_PX`].
pub const END_TOUCH_PX: f32 = 20.0;

/// A press on an end handle, and the drag it may become.
#[derive(Clone, Debug)]
pub(crate) struct EndDrag {
    /// The arrow as the pointer went down.
    origin: Element,
    /// Its path then, on the board, any rotation folded in.
    path: Vec<Point>,
    /// The attached shapes then.
    shapes: [Option<bends::Shape>; 2],
    /// 0 for the first point, 1 for the last.
    end: usize,
    press: PointerInfo,
    dragging: bool,
}

impl EndDrag {
    pub(crate) fn dragging(&self) -> bool {
        self.dragging
    }
}

/// The live shapes `b` attaches to.
fn shapes_of(store: &Store, b: Bindings) -> [Option<bends::Shape>; 2] {
    [b.start, b.end].map(|id| id.and_then(|id| store.doc.get_live(id)).map(|s| (Form::from(s), s.transform)))
}

impl Tools {
    /// The arrow that has end handles in place of a box: the one selected element, unlocked.
    pub(crate) fn end_arrow<'s>(&self, store: &'s Store) -> Option<&'s Element> {
        let [id] = self.selection.as_slice() else { return None };
        store.doc.get_live(*id).filter(|e| e.kind == ElementKind::Arrow && !e.locked)
    }

    /// Whether the selection is one arrow, locked or not: its box isn't something to grab.
    fn single_arrow(&self, store: &Store) -> bool {
        matches!(self.selected_elements(store).as_slice(), [e] if e.kind == ElementKind::Arrow)
    }

    /// The end of the selected arrow under the world point `p`. On a short arrow the reach
    /// is a third of the space between the ends, never under [`HANDLE_HIT_PX`]; where both
    /// ends are in reach the nearer wins, and the last point on a tie.
    pub(crate) fn end_at(&self, store: &Store, camera: &Camera, p: Point, touch: bool) -> Option<Handle> {
        let [first, last] = arrows::path_ends(self.end_arrow(store)?)?;
        let zoom = camera.zoom;
        let reach = if touch { END_TOUCH_PX } else { HANDLE_HIT_PX };
        // Screen px, edge included; the slack is for float error.
        let reach = reach.min((dist(first, last) * zoom / 3.0).max(HANDLE_HIT_PX)) + 1e-3;
        let (from_first, from_last) = (dist(p, first) * zoom, dist(p, last) * zoom);
        let (handle, d) =
            if from_first < from_last - 1e-3 { (Handle::Start, from_first) } else { (Handle::End, from_last) };
        (d <= reach).then_some(handle)
    }

    /// Whether `p` is inside the selection's frame, where a press drags the selection. Never
    /// so for a single arrow: only its line and ends are the arrow.
    pub(crate) fn inside_selection(&self, store: &Store, p: Point) -> bool {
        !self.single_arrow(store) && self.selection_frame(store).is_some_and(|f| f.contains(p))
    }

    /// Fix the selection for a right-click at `p`: the element under it, or nothing over
    /// empty board.
    pub fn context_select(&mut self, store: &Store, camera: &Camera, p: Point) {
        match self.hit(store, p, HIT_TOLERANCE_PX / camera.zoom) {
            Some(id) if !self.selection.contains(&id) => self.select(vec![id]),
            Some(_) => {}
            None if self.inside_selection(store, p) || self.end_at(store, camera, p, false).is_some() => {}
            None => self.select(Vec::new()),
        }
    }

    pub(crate) fn end_down(&mut self, handle: Handle, press: PointerInfo, store: &Store) {
        let Some(origin) = self.end_arrow(store).cloned() else { return };
        let (path, shapes) = path_and_shapes(store, &origin);
        if path.len() < 2 {
            return;
        }
        let end = usize::from(handle == Handle::End);
        self.state = State::DragEnd(Box::new(EndDrag { origin, path, shapes, end, press, dragging: false }));
        self.touch();
    }

    /// False once the arrow is gone: the drag then writes nothing more and leaves no undo step.
    pub(crate) fn end_drag(&mut self, d: &mut EndDrag, p: PointerInfo, ctx: &mut Ctx) -> bool {
        if !d.dragging {
            if dist(d.press.screen, p.screen) < DRAG_THRESHOLD_PX {
                return true;
            }
            d.dragging = true;
            self.editor.begin();
        }
        if ctx.store.doc.get_live(d.origin.id).is_none() {
            self.editor.discard();
            return false;
        }
        self.move_end(d, p, ctx, arrows::DRAG_OBSTACLE_LIMIT);
        true
    }

    pub(crate) fn end_up(&mut self, mut d: Box<EndDrag>, p: PointerInfo, ctx: &mut Ctx) {
        // A click changes nothing.
        if !d.dragging {
            return;
        }
        if ctx.store.doc.get_live(d.origin.id).is_none() {
            self.editor.discard();
            return;
        }
        self.move_end(&mut d, p, ctx, arrows::RELEASE_OBSTACLE_LIMIT);
        let length = |a: &Element| a.points.windows(2).map(|w| dist(w[0], w[1])).sum::<f32>();
        if ctx.store.doc.get_live(d.origin.id).is_some_and(|a| length(a) * ctx.camera.zoom < MIN_ARROW_PX) {
            self.editor.rollback(ctx.store);
        } else if self.editor.tx_is_noop() {
            self.editor.discard();
        } else {
            self.editor.commit();
        }
    }

    /// Write the arrow with its dragged end at `p`, worked out from how it was at
    /// pointer-down.
    fn move_end(&mut self, d: &mut EndDrag, p: PointerInfo, ctx: &mut Ctx, limit: usize) {
        let (i, other) = (d.end, 1 - d.end);
        let ends = [d.path[0], d.path[d.path.len() - 1]];
        let elbow = arrows::is_elbow(&d.origin);
        let zoom = ctx.camera.zoom;
        let mut to = self.snap(p.world);
        let mut bindings = d.origin.bindings;
        let kept = if i == 0 { bindings.end } else { bindings.start };
        // A straight arrow can't have both ends on one shape.
        let allow = |id| elbow || kept != Some(id);
        let mut hint = self.attach_at(ctx.store, to, zoom, p.is_touch, allow);
        // An attachment point in reach wins over shift's angle.
        if p.mods.shift && !elbow && hint.is_none_or(|h| h.snap.is_none()) {
            to = add(ends[other], snap_angle(sub(to, ends[other]), SNAP_STEP));
            hint = self.attach_at(ctx.store, to, zoom, p.is_touch, allow);
        }
        let target = hint.map(|h| h.id);
        *(if i == 0 { &mut bindings.start } else { &mut bindings.end }) = target;
        let shape = target.and_then(|id| ctx.store.doc.get_live(id));
        let dot = shape.zip(hint.and_then(|h| h.snap)).and_then(|(s, i)| pins::dot_anchors(s, &s.transform).get(i).copied());
        let anchor = dot.or_else(|| shape.and_then(|s| pins::anchor_at(s, &s.transform, to, zoom)));
        if let Some((s, dot)) = shape.zip(dot) {
            to = pins::point(&s.transform, dot);
        }
        self.set_hint(hint);
        let mut anchors = d.origin.anchors;
        *(if i == 0 { &mut anchors.start } else { &mut anchors.end }) = anchor;
        let end = NewEnd { end: i, to, bindings, anchors };
        let path = EndPath::at(ctx.store, &d.origin, &d.path, d.shapes, end, limit);
        path.write(&mut self.editor, ctx.store, d.origin.id);
        self.touch();
    }
}

/// An arrow's end `end` taken to `to`, attached and pinned as said.
#[derive(Clone, Copy, Debug)]
pub(crate) struct NewEnd {
    pub end: usize,
    pub to: Point,
    pub bindings: Bindings,
    pub anchors: Anchors,
}

/// What an arrow becomes with a [`NewEnd`].
pub(crate) struct EndPath {
    pub t: Transform,
    pub points: Vec<Point>,
    pub waypoints: Vec<Point>,
    pub bindings: Bindings,
    pub anchors: Anchors,
}

impl EndPath {
    /// `origin` is the arrow, `path` it on the board and `shapes` what it was attached to,
    /// all from before the change.
    pub(crate) fn at(
        store: &Store,
        origin: &Element,
        path: &[Point],
        shapes: [Option<bends::Shape>; 2],
        new: NewEnd,
        limit: usize,
    ) -> EndPath {
        let NewEnd { end: i, to, bindings, anchors } = new;
        let other = 1 - i;
        let mut moved = origin.clone();
        (moved.bindings, moved.anchors) = (bindings, anchors);
        let pins = arrows::pins_of(store, &moved);
        let now = shapes_of(store, bindings);
        let (t, points, waypoints) = if arrows::is_hand_placed(origin) {
            // The other end goes where its shape is by now.
            let mut was = shapes;
            let mut there = now;
            (was[i], there[i]) = (None, None);
            let (path, bends) = bends::follow(path, &origin.waypoints, was, there, pins)
                .unwrap_or_else(|| (path.to_vec(), origin.waypoints.clone()));
            let (path, bends) = bends::reend(&path, &bends, i, to, now[i], now[other], pins);
            let (t, points) = path_from_abs(&path, 0.0);
            (t, points, bends)
        } else {
            let mut arrow = moved;
            let mut path = path.to_vec();
            let at = if i == 0 { 0 } else { path.len() - 1 };
            path[at] = to;
            (arrow.transform, arrow.points) = path_from_abs(&path, 0.0);
            let route = if arrows::is_elbow(origin) {
                arrows::elbow(store, &arrow, limit)
            } else {
                arrows::routed(store, &arrow, limit)
            };
            let (t, points) = route.unwrap_or((arrow.transform, arrow.points));
            (t, points, Vec::new())
        };
        EndPath { t, points, waypoints, bindings, anchors }
    }

    /// Write it, inside the open transaction.
    pub(crate) fn write(self, ed: &mut Editor, store: &mut Store, id: ElementId) {
        // Bindings first: undo notes where the old shapes were.
        arrows::attach(ed, store, id, self.bindings, self.anchors);
        arrows::write_path(ed, store, id, self.t, self.points, self.waypoints);
    }
}

/// `arrow` on the board, any rotation folded in, and the shapes it is attached to.
pub(crate) fn path_and_shapes(store: &Store, arrow: &Element) -> (Vec<Point>, [Option<bends::Shape>; 2]) {
    let c = center(&arrow.transform);
    let turned = |p: Point| rotate_about(p, c, arrow.transform.rotation);
    (abs_points(arrow).into_iter().map(turned).collect(), shapes_of(store, arrow.bindings))
}
