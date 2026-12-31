//! Arrows whose ends move together are shifted whole (XTT-27).

use super::avoid::crosses;
use super::*;
use crate::tools::router::ROUTINGS;

/// Two boxes and an arrow from one to the other.
fn joined() -> (H, ElementId, ElementId, ElementId) {
    let mut h = H::new();
    let a = h.add(0.0, 0.0, 100.0, 100.0);
    let b = h.add(300.0, 200.0, 100.0, 100.0);
    let arrow = h.arrow(Tool::Arrow, &[(50.0, 50.0), (350.0, 250.0)]);
    h.tools.take_ops();
    (h, a, b, arrow)
}

fn moved_by(before: &(Transform, Vec<Point>), after: &(Transform, Vec<Point>), dx: f32, dy: f32) -> bool {
    before.1 == after.1
        && (after.0.x - before.0.x - dx).abs() <= 0.05
        && (after.0.y - before.0.y - dy).abs() <= 0.05
}

/// Drag from inside the first box by (`dx`, `dy`), returning how often anything was routed
/// before the release.
fn drag_by(h: &mut H, dx: f32, dy: f32) -> usize {
    let before = ROUTINGS.get();
    h.down(30.0, 30.0, NONE);
    for i in 1..=4 {
        h.mv(30.0 + dx * i as f32 / 4.0, 30.0 + dy * i as f32 / 4.0, NONE);
    }
    let during = ROUTINGS.get() - before;
    h.up(30.0 + dx, 30.0 + dy, NONE);
    during
}

#[test]
fn a_joined_pair_takes_its_arrow_along() {
    for selected in [false, true] {
        let (mut h, a, b, arrow) = joined();
        h.click_select(&[a, b, arrow][..if selected { 3 } else { 2 }]);
        let before = h.geometry(arrow);
        assert_eq!(drag_by(&mut h, 70.0, 40.0), 0, "selected: {selected}");
        let after = h.geometry(arrow);
        assert!(moved_by(&before, &after, 70.0, 40.0), "{before:?} {after:?}");
        let ops = h.tools.take_ops();
        assert!(!ops.iter().any(|o| matches!(o, Op::Set { field: Field::Points(_), .. })), "{ops:?}");
        // Neither undo nor redo moves it twice.
        h.cmd(Command::Undo);
        assert_eq!(h.geometry(arrow), before);
        h.cmd(Command::Redo);
        assert_eq!(h.geometry(arrow), after);
    }
}

#[test]
fn a_thousand_joined_pairs_drag_without_routing() {
    let mut h = H::new();
    let mut shapes = Vec::new();
    for i in 0..1000 {
        let (x, y) = ((i % 40) as f32 * 200.0, (i / 40) as f32 * 100.0);
        let ids = [h.add(x, y, 40.0, 40.0), h.add(x + 100.0, y, 40.0, 40.0)];
        let fields = vec![
            Field::Transform(Transform { x: x + 40.0, y: y + 20.0, w: 60.0, h: 0.0, rotation: 0.0 }),
            Field::Points(vec![pt(0.0, 0.0), pt(60.0, 0.0)]),
            Field::Routing(Routing::Elbow),
            Field::Bindings(xtt_doc::Bindings { start: Some(ids[0]), end: Some(ids[1]) }),
        ];
        let op = xtt_doc::ops::create(&mut h.store.doc, OTHER, ElementKind::Arrow, fields);
        h.store.apply(&op);
        shapes.extend(ids);
    }
    h.click_select(&shapes);
    assert_eq!(drag_by(&mut h, 13.0, 7.0), 0);
    assert!(h.tools.take_ops().iter().all(|o| !matches!(o, Op::Set { field: Field::Points(_), .. })));
}

#[test]
fn a_self_loop_shifts_whole() {
    let mut h = H::new();
    let a = h.add(0.0, 0.0, 200.0, 100.0);
    let looped = h.arrow(Tool::Arrow, &[(100.0, 50.0), (400.0, 50.0), (100.0, 50.0)]);
    h.click_select(&[a]);
    let before = h.geometry(looped);
    assert_eq!(drag_by(&mut h, 50.0, 60.0), 0);
    assert!(moved_by(&before, &h.geometry(looped), 50.0, 60.0));
}

#[test]
fn an_arrow_with_one_end_shifts_only_if_it_is_selected() {
    for selected in [false, true] {
        let mut h = H::new();
        let a = h.add(0.0, 0.0, 100.0, 100.0);
        let arrow = h.arrow(Tool::Arrow, &[(50.0, 50.0), (400.0, 250.0)]);
        h.click_select(&[a, arrow][..1 + usize::from(selected)]);
        let before = h.geometry(arrow);
        let routed = drag_by(&mut h, 20.0, 40.0);
        if selected {
            assert_eq!(routed, 0);
            assert!(moved_by(&before, &h.geometry(arrow), 20.0, 40.0));
        } else {
            assert_eq!(h.path(arrow).last(), Some(&pt(400.0, 250.0)));
            h.assert_elbow(arrow);
        }
    }
}

#[test]
fn locks() {
    let (mut h, a, b, arrow) = joined();
    h.remote(arrow, Field::Locked(true));
    h.click_select(&[a, b]);
    let before = h.geometry(arrow);
    assert_eq!(drag_by(&mut h, 30.0, 20.0), 0);
    assert!(moved_by(&before, &h.geometry(arrow), 30.0, 20.0));

    // A locked shape stays, so the arrow is routed between the two.
    let (mut h, a, b, arrow) = joined();
    h.remote(b, Field::Locked(true));
    h.click_select(&[a, b]);
    assert!(drag_by(&mut h, 30.0, 20.0) > 0);
    h.assert_elbow(arrow);
}

#[test]
fn a_nudge_shifts_and_resizing_or_rotating_the_pair_routes() {
    let (mut h, a, b, arrow) = joined();
    h.click_select(&[a, b]);
    let (before, routings) = (h.geometry(arrow), ROUTINGS.get());
    h.cmd(Command::Nudge(10.0, 0.0));
    assert_eq!(ROUTINGS.get(), routings);
    assert!(moved_by(&before, &h.geometry(arrow), 10.0, 0.0));

    for handle in [Handle::SE, Handle::Rotate] {
        let (mut h, a, b, arrow) = joined();
        h.click_select(&[a, b]);
        let routings = ROUTINGS.get();
        h.drag_handle(handle, 80.0, 60.0);
        assert!(ROUTINGS.get() > routings, "{handle:?}");
        h.assert_elbow(arrow);
    }
}

#[test]
fn a_pair_dropped_across_a_shape_is_routed_on_release() {
    let (mut h, a, b, arrow) = joined();
    // In the way of the upright run at x = 50, once the pair is 400 lower.
    let c = h.add(20.0, 520.0, 60.0, 40.0);
    h.click_select(&[a, b]);
    let (before, shapes) = (h.geometry(arrow), [h.t_of(a), h.t_of(b)]);
    h.down(30.0, 30.0, NONE);
    h.mv(30.0, 430.0, NONE);
    assert!(moved_by(&before, &h.geometry(arrow), 0.0, 400.0), "{:?}", h.path(arrow));
    assert!(crosses(&h.path(arrow), h.t_of(c)));
    h.up(30.0, 430.0, NONE);
    assert!(!crosses(&h.path(arrow), h.t_of(c)));
    let after = h.geometry(arrow);
    h.cmd(Command::Undo);
    assert_eq!((h.geometry(arrow), [h.t_of(a), h.t_of(b)]), (before, shapes));
    h.cmd(Command::Redo);
    assert_eq!(h.geometry(arrow), after);
}

#[test]
fn escape_puts_a_shifted_arrow_back_exactly() {
    let (mut h, a, b, arrow) = joined();
    h.click_select(&[a, b]);
    let before = h.geometry(arrow);
    h.down(30.0, 30.0, NONE);
    h.mv(43.3, 71.7, NONE);
    assert_ne!(h.geometry(arrow), before);
    h.escape();
    assert_eq!(h.geometry(arrow), before);
}

#[test]
fn a_straight_arrow_across_a_shape_is_only_shifted() {
    let (mut h, a, b, arrow) = joined();
    h.straighten(arrow);
    let before = h.geometry(arrow);
    let c = h.add(180.0, 540.0, 40.0, 40.0);
    h.click_select(&[a, b]);
    drag_by(&mut h, 0.0, 400.0);
    assert!(moved_by(&before, &h.geometry(arrow), 0.0, 400.0));
    let path = h.path(arrow);
    let mid = pt((path[0].x + path[1].x) / 2.0, (path[0].y + path[1].y) / 2.0);
    let t = h.t_of(c);
    assert!(mid.x > t.x && mid.x < t.x + t.w && mid.y > t.y && mid.y < t.y + t.h, "{path:?}");
}
