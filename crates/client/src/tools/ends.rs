//! End handles: a single selected, unlocked arrow has a handle at its first and last point
//! instead of the resize box.

use super::geom::*;
use super::*;

/// Distance within which a finger finds an end (screen px). Mouse and pen: [`HANDLE_HIT_PX`].
pub const END_TOUCH_PX: f32 = 20.0;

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

    /// A press on an end: a drag from it moves the arrow.
    pub(crate) fn end_down(&mut self, p: PointerInfo) {
        let hit = self.selection.first().copied();
        self.state = State::Pressing { start: p.world, start_screen: p.screen, hit, select_on_up: None };
        self.touch();
    }
}
