//! Arrow bindings: arrows attach to shapes under their start/end point and are
//! re-routed (locally, as normal undoable ops) whenever a bound shape moves. Straight
//! arrows aim at the other end; elbow arrows ([`Routing::Elbow`]) take the router's path.

use super::geom::*;
use super::router::{End, route};
use super::{Ctx, Tools};
use crate::store::Store;
use std::collections::HashSet;
use xtt_doc::{Bindings, Element, ElementId, ElementKind, Field, Point, Routing, Transform, paint_cmp};
use xtt_protocol::Rect;

/// Gap between an arrow tip and the bound shape's outline (world units).
pub const BIND_GAP: f32 = 4.0;

/// Topmost bindable element (not a path) under `p`.
pub fn bind_target(store: &Store, p: Point, tol: f32, exclude: Option<ElementId>) -> Option<ElementId> {
    bind_targets(store, p, tol).into_iter().find(|id| Some(*id) != exclude)
}

/// Every bindable element under `p`, topmost first.
pub fn bind_targets(store: &Store, p: Point, tol: f32) -> Vec<ElementId> {
    let r = Rect { x: p.x - tol, y: p.y - tol, w: 2.0 * tol, h: 2.0 * tol };
    store
        .query(r)
        .into_iter()
        .rev()
        .filter(|e| !is_path_kind(e.kind) && hit_element(e, p, tol))
        .map(|e| e.id)
        .collect()
}

fn live(store: &Store, id: Option<ElementId>) -> Option<&Element> {
    id.and_then(|id| store.doc.get_live(id))
}

pub fn is_elbow(e: &Element) -> bool {
    e.kind == ElementKind::Arrow && e.routing == Routing::Elbow
}

/// First and last point of a path element in world coordinates, rotation applied.
pub fn path_ends(e: &Element) -> Option<[Point; 2]> {
    let pts = abs_points(e);
    let c = center(&e.transform);
    let at = |p: &Point| rotate_about(*p, c, e.transform.rotation);
    (pts.len() >= 2).then(|| [at(&pts[0]), at(&pts[pts.len() - 1])])
}

/// Elbow geometry for `arrow`: each end on its live bound shape, else where it is now.
/// Upright, whatever the arrow's rotation was.
pub fn elbow(store: &Store, arrow: &Element) -> Option<(Transform, Vec<Point>)> {
    let [from, to] = path_ends(arrow)?;
    let end = |id, free| match live(store, id) {
        Some(e) => End::Shape { kind: e.kind, transform: e.transform },
        None => End::Free(free),
    };
    let (start, finish) = (end(arrow.bindings.start, from), end(arrow.bindings.end, to));
    let same_shape = matches!(start, End::Shape { .. }) && arrow.bindings.start == arrow.bindings.end;
    Some(path_from_abs(&route(start, finish, same_shape), 0.0))
}

/// An elbow arrow with both ends on one live shape: it loops, so it can't be made straight.
pub fn is_self_loop(store: &Store, e: &Element) -> bool {
    is_elbow(e) && e.bindings.start == e.bindings.end && live(store, e.bindings.start).is_some()
}

/// Switch the selected, unlocked arrows to `routing` and draw their paths again, as one undo
/// step. Arrows that already have it are left alone, and so are self-loops.
pub(crate) fn set_routing(tools: &mut Tools, ctx: &mut Ctx, routing: Routing) {
    let changing: Vec<Element> = tools
        .selected_elements(ctx.store)
        .into_iter()
        .filter(|e| e.kind == ElementKind::Arrow && !e.locked && e.routing != routing)
        .filter(|e| !is_self_loop(ctx.store, e))
        .cloned()
        .collect();
    if changing.is_empty() {
        return;
    }
    tools.editor.begin();
    for mut arrow in changing {
        arrow.routing = routing;
        let path = match routing {
            Routing::Elbow => elbow(ctx.store, &arrow),
            // The two on-screen ends, then bound ones aimed again with the gap.
            Routing::Straight => path_ends(&arrow).map(|ends| {
                (arrow.transform, arrow.points) = path_from_abs(&ends, 0.0);
                routed(ctx.store, &arrow).unwrap_or((arrow.transform, arrow.points.clone()))
            }),
        };
        let Some((t, pts)) = path else { continue };
        tools.editor.set(ctx.store, arrow.id, Field::Routing(routing));
        tools.editor.set(ctx.store, arrow.id, Field::Waypoints(Vec::new()));
        tools.editor.set(ctx.store, arrow.id, Field::Transform(t));
        tools.editor.set(ctx.store, arrow.id, Field::Points(pts));
    }
    tools.reroute_moved(ctx);
    tools.editor.commit();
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
    if is_elbow(arrow) {
        return elbow(store, arrow);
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

/// Route an elbow arrow that is being resized or rotated, `origin` being the arrow as the
/// gesture found it and `ends` where its ends are now. An end whose shape isn't in
/// `selected` is detached, as dragging does.
pub(crate) fn reshape_elbow(
    tools: &mut Tools,
    ctx: &mut Ctx,
    origin: &Element,
    selected: &HashSet<ElementId>,
    ends: [Point; 2],
) {
    let keep = |id: Option<ElementId>| id.filter(|id| selected.contains(id));
    let mut arrow = origin.clone();
    arrow.bindings = Bindings { start: keep(origin.bindings.start), end: keep(origin.bindings.end) };
    (arrow.transform, arrow.points) = path_from_abs(&ends, 0.0);
    let Some((t, pts)) = elbow(ctx.store, &arrow) else { return };
    tools.editor.set(ctx.store, origin.id, Field::Bindings(arrow.bindings));
    tools.editor.set(ctx.store, origin.id, Field::Transform(t));
    tools.editor.set(ctx.store, origin.id, Field::Points(pts));
}
