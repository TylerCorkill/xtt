//! Arrow bindings: arrows attach to shapes under their start/end point and are
//! re-routed (locally, as normal undoable ops) whenever a bound shape moves. Straight
//! arrows aim at the other end; elbow arrows ([`Routing::Elbow`]) take the router's path,
//! around the shapes in the way (see [`clear_route`]).

use super::bends;
use super::lifelines;
use super::geom::*;
use super::pins;
use super::edit::Editor;
use super::budget::Job;
use super::router::{End, MARGIN, count_routing, route, route_around};
use super::{Ctx, Tools};
use crate::store::Store;
use std::collections::{BTreeSet, HashSet};
use xtt_doc::shapes;
use xtt_doc::validate::MAX_WAYPOINTS;
use xtt_doc::{
    Anchors, Bindings, Element, ElementId, ElementKind, Field, FieldTag, Point, Routing, Transform, paint_cmp,
};
use xtt_protocol::Rect;

/// Gap between an arrow tip and the bound shape's outline (world units).
pub const BIND_GAP: f32 = 4.0;
/// Most obstacles (end shapes aside) a route goes around while a gesture is in progress.
pub const DRAG_OBSTACLE_LIMIT: usize = 64;
/// The same when a change is final: on release, a nudge, a paste…
pub const RELEASE_OBSTACLE_LIMIT: usize = 256;
/// Shapes this close to an end shape are obstacles from the first round.
const SEED_REACH: f32 = 32.0;
/// Two moves this close on each axis are the same move.
const SAME_MOVE: f32 = 0.05;

/// Whether an arrow end at `p` can attach to `e`: inside it or within `tol` of its outline,
/// filled or not. A frame takes ends only that near its outline, from either side.
pub(crate) fn attaches_at(e: &Element, p: Point, tol: f32) -> bool {
    if shapes::is_frame(e) {
        dist(p, nearest_outline_point(e, p)) <= tol
    } else {
        hit_element(e, p, tol)
    }
}

/// Topmost bindable element (not a path) under `p`.
pub fn bind_target(store: &Store, p: Point, tol: f32, exclude: Option<ElementId>) -> Option<ElementId> {
    bind_targets(store, p, tol).into_iter().find(|id| Some(*id) != exclude)
}

/// Every bindable element under `p`, topmost first.
pub fn bind_targets(store: &Store, p: Point, tol: f32) -> Vec<ElementId> {
    let r = Rect { x: p.x - tol, y: p.y - tol, w: 2.0 * tol, h: 2.0 * tol };
    let mut ids: Vec<ElementId> = store
        .query(r)
        .into_iter()
        .rev()
        .filter(|e| !is_path_kind(e.kind) && attaches_at(e, p, tol))
        .map(|e| e.id)
        .collect();
    lifelines::prefer_bar(store, &mut ids);
    ids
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
        // Not round a frame: what is inside it may be far from the arrow.
        if let End::Shape { form, transform, .. } = end
            && !form.def.is_some_and(|d| d.frame)
        {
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

/// The pins of `arrow`'s ends that count: those on a live shape that takes one.
pub(crate) fn pins_of(store: &Store, arrow: &Element) -> [Option<Point>; 2] {
    let at = |id: Option<ElementId>, anchor: Option<Point>| {
        let shape = live(store, id).filter(|s| pins::pinnable(s.kind))?;
        anchor.map(|a| pins::settle(shape, &shape.transform, a))
    };
    [at(arrow.bindings.start, arrow.anchors.start), at(arrow.bindings.end, arrow.anchors.end)]
}

/// Write what an arrow is attached to and where, as one: never a pin without a shape.
pub(crate) fn attach(ed: &mut Editor, store: &mut Store, id: ElementId, bindings: Bindings, anchors: Anchors) {
    let anchors = Anchors {
        start: anchors.start.filter(|_| bindings.start.is_some()),
        end: anchors.end.filter(|_| bindings.end.is_some()),
    };
    let Some(a) = store.doc.get(id) else { return };
    if a.anchors == Anchors::default() && anchors == Anchors::default() {
        ed.set(store, id, Field::Bindings(bindings));
    } else if a.bindings != bindings || a.anchors != anchors {
        ed.set_forced(store, id, Field::Bindings(bindings));
        ed.set_forced(store, id, Field::Anchors(anchors));
    }
}

/// The two ends `arrow` is routed between and the live shapes it is bound to.
fn elbow_ends(store: &Store, arrow: &Element) -> Option<([End; 2], [Option<ElementId>; 2])> {
    let [from, to] = path_ends(arrow)?;
    let mut own = [arrow.bindings.start, arrow.bindings.end];
    let mut ends = [End::Free(from), End::Free(to)];
    let anchors = [arrow.anchors.start, arrow.anchors.end];
    for ((id, end), anchor) in own.iter_mut().zip(&mut ends).zip(anchors) {
        match live(store, *id) {
            Some(e) => *end = pins::end_of(e, anchor),
            None => *id = None,
        }
    }
    lifelines::orient(&mut ends);
    Some((ends, own))
}

/// An elbow arrow whose path was placed by hand: its bends are saved as waypoints.
pub fn is_hand_placed(e: &Element) -> bool {
    is_elbow(e) && !e.waypoints.is_empty()
}

/// Keep a hand-placed arrow's ends on its shapes and its bends where they were put, working
/// from where both were when the gesture began.
fn follow_bends(ed: &mut Editor, store: &mut Store, arrow: &Element) {
    if ed.carried(arrow.id) {
        return;
    }
    let (base, then) = ed.follow_base(store, arrow);
    let now = [arrow.bindings.start, arrow.bindings.end].map(|id| live(store, id));
    let was = now.map(|shape| {
        shape.map(|s| (Form::from(s), then.iter().find(|t| t.0 == s.id).map_or(s.transform, |t| t.1)))
    });
    let now = now.map(|shape| shape.map(|s| (Form::from(s), s.transform)));
    let path: Vec<Point> = base.points.iter().map(|p| base.local_to_world(*p)).collect();
    let (t, points, waypoints) = match bends::follow(&path, &base.waypoints, was, now, pins_of(store, arrow)) {
        Some((path, waypoints)) => {
            count_routing();
            let (t, points) = path_from_abs(&path, 0.0);
            (t, points, waypoints)
        }
        None => (base.transform, base.points, base.waypoints),
    };
    write_path(ed, store, arrow.id, t, points, waypoints);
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

/// The elbow that looks at its two ends only: what [`elbow`] falls back to.
fn plain_elbow(store: &Store, arrow: &Element) -> Option<(Transform, Vec<Point>)> {
    let (ends, own) = elbow_ends(store, arrow)?;
    Some(path_from_abs(&route(ends[0], ends[1], own[0].is_some() && own[0] == own[1]), 0.0))
}

/// Whether routing `arrow` means searching for a way round shapes: an elbow arrow that is
/// neither hand-placed nor a loop back to its shape.
pub(crate) fn needs_search(store: &Store, arrow: &Element) -> bool {
    is_elbow(arrow) && arrow.waypoints.is_empty() && !is_self_loop(store, arrow)
}

/// The elbow arrows Reset path applies to: selected, unlocked and hand-placed.
pub(crate) fn resettable<'s>(tools: &Tools, store: &'s Store) -> impl Iterator<Item = &'s Element> {
    tools.selection.iter().filter_map(|id| store.doc.get_live(*id)).filter(|e| is_hand_placed(e) && !e.locked)
}

/// Hand the selected arrows back to automatic routing, as one undo step. Routed like a nudge:
/// a frame's budget at a time.
pub(crate) fn reset_path(tools: &mut Tools, ctx: &mut Ctx) {
    if !tools.is_idle() {
        return;
    }
    let ids: Vec<ElementId> = resettable(tools, ctx.store).map(|e| e.id).collect();
    if ids.is_empty() {
        return;
    }
    tools.editor.begin();
    for &id in &ids {
        tools.routes.queue(Job::Reset(id));
    }
    let msg = match ids.len() {
        1 => "Path reset".to_string(),
        n => format!("{n} paths reset"),
    };
    tools.commit_release(ctx);
    tools.announce(msg);
    tools.touch();
}

/// Clear one arrow's bends and write its route. With no clear way it is the plain elbow.
pub(crate) fn reset(ed: &mut Editor, store: &mut Store, id: ElementId) {
    let Some(arrow) = store.doc.get_live(id).filter(|a| is_hand_placed(a) && !a.locked) else { return };
    if let Some((t, pts)) = automatic(store, arrow) {
        write_route(ed, store, id, t, pts);
    }
}

/// The path `arrow` would have if its bends weren't saved.
pub(crate) fn automatic(store: &Store, arrow: &Element) -> Option<(Transform, Vec<Point>)> {
    let mut arrow = arrow.clone();
    arrow.waypoints.clear();
    elbow(store, &arrow, RELEASE_OBSTACLE_LIMIT)
}

/// The automatic route of `arrow`, if its drawn path is on it: the same segments once pieces
/// of no length and in one line are merged, each within `tolerance` (world units).
pub(crate) fn back_on_automatic(store: &Store, arrow: &Element, tolerance: f32) -> Option<(Transform, Vec<Point>)> {
    let (t, pts) = automatic(store, arrow)?;
    let path = bends::tidy(&arrow.points.iter().map(|p| arrow.local_to_world(*p)).collect::<Vec<_>>());
    let auto = bends::tidy(&pts.iter().map(|p| pt(t.x + p.x, t.y + p.y)).collect::<Vec<_>>());
    let close = |(a, b): (&Point, &Point)| (a.x - b.x).abs() <= tolerance && (a.y - b.y).abs() <= tolerance;
    (path.len() == auto.len() && path.iter().zip(&auto).all(close)).then_some((t, pts))
}

/// Write an arrow's path: Transform, Points and Waypoints, all three with consecutive stamps
/// whenever any of them changes, so that one writer's whole path wins. A path with more bends
/// than can be saved is written without any (the server would refuse the whole batch): it
/// stays as drawn, and xtt chooses the route again.
pub(crate) fn write_path(
    ed: &mut Editor,
    store: &mut Store,
    id: ElementId,
    t: Transform,
    pts: Vec<Point>,
    mut waypoints: Vec<Point>,
) {
    if waypoints.len() > MAX_WAYPOINTS {
        waypoints.clear();
    }
    if store.doc.get(id).is_some_and(|a| a.transform != t || a.points != pts || a.waypoints != waypoints) {
        ed.set_forced(store, id, Field::Transform(t));
        ed.set_forced(store, id, Field::Points(pts));
        ed.set_forced(store, id, Field::Waypoints(waypoints));
    }
}

/// Write an automatic route, which has no waypoints.
pub(crate) fn write_route(ed: &mut Editor, store: &mut Store, id: ElementId, t: Transform, pts: Vec<Point>) {
    write_path(ed, store, id, t, pts, Vec::new());
}

/// Put `arrow` at `t` as part of moving the selection. The bends of a hand-placed one go with
/// it, and it then follows no shape in this transaction.
pub(crate) fn carry(ed: &mut Editor, store: &mut Store, id: ElementId, t: Transform) {
    let Some(arrow) = store.doc.get(id).filter(|a| is_hand_placed(a)) else {
        ed.set(store, id, Field::Transform(t));
        return;
    };
    // From where it was when the gesture began, so a long drag can't drift.
    let was = match ed.tx_before(id, FieldTag::Transform) {
        Some(&Field::Transform(was)) => was,
        _ => arrow.transform,
    };
    let bends = match ed.tx_before(id, FieldTag::Waypoints) {
        Some(Field::Waypoints(bends)) => bends,
        _ => &arrow.waypoints,
    };
    let bends = bends.iter().map(|p| pt(p.x + t.x - was.x, p.y + t.y - was.y)).collect();
    let points = arrow.points.clone();
    ed.carry(id);
    write_path(ed, store, id, t, points, bends);
}

/// Give a hand-placed arrow that is being resized or rotated its new `path` and `bends`,
/// `origin` being the arrow as the gesture found it. An end whose shape isn't in `selected`
/// is detached, as dragging does.
pub(crate) fn place_bends(
    tools: &mut Tools,
    ctx: &mut Ctx,
    origin: &Element,
    selected: &HashSet<ElementId>,
    path: &[Point],
    bends: Vec<Point>,
) {
    let keep = |id: Option<ElementId>| id.filter(|id| selected.contains(id));
    let bindings = Bindings { start: keep(origin.bindings.start), end: keep(origin.bindings.end) };
    attach(&mut tools.editor, ctx.store, origin.id, bindings, origin.anchors);
    tools.editor.carry(origin.id);
    // A pinned end goes to its pin, which scaling or turning the path needn't have done.
    let mut kept = origin.clone();
    kept.bindings = bindings;
    let pins = pins_of(ctx.store, &kept);
    let shapes = [bindings.start, bindings.end].map(|id| live(ctx.store, id).map(|s| (Form::from(s), s.transform)));
    let (mut path, mut bends) = (path.to_vec(), bends);
    for i in 0..2 {
        let (Some(anchor), Some(shape)) = (pins[i], shapes[i]) else { continue };
        let tip = path[if i == 0 { 0 } else { path.len() - 1 }];
        if !bends.is_empty() && !bends::near(tip, pins::point(&shape.1, anchor)) {
            (path, bends) = bends::reend(&path, &bends, i, tip, Some(shape), shapes[1 - i], pins);
        }
    }
    let (t, points) = path_from_abs(&path, 0.0);
    write_path(&mut tools.editor, ctx.store, origin.id, t, points, bends);
}

/// A straight arrow that is being resized or rotated keeps an end on its shape only if the
/// shape is in `selected` too; otherwise the end is detached and its pin cleared, as dragging
/// does.
pub(crate) fn keep_selected(tools: &mut Tools, ctx: &mut Ctx, origin: &Element, selected: &HashSet<ElementId>) {
    let keep = |id: Option<ElementId>| id.filter(|id| selected.contains(id));
    let bindings = Bindings { start: keep(origin.bindings.start), end: keep(origin.bindings.end) };
    if bindings != origin.bindings {
        attach(&mut tools.editor, ctx.store, origin.id, bindings, origin.anchors);
    }
}

/// Merge the corners a resize or rotation has left on top of each other or in a straight line.
pub(crate) fn merge_bends(ed: &mut Editor, store: &mut Store, id: ElementId) {
    let Some(arrow) = store.doc.get_live(id).filter(|a| is_hand_placed(a)) else { return };
    let path: Vec<Point> = arrow.points.iter().map(|p| arrow.local_to_world(*p)).collect();
    let merged = bends::tidy(&path);
    if merged.len() < path.len() && merged.len() <= MAX_WAYPOINTS + 2 {
        let (t, points) = path_from_abs(&merged, 0.0);
        write_path(ed, store, id, t, points, bends::corners(&merged));
    }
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
    tools.routes.defer();
    for mut arrow in changing {
        arrow.routing = routing;
        arrow.waypoints.clear();
        // An attached one that needs a search gets the plain elbow now and is queued.
        let attached = [arrow.bindings.start, arrow.bindings.end].into_iter().any(|id| live(ctx.store, id).is_some());
        let later = routing == Routing::Elbow && attached && needs_search(ctx.store, &arrow);
        if later {
            tools.routes.queue(Job::Attached(arrow.id));
        }
        let path = match routing {
            Routing::Elbow if later => plain_elbow(ctx.store, &arrow),
            Routing::Elbow => elbow(ctx.store, &arrow, RELEASE_OBSTACLE_LIMIT),
            // The two on-screen ends, then bound ones aimed again with the gap.
            Routing::Straight => path_ends(&arrow).map(|ends| {
                (arrow.transform, arrow.points) = path_from_abs(&ends, 0.0);
                routed(ctx.store, &arrow, RELEASE_OBSTACLE_LIMIT).unwrap_or((arrow.transform, arrow.points.clone()))
            }),
        };
        let Some((t, pts)) = path else { continue };
        tools.editor.set(ctx.store, arrow.id, Field::Routing(routing));
        write_route(&mut tools.editor, ctx.store, arrow.id, t, pts);
    }
    tools.reroute_moved(ctx);
    tools.commit_release(ctx);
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
    count_routing();
    let c = center(&arrow.transform);
    let mut pts: Vec<Point> =
        abs_points(arrow).into_iter().map(|p| rotate_about(p, c, arrow.transform.rotation)).collect();
    if pts.len() < 2 {
        return None;
    }
    let n = pts.len();
    let start0 = pts[0];
    let end0 = pts[n - 1];
    let [start_pin, end_pin] = pins_of(store, arrow);
    // Aim each bound end at the next point along the arrow (or the other shape's pin, else
    // its center).
    let spot = |e: &Element, pin: Option<Point>| pin.map_or_else(|| center(&e.transform), |p| pins::point(&e.transform, p));
    let start_aim = if n > 2 { pts[1] } else { b.map(|e| spot(e, end_pin)).unwrap_or(end0) };
    let end_aim = if n > 2 { pts[n - 2] } else { a.map(|e| spot(e, start_pin)).unwrap_or(start0) };
    // A pinned end stands off its pin, straight out of the outline.
    let tip = |e: &Element, pin: Option<Point>, aim: Point| match pin {
        Some(p) => {
            let mut out = pins::normal(e, &e.transform, p);
            // A lifeline's line is left towards the other end.
            if shapes::of(e).is_some_and(|d| lifelines::on_stem(d, &e.transform, p) && e.transform.rotation == 0.0) {
                out = pt(if aim.x >= pins::point(&e.transform, p).x - SAME_MOVE { 1.0 } else { -1.0 }, 0.0);
            }
            add(pins::point(&e.transform, p), pt(out.x * BIND_GAP, out.y * BIND_GAP))
        }
        None => boundary_point(e, aim, BIND_GAP),
    };
    if let Some(a) = a {
        pts[0] = tip(a, start_pin, start_aim);
    }
    if let Some(b) = b {
        pts[n - 1] = tip(b, end_pin, end_aim);
    }
    Some(path_from_abs(&pts, 0.0))
}

/// How far the open transaction has moved `id` without resizing or turning it.
fn translation(ed: &Editor, store: &Store, id: ElementId) -> Option<Point> {
    let &Field::Transform(was) = ed.tx_before(id, FieldTag::Transform)? else { return None };
    let now = live(store, Some(id))?.transform;
    (now.w == was.w && now.h == was.h && now.rotation == was.rotation).then(|| pt(now.x - was.x, now.y - was.y))
}

fn near(a: Point, b: Point) -> bool {
    (a.x - b.x).abs() <= SAME_MOVE && (a.y - b.y).abs() <= SAME_MOVE
}

/// Where `arrow` goes when the open transaction has moved both its shapes by the same amount:
/// there as a whole, points untouched. An arrow attached at one end does so only if it is
/// itself being moved along with its shape. Worked out from where things were when the
/// transaction began, so a long drag can't drift.
fn shift(ed: &Editor, store: &Store, arrow: &Element) -> Option<Transform> {
    if ed.tx_before(arrow.id, FieldTag::Points).is_some() {
        return None;
    }
    let own = match ed.tx_before(arrow.id, FieldTag::Transform) {
        Some(&Field::Transform(t)) => Some(t),
        _ => None,
    };
    let start = own.unwrap_or(arrow.transform);
    let by = match (arrow.bindings.start, arrow.bindings.end) {
        (Some(a), Some(b)) => {
            let d = translation(ed, store, a)?;
            near(d, translation(ed, store, b)?).then_some(d)?
        }
        (Some(s), None) | (None, Some(s)) => {
            own?;
            let (d, mine) = (translation(ed, store, s)?, translation(ed, store, arrow.id)?);
            near(d, mine).then_some(d)?
        }
        (None, None) => return None,
    };
    Some(Transform { x: start.x + by.x, y: start.y + by.y, ..start })
}

/// Route an elbow arrow that has been shifted whole, if it came to rest across something.
/// With no clear way it keeps the shifted path.
pub(crate) fn settle_shifted(ed: &mut Editor, store: &mut Store, id: ElementId) {
    let Some(arrow) = store.doc.get_live(id) else { return };
    let looped = arrow.bindings.start.is_some() && arrow.bindings.start == arrow.bindings.end;
    if !is_elbow(arrow) || !arrow.waypoints.is_empty() || looped {
        return;
    }
    let Some((ends, own)) = elbow_ends(store, arrow) else { return };
    let path: Vec<Point> = arrow.points.iter().map(|p| arrow.local_to_world(*p)).collect();
    if store.obstacles_crossed(&path, 0.0, own, &ends).is_empty() {
        return;
    }
    if let Some(path) = clear_route(store, ends, own, RELEASE_OBSTACLE_LIMIT) {
        let (t, pts) = path_from_abs(&path, 0.0);
        write_route(ed, store, id, t, pts);
    }
}

/// Re-route every arrow bound to one of `moved`, or shift it whole when both its shapes
/// moved alike (checking it against the board once the gesture is over). Uses the store's reverse binding index, so
/// it costs O(moved + bound arrows), not a scan of the document. `restored` are arrows whose
/// saved path was just put back (see [`Editor::take_restored`]): those keep it, unless an
/// attached shape is elsewhere now.
pub fn update_bound_arrows(tools: &mut Tools, ctx: &mut Ctx, moved: &[ElementId], restored: &[(ElementId, bool)]) {
    let limit = tools.obstacle_limit();
    let mut ids: HashSet<ElementId> = HashSet::new();
    for id in moved {
        // Deleting a shape leaves a straight arrow's points alone: only an elbow arrow is
        // routed again from where its end was.
        let gone = ctx.store.doc.get_live(*id).is_none();
        ids.extend(
            ctx.store.arrows_bound_to(*id).filter(|a| !gone || ctx.store.doc.get_live(*a).is_some_and(is_elbow)),
        );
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
    let gesture = tools.in_reshaping_gesture();
    let routes = &mut tools.routes;
    let store = &mut *ctx.store;
    tools.editor.derived(|ed| {
        for arrow in arrows {
            if is_hand_placed(&arrow) {
                follow_bends(ed, store, &arrow);
                continue;
            } else if let Some(t) = shift(ed, store, &arrow) {
                // A selected arrow is already there.
                if !near(pt(t.x, t.y), pt(arrow.transform.x, arrow.transform.y)) {
                    ed.set(store, arrow.id, Field::Transform(t));
                }
                if limit == RELEASE_OBSTACLE_LIMIT {
                    if routes.deferring() {
                        routes.queue(Job::Shifted(arrow.id));
                    } else {
                        settle_shifted(ed, store, arrow.id);
                    }
                }
                continue;
            }
            let bound = [arrow.bindings.start, arrow.bindings.end].into_iter().any(|id| live(store, id).is_some());
            let searches = bound && needs_search(store, &arrow);
            let path = if searches && routes.deferring() {
                routes.queue(Job::Attached(arrow.id));
                None
            } else if searches && gesture {
                if routes.allows(arrow.id) {
                    routes.charge(|| routed(store, &arrow, limit))
                } else {
                    plain_elbow(store, &arrow)
                }
            } else {
                routed(store, &arrow, limit)
            };
            if let Some((t, pts)) = path {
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
        if tools.routes.deferring() {
            tools.routes.queue(Job::Crossed(id));
        } else {
            route_crossed(&mut tools.editor, ctx.store, id);
        }
    }
}

/// Route one arrow that a shape has been dropped on. It keeps its path when there is no
/// clear way, and when it is by now deleted, locked, straight, hand-placed or a loop.
pub(crate) fn route_crossed(ed: &mut Editor, store: &mut Store, id: ElementId) {
    let Some(arrow) = store.doc.get_live(id) else { return };
    let looped = arrow.bindings.start.is_some() && arrow.bindings.start == arrow.bindings.end;
    if arrow.locked || looped || !is_elbow(arrow) || !arrow.waypoints.is_empty() {
        return;
    }
    let route = elbow_ends(store, arrow).and_then(|(ends, own)| clear_route(store, ends, own, RELEASE_OBSTACLE_LIMIT));
    if let Some(path) = route {
        let (t, pts) = path_from_abs(&path, 0.0);
        write_route(ed, store, id, t, pts);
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
    arrow.anchors = Anchors {
        start: origin.anchors.start.filter(|_| arrow.bindings.start.is_some()),
        end: origin.anchors.end.filter(|_| arrow.bindings.end.is_some()),
    };
    (arrow.transform, arrow.points) = path_from_abs(&ends, 0.0);
    let path = if !needs_search(ctx.store, &arrow) {
        elbow(ctx.store, &arrow, DRAG_OBSTACLE_LIMIT)
    } else if tools.routes.allows(origin.id) {
        tools.routes.charge(|| elbow(ctx.store, &arrow, DRAG_OBSTACLE_LIMIT))
    } else {
        plain_elbow(ctx.store, &arrow)
    };
    let Some((t, pts)) = path else { return };
    attach(&mut tools.editor, ctx.store, origin.id, arrow.bindings, arrow.anchors);
    write_path(&mut tools.editor, ctx.store, origin.id, t, pts, arrow.waypoints);
}
