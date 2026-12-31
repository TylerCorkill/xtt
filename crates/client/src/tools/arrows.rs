//! Arrow bindings: arrows attach to shapes under their start/end point and are
//! re-routed (locally, as normal undoable ops) whenever a bound shape moves. Straight
//! arrows aim at the other end; elbow arrows ([`Routing::Elbow`]) take the router's path,
//! around the shapes in the way (see [`clear_route`]).

use super::geom::*;
use super::edit::Editor;
use super::router::{End, MARGIN, route, route_around};
use super::{Ctx, Tools};
use crate::store::Store;
use std::collections::{BTreeSet, HashSet};
use xtt_doc::{Bindings, Element, ElementId, ElementKind, Field, Point, Routing, Transform, paint_cmp};
use xtt_protocol::Rect;

/// Gap between an arrow tip and the bound shape's outline (world units).
pub const BIND_GAP: f32 = 4.0;
/// Most obstacles (end shapes aside) a route goes around while a gesture is in progress.
pub const DRAG_OBSTACLE_LIMIT: usize = 64;
/// The same when a change is final: on release, a nudge, a paste…
pub const RELEASE_OBSTACLE_LIMIT: usize = 256;
/// Shapes this close to an end shape are obstacles from the first round.
const SEED_REACH: f32 = 32.0;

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

/// An elbow path between `ends` that crosses no obstacle, found in rounds: route around
/// what is known, ask the store what the path comes within [`MARGIN`] of, add that and route
/// again until nothing is new. `None` when there is no way, or there are more than `limit`
/// obstacles to go around.
pub fn clear_route(
    store: &Store,
    ends: [End; 2],
    own: [Option<ElementId>; 2],
    limit: usize,
) -> Option<Vec<Point>> {
    let mut found: Vec<(ElementId, Rect)> = Vec::new();
    for end in &ends {
        if let End::Shape { transform, .. } = end {
            let r = transform_aabb(transform);
            let near = Rect {
                x: r.x.min(r.x + r.w) - SEED_REACH,
                y: r.y.min(r.y + r.h) - SEED_REACH,
                w: r.w.abs() + 2.0 * SEED_REACH,
                h: r.h.abs() + 2.0 * SEED_REACH,
            };
            found.extend(store.obstacles_near(near, own, &ends));
        }
    }
    found.sort_unstable_by_key(|f| f.0);
    found.dedup_by_key(|f| f.0);
    let mut known: HashSet<ElementId> = found.iter().map(|f| f.0).collect();
    loop {
        if found.len() > limit {
            return None;
        }
        let path = if found.is_empty() {
            route(ends[0], ends[1], false)
        } else {
            let boxes: Vec<Rect> = found.iter().map(|f| f.1).collect();
            route_around(ends[0], ends[1], &boxes)?
        };
        let before = found.len();
        found.extend(store.obstacles_crossed(&path, MARGIN, own, &ends).into_iter().filter(|c| known.insert(c.0)));
        if found.len() == before {
            return Some(path);
        }
    }
}

/// The two ends `arrow` is routed between and the live shapes it is bound to.
fn elbow_ends(store: &Store, arrow: &Element) -> Option<([End; 2], [Option<ElementId>; 2])> {
    let [from, to] = path_ends(arrow)?;
    let mut own = [arrow.bindings.start, arrow.bindings.end];
    let mut ends = [End::Free(from), End::Free(to)];
    for (id, end) in own.iter_mut().zip(&mut ends) {
        match live(store, *id) {
            Some(e) => *end = End::Shape { kind: e.kind, transform: e.transform },
            None => *id = None,
        }
    }
    Some((ends, own))
}

/// Elbow geometry for `arrow`: each end on its live bound shape, else where it is now.
/// Upright, whatever the arrow's rotation was. It goes around shapes unless the arrow has a
/// hand-placed path or loops back to its shape; with no clear way within `limit` it is the
/// plain elbow.
pub fn elbow(store: &Store, arrow: &Element, limit: usize) -> Option<(Transform, Vec<Point>)> {
    let (ends, own) = elbow_ends(store, arrow)?;
    let same_shape = own[0].is_some() && own[0] == own[1];
    let clear = (!same_shape && arrow.waypoints.is_empty()).then(|| clear_route(store, ends, own, limit)).flatten();
    let path = clear.unwrap_or_else(|| route(ends[0], ends[1], same_shape));
    Some(path_from_abs(&path, 0.0))
}

/// Write a route: Transform and Points together whenever either changes.
pub(crate) fn write_route(ed: &mut Editor, store: &mut Store, id: ElementId, t: Transform, pts: Vec<Point>) {
    if store.doc.get(id).is_some_and(|a| a.transform != t || a.points != pts) {
        ed.set_forced(store, id, Field::Transform(t));
        ed.set_forced(store, id, Field::Points(pts));
    }
}

/// Geometry for `arrow` with endpoints snapped to its bound shapes' outlines.
/// None when the arrow has no live bindings.
pub fn routed(store: &Store, arrow: &Element, limit: usize) -> Option<(Transform, Vec<Point>)> {
    let a = live(store, arrow.bindings.start);
    let mut b = live(store, arrow.bindings.end);
    if a.is_some() && b.is_some() && arrow.bindings.start == arrow.bindings.end {
        b = None;
    }
    if a.is_none() && b.is_none() {
        return None;
    }
    if is_elbow(arrow) {
        return elbow(store, arrow, limit);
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
/// it costs O(moved + bound arrows), not a scan of the document. `restored` are arrows whose
/// saved path was just put back (see [`Editor::take_restored`]): those keep it, unless an
/// attached shape is elsewhere now.
pub fn update_bound_arrows(tools: &mut Tools, ctx: &mut Ctx, moved: &[ElementId], restored: &[(ElementId, bool)]) {
    let limit = tools.obstacle_limit();
    let mut ids: HashSet<ElementId> = HashSet::new();
    for id in moved {
        ids.extend(ctx.store.arrows_bound_to(*id));
    }
    for &(id, keep) in restored {
        if keep {
            ids.remove(&id);
        } else {
            ids.insert(id);
        }
    }
    if ids.is_empty() {
        return;
    }
    let mut arrows: Vec<Element> = ids.into_iter().filter_map(|id| ctx.store.doc.get_live(id)).cloned().collect();
    arrows.sort_by(paint_cmp); // deterministic order, as before
    let store = &mut *ctx.store;
    tools.editor.derived(|ed| {
        for arrow in arrows {
            if let Some((t, pts)) = routed(store, &arrow, limit) {
                write_route(ed, store, arrow.id, t, pts);
            }
        }
    });
}

/// Shapes among `changed` have just been placed or changed: route the elbow arrows their boxes
/// now cross around them. Selected, locked and self-loop arrows stay, as does (through
/// [`Store::elbow_arrows_crossing`]) any arrow that is straight, hand-placed, bound to the
/// shape or has an end inside it, and any arrow there is no clear route for.
pub(crate) fn route_around_dropped(tools: &mut Tools, ctx: &mut Ctx, changed: &[ElementId]) {
    let mut crossed = BTreeSet::new();
    for &shape in changed {
        crossed.extend(ctx.store.elbow_arrows_crossing(shape));
    }
    if crossed.is_empty() {
        return;
    }
    let selected: HashSet<ElementId> = tools.selection.iter().chain(changed).copied().collect();
    for id in crossed.into_iter().filter(|id| !selected.contains(id)) {
        let Some(arrow) = ctx.store.doc.get_live(id) else { continue };
        let looped = arrow.bindings.start.is_some() && arrow.bindings.start == arrow.bindings.end;
        if arrow.locked || looped {
            continue;
        }
        let route = elbow_ends(ctx.store, arrow)
            .and_then(|(ends, own)| clear_route(ctx.store, ends, own, RELEASE_OBSTACLE_LIMIT));
        if let Some(path) = route {
            let (t, pts) = path_from_abs(&path, 0.0);
            write_route(&mut tools.editor, ctx.store, id, t, pts);
        }
    }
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
    let Some((t, pts)) = elbow(ctx.store, &arrow, DRAG_OBSTACLE_LIMIT) else { return };
    tools.editor.set(ctx.store, origin.id, Field::Bindings(arrow.bindings));
    write_route(&mut tools.editor, ctx.store, origin.id, t, pts);
}
