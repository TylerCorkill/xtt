//! Arrow bindings: arrows attach to shapes under their start/end point and are
//! re-routed (locally, as normal undoable ops) whenever a bound shape moves.

use super::geom::*;
use super::{Ctx, Tools};
use crate::store::Store;
use std::collections::HashSet;
use xtt_doc::{Element, ElementId, Field, Point, Transform, paint_cmp};
use xtt_protocol::Rect;

/// Gap between an arrow tip and the bound shape's outline (world units).
pub const BIND_GAP: f32 = 4.0;

/// Topmost bindable element (not a path) under `p`.
pub fn bind_target(store: &Store, p: Point, tol: f32, exclude: Option<ElementId>) -> Option<ElementId> {
    let r = Rect { x: p.x - tol, y: p.y - tol, w: 2.0 * tol, h: 2.0 * tol };
    store
        .query(r)
        .into_iter()
        .rev()
        .find(|e| Some(e.id) != exclude && !is_path_kind(e.kind) && hit_element(e, p, tol))
        .map(|e| e.id)
}

fn live(store: &Store, id: Option<ElementId>) -> Option<&Element> {
    id.and_then(|id| store.doc.get_live(id))
}

/// Geometry for `arrow` with endpoints snapped to its bound shapes' outlines.
/// None when the arrow has no live bindings.
pub fn routed(store: &Store, arrow: &Element) -> Option<(Transform, Vec<Point>)> {
    let a = live(store, arrow.bindings.start);
    let mut b = live(store, arrow.bindings.end);
    if a.is_some() && b.is_some() && arrow.bindings.start == arrow.bindings.end {
        b = None;
    }
    if a.is_none() && b.is_none() {
        return None;
    }
    let c = center(&arrow.transform);
    let mut pts: Vec<Point> =
        abs_points(arrow).into_iter().map(|p| rotate_about(p, c, arrow.transform.rotation)).collect();
    if pts.len() < 2 {
        return None;
    }
    let n = pts.len();
    let start0 = pts[0];
    let end0 = pts[n - 1];
    // Aim each bound end at the next point along the arrow (or the other shape's center).
    let start_aim = if n > 2 { pts[1] } else { b.map(|e| center(&e.transform)).unwrap_or(end0) };
    let end_aim = if n > 2 { pts[n - 2] } else { a.map(|e| center(&e.transform)).unwrap_or(start0) };
    if let Some(a) = a {
        pts[0] = boundary_point(a, start_aim, BIND_GAP);
    }
    if let Some(b) = b {
        pts[n - 1] = boundary_point(b, end_aim, BIND_GAP);
    }
    Some(path_from_abs(&pts, 0.0))
}

/// Re-route every arrow bound to one of `moved`. Uses the store's reverse binding index, so
/// it costs O(moved + bound arrows), not a scan of the document.
pub fn update_bound_arrows(tools: &mut Tools, ctx: &mut Ctx, moved: &[ElementId]) {
    let mut ids: HashSet<ElementId> = HashSet::new();
    for id in moved {
        ids.extend(ctx.store.arrows_bound_to(*id));
    }
    if ids.is_empty() {
        return;
    }
    let mut arrows: Vec<Element> = ids.into_iter().filter_map(|id| ctx.store.doc.get_live(id)).cloned().collect();
    arrows.sort_by(paint_cmp); // deterministic order, as before
    let store = &mut *ctx.store;
    tools.editor.derived(|ed| {
        for arrow in arrows {
            if let Some((t, pts)) = routed(store, &arrow) {
                if t != arrow.transform {
                    ed.set(store, arrow.id, Field::Transform(t));
                }
                if pts != arrow.points {
                    ed.set(store, arrow.id, Field::Points(pts));
                }
            }
        }
    });
}
