//! Shaping an elbow arrow's path from the keyboard: Tab chooses a segment of the selected
//! arrow, the arrow keys move it, Backspace resets it and Escape lets go of it.

use super::geom::*;
use super::router::{BEND_COST, End, route};
use super::segments::{AUTOMATIC_AGAIN, SQUARE_EPS, orientation};
use super::*;
use super::bends;
use xtt_doc::validate::MAX_WAYPOINTS;

/// How far inside the view (screen px) an off-screen handle is brought.
const SHOW_MARGIN_PX: f32 = 48.0;

/// What Tab has chosen on the selected arrow. The arrow's ends (1.4) join the same order:
/// start end, segments, finish end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PathItem {
    /// A segment, counted from the start of the path from 0, zero-length ones left out.
    Segment(usize),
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
    /// The chosen segment.
    pub chosen: Option<usize>,
    /// How many there are: none without an arrow to shape.
    pub count: usize,
}

impl TabStops {
    /// Tab (`back`: Shift+Tab): the segment it chooses, or none when focus should move on.
    pub fn step(&mut self, back: bool) -> Option<usize> {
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
        let Some(arrow) = self.segment_arrow(store).filter(|_| idle) else { return TabStops::default() };
        let count = segments(&path_of(arrow)).len();
        let chosen = self.chosen.filter(|c| c.arrow == arrow.id && c.count == count);
        let chosen = chosen.map(|c| {
            let PathItem::Segment(n) = c.item;
            n
        });
        TabStops { chosen, count }
    }

    /// The item Tab has chosen.
    pub fn chosen(&self) -> Option<PathItem> {
        self.chosen.map(|c| c.item)
    }

    /// Let go of the chosen segment, if there is one.
    pub fn drop_chosen(&mut self) {
        if self.chosen.take().is_some() {
            self.touch();
        }
    }

    /// Let go of a segment that no longer stands: its arrow is no longer the one selected,
    /// or is locked or straight now (silently), or an undo or a re-route changed how many
    /// segments there are or which way this one runs (announced).
    pub(crate) fn sync_chosen(&mut self, store: &Store) {
        let Some(c) = self.chosen else { return };
        let Some(arrow) = self.segment_arrow(store).filter(|a| a.id == c.arrow) else {
            self.drop_chosen();
            return;
        };
        let now = segments(&path_of(arrow));
        let PathItem::Segment(n) = c.item;
        if now.len() != c.count || now.get(n).is_none_or(|s| s.horizontal != c.horizontal) {
            self.drop_chosen();
            self.announce("Arrow selected");
        }
    }

    pub(crate) fn chosen_segment(&self, store: &Store) -> Option<Segment> {
        let c = self.chosen?;
        let arrow = self.segment_arrow(store).filter(|a| a.id == c.arrow)?;
        let PathItem::Segment(n) = c.item;
        segments(&path_of(arrow)).get(n).copied()
    }

    /// Choose segment `n` of `of`, and pan its handle into view if it is outside it.
    fn choose(&mut self, arrow: ElementId, n: usize, of: &[Segment], camera: &mut Camera) {
        let s = of[n];
        self.chosen = Some(Chosen { arrow, item: PathItem::Segment(n), count: of.len(), horizontal: s.horizontal });
        let at = camera.world_to_screen(middle(s.ends));
        let back = |v: f32, len: f32| {
            let margin = SHOW_MARGIN_PX.min(len / 2.0);
            if v < 0.0 || v > len { v.clamp(margin, len - margin) - v } else { 0.0 }
        };
        camera.pan(back(at.x, camera.width), back(at.y, camera.height));
        self.touch();
    }

    /// Tab (`back`: Shift+Tab) on the focused canvas. False when focus should move on.
    pub(crate) fn tab(&mut self, back: bool, ctx: &mut Ctx) -> bool {
        self.sync_chosen(ctx.store);
        let Some(arrow) = self.segment_arrow(ctx.store) else { return false };
        let (id, of) = (arrow.id, segments(&path_of(arrow)));
        let chosen = self.chosen().map(|PathItem::Segment(n)| n);
        let Some(n) = (TabStops { chosen, count: of.len() }).step(back) else {
            self.drop_chosen();
            return false;
        };
        self.choose(id, n, &of, ctx.camera);
        let way = if of[n].horizontal { "horizontal" } else { "vertical" };
        self.announce(format!("Segment {} of {}, {way}", n + 1, of.len()));
        true
    }

    /// A key that acts on the chosen segment. False when there is none, or the key means
    /// something else.
    pub(crate) fn segment_key(&mut self, key: &str, mods: Modifiers, repeat: bool, ctx: &mut Ctx) -> bool {
        if self.chosen.is_none() || mods.cmd() || mods.alt {
            return false;
        }
        let step = if mods.shift { 10.0 } else { 1.0 };
        let by = match key {
            "ArrowLeft" => pt(-step, 0.0),
            "ArrowRight" => pt(step, 0.0),
            "ArrowUp" => pt(0.0, -step),
            "ArrowDown" => pt(0.0, step),
            "Backspace" => {
                if !repeat {
                    self.reset_chosen(ctx);
                }
                return true;
            }
            _ => return false,
        };
        self.move_chosen(by, ctx);
        true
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
            match (end(from, arrow.bindings.start), end(to, arrow.bindings.end)) {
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
