//! The routing budget per frame and the routes spread over frames after release (XTT-28).

use super::avoid::crosses;
use super::*;

const TINY: u64 = 1;
const LARGE: u64 = u64::MAX;

type Geometry = Vec<(Transform, Vec<Point>)>;

/// A hub with arrows to three boxes, a wall in the way of each.
struct Fan {
    h: H,
    hub: ElementId,
    walls: [ElementId; 3],
    arrows: [ElementId; 3],
}

fn fan(budget: u64) -> Fan {
    let mut h = H::new();
    let hub = h.add(0.0, 300.0, 100.0, 100.0);
    let ys = [0.0, 300.0, 600.0];
    let targets = ys.map(|y| h.add(600.0, y, 100.0, 100.0));
    let walls = [60.0, 260.0, 540.0].map(|y| h.add(300.0, y, 40.0, 180.0));
    let arrows = [0, 1, 2].map(|i| h.arrow(Tool::Arrow, &[(50.0, 350.0), (650.0, ys[i] + 50.0)]));
    assert_eq!(h.ends(arrows[1]), (Some(hub), Some(targets[1])));
    h.tools.routes.drag_budget = budget;
    h.tools.routes.release_budget = budget;
    h.click_select(&[hub]);
    h.tools.take_ops();
    Fan { h, hub, walls, arrows }
}

fn geometry(h: &H, ids: &[ElementId]) -> Geometry {
    ids.iter().map(|id| h.geometry(*id)).collect()
}

/// One frame of the app: the budget starts over, the input, then the queued routes.
fn frame(h: &mut H, input: impl FnOnce(&mut H)) {
    h.tools.begin_frame();
    input(h);
    let mut ctx = Ctx { store: &mut h.store, camera: &mut h.cam };
    h.tools.route_queued(&mut ctx);
}

/// Frames until nothing is left to route.
fn finish(h: &mut H) -> usize {
    let mut frames = 0;
    while h.tools.routes.pending() {
        frame(h, |_| {});
        frames += 1;
        assert!(frames < 100);
    }
    frames
}

/// Drag the hub down and right in four frames, and let go.
fn drag(h: &mut H) {
    frame(h, |h| h.down(30.0, 330.0, NONE));
    for i in 1..=4 {
        frame(h, |h| h.mv(30.0 + 5.0 * i as f32, 330.0 + 10.0 * i as f32, NONE));
    }
    frame(h, |h| h.up(50.0, 370.0, NONE));
}

#[test]
fn a_tiny_budget_leaves_plain_elbows_until_release() {
    let mut f = fan(TINY);
    let h = &mut f.h;
    frame(h, |h| h.down(30.0, 330.0, NONE));
    for i in 1..=4 {
        frame(h, |h| h.mv(30.0 + 5.0 * i as f32, 330.0 + 10.0 * i as f32, NONE));
        // One full route each frame, always the first in order; the others stay plain.
        h.assert_elbow(f.arrows[0]);
        h.assert_plain(f.arrows[1]);
        h.assert_plain(f.arrows[2]);
    }
    frame(h, |h| h.up(50.0, 370.0, NONE));
    assert!(h.tools.routes.pending());
    assert!(finish(h) >= 1, "spread over frames");
    for (arrow, wall) in f.arrows.into_iter().zip(f.walls) {
        h.assert_elbow(arrow);
        h.assert_around(arrow, wall);
    }
}

#[test]
fn an_arrow_that_fell_back_stays_plain_with_budget_to_spare() {
    let mut f = fan(TINY);
    let h = &mut f.h;
    frame(h, |h| h.down(30.0, 330.0, NONE));
    frame(h, |h| h.mv(35.0, 340.0, NONE));
    h.assert_plain(f.arrows[2]);
    h.tools.routes.drag_budget = LARGE;
    frame(h, |h| h.mv(40.0, 350.0, NONE));
    h.assert_plain(f.arrows[1]);
    h.assert_plain(f.arrows[2]);
    frame(h, |h| h.up(40.0, 350.0, NONE));
    finish(h);
    h.assert_elbow(f.arrows[2]);
    // The next gesture starts afresh.
    frame(h, |h| h.down(40.0, 350.0, NONE));
    frame(h, |h| h.mv(45.0, 360.0, NONE));
    h.assert_elbow(f.arrows[2]);
}

#[test]
fn resizing_and_rotating_keep_to_the_budget() {
    for handle in [Handle::SE, Handle::Rotate] {
        let mut f = fan(TINY);
        let h = &mut f.h;
        let p = h.tools.selection_frame(&h.store).unwrap().handle_pos(handle, 1.0);
        frame(h, |h| h.down(p.x, p.y, NONE));
        frame(h, |h| h.mv(p.x + 30.0, p.y + 20.0, NONE));
        h.assert_plain(f.arrows[2]);
        frame(h, |h| h.up(p.x + 30.0, p.y + 20.0, NONE));
        finish(h);
        for arrow in f.arrows {
            h.assert_elbow(arrow);
        }
    }
}

#[test]
fn one_undo_after_release_restores_everything() {
    let mut f = fan(TINY);
    let h = &mut f.h;
    let ids = [f.arrows[0], f.arrows[1], f.arrows[2]];
    let before = (h.t_of(f.hub), geometry(h, &ids));
    drag(h);
    finish(h);
    let after = (h.t_of(f.hub), geometry(h, &ids));
    assert_ne!(after, before);
    h.cmd(Command::Undo);
    assert_eq!((h.t_of(f.hub), geometry(h, &ids)), before);
    h.cmd(Command::Redo);
    assert_eq!((h.t_of(f.hub), geometry(h, &ids)), after);
}

/// A fan, plus an arrow the hub is dropped on and a joined pair that shifts onto a box.
/// Returns where the four other arrows end up.
fn crossed_and_shifted(budget: u64) -> Geometry {
    let mut f = fan(budget);
    let h = &mut f.h;
    let loose = h.arrow(Tool::Arrow, &[(-100.0, 440.0), (200.0, 440.0)]);
    let a = h.add(0.0, 800.0, 100.0, 100.0);
    let b = h.add(500.0, 800.0, 100.0, 100.0);
    let joined = h.arrow(Tool::Arrow, &[(50.0, 850.0), (550.0, 850.0)]);
    let in_the_way = h.add(300.0, 870.0, 40.0, 60.0);
    h.click_select(&[f.hub, a, b]);
    drag(h);
    finish(h);
    assert!(!crosses(&h.path(loose), h.t_of(f.hub)), "crossed arrow re-routed");
    assert!(!crosses(&h.path(joined), h.t_of(in_the_way)), "shifted arrow re-routed");
    let mut ids = f.arrows.to_vec();
    ids.extend([loose, joined]);
    geometry(h, &ids)
}

#[test]
fn the_final_paths_do_not_depend_on_the_budget() {
    assert_eq!(crossed_and_shifted(TINY), crossed_and_shifted(LARGE));
}

/// A release with two routes still to do, and everything as it was before the drag.
fn released() -> (Fan, Geometry) {
    let mut f = fan(TINY);
    let before = geometry(&f.h, &f.arrows);
    drag(&mut f.h);
    assert!(f.h.tools.routes.pending());
    f.h.assert_plain(f.arrows[2]);
    (f, before)
}

type Action = (&'static str, fn(&mut H));

#[test]
fn edits_undo_and_blur_finish_the_routes_first() {
    let actions: [Action; 4] = [
        ("new gesture", |h| h.drag((900.0, 900.0), (950.0, 950.0), NONE)),
        ("nudge", |h| h.cmd(Command::Nudge(1.0, 0.0))),
        ("tool change then drawing", |h| {
            h.rect(900.0, 900.0, 50.0, 50.0);
        }),
        ("blur", |h| h.ev(InputEvent::Blur)),
    ];
    for (name, action) in actions {
        let (mut f, before) = released();
        let h = &mut f.h;
        let hub = h.t_of(f.hub);
        action(h);
        if name == "nudge" {
            // Its own release is spread in turn.
            finish(h);
            h.cmd(Command::Undo);
            assert_eq!(h.t_of(f.hub), hub, "{name}");
        }
        assert!(!h.tools.routes.pending(), "{name}");
        for arrow in f.arrows {
            h.assert_elbow(arrow);
        }
        if name == "tool change then drawing" {
            h.cmd(Command::Undo);
        }
        h.cmd(Command::Undo);
        assert_eq!(geometry(h, &f.arrows), before, "{name}");
    }
}

#[test]
fn undo_during_the_release_undoes_the_whole_drag() {
    let (mut f, before) = released();
    assert!(f.h.tools.can_undo(), "the open step can be undone");
    f.h.cmd(Command::Undo);
    assert!(!f.h.tools.routes.pending());
    assert_eq!(geometry(&f.h, &f.arrows), before);
    assert_eq!(f.h.t_of(f.hub).x, 0.0);
}

#[test]
fn pan_zoom_and_a_peers_edit_do_not_finish_them() {
    let (mut f, _) = released();
    let h = &mut f.h;
    let ctrl = Modifiers { ctrl: true, ..NONE };
    h.ev(InputEvent::Wheel { screen: pt(10.0, 10.0), dx: 20.0, dy: 20.0, mods: NONE });
    h.ev(InputEvent::Wheel { screen: pt(10.0, 10.0), dx: 0.0, dy: -10.0, mods: ctrl });
    h.cmd(Command::ZoomToFit);
    h.tool(Tool::Hand);
    h.drag((900.0, 900.0), (950.0, 950.0), NONE);
    h.tool(Tool::Select);
    h.mv(20.0, 20.0, NONE);
    h.escape();
    h.remote(f.walls[2], Field::Opacity(0.5));
    assert!(h.tools.routes.pending());
    h.assert_plain(f.arrows[2]);
    finish(h);
    h.assert_elbow(f.arrows[2]);
}

#[test]
fn a_queued_arrow_a_peer_has_taken_over_is_skipped() {
    let changes = [Field::Deleted(true), Field::Routing(Routing::Straight), Field::Waypoints(vec![pt(1.0, 2.0)])];
    for change in changes {
        let (mut f, _) = released();
        let h = &mut f.h;
        h.remote(f.arrows[2], change.clone());
        let left = h.geometry(f.arrows[2]);
        h.tools.take_ops();
        finish(h);
        assert_eq!(h.geometry(f.arrows[2]), left, "{change:?}");
        assert!(h.tools.take_ops().iter().all(|o| !matches!(o, Op::Set { id, .. } if *id == f.arrows[2])));
        h.assert_elbow(f.arrows[1]);
    }
}

#[test]
fn a_duplicate_spreads_its_routes_over_frames() {
    let mut f = fan(TINY);
    let h = &mut f.h;
    h.cmd(Command::SelectAll);
    frame(h, |h| h.cmd(Command::Duplicate));
    assert!(h.tools.routes.pending(), "not all in one frame");
    finish(h);
    h.cmd(Command::Undo);
    assert_eq!(h.live().len(), 10, "the copies and their routes are one undo step");
}

#[test]
fn switching_to_elbow_spreads_its_routes_over_frames() {
    let mut f = fan(TINY);
    let h = &mut f.h;
    h.tools.select(f.arrows.to_vec());
    let set = |h: &mut H, routing| {
        let mut ctx = Ctx { store: &mut h.store, camera: &mut h.cam };
        h.tools.set_style(&mut ctx, Field::Routing(routing));
    };
    frame(h, |h| set(h, Routing::Straight));
    finish(h);
    frame(h, |h| set(h, Routing::Elbow));
    assert!(h.tools.routes.pending(), "not all in one frame");
    finish(h);
    for (arrow, wall) in f.arrows.into_iter().zip(f.walls) {
        h.assert_elbow(arrow);
        h.assert_around(arrow, wall);
    }
}
