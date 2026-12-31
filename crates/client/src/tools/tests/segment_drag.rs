//! Dragging a segment (XTT-7).

use super::*;
use crate::tools::segments::orientation;
use xtt_doc::validate::MAX_WAYPOINTS;

pub(super) type Geometry = (Transform, Vec<Point>, Vec<Point>);

impl H {
    pub(super) fn whole(&self, id: ElementId) -> Geometry {
        let e = self.el(id);
        (e.transform, e.points, e.waypoints)
    }
    #[track_caller]
    pub(super) fn assert_square(&self, id: ElementId) {
        let path = self.path(id);
        assert!(path.windows(2).all(|w| orientation(w[0], w[1]).is_some()), "{path:?}");
    }
    /// The path on the screen.
    fn screen_path(&self, id: ElementId) -> Vec<Point> {
        self.path(id).into_iter().map(|p| self.cam.world_to_screen(p)).collect()
    }
    /// Drag the middle of segment `i` of the selected arrow by `by` world units across it.
    pub(super) fn drag_segment(&mut self, id: ElementId, i: usize, by: f32) {
        let s = self.screen_path(id);
        let (a, b) = (s[i], s[i + 1]);
        let from = pt((a.x + b.x) / 2.0, (a.y + b.y) / 2.0);
        let by = by * self.cam.zoom;
        let to = if orientation(a, b) == Some(true) { pt(from.x, from.y + by) } else { pt(from.x + by, from.y) };
        self.drag((from.x, from.y), (to.x, to.y), NONE);
    }
}

fn path_is(h: &H, id: ElementId, want: &[(f32, f32)]) {
    let path = h.path(id);
    assert_eq!(path.len(), want.len(), "{path:?} != {want:?}");
    assert!(path.iter().zip(want).all(|(p, w)| dist(*p, pt(w.0, w.1)) < 1e-2), "{path:?} != {want:?}");
    assert_eq!(h.el(id).waypoints, path[1..path.len() - 1], "waypoints are the corners");
}

/// Right, down, right between two points.
const FREE: [(f32, f32); 4] = [(0.0, 0.0), (200.0, 0.0), (200.0, 200.0), (400.0, 200.0)];

fn free() -> (H, ElementId) {
    let mut h = H::new();
    let arrow = h.bent(&FREE);
    h.click_select(&[arrow]);
    (h, arrow)
}

/// Two boxes and the arrow between them: out of the right of one, into the left of the other.
fn joined() -> (H, ElementId, ElementId, ElementId) {
    let mut h = H::new();
    let a = h.add(0.0, 0.0, 100.0, 100.0);
    let b = h.add(400.0, 60.0, 100.0, 100.0);
    let arrow = h.arrow(Tool::Arrow, &[(50.0, 50.0), (450.0, 110.0)]);
    h.click_select(&[arrow]);
    h.tools.take_ops();
    path_is_drawn(&h, arrow, &[(100.0, 50.0), (250.0, 50.0), (250.0, 110.0), (400.0, 110.0)]);
    (h, a, b, arrow)
}

fn path_is_drawn(h: &H, id: ElementId, want: &[(f32, f32)]) {
    assert_eq!(h.path(id), want.iter().map(|w| pt(w.0, w.1)).collect::<Vec<_>>());
}

#[test]
fn a_middle_segment_moves_and_its_neighbours_stretch() {
    let (mut h, arrow) = free();
    h.drag_segment(arrow, 1, 50.0);
    path_is(&h, arrow, &[(0.0, 0.0), (250.0, 0.0), (250.0, 200.0), (400.0, 200.0)]);
    let (mut h, _, _, arrow) = joined();
    h.drag_segment(arrow, 1, -70.0);
    path_is(&h, arrow, &[(100.0, 50.0), (180.0, 50.0), (180.0, 110.0), (400.0, 110.0)]);
}

#[test]
fn an_end_segment_gets_a_short_piece_and_the_end_stays() {
    let (mut h, arrow) = free();
    h.drag_segment(arrow, 0, 40.0);
    path_is(&h, arrow, &[(0.0, 0.0), (16.0, 0.0), (16.0, 40.0), (200.0, 40.0), (200.0, 200.0), (400.0, 200.0)]);
    let (mut h, arrow) = free();
    h.drag_segment(arrow, 2, 40.0);
    path_is(&h, arrow, &[(0.0, 0.0), (200.0, 0.0), (200.0, 240.0), (384.0, 240.0), (384.0, 200.0), (400.0, 200.0)]);
    for i in [0, 2] {
        let (mut h, _, _, arrow) = joined();
        h.drag_segment(arrow, i, -20.0);
        h.assert_square(arrow);
        let path = h.path(arrow);
        assert_eq!((path[0], path[path.len() - 1]), (pt(100.0, 50.0), pt(400.0, 110.0)));
        assert_eq!(path.len(), 6);
    }
}

#[test]
fn one_segment_gets_a_piece_at_both_ends() {
    let mut h = H::new();
    let arrow = h.bent(&[(0.0, 0.0), (200.0, 0.0)]);
    h.click_select(&[arrow]);
    h.drag_segment(arrow, 0, 40.0);
    path_is(&h, arrow, &[(0.0, 0.0), (16.0, 0.0), (16.0, 40.0), (184.0, 40.0), (184.0, 0.0), (200.0, 0.0)]);
    // A short one: a third of it at each end.
    let arrow = h.bent(&[(0.0, 300.0), (30.0, 300.0)]);
    h.click_select(&[arrow]);
    h.drag_segment(arrow, 0, 40.0);
    path_is(&h, arrow, &[(0.0, 300.0), (10.0, 300.0), (10.0, 340.0), (20.0, 340.0), (20.0, 300.0), (30.0, 300.0)]);
}

#[test]
fn a_segment_stops_short_of_an_attached_shape() {
    for zoom in [1.0, 4.0] {
        let (mut h, _, _, arrow) = joined();
        h.cam.zoom = zoom;
        h.drag_segment(arrow, 1, -500.0);
        path_is(&h, arrow, &[(100.0, 50.0), (116.0, 50.0), (116.0, 110.0), (400.0, 110.0)]);
        h.drag_segment(arrow, 1, 500.0);
        path_is(&h, arrow, &[(100.0, 50.0), (384.0, 50.0), (384.0, 110.0), (400.0, 110.0)]);
    }
}

#[test]
fn a_segment_snaps_to_the_next_parallel_one_within_6px() {
    for zoom in [0.5, 1.0, 4.0] {
        for (short, merged) in [(5.0, true), (7.0, false)] {
            let mut h = H::new();
            h.cam.zoom = zoom;
            let arrow = h.bent(&[(0.0, 0.0), (200.0, 0.0), (200.0, 100.0), (400.0, 100.0), (400.0, 200.0)]);
            h.click_select(&[arrow]);
            h.drag_segment(arrow, 2, -100.0 + short / zoom);
            let corners = h.el(arrow).waypoints.len();
            assert_eq!(corners, if merged { 1 } else { 3 }, "{zoom} {short}");
            h.assert_square(arrow);
        }
    }
}

#[test]
fn a_click_or_a_drag_back_writes_nothing_new() {
    let (mut h, _, _, arrow) = joined();
    let before = h.whole(arrow);
    let undo = h.tools.editor.can_undo();
    h.down(250.0, 80.0, NONE);
    h.mv(252.0, 80.0, NONE);
    h.up(252.0, 80.0, NONE);
    assert!(h.tools.take_ops().is_empty());
    assert_eq!(h.tools.selection, vec![arrow]);
    h.down(250.0, 80.0, NONE);
    h.mv(300.0, 80.0, NONE);
    h.mv(250.0, 80.0, NONE);
    h.up(250.0, 80.0, NONE);
    assert_eq!(h.whole(arrow), before);
    assert_eq!(h.tools.editor.can_undo(), undo);
    // Undo still takes back the step before: drawing the arrow.
    h.cmd(Command::Undo);
    assert!(!h.el(arrow).is_live());
}

#[test]
fn clicks_on_a_segment_select_as_before() {
    let (mut h, arrow) = free();
    h.down(100.0, 0.0, SHIFT);
    h.up(100.0, 0.0, SHIFT);
    assert!(h.tools.selection.is_empty());
    h.click_select(&[arrow]);
    // Within a segment's reach but outside every hit test: an empty click.
    h.down(100.0, 6.9, NONE);
    h.up(100.0, 6.9, NONE);
    assert_eq!(h.tools.selection, vec![arrow], "inside the frame");
    let over = h.add(50.0, -50.0, 100.0, 100.0);
    h.remote(over, Field::FillColor(Color::BLACK));
    h.down(100.0, 0.0, NONE);
    h.up(100.0, 0.0, NONE);
    assert_eq!(h.tools.selection, vec![over]);
}

#[test]
fn alternating_drags_do_not_pile_up_bends() {
    for (segment, sign) in [(1, 1.0), (0, 1.0), (2, 1.0)] {
        for (there, back) in [(60.0, -60.0), (60.0, -30.0)] {
            let (mut h, arrow) = free();
            let mut at = segment;
            let mut counts = Vec::new();
            for n in 0..100 {
                h.drag_segment(arrow, at, sign * if n % 2 == 0 { there } else { back });
                h.assert_square(arrow);
                counts.push(h.el(arrow).waypoints.len());
                // An end segment moves down the path as its short piece is added.
                let points = h.path(arrow).len();
                at = match segment {
                    0 => if points > FREE.len() { 2 } else { 0 },
                    1 => 1,
                    _ => if points > FREE.len() { points - 4 } else { 2 },
                };
            }
            assert_eq!(counts[99], counts[1], "segment {segment}, {there} {back}: {counts:?}");
        }
    }
}

/// A staircase with `corners` corners.
fn stairs(corners: usize) -> (H, ElementId) {
    let mut h = H::new();
    let path: Vec<(f32, f32)> =
        (0..corners + 2).map(|i| (i.div_ceil(2) as f32 * 40.0, (i / 2) as f32 * 40.0)).collect();
    let arrow = h.bent(&path);
    h.click_select(&[arrow]);
    (h, arrow)
}

#[test]
fn a_drag_past_the_bend_limit_changes_nothing() {
    let (mut h, arrow) = stairs(MAX_WAYPOINTS - 1);
    let before = h.whole(arrow);
    h.drag_segment(arrow, 0, -30.0);
    assert_eq!(h.whole(arrow), before);
    assert!(!h.tools.editor.can_undo());
    // A middle segment adds no corner.
    h.drag_segment(arrow, 1, 10.0);
    assert_eq!(h.el(arrow).waypoints.len(), MAX_WAYPOINTS - 1);
}

#[test]
fn undo_restores_the_automatic_path_and_redo_the_bends() {
    let (mut h, _, _, arrow) = joined();
    let automatic = h.whole(arrow);
    h.drag_segment(arrow, 1, 60.0);
    let bent = h.whole(arrow);
    assert!(!bent.2.is_empty());
    h.cmd(Command::Undo);
    assert_eq!(h.whole(arrow), automatic);
    assert!(automatic.2.is_empty());
    h.cmd(Command::Redo);
    assert_eq!(h.whole(arrow), bent);
}

#[test]
fn escape_and_a_second_finger_put_the_path_back() {
    for finger in [false, true] {
        let (mut h, _, _, arrow) = joined();
        h.drag_segment(arrow, 1, 30.0);
        let before = h.whole(arrow);
        let touch = |h: &mut H, x, y, id| {
            let i = h.info(x, y, NONE);
            PointerInfo { is_touch: true, pointer_id: id, ..i }
        };
        let i = touch(&mut h, 280.0, 80.0, 1);
        h.ev(InputEvent::PointerDown(i));
        let i = touch(&mut h, 320.0, 80.0, 1);
        h.ev(InputEvent::PointerMove(i));
        assert_ne!(h.whole(arrow), before);
        if finger {
            let i = touch(&mut h, 600.0, 600.0, 2);
            h.ev(InputEvent::PointerDown(i));
        } else {
            h.escape();
        }
        assert_eq!(h.whole(arrow), before, "finger: {finger}");
        // The one earlier step is all there is to undo.
        h.tools.cancel(&mut Ctx { store: &mut h.store, camera: &mut h.cam });
        h.cmd(Command::Undo);
        assert!(h.el(arrow).waypoints.is_empty());
    }
}

#[test]
fn pointercancel_and_blur_keep_the_new_path() {
    for blur in [false, true] {
        let (mut h, arrow) = free();
        h.down(200.0, 100.0, NONE);
        h.mv(250.0, 100.0, NONE);
        let i = h.info(250.0, 100.0, NONE);
        h.ev(if blur { InputEvent::Blur } else { InputEvent::PointerCancel(i) });
        assert_eq!(h.path(arrow)[1], pt(250.0, 0.0));
        h.cmd(Command::Undo);
        assert_eq!(h.path(arrow)[1], pt(200.0, 0.0));
    }
}

#[test]
fn other_arrows_and_selections_drag_as_before() {
    for what in ["straight", "locked", "rotated", "multiple"] {
        let (mut h, arrow) = free();
        match what {
            "straight" => h.remote(arrow, Field::Routing(Routing::Straight)),
            "locked" => h.remote(arrow, Field::Locked(true)),
            "rotated" => {
                let t = h.t_of(arrow);
                h.remote(arrow, Field::Transform(Transform { rotation: std::f32::consts::PI, ..t }));
            }
            _ => {
                let other = h.bent(&[(0.0, 600.0), (400.0, 600.0)]);
                h.click_select(&[arrow, other]);
            }
        }
        let before = h.whole(arrow);
        h.drag((100.0, 0.0), (100.0, 50.0), NONE);
        assert_eq!(h.el(arrow).points, before.1, "{what}");
        assert!(h.el(arrow).waypoints.is_empty(), "{what}");
    }
}

/// The path writes among `ops`, as runs: which of the three fields, with consecutive stamps.
fn path_writes(ops: &[Op], arrow: ElementId) -> Vec<&'static str> {
    let sets: Vec<(&'static str, Stamp)> = ops
        .iter()
        .filter_map(|o| match o {
            Op::Set { id, stamp, field } if *id == arrow => match field {
                Field::Transform(_) => Some(("T", *stamp)),
                Field::Points(_) => Some(("P", *stamp)),
                Field::Waypoints(_) => Some(("W", *stamp)),
                _ => None,
            },
            _ => None,
        })
        .collect();
    for w in sets.chunks(3) {
        assert!(w.windows(2).all(|p| p[1].1.lamport == p[0].1.lamport + 1), "{sets:?}");
    }
    sets.iter().map(|s| s.0).collect()
}

#[test]
fn every_change_of_path_sends_all_three_in_order() {
    let (mut h, a, b, arrow) = joined();
    let tpw = ["T", "P", "W"];
    h.drag_segment(arrow, 1, 60.0);
    assert_eq!(path_writes(&h.tools.take_ops(), arrow), tpw);
    h.cmd(Command::Undo);
    assert_eq!(path_writes(&h.tools.take_ops(), arrow), tpw);
    h.cmd(Command::Redo);
    assert_eq!(path_writes(&h.tools.take_ops(), arrow), tpw);
    h.cmd(Command::Undo);
    // Automatic routes: a shape move, the Straight / Elbow switch and a drop.
    h.click_select(&[b]);
    h.drag((470.0, 90.0), (470.0, 190.0), NONE);
    assert_eq!(path_writes(&h.tools.take_ops(), arrow), tpw);
    h.click_select(&[arrow]);
    for routing in [Routing::Straight, Routing::Elbow] {
        h.style(Field::Routing(routing));
        assert_eq!(path_writes(&h.tools.take_ops(), arrow), tpw, "{routing:?}");
    }
    let c = h.rect(600.0, 0.0, 40.0, 40.0);
    h.click_select(&[c]);
    h.click_select(&[]);
    h.drag((600.0, 10.0), (230.0, 200.0), NONE);
    assert_eq!(path_writes(&h.tools.take_ops(), arrow), tpw);
    // Nothing changes: nothing is sent.
    h.click_select(&[a]);
    h.style(Field::FontSize(31.0));
    assert!(path_writes(&h.tools.take_ops(), arrow).is_empty());
}

impl H {
    fn style(&mut self, f: Field) {
        let mut ctx = Ctx { store: &mut self.store, camera: &mut self.cam };
        self.tools.set_style(&mut ctx, f);
    }
}

#[test]
fn another_document_converges_in_any_order() {
    let (mut h, _, _, arrow) = joined();
    let start = h.store.doc.clone();
    h.drag_segment(arrow, 1, 60.0);
    h.drag_segment(arrow, 0, 30.0);
    h.cmd(Command::Undo);
    let ops = h.tools.take_ops();
    for reverse in [false, true] {
        let mut doc = start.clone();
        let mut shuffled = ops.clone();
        if reverse {
            shuffled.reverse();
        } else {
            shuffled.sort_by_key(|o| (o.stamp().lamport * 7919) % 97);
        }
        for op in &shuffled {
            doc.apply(op);
        }
        let e = doc.get(arrow).unwrap();
        assert_eq!((e.transform, e.points.clone(), e.waypoints.clone()), h.whole(arrow));
    }
}

#[test]
fn an_undo_racing_a_write_takes_one_writers_path() {
    // Their write at every clock offset from just below our undo to just above it.
    for offset in -4_i64..=4 {
        for theirs_first in [false, true] {
            let (mut h, arrow) = free();
            h.drag_segment(arrow, 1, 50.0);
            h.tools.take_ops();
            let mut peer = h.store.doc.clone();
            let mine = h.whole(arrow);
            h.cmd(Command::Undo);
            let undo = h.tools.take_ops();
            let base = undo[0].stamp().lamport;
            let t = Transform { x: 0.0, y: 0.0, w: 7.0, h: 9.0, rotation: 0.0 };
            let fields = [
                Field::Transform(t),
                Field::Points(vec![pt(0.0, 0.0), pt(7.0, 9.0)]),
                Field::Waypoints(vec![pt(7.0, 0.0)]),
            ];
            let theirs: Vec<Op> = fields
                .into_iter()
                .enumerate()
                .map(|(i, field)| {
                    let lamport = (base as i64 + offset) as u64 + i as u64;
                    Op::Set { id: arrow, stamp: Stamp { lamport, client: OTHER }, field }
                })
                .collect();
            let (first, second) = if theirs_first { (&theirs, &undo) } else { (&undo, &theirs) };
            for op in first.iter().chain(second) {
                peer.apply(op);
            }
            for op in &theirs {
                h.store.apply(op);
            }
            let whole = |d: &xtt_doc::Document| {
                let e = d.get(arrow).unwrap();
                (e.transform, e.points.clone(), e.waypoints.clone())
            };
            assert_eq!(whole(&peer), whole(&h.store.doc), "{offset} {theirs_first}");
            let undone = geom::path_from_abs(&FREE.map(|p| pt(p.0, p.1)), 0.0);
            let got = whole(&peer);
            let theirs_won = got.0 == t && got.2 == vec![pt(7.0, 0.0)] && got.1.len() == 2;
            let undo_won = got == (undone.0, undone.1, Vec::new());
            assert!(theirs_won || undo_won, "{offset} {theirs_first}: {got:?} (dragged {mine:?})");
        }
    }
}
