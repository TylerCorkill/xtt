//! Segment handles: a segment of a selected elbow arrow can be found under the pointer and
//! dragged sideways, which saves the path's corners as waypoints.

use super::geom::*;
use super::*;
use super::bends;
use xtt_doc::validate::MAX_WAYPOINTS;

/// Distance within which a finger finds a segment (screen px). Mouse and pen: [`HANDLE_HIT_PX`].
pub const SEGMENT_TOUCH_PX: f32 = 20.0;
/// A segment is horizontal or vertical when its ends differ by no more than this (world units).
pub(crate) const SQUARE_EPS: f32 = 0.05;

/// A drag that ends this close (screen px) to the automatic route hands the arrow back to it.
const BACK_PX: f32 = 6.0;
pub(crate) const AUTOMATIC_AGAIN: &str = "Path is automatic again";

/// A segment of the selected arrow found under the pointer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SegmentHit {
    /// Index of the segment's first point in the arrow's path.
    pub index: usize,
    pub horizontal: bool,
    /// Found at the handle in the segment's middle, which wins over a resize handle.
    pub dot: bool,
}

impl SegmentHit {
    pub(crate) fn cursor(self) -> &'static str {
        if self.horizontal { "ns-resize" } else { "ew-resize" }
    }
}

/// `Some(true)` for a horizontal segment, `Some(false)` for a vertical one, `None` for a
/// segment that is neither, or has no length.
pub(crate) fn orientation(a: Point, b: Point) -> Option<bool> {
    let (dx, dy) = ((b.x - a.x).abs(), (b.y - a.y).abs());
    match (dx > SQUARE_EPS, dy > SQUARE_EPS) {
        (true, false) => Some(true),
        (false, true) => Some(false),
        _ => None,
    }
}

/// A press on a segment, and the drag it may become.
#[derive(Clone, Debug)]
pub(crate) struct SegmentDrag {
    /// The arrow as the pointer went down.
    origin: Element,
    /// Its path then, on the board.
    path: Vec<Point>,
    /// The attached shapes then.
    shapes: [Option<bends::Shape>; 2],
    hit: SegmentHit,
    press: PointerInfo,
    dragging: bool,
}

impl SegmentDrag {
    pub(crate) fn cursor(&self) -> &'static str {
        self.hit.cursor()
    }
    pub(crate) fn dragging(&self) -> bool {
        self.dragging
    }
}

/// The live shapes `arrow`'s ends are attached to.
fn attached(store: &Store, arrow: &Element) -> [Option<bends::Shape>; 2] {
    [arrow.bindings.start, arrow.bindings.end]
        .map(|id| id.and_then(|id| store.doc.get_live(id)).map(|s| (s.into(), s.transform)))
}

impl Tools {
    pub(crate) fn segment_down(&mut self, hit: SegmentHit, press: PointerInfo, store: &Store) {
        let Some(origin) = self.segment_arrow(store).cloned() else { return };
        let path = origin.points.iter().map(|p| origin.local_to_world(*p)).collect();
        let shapes = attached(store, &origin);
        self.state = State::Segment(Box::new(SegmentDrag { origin, path, shapes, hit, press, dragging: false }));
        self.touch();
    }

    pub(crate) fn segment_drag(&mut self, d: &mut SegmentDrag, p: PointerInfo, ctx: &mut Ctx) {
        if !d.dragging {
            if dist(d.press.screen, p.screen) < DRAG_THRESHOLD_PX {
                return;
            }
            d.dragging = true;
            self.editor.begin();
        }
        self.move_segment(d, p, ctx);
    }

    pub(crate) fn segment_up(&mut self, mut d: Box<SegmentDrag>, p: PointerInfo, ctx: &mut Ctx) {
        if !d.dragging {
            // A click: select and deselect as a press anywhere else does.
            if self.handle_at(ctx.store, ctx.camera, d.press.world, d.press.is_touch).is_none() {
                self.press(d.press, ctx);
                self.select_up(p, ctx);
            }
            return;
        }
        // Once more: a shape may have moved since the last pointer move.
        self.move_segment(&mut d, p, ctx);
        // Dragged back onto the route xtt would choose: hand the arrow back to it. Compared
        // only if the drag wrote bends of its own, so a click or a full return changes nothing.
        let id = d.origin.id;
        let tolerance = BACK_PX / ctx.camera.zoom;
        let dragged = ctx.store.doc.get_live(id).filter(|a| self.editor.tx_changed() && !a.waypoints.is_empty());
        if !self.editor.tx_is_noop()
            && let Some((t, pts)) = dragged.and_then(|a| arrows::back_on_automatic(ctx.store, a, tolerance))
        {
            arrows::write_route(&mut self.editor, ctx.store, id, t, pts);
            self.announce(AUTOMATIC_AGAIN);
        }
        if self.editor.tx_is_noop() {
            self.editor.discard();
        } else {
            self.editor.commit();
        }
    }

    /// Write the path for a segment dragged to `p`, worked out from the path as it was at
    /// pointer-down.
    fn move_segment(&mut self, d: &mut SegmentDrag, p: PointerInfo, ctx: &mut Ctx) {
        let (o, i) = (&d.origin, d.hit.index);
        let across = |p: Point| if d.hit.horizontal { p.y } else { p.x };
        let by = across(p.world) - across(d.press.world);
        let mut path = d.path.clone();
        if by.abs() > SQUARE_EPS {
            let attached = attached(ctx.store, o).map(|s| s.is_some());
            path = bends::drag_segment(&d.path, i, across(d.path[i]) + by, attached, ctx.camera.zoom);
        }
        let same = path.len() == d.path.len() && path.iter().zip(&d.path).all(|(a, b)| bends::near(*a, *b));
        // Where it began, or too many bends to save: the arrow as it was.
        let kept = same || path.len() > MAX_WAYPOINTS + 2;
        let (path, waypoints) =
            if kept { (d.path.clone(), o.waypoints.clone()) } else { (path.clone(), bends::corners(&path)) };
        // The ends go where the shapes are now.
        let (t, points, waypoints) = match bends::follow(&path, &waypoints, d.shapes, attached(ctx.store, o), arrows::pins_of(ctx.store, o)) {
            Some((path, waypoints)) => {
                let (t, points) = path_from_abs(&path, 0.0);
                (t, points, waypoints)
            }
            None if kept => (o.transform, o.points.clone(), waypoints),
            None => {
                let (t, points) = path_from_abs(&path, 0.0);
                (t, points, waypoints)
            }
        };
        arrows::write_path(&mut self.editor, ctx.store, o.id, t, points, waypoints);
    }

    /// The arrow whose segments can be worked on: the one selected element, an unlocked,
    /// upright elbow arrow.
    pub fn segment_arrow<'s>(&self, store: &'s Store) -> Option<&'s Element> {
        let [id] = self.selection.as_slice() else { return None };
        store.doc.get_live(*id).filter(|e| arrows::is_elbow(e) && !e.locked && e.transform.rotation == 0.0)
    }

    /// The segment of the selected arrow under the world point `p`. Handles come first, then
    /// the nearest segment, the earlier one on a tie.
    pub fn segment_at(&self, store: &Store, camera: &Camera, p: Point, touch: bool) -> Option<SegmentHit> {
        let arrow = self.segment_arrow(store)?;
        let zoom = camera.zoom;
        // Screen px, edge included; the slack is for float error.
        let tol = if touch { SEGMENT_TOUCH_PX } else { HANDLE_HIT_PX } + 1e-3;
        let mut best: Option<(bool, f32, SegmentHit)> = None;
        for (index, w) in arrow.points.windows(2).enumerate() {
            let (a, b) = (arrow.local_to_world(w[0]), arrow.local_to_world(w[1]));
            let Some(horizontal) = orientation(a, b) else { continue };
            let middle = dist(p, pt((a.x + b.x) / 2.0, (a.y + b.y) / 2.0)) * zoom;
            let dot = dist(a, b) * zoom >= SEGMENT_HANDLE_MIN_PX && middle <= tol;
            let d = if dot { middle } else { dist_to_segment(p, a, b) * zoom };
            let better = best.is_none_or(|(on_dot, at, _)| (dot && !on_dot) || (dot == on_dot && d < at - 1e-3));
            if d <= tol && better {
                best = Some((dot, d, SegmentHit { index, horizontal, dot }));
            }
        }
        best.map(|b| b.2)
    }
}
