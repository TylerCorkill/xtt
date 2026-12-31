//! Moving, resizing, rotating and copying a hand-placed arrow (XTT-9).

use super::follow::off_outline;
use super::*;
use crate::tools::segments::orientation;
use xtt_doc::validate::MAX_WAYPOINTS;

/// Two boxes and an arrow with four saved bends, selected:
/// (100,50) (116,50) (116,130) (250,130) (250,110) (400,110).
fn placed() -> (H, ElementId, ElementId, ElementId) {
    let mut h = H::new();
    let a = h.add(0.0, 0.0, 100.0, 100.0);
    let b = h.add(400.0, 60.0, 100.0, 100.0);
    let arrow = h.arrow(Tool::Arrow, &[(50.0, 50.0), (450.0, 110.0)]);
    h.click_select(&[arrow]);
    h.drag_segment(arrow, 0, 80.0);
    h.add(900.0, 700.0, 20.0, 20.0);
    h.tools.take_ops();
    (h, a, b, arrow)
}

/// The arrow with a box it isn't attached to: a single arrow has no resize box.
fn resizable(h: &mut H, arrow: ElementId) {
    let far = h.live().iter().find(|e| e.transform.x == 900.0).unwrap().id;
    h.click_select(&[arrow, far]);
}

impl H {
    /// Square, upright, and every saved bend a corner of the path, in order.
    #[track_caller]
    fn assert_bent(&self, arrow: ElementId) {
        let (e, path) = (self.el(arrow), self.path(arrow));
        assert_eq!(e.transform.rotation, 0.0);
        assert!(path.windows(2).all(|w| orientation(w[0], w[1]).is_some()), "{path:?}");
        assert!(!e.waypoints.is_empty(), "{path:?}");
        let mut corners = path[1..path.len() - 1].iter();
        for bend in &e.waypoints {
            assert!(corners.any(|c| dist(*c, *bend) <= 0.05), "{bend:?} of {:?} not on {path:?}", e.waypoints);
        }
    }
}

/// The arrow with its shapes, so that it can be resized and rotated by the group's handles.
fn group(h: &mut H, ids: &[ElementId]) {
    h.click_select(ids);
}

fn frame_of(h: &H) -> Frame {
    h.tools.selection_frame(&h.store).unwrap()
}

/// Turn the selection by `angle`, in `steps` pointer moves.
fn turn(h: &mut H, angle: f32, steps: usize) {
    let frame = frame_of(h);
    let start = frame.handle_pos(Handle::Rotate, h.cam.zoom);
    h.down(start.x, start.y, NONE);
    let mut at = start;
    for i in 1..=steps {
        at = geom::rotate_about(start, frame.c, angle * i as f32 / steps as f32);
        h.mv(at.x, at.y, NONE);
    }
    h.up(at.x, at.y, NONE);
}

#[derive(Clone, Copy, Debug)]
enum Act {
    Move,
    Nudge,
    Resize,
    GroupResize,
    Rotate,
    Duplicate,
    Paste,
}

const ACTS: [Act; 7] = [Act::Move, Act::Nudge, Act::Resize, Act::GroupResize, Act::Rotate, Act::Duplicate, Act::Paste];

/// Do `act` to the arrow, returning the arrow it ends up as.
fn act(h: &mut H, what: Act, a: ElementId, b: ElementId, arrow: ElementId) -> ElementId {
    match what {
        Act::Move => {
            h.click_select(&[]);
            h.drag((180.0, 130.0), (210.0, 170.0), NONE);
        }
        Act::Nudge => {
            h.click_select(&[arrow]);
            h.cmd(Command::Nudge(10.0, 5.0));
        }
        Act::Resize => {
            resizable(h, arrow);
            h.drag_handle(Handle::SE, 60.0, 30.0);
        }
        Act::GroupResize => {
            group(h, &[a, b, arrow]);
            h.drag_handle(Handle::SE, 100.0, 60.0);
        }
        Act::Rotate => {
            group(h, &[a, b, arrow]);
            turn(h, std::f32::consts::FRAC_PI_2, 4);
        }
        Act::Duplicate => {
            group(h, &[a, b, arrow]);
            h.cmd(Command::Duplicate);
        }
        Act::Paste => {
            group(h, &[a, b, arrow]);
            let json = h.tools.copy_selection(&h.store).unwrap();
            let mut ctx = Ctx { store: &mut h.store, camera: &mut h.cam };
            assert!(h.tools.paste_json(&mut ctx, &json, None));
        }
    }
    match what {
        Act::Duplicate | Act::Paste => {
            *h.tools.selection.iter().find(|&&id| h.el(id).kind == ElementKind::Arrow).unwrap()
        }
        _ => arrow,
    }
}

#[test]
fn every_action_keeps_the_bends_and_is_one_undo_step() {
    for what in ACTS {
        let (mut h, a, b, arrow) = placed();
        let before = (h.whole(arrow), h.ends(arrow), h.live().len());
        let result = act(&mut h, what, a, b, arrow);
        h.assert_bent(result);
        assert_eq!(h.el(result).waypoints.len(), 4, "{what:?}");
        let after = (h.whole(result), h.ends(result), h.live().len());
        assert_ne!((&after.0, after.2), (&before.0, before.2), "{what:?}");
        h.cmd(Command::Undo);
        assert_eq!((h.whole(arrow), h.ends(arrow), h.live().len()), before, "{what:?}");
        h.cmd(Command::Redo);
        assert_eq!((h.whole(result), h.ends(result), h.live().len()), after, "{what:?}");
    }
}

#[test]
fn move_nudge_duplicate_and_paste_shift_every_corner_alike() {
    for what in [Act::Move, Act::Nudge, Act::Duplicate, Act::Paste] {
        let (mut h, a, b, arrow) = placed();
        let (path, bends) = (h.path(arrow), h.el(arrow).waypoints);
        let result = act(&mut h, what, a, b, arrow);
        let by = geom::sub(h.path(result)[0], path[0]);
        assert_ne!(by, pt(0.0, 0.0), "{what:?}");
        if matches!(what, Act::Duplicate | Act::Paste) {
            assert_eq!(by, pt(10.0, 10.0));
        }
        let shifted = |ps: &[Point]| ps.iter().map(|p| geom::add(*p, by)).collect::<Vec<_>>();
        let near = |x: &[Point], y: &[Point]| x.len() == y.len() && x.iter().zip(y).all(|(p, q)| dist(*p, *q) <= 0.05);
        assert!(near(&h.path(result), &shifted(&path)), "{what:?}: {:?}", h.path(result));
        assert!(near(&h.el(result).waypoints, &shifted(&bends)), "{what:?}");
    }
}

#[test]
fn attached_ends_still_follow_after_every_action() {
    for what in [Act::GroupResize, Act::Rotate, Act::Duplicate, Act::Paste] {
        let (mut h, a, b, arrow) = placed();
        let result = act(&mut h, what, a, b, arrow);
        let (start, end) = h.ends(result);
        let (start, end) = (start.unwrap(), end.unwrap());
        if matches!(what, Act::Duplicate | Act::Paste) {
            assert!(start != a && end != b, "{what:?}: the copy is attached to the new shapes");
        }
        let (path, bends) = (h.path(result), h.el(result).waypoints);
        h.click_select(&[]);
        h.click_select(&[end]);
        h.cmd(Command::Nudge(3.0, 7.0));
        let (now, kept) = (h.path(result), h.el(result).waypoints);
        assert_eq!(kept.len(), bends.len(), "{what:?}");
        assert_eq!(kept[..3], bends[..3], "{what:?}");
        assert_eq!(now[..now.len() - 2], path[..path.len() - 2], "{what:?}");
        assert!(off_outline(h.t_of(end), *now.last().unwrap()) <= 0.05, "{what:?}: {now:?}");
        h.assert_bent(result);
    }
}

#[test]
fn an_arrow_without_its_shapes_detaches_and_with_them_stays() {
    for what in [Act::Move, Act::Nudge, Act::Resize] {
        let (mut h, a, b, arrow) = placed();
        act(&mut h, what, a, b, arrow);
        assert_eq!(h.ends(arrow), (None, None), "{what:?}");
        h.cmd(Command::Undo);
        assert_eq!(h.ends(arrow), (Some(a), Some(b)), "{what:?}");
    }
    for what in [Act::GroupResize, Act::Rotate] {
        let (mut h, a, b, arrow) = placed();
        act(&mut h, what, a, b, arrow);
        assert_eq!(h.ends(arrow), (Some(a), Some(b)), "{what:?}");
    }
    let (mut h, a, b, arrow) = placed();
    group(&mut h, &[a, b, arrow]);
    h.cmd(Command::Nudge(10.0, 0.0));
    assert_eq!(h.ends(arrow), (Some(a), Some(b)));
    // With one of the two shapes: shifted once, and detached from the other.
    let (mut h, a, _, arrow) = placed();
    let path = h.path(arrow);
    group(&mut h, &[a, arrow]);
    h.drag((30.0, 0.0), (50.0, 30.0), NONE);
    assert_eq!(h.path(arrow), path.iter().map(|p| pt(p.x + 20.0, p.y + 30.0)).collect::<Vec<_>>());
    assert_eq!(h.ends(arrow), (Some(a), None));
    // An automatic arrow is nudged off its shapes too.
    let mut h = H::new();
    h.add(0.0, 0.0, 100.0, 100.0);
    h.add(400.0, 60.0, 100.0, 100.0);
    let arrow = h.arrow(Tool::Arrow, &[(50.0, 50.0), (450.0, 110.0)]);
    h.click_select(&[arrow]);
    h.cmd(Command::Nudge(0.0, 1.0));
    assert_eq!(h.ends(arrow), (None, None));
}

#[test]
fn a_quarter_turn_is_exact_and_others_stay_square() {
    let free = [(0.0, 0.0), (100.0, 0.0), (100.0, 60.0), (300.0, 60.0)];
    let others = |h: &mut H| h.bent(&[(0.0, 200.0), (300.0, 200.0)]);
    let make = || {
        let mut h = H::new();
        let arrow = h.bent(&free);
        h.remote(arrow, Field::Waypoints(vec![pt(100.0, 0.0), pt(100.0, 60.0)]));
        let other = others(&mut h);
        group(&mut h, &[arrow, other]);
        (h, arrow)
    };
    let (mut h, arrow) = make();
    let c = frame_of(&h).c;
    let path = h.path(arrow);
    turn(&mut h, std::f32::consts::FRAC_PI_2, 1);
    h.assert_bent(arrow);
    for (got, was) in h.path(arrow).iter().zip(&path) {
        let want = geom::rotate_about(*was, c, std::f32::consts::FRAC_PI_2);
        assert!(dist(*got, want) <= 0.05, "{got:?} != {want:?}");
    }
    for degrees in [30.0_f32, 45.0, 60.0, -45.0, 135.0] {
        let (mut h, arrow) = make();
        turn(&mut h, degrees.to_radians(), 3);
        h.assert_bent(arrow);
        let path = h.path(arrow);
        // Past halfway to the next quarter turn, segments swap direction.
        let swapped = degrees == 60.0 || degrees == 135.0;
        assert_eq!(orientation(path[0], path[1]), Some(!swapped), "{degrees}");
    }
}

#[test]
fn several_pointer_moves_rotate_like_one() {
    let angle = 1.1;
    for (hand_placed, straight) in [(false, false), (false, true), (true, false)] {
        let results: Vec<_> = [1, 7]
            .into_iter()
            .map(|steps| {
                let mut h = H::new();
                let a = h.add(0.0, 0.0, 100.0, 100.0);
                let c = h.add(0.0, 300.0, 100.0, 100.0);
                // One end on a shape of the group, the other free.
                let arrow = h.arrow(Tool::Arrow, &[(50.0, 50.0), (400.0, 250.0)]);
                if straight {
                    h.remote(arrow, Field::Routing(Routing::Straight));
                }
                if hand_placed {
                    h.click_select(&[arrow]);
                    h.drag_segment(arrow, 0, 40.0);
                }
                group(&mut h, &[a, c, arrow]);
                turn(&mut h, angle, steps);
                h.path(arrow)
            })
            .collect();
        assert_eq!(results[0].len(), results[1].len(), "{results:?}");
        assert!(results[0].iter().zip(&results[1]).all(|(p, q)| dist(*p, *q) <= 0.05), "{hand_placed}: {results:?}");
    }
}

#[test]
fn copies_without_the_shapes_are_unattached_with_the_same_bends() {
    let (mut h, _, _, arrow) = placed();
    let bends = h.el(arrow).waypoints;
    h.click_select(&[arrow]);
    h.cmd(Command::Duplicate);
    let copy = h.tools.selection[0];
    assert_eq!(h.ends(copy), (None, None));
    assert_eq!(h.el(copy).waypoints, bends.iter().map(|p| pt(p.x + 10.0, p.y + 10.0)).collect::<Vec<_>>());
    h.assert_bent(copy);
}

fn paste_one(h: &mut H, element: &str) -> Element {
    let json = format!(r#"{{"type":"xtt/elements","version":1,"elements":[{element}]}}"#);
    let mut ctx = Ctx { store: &mut h.store, camera: &mut h.cam };
    assert!(h.tools.paste_json(&mut ctx, &json, None), "{json}");
    h.el(h.tools.selection[0])
}

/// An arrow as a client copied it before routing existed, plus `more` fields.
fn clip(more: &str) -> String {
    let style = r#""text":"","stroke_color":[0,0,0,255],"fill_color":[0,0,0,0],"stroke_width":2.0,"stroke_style":"Solid","opacity":1.0,"font_size":20.0,"bindings":{"start":null,"end":null}"#;
    format!(
        r#"{{"id":"0192f0c0-0000-7000-8000-000000000001","kind":"Arrow","transform":{{"x":0.0,"y":0.0,"w":100.0,"h":50.0,"rotation":0.0}},"points":[{{"x":0.0,"y":0.0}},{{"x":100.0,"y":50.0}}],{style}{more}}}"#
    )
}

#[test]
fn older_clipboards_paste_and_bad_bends_are_dropped() {
    let mut h = H::new();
    let e = paste_one(&mut h, &clip(""));
    assert_eq!((e.routing, e.waypoints.len()), (Routing::Straight, 0));
    let e = paste_one(&mut h, &clip(r#","arrowheads":{"start":"None","end":"Arrow"},"routing":"Elbow","shape":"""#));
    assert_eq!((e.routing, e.waypoints.len()), (Routing::Elbow, 0));
    let bends = |n: usize, x: f32| {
        let one = format!(r#"{{"x":{x:?},"y":5.0}}"#);
        clip(&format!(r#","routing":"Elbow","waypoints":[{}]"#, vec![one; n].join(",")))
    };
    assert_eq!(paste_one(&mut h, &bends(MAX_WAYPOINTS, 3.0)).waypoints.len(), MAX_WAYPOINTS);
    for bad in [bends(MAX_WAYPOINTS + 1, 3.0), bends(2, 2.0e7)] {
        let e = paste_one(&mut h, &bad);
        assert_eq!((e.points.len(), e.waypoints.len()), (2, 0));
    }
}

#[test]
fn escape_and_a_second_finger_restore_path_bends_and_bindings() {
    for what in [Act::Move, Act::Resize, Act::GroupResize, Act::Rotate] {
        for finger in [false, true] {
            let (mut h, a, b, arrow) = placed();
            match what {
                Act::Move => h.click_select(&[]),
                Act::Resize => resizable(&mut h, arrow),
                _ => group(&mut h, &[a, b, arrow]),
            }
            let (from, to) = match what {
                Act::Move => (pt(180.0, 130.0), pt(210.0, 170.0)),
                Act::Rotate => {
                    let p = frame_of(&h).handle_pos(Handle::Rotate, 1.0);
                    (p, pt(p.x + 200.0, p.y + 100.0))
                }
                _ => {
                    let p = frame_of(&h).handle_pos(Handle::SE, 1.0);
                    (p, pt(p.x + 80.0, p.y + 40.0))
                }
            };
            let before = (h.whole(arrow), h.ends(arrow), h.t_of(a), h.t_of(b));
            let undo = h.tools.editor.can_undo();
            let at = |h: &mut H, p: Point, id| {
                let i = h.info(p.x, p.y, NONE);
                PointerInfo { is_touch: finger, pointer_id: id, ..i }
            };
            let p = at(&mut h, from, 1);
            h.ev(InputEvent::PointerDown(p));
            let p = at(&mut h, to, 1);
            h.ev(InputEvent::PointerMove(p));
            assert_ne!(h.whole(arrow), before.0, "{what:?}");
            if finger {
                let p = at(&mut h, pt(700.0, 700.0), 2);
                h.ev(InputEvent::PointerDown(p));
                h.ev(InputEvent::Blur);
            } else {
                h.escape();
            }
            assert_eq!((h.whole(arrow), h.ends(arrow), h.t_of(a), h.t_of(b)), before, "{what:?} {finger}");
            assert_eq!(h.tools.editor.can_undo(), undo);
            // Nothing new to undo: the step before is the segment drag.
            h.cmd(Command::Undo);
            assert!(h.el(arrow).waypoints.is_empty(), "{what:?} {finger}");
        }
    }
}

#[test]
fn a_resize_undo_racing_another_write_takes_one_writers_path() {
    let (mut h, a, b, arrow) = placed();
    act(&mut h, Act::GroupResize, a, b, arrow);
    h.tools.take_ops();
    let shared = h.store.doc.clone();
    let mut peer = shared.clone();
    let theirs: Vec<Op> = [
        Field::Transform(Transform { x: 0.0, y: 0.0, w: 7.0, h: 9.0, rotation: 0.0 }),
        Field::Points(vec![pt(0.0, 0.0), pt(7.0, 0.0), pt(7.0, 9.0)]),
        Field::Waypoints(vec![pt(7.0, 0.0)]),
    ]
    .into_iter()
    .map(|f| xtt_doc::ops::set(&mut peer, OTHER, arrow, f))
    .collect();
    h.cmd(Command::Undo);
    let undo = h.tools.take_ops();
    let whole = |first: &[Op], second: &[Op]| {
        let mut doc = shared.clone();
        for op in first.iter().chain(second) {
            doc.apply(op);
        }
        let e = doc.get(arrow).unwrap();
        (e.transform, e.points.clone(), e.waypoints.clone())
    };
    let got = whole(&undo, &theirs);
    assert_eq!(got, whole(&theirs, &undo));
    assert!(got == whole(&theirs, &[]) || got == whole(&undo, &[]), "{got:?}");
}
