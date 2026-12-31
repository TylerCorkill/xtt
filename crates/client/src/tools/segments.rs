//! Segment handles: the segments of a selected elbow arrow can be found under the pointer.

use super::geom::*;
use super::*;

/// Distance within which a finger finds a segment (screen px). Mouse and pen: [`HANDLE_HIT_PX`].
pub const SEGMENT_TOUCH_PX: f32 = 20.0;
/// A segment is horizontal or vertical when its ends differ by no more than this (world units).
pub(crate) const SQUARE_EPS: f32 = 0.05;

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

impl Tools {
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
