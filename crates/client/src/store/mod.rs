//! Local document replica + spatial index. OWNER: Eng 2.
//!
//! TODO(eng2): replace the linear scans with an `rstar` R-tree kept in sync on every apply.

use xtt_doc::{Applied, Document, Element, ElementId, Op, Point};
use xtt_protocol::Rect;

#[derive(Default)]
pub struct Store {
    pub doc: Document,
    /// Bumped whenever the visible document changes (renderer/ui dirty flag).
    pub version: u64,
}

impl Store {
    pub fn apply(&mut self, op: &Op) -> Applied {
        let r = self.doc.apply(op);
        if matches!(r, Applied::Changed(_)) {
            self.version += 1;
        }
        r
    }

    /// Topmost live element under `p` (world), with `tolerance` in world units.
    pub fn hit_test(&self, p: Point, tolerance: f32) -> Option<ElementId> {
        self.doc
            .visible_sorted()
            .into_iter()
            .rev()
            .find(|e| {
                let t = &e.transform;
                p.x >= t.x - tolerance && p.x <= t.x + t.w + tolerance
                    && p.y >= t.y - tolerance && p.y <= t.y + t.h + tolerance
            })
            .map(|e| e.id)
    }

    /// Live elements intersecting `r`, in paint order.
    pub fn query(&self, r: Rect) -> Vec<&Element> {
        self.doc
            .visible_sorted()
            .into_iter()
            .filter(|e| {
                let t = &e.transform;
                t.x <= r.x + r.w && t.x + t.w >= r.x && t.y <= r.y + r.h && t.y + t.h >= r.y
            })
            .collect()
    }
}
