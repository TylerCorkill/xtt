//! Reset path and dragging back onto the automatic route (XTT-10).

use super::avoid::crosses;
use super::*;

/// Two boxes and a hand-placed arrow between them, its middle segment dragged to x = 180.
fn placed() -> (H, ElementId) {
    let mut h = H::new();
    h.add(0.0, 0.0, 100.0, 100.0);
    h.add(400.0, 60.0, 100.0, 100.0);
    let arrow = h.arrow(Tool::Arrow, &[(50.0, 50.0), (450.0, 110.0)]);
    h.click_select(&[arrow]);
    h.drag_segment(arrow, 1, -70.0);
    h.tools.take_ops();
    (h, arrow)
}

fn announced(h: &mut H) -> Vec<String> {
    let said = |r| match r {
        UiRequest::Announce(m) => Some(m),
        _ => None,
    };
    h.tools.take_requests().into_iter().filter_map(said).collect()
}

#[test]
fn reset_gives_the_router_path_around_a_shape_in_the_way() {
    let (mut h, arrow) = placed();
    let block = h.add(230.0, 40.0, 40.0, 80.0);
    h.cmd(Command::ResetPath);
    assert!(h.el(arrow).waypoints.is_empty());
    h.assert_elbow(arrow);
    assert!(!crosses(&h.path(arrow), h.t_of(block)));
    assert_eq!(h.tools.selection, vec![arrow]);
    assert_eq!(announced(&mut h), ["Path reset"]);
    assert!(!h.tools.can_reset_path(&h.store));
}

#[test]
fn reset_changes_only_unlocked_elbow_arrows_with_bends_in_one_step() {
    let mut h = H::new();
    let bend = [(0.0, 0.0), (50.0, 0.0), (50.0, 100.0), (200.0, 100.0)];
    let place = |h: &mut H, y: f32| {
        let abs: Vec<_> = bend.iter().map(|&(x, dy)| (x, y + dy)).collect();
        let id = h.bent(&abs);
        let corners = geom::abs_points(&h.el(id))[1..3].to_vec();
        h.remote(id, Field::Waypoints(corners));
        id
    };
    let (a, b, locked) = (place(&mut h, 0.0), place(&mut h, 200.0), place(&mut h, 400.0));
    h.remote(locked, Field::Locked(true));
    let straight = place(&mut h, 600.0);
    h.remote(straight, Field::Routing(Routing::Straight));
    let plain = h.bent(&[(0.0, 800.0), (50.0, 800.0), (50.0, 900.0), (200.0, 900.0)]);
    let shape = h.add(600.0, 0.0, 100.0, 100.0);
    let all = [a, b, locked, straight, plain, shape];
    let before: Vec<_> = all.iter().map(|&id| (h.whole(id), h.el(id).bindings)).collect();

    h.click_select(&[locked, straight, plain, shape]);
    assert!(!h.tools.can_reset_path(&h.store));
    h.cmd(Command::ResetPath);
    assert!(h.tools.take_ops().is_empty() && !h.tools.can_undo());

    h.click_select(&all);
    h.cmd(Command::ResetPath);
    assert_eq!(announced(&mut h), ["2 paths reset"]);
    for (i, &id) in all.iter().enumerate() {
        if i < 2 {
            assert!(h.el(id).waypoints.is_empty());
            // Both ends are free: they stay where they are.
            let (was, now) = (h.path_of(&before[i].0), h.path(id));
            assert_eq!((now[0], now[now.len() - 1]), (was[0], was[was.len() - 1]));
        } else {
            assert_eq!(h.whole(id), before[i].0);
        }
        assert_eq!(h.el(id).bindings, before[i].1);
    }
    h.cmd(Command::Undo);
    for (i, &id) in all.iter().enumerate() {
        assert_eq!(h.whole(id), before[i].0);
    }
    assert!(!h.tools.can_undo());
}

#[test]
fn a_reset_spread_over_frames_is_one_step() {
    let (mut h, arrow) = placed();
    let before = h.whole(arrow);
    h.tools.routes.release_budget = 0;
    h.cmd(Command::ResetPath);
    let mut ctx = Ctx { store: &mut h.store, camera: &mut h.cam };
    h.tools.begin_frame();
    h.tools.route_queued(&mut ctx);
    assert!(h.el(arrow).waypoints.is_empty());
    h.cmd(Command::Undo);
    assert_eq!(h.whole(arrow), before);
}

#[test]
fn a_drag_back_to_within_6px_empties_the_bends() {
    for zoom in [0.5, 1.0, 4.0] {
        for (short, back) in [(5.0, true), (7.0, false)] {
            let (mut h, arrow) = placed();
            h.cam.zoom = zoom;
            let before = h.whole(arrow);
            // The automatic route's middle segment is at x = 250, this one at 180.
            h.drag_segment(arrow, 1, 70.0 - short / zoom);
            assert_eq!(h.el(arrow).waypoints.is_empty(), back, "{zoom} {short}");
            assert_eq!(announced(&mut h).contains(&"Path is automatic again".to_string()), back);
            if back {
                h.assert_elbow(arrow);
            }
            h.cmd(Command::Undo);
            assert_eq!(h.whole(arrow), before);
        }
    }
}

#[test]
fn after_a_drag_back_a_dropped_shape_is_avoided() {
    let (mut h, arrow) = placed();
    h.drag_segment(arrow, 1, 68.0);
    assert!(h.el(arrow).waypoints.is_empty());
    let block = h.add(600.0, 600.0, 40.0, 40.0);
    h.click_select(&[block]);
    // Onto the middle segment.
    h.drag((620.0, 620.0), (250.0, 80.0), NONE);
    assert!(!crosses(&h.path(arrow), h.t_of(block)), "{:?}", h.path(arrow));
}

#[test]
fn switching_the_arrow_type_empties_the_bends() {
    for routing in [Routing::Straight, Routing::Elbow] {
        let (mut h, arrow) = placed();
        if routing == Routing::Elbow {
            // A straight arrow that still carries bends.
            h.remote(arrow, Field::Routing(Routing::Straight));
        }
        let before = h.whole(arrow);
        let mut ctx = Ctx { store: &mut h.store, camera: &mut h.cam };
        h.tools.set_style(&mut ctx, Field::Routing(routing));
        assert!(h.el(arrow).waypoints.is_empty(), "{routing:?}");
        h.cmd(Command::Undo);
        assert_eq!(h.whole(arrow), before);
    }
}

impl H {
    fn path_of(&self, g: &super::segment_drag::Geometry) -> Vec<Point> {
        g.1.iter().map(|p| pt(g.0.x + p.x, g.0.y + p.y)).collect()
    }
}
