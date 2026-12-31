//! How much routing one frame does, so that a shape with many arrows stays smooth to drag.
//!
//! * While shapes are moved, resized or rotated, routes are searched until the frame's
//!   budget is used up (one search at least). An arrow that doesn't fit takes the plain
//!   elbow and keeps it for the rest of the gesture, so it doesn't flicker.
//! * On release (and on a nudge) every arrow gets its full route, a frame's budget at a
//!   time. The undo step stays open until the last one, and whatever would edit the board or
//!   change undo finishes them first.
//!
//! Work is counted in the router's search steps, not time, and the arrows go in a fixed
//! order, so the final paths don't depend on how fast the computer is.

use super::arrows::{self, RELEASE_OBSTACLE_LIMIT};
use super::router::take_work;
use super::{Ctx, State, Tools};
use std::collections::{HashSet, VecDeque};
use xtt_doc::{ElementId, ElementKind};

/// Search steps a frame of a gesture may spend before arrows take the plain elbow. Tuned
/// once from browser timings: the wasm router does 1,500 to 3,000 steps a millisecond.
pub const DRAG_BUDGET: u64 = 10_000;
/// The same for a frame of the routes after release.
pub const RELEASE_BUDGET: u64 = 30_000;
/// Charged per route on top of its search steps, for the obstacle queries around it.
const ROUTE_COST: u64 = 100;

/// A route still to do after a release.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Job {
    /// An arrow attached to a shape.
    Attached(ElementId),
    /// An arrow shifted whole: route it only if it came to rest across something.
    Shifted(ElementId),
    /// An arrow a shape was dropped on.
    Crossed(ElementId),
    /// A resized or rotated arrow with both ends free.
    Free(ElementId),
    /// A hand-placed arrow whose bends Reset path clears.
    Reset(ElementId),
}

pub struct Routes {
    /// Search steps per frame during a gesture ([`DRAG_BUDGET`]).
    pub drag_budget: u64,
    /// Search steps per frame after release ([`RELEASE_BUDGET`]).
    pub release_budget: u64,
    spent: u64,
    /// This frame has done a search.
    searched: bool,
    /// Arrows that keep the plain elbow until the gesture ends.
    plain: HashSet<ElementId>,
    queue: VecDeque<Job>,
    /// A release is being set up: queue its searches instead of doing them.
    defer: bool,
}

impl Default for Routes {
    fn default() -> Self {
        Self {
            drag_budget: DRAG_BUDGET,
            release_budget: RELEASE_BUDGET,
            spent: 0,
            searched: false,
            plain: HashSet::new(),
            queue: VecDeque::new(),
            defer: false,
        }
    }
}

impl Routes {
    /// Whether a release still has routes to do.
    pub fn pending(&self) -> bool {
        !self.queue.is_empty()
    }

    pub(crate) fn defer(&mut self) {
        self.defer = true;
    }

    pub(crate) fn deferring(&self) -> bool {
        self.defer
    }

    pub(crate) fn queue(&mut self, job: Job) {
        self.queue.push_back(job);
    }

    /// Whether `arrow` may be searched for during a gesture. Once refused, always refused
    /// until [`Routes::end_gesture`].
    pub(crate) fn allows(&mut self, arrow: ElementId) -> bool {
        if self.plain.contains(&arrow) {
            return false;
        }
        if self.searched && self.spent >= self.drag_budget {
            self.plain.insert(arrow);
            return false;
        }
        true
    }

    /// Run `f`, counting the router's work against this frame.
    pub(crate) fn charge<R>(&mut self, f: impl FnOnce() -> R) -> R {
        take_work();
        let out = f();
        self.count();
        out
    }

    /// Count the router's work since the last `take_work`, if there was any.
    fn count(&mut self) {
        let work = take_work();
        if work > 0 {
            self.spent += work + ROUTE_COST;
            self.searched = true;
        }
    }

    pub(crate) fn end_gesture(&mut self) {
        self.plain.clear();
    }
}

impl Tools {
    /// The frame is over: the budget starts over. Input handled between frames counts
    /// against the next one.
    pub fn begin_frame(&mut self) {
        self.routes.spent = 0;
        self.routes.searched = false;
    }

    /// Do as many of the released arrows' routes as this frame has budget left for.
    pub fn route_queued(&mut self, ctx: &mut Ctx) {
        self.run_jobs(ctx, false);
    }

    /// Do all of them now.
    pub(crate) fn flush_routes(&mut self, ctx: &mut Ctx) {
        self.run_jobs(ctx, true);
    }

    /// Whether there is anything to undo, counting a release still routing.
    pub fn can_undo(&self) -> bool {
        self.editor.can_undo() || self.routes.pending()
    }

    pub(crate) fn in_reshaping_gesture(&self) -> bool {
        matches!(self.state, State::Moving { .. } | State::Resizing { .. } | State::Rotating { .. })
    }

    /// In place of `editor.commit` for a release set up with [`Routes::defer`]: the undo
    /// step closes once its routes are done.
    pub(crate) fn commit_release(&mut self, ctx: &mut Ctx) {
        self.routes.defer = false;
        if self.routes.pending() {
            self.route_queued(ctx);
        } else {
            self.editor.commit();
        }
    }

    fn run_jobs(&mut self, ctx: &mut Ctx, all: bool) {
        if !self.routes.pending() {
            return;
        }
        while all || !(self.routes.searched && self.routes.spent >= self.routes.release_budget) {
            let Some(job) = self.routes.queue.pop_front() else { break };
            take_work();
            self.run_job(ctx, job);
            self.routes.count();
        }
        // Arrows aren't bound to, so there is nothing to follow up.
        self.editor.take_moved();
        if !self.routes.pending() {
            self.editor.commit();
        }
        self.sync_chosen(ctx.store);
        self.touch();
    }

    /// Route one arrow against the board as it is now. One that is by now deleted, straight
    /// or hand-placed is left alone.
    fn run_job(&mut self, ctx: &mut Ctx, job: Job) {
        match job {
            Job::Attached(id) => {
                let Some(arrow) = ctx.store.doc.get_live(id).filter(|a| a.kind == ElementKind::Arrow) else { return };
                if !arrows::needs_search(ctx.store, arrow) {
                    return;
                }
                if let Some((t, pts)) = arrows::routed(ctx.store, arrow, RELEASE_OBSTACLE_LIMIT) {
                    arrows::write_route(&mut self.editor, ctx.store, id, t, pts);
                }
            }
            Job::Shifted(id) => arrows::settle_shifted(&mut self.editor, ctx.store, id),
            Job::Crossed(id) => arrows::route_crossed(&mut self.editor, ctx.store, id),
            Job::Reset(id) => arrows::reset(&mut self.editor, ctx.store, id),
            Job::Free(id) => {
                let free = ctx.store.doc.get_live(id).is_some_and(|a| arrows::needs_search(ctx.store, a));
                if free {
                    self.route_free_arrow(ctx, id);
                }
            }
        }
    }
}
