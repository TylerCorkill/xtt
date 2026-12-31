//! Shapes dropped on elbow arrows (XTT-26).

use super::avoid::crosses;
use super::*;

type Snapshot = (Transform, Vec<Point>);

/// An arrow drawn on an empty board from (100, 200) to (600, 200).
fn line() -> (H, ElementId) {
    let mut h = H::new();
    let arrow = h.arrow(Tool::Arrow, &[(100.0, 200.0), (600.0, 200.0)]);
    (h, arrow)
}

/// Run `change` and check the arrow goes around whatever it placed or changed, in one undo step.
#[track_caller]
fn check(mut h: H, arrow: ElementId, change: impl FnOnce(&mut H) -> ElementId) {
    let before = h.geometry(arrow);
    let shapes = |h: &H| h.live().iter().filter(|e| e.id != arrow).map(|e| (e.id, e.transform)).collect::<Vec<_>>();
    let was = shapes(&h);
    let shape = change(&mut h);
    let after: Snapshot = h.geometry(arrow);
    assert_ne!(after, before, "not re-routed");
    assert!(!crosses(&h.path(arrow), h.t_of(shape)), "{:?} crosses {:?}", h.path(arrow), h.t_of(shape));
    let now = shapes(&h);
    h.cmd(Command::Undo);
    assert_eq!((h.geometry(arrow), shapes(&h)), (before, was), "one undo");
    h.cmd(Command::Redo);
    assert_eq!((h.geometry(arrow), shapes(&h)), (after, now), "redo");
}

/// Drag, checking that the arrow waits for the release.
#[track_caller]
fn drag_checked(h: &mut H, arrow: ElementId, from: (f32, f32), to: (f32, f32)) {
    let before = h.geometry(arrow);
    h.down(from.0, from.1, NONE);
    h.mv(to.0, to.1, NONE);
    assert_eq!(h.geometry(arrow), before, "moved under the pointer");
    h.up(to.0, to.1, NONE);
}

fn handle(h: &H, which: Handle) -> (f32, f32) {
    let p = h.tools.selection_frame(&h.store).unwrap().handle_pos(which, 1.0);
    (p.x, p.y)
}

#[test]
fn moving_resizing_and_rotating_onto_an_arrow() {
    let (mut h, arrow) = line();
    let s = h.add(300.0, 300.0, 100.0, 100.0);
    h.click_select(&[s]);
    check(h, arrow, |h| {
        drag_checked(h, arrow, (330.0, 330.0), (330.0, 180.0));
        s
    });

    let (mut h, arrow) = line();
    let s = h.add(300.0, 250.0, 100.0, 50.0);
    h.click_select(&[s]);
    check(h, arrow, |h| {
        let from = handle(h, Handle::N);
        drag_checked(h, arrow, from, (from.0, 150.0));
        s
    });

    let (mut h, arrow) = line();
    let s = h.add(250.0, 230.0, 200.0, 20.0);
    h.click_select(&[s]);
    check(h, arrow, |h| {
        let from = handle(h, Handle::Rotate);
        drag_checked(h, arrow, from, (450.0, 240.0));
        s
    });
}

#[test]
fn drawing_a_shape_or_sticky_onto_an_arrow() {
    let (h, arrow) = line();
    check(h, arrow, |h| {
        h.tool(Tool::Rectangle);
        drag_checked(h, arrow, (300.0, 150.0), (400.0, 250.0));
        h.tools.selection[0]
    });
    for tool in [Tool::Rectangle, Tool::Sticky] {
        let (h, arrow) = line();
        check(h, arrow, |h| {
            h.tool(tool);
            h.down(350.0, 200.0, NONE);
            h.up(350.0, 200.0, NONE);
            let id = h.tools.selection[0];
            h.commit("", None);
            id
        });
    }
}

#[test]
fn pasting_duplicating_and_nudging_onto_an_arrow() {
    let (mut h, arrow) = line();
    let s = h.add(300.0, 500.0, 100.0, 100.0);
    h.click_select(&[s]);
    let json = h.tools.copy_selection(&h.store).unwrap();
    h.click_select(&[]);
    h.mv(350.0, 200.0, NONE);
    check(h, arrow, |h| {
        let mut ctx = Ctx { store: &mut h.store, camera: &mut h.cam };
        h.tools.paste(&mut ctx, &json);
        h.tools.selection[0]
    });

    let (mut h, arrow) = line();
    let s = h.add(300.0, 140.0, 100.0, 55.0);
    h.click_select(&[s]);
    check(h, arrow, |h| {
        h.cmd(Command::Duplicate);
        h.tools.selection[0]
    });

    let (mut h, arrow) = line();
    let s = h.add(300.0, 201.0, 100.0, 50.0);
    h.click_select(&[s]);
    check(h, arrow, |h| {
        h.cmd(Command::Nudge(0.0, -10.0));
        s
    });
}

#[test]
fn text_growth_onto_an_arrow() {
    let (mut h, arrow) = line();
    let s = h.add(300.0, 220.0, 100.0, 50.0);
    check(h, arrow, |h| {
        h.tools.edit_element(&h.store, s);
        h.commit("a\nb\nc\nd\ne\nf", Some(pt(60.0, 200.0)));
        s
    });

    let (mut h, arrow) = line();
    let t = Transform { x: 300.0, y: 0.0, w: 200.0, h: 150.0, rotation: 0.0 };
    let op = xtt_doc::ops::create(&mut h.store.doc, OTHER, ElementKind::Sticky, vec![Field::Transform(t)]);
    h.store.apply(&op);
    check(h, arrow, |h| {
        h.tools.edit_element(&h.store, op.id());
        h.commit("tall", Some(pt(100.0, 300.0)));
        op.id()
    });
}

#[test]
fn escape_leaves_every_arrow_as_it_was() {
    let (mut h, detoured) = line();
    let first = h.add(300.0, 500.0, 100.0, 100.0);
    h.click_select(&[first]);
    h.drag((330.0, 530.0), (330.0, 180.0), NONE);
    h.drag((330.0, 180.0), (330.0, 530.0), NONE);
    let other = h.arrow(Tool::Arrow, &[(100.0, 400.0), (600.0, 400.0)]);
    let before = [h.geometry(detoured), h.geometry(other)];
    let s = h.add(150.0, 700.0, 100.0, 300.0);
    h.click_select(&[s]);
    h.down(180.0, 730.0, NONE);
    h.mv(180.0, 180.0, NONE);
    h.escape();
    assert_eq!([h.geometry(detoured), h.geometry(other)], before);
    assert_eq!(h.t_of(s).y, 700.0);
}

#[test]
fn cancel_and_blur_end_the_drag_like_a_release() {
    for blur in [false, true] {
        let (mut h, arrow) = line();
        let s = h.add(300.0, 300.0, 100.0, 100.0);
        h.click_select(&[s]);
        h.down(330.0, 330.0, NONE);
        h.mv(330.0, 180.0, NONE);
        if blur {
            h.ev(InputEvent::Blur);
        } else {
            let i = h.info(330.0, 180.0, NONE);
            h.ev(InputEvent::PointerCancel(i));
        }
        assert!(!crosses(&h.path(arrow), h.t_of(s)), "blur: {blur}");
    }
}

/// Drag a shape from below onto (350, 200) and check `arrow` isn't written.
#[track_caller]
fn assert_left_alone(h: &mut H, arrow: ElementId) {
    let before = h.geometry(arrow);
    let s = h.add(300.0, 500.0, 100.0, 100.0);
    h.click_select(&[s]);
    h.drag((330.0, 530.0), (330.0, 180.0), NONE);
    assert_eq!(h.geometry(arrow), before);
}

#[test]
fn some_arrows_are_never_changed_by_a_drop() {
    let (mut h, arrow) = line();
    h.straighten(arrow);
    assert_left_alone(&mut h, arrow);

    for field in [Field::Waypoints(vec![pt(350.0, 200.0)]), Field::Locked(true)] {
        let (mut h, arrow) = line();
        h.remote(arrow, field);
        assert_left_alone(&mut h, arrow);
    }

    // A self-loop, whose top run is at y = 168.
    let mut h = H::new();
    let a = h.add(200.0, 200.0, 200.0, 100.0);
    let looped = h.arrow(Tool::Arrow, &[(300.0, 250.0), (600.0, 250.0), (300.0, 250.0)]);
    assert_eq!(h.ends(looped), (Some(a), Some(a)));
    let before = h.geometry(looped);
    let s = h.add(300.0, 500.0, 60.0, 30.0);
    h.click_select(&[s]);
    h.drag((320.0, 510.0), (320.0, 165.0), NONE);
    assert_eq!(h.geometry(looped), before);

    // The shape surrounds a free end.
    let mut h = H::new();
    let arrow = h.arrow(Tool::Arrow, &[(350.0, 200.0), (600.0, 200.0)]);
    assert_left_alone(&mut h, arrow);

    // Merely nearby: the shape's top edge lies on the arrow.
    let (mut h, arrow) = line();
    let before = h.geometry(arrow);
    let s = h.add(300.0, 300.0, 100.0, 100.0);
    h.click_select(&[s]);
    h.drag((330.0, 330.0), (330.0, 230.0), NONE);
    assert_eq!((h.t_of(s).y, h.geometry(arrow)), (200.0, before));

    // Selected with the shape: it moves, and keeps its points.
    let (mut h, arrow) = line();
    let s = h.add(300.0, 300.0, 100.0, 100.0);
    h.click_select(&[s, arrow]);
    let points = h.el(arrow).points;
    h.drag((330.0, 330.0), (330.0, 180.0), NONE);
    assert_eq!(h.el(arrow).points, points);

    // Pasted and duplicated arrows, under a pasted or duplicated shape.
    for duplicate in [false, true] {
        let (mut h, arrow) = line();
        let s = h.add(300.0, 150.0, 100.0, 100.0);
        h.click_select(&[s, arrow]);
        let points = h.el(arrow).points;
        if duplicate {
            h.cmd(Command::Duplicate);
        } else {
            let json = h.tools.copy_selection(&h.store).unwrap();
            let mut ctx = Ctx { store: &mut h.store, camera: &mut h.cam };
            h.tools.paste(&mut ctx, &json);
        }
        let copy = *h.tools.selection.iter().find(|id| h.el(**id).kind == ElementKind::Arrow).unwrap();
        assert_eq!(h.el(copy).points, points, "duplicate: {duplicate}");
    }
}

#[test]
fn free_and_half_attached_arrows_go_around_with_free_ends_unmoved() {
    for attached in [false, true] {
        let mut h = H::new();
        if attached {
            h.add(0.0, 150.0, 100.0, 100.0);
        }
        let arrow = h.arrow(Tool::Arrow, &[(if attached { 50.0 } else { 100.0 }, 200.0), (600.0, 200.0)]);
        assert_eq!(h.ends(arrow).0.is_some(), attached);
        let ends = (h.path(arrow)[0], *h.path(arrow).last().unwrap());
        let s = h.add(300.0, 500.0, 100.0, 100.0);
        h.click_select(&[s]);
        h.drag((330.0, 530.0), (330.0, 180.0), NONE);
        assert!(!crosses(&h.path(arrow), h.t_of(s)));
        if !attached {
            assert_eq!(h.path(arrow)[0], ends.0);
        }
        assert_eq!(*h.path(arrow).last().unwrap(), ends.1);
    }
}

#[test]
fn with_no_clear_route_the_arrow_keeps_its_path() {
    let (mut h, arrow) = line();
    for (x, y, w, hh) in [(40.0, 140.0, 120.0, 20.0), (40.0, 240.0, 120.0, 20.0), (40.0, 160.0, 20.0, 80.0), (140.0, 160.0, 20.0, 80.0)] {
        h.add(x, y, w, hh);
    }
    assert_left_alone(&mut h, arrow);
}

#[test]
fn the_detour_stays_after_the_shape_is_moved_off_or_deleted() {
    for delete in [false, true] {
        let (mut h, arrow) = line();
        let s = h.add(300.0, 300.0, 100.0, 100.0);
        h.click_select(&[s]);
        h.drag((330.0, 330.0), (330.0, 180.0), NONE);
        let detour = h.geometry(arrow);
        if delete {
            h.cmd(Command::Delete);
        } else {
            h.drag((330.0, 180.0), (330.0, 600.0), NONE);
        }
        assert_eq!(h.geometry(arrow), detour, "delete: {delete}");
    }
}

#[test]
fn dropping_several_shapes_reroutes_every_arrow_they_cross() {
    let (mut h, first) = line();
    let second = h.arrow(Tool::Arrow, &[(100.0, 400.0), (600.0, 400.0)]);
    let a = h.add(200.0, 600.0, 80.0, 100.0);
    let b = h.add(400.0, 800.0, 80.0, 100.0);
    h.click_select(&[a, b]);
    h.drag((230.0, 630.0), (230.0, 180.0), NONE);
    assert!(!crosses(&h.path(first), h.t_of(a)));
    assert!(!crosses(&h.path(second), h.t_of(b)));
    assert!(h.path(first).len() > 2 && h.path(second).len() > 2);
}
