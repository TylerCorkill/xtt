//! Shaping an arrow's path from the keyboard (XTT-11).

use super::*;
use crate::tools::keys::PathItem;

/// Right, down, right between two free points: segments 0, 1 and 2.
const Z: [(f32, f32); 4] = [(0.0, 0.0), (200.0, 0.0), (200.0, 200.0), (400.0, 200.0)];
/// Five segments, with saved bends.
const STEPS: [(f32, f32); 6] = [(0.0, 0.0), (100.0, 0.0), (100.0, 100.0), (200.0, 100.0), (200.0, 200.0), (300.0, 200.0)];

impl H {
    /// Whether the key was taken.
    pub(super) fn key(&mut self, key: &str, mods: Modifiers, repeat: bool) -> bool {
        let mut ctx = Ctx { store: &mut self.store, camera: &mut self.cam };
        let ev = InputEvent::KeyDown { key: key.into(), code: key.into(), mods, repeat };
        self.tools.handle(ev, &mut ctx)
    }
    fn press(&mut self, key: &str) -> bool {
        self.key(key, NONE, false)
    }
    fn said(&mut self) -> Vec<String> {
        let said = |r| match r {
            UiRequest::Announce(m) => Some(m),
            _ => None,
        };
        self.tools.take_requests().into_iter().filter_map(said).collect()
    }
    /// Choose segment `n`, counted from 0, and forget what was said.
    fn tab_to(&mut self, n: usize) {
        self.tools.drop_chosen();
        // The start comes first.
        for _ in 0..=n + 1 {
            assert!(self.press("Tab"));
        }
        self.said();
    }
}

fn selected(path: &[(f32, f32)]) -> (H, ElementId) {
    let mut h = H::new();
    let arrow = h.bent(path);
    let corners: Vec<Point> = path[1..path.len() - 1].iter().map(|p| pt(p.0, p.1)).collect();
    h.remote(arrow, Field::Waypoints(corners));
    h.click_select(&[arrow]);
    (h, arrow)
}

fn at(points: &[(f32, f32)]) -> Vec<Point> {
    points.iter().map(|p| pt(p.0, p.1)).collect()
}

fn chosen(h: &H) -> Option<usize> {
    match h.tools.chosen() {
        Some(PathItem::Segment(n)) => Some(n),
        _ => None,
    }
}

#[test]
fn tab_visits_the_start_each_segment_and_the_end_and_leaves_past_either() {
    let (mut h, _) = selected(&Z);
    assert!(!h.key("Tab", SHIFT, false), "Shift+Tab leaves as usual with none chosen");
    assert!(h.press("Tab"));
    assert_eq!(h.tools.chosen(), Some(PathItem::End(0)));
    assert_eq!(h.said(), ["Arrow start, free"]);
    for (n, way) in [(0, "horizontal"), (1, "vertical"), (2, "horizontal")] {
        assert!(h.press("Tab"));
        assert_eq!(chosen(&h), Some(n));
        assert_eq!(h.said(), [format!("Segment {} of 3, {way}", n + 1)]);
    }
    assert!(h.press("Tab"));
    assert_eq!(h.tools.chosen(), Some(PathItem::End(1)));
    assert_eq!(h.said(), ["Arrow end, free"]);
    assert!(!h.press("Tab"));
    assert_eq!(chosen(&h), None);
    assert_eq!(h.tools.selection.len(), 1);
    h.tab_to(1);
    assert!(h.key("Tab", SHIFT, false));
    assert_eq!(chosen(&h), Some(0));
    assert!(h.key("Tab", SHIFT, false));
    assert_eq!(h.tools.chosen(), Some(PathItem::End(0)));
    assert!(!h.key("Tab", SHIFT, false));
    assert_eq!(h.tools.chosen(), None);
}

/// The listener's copy takes and passes on exactly the presses the tools would.
#[test]
fn tab_stops_agree_with_the_tools() {
    let (mut h, _) = selected(&Z);
    let mut stops = h.tools.tab_stops(&h.store);
    for back in [true, false, false, true, false, false, false, false, false, false] {
        let taken = stops.step(back).is_some();
        assert_eq!(h.key("Tab", if back { SHIFT } else { NONE }, false), taken);
        assert_eq!(h.tools.tab_stops(&h.store), stops);
    }
    h.tools.select(Vec::new());
    assert_eq!(h.tools.tab_stops(&h.store), Default::default());
}

#[test]
fn zero_length_pieces_are_skipped_in_the_order_and_the_count() {
    let (mut h, _) = selected(&[(0.0, 0.0), (100.0, 0.0), (100.0, 0.0), (100.0, 100.0)]);
    for _ in 0..3 {
        assert!(h.press("Tab"));
    }
    assert_eq!(h.said()[1..], ["Segment 1 of 2, horizontal", "Segment 2 of 2, vertical"]);
}

#[test]
fn tab_leaves_without_one_unlocked_arrow_and_offers_only_ends_without_segments() {
    let (mut h, arrow) = selected(&Z);
    let other = h.add(600.0, 600.0, 50.0, 50.0);
    for ids in [vec![], vec![other], vec![arrow, other]] {
        h.tools.select(ids.clone());
        assert!(!h.press("Tab"), "{ids:?}");
    }
    let turned = Transform { rotation: 0.3, ..h.t_of(arrow) };
    let upright = h.t_of(arrow);
    let cases = [
        (Field::Locked(true), Field::Locked(false), 0),
        (Field::Routing(Routing::Straight), Field::Routing(Routing::Elbow), 2),
        (Field::Transform(turned), Field::Transform(upright), 2),
    ];
    for (on, off, stops) in cases {
        h.click_select(&[arrow]);
        h.tab_to(0);
        h.remote(arrow, on);
        h.tools.prune(&h.store);
        assert_eq!(chosen(&h), None);
        assert!(h.said().is_empty());
        for _ in 0..stops {
            assert!(h.press("Tab"));
            assert!(matches!(h.tools.chosen(), Some(PathItem::End(_))));
        }
        assert!(!h.press("Tab"));
        h.said();
        h.remote(arrow, off);
    }
}

#[test]
fn arrow_keys_move_the_chosen_segment_by_1_or_10_and_each_press_is_one_step() {
    for zoom in [0.5, 1.0, 4.0] {
        let (mut h, arrow) = selected(&Z);
        h.cam.zoom = zoom;
        h.tab_to(1);
        let start = h.whole(arrow);
        assert!(h.press("ArrowRight"));
        assert_eq!(h.path(arrow), at(&[(0.0, 0.0), (201.0, 0.0), (201.0, 200.0), (400.0, 200.0)]));
        assert_eq!(h.said(), ["Segment 2 of 3 moved to x 201"]);
        let one = h.whole(arrow);
        assert!(h.key("ArrowLeft", SHIFT, true), "key repeat moves too");
        assert_eq!(h.path(arrow)[1], pt(191.0, 0.0));
        assert_eq!(h.said(), ["Segment 2 of 3 moved to x 191"]);
        // Along the segment: nothing, and the arrow doesn't move either.
        let now = h.whole(arrow);
        for key in ["ArrowUp", "ArrowDown"] {
            assert!(h.press(key));
        }
        assert_eq!(h.whole(arrow), now);
        assert!(h.said().is_empty());
        h.cmd(Command::Undo);
        assert_eq!(h.whole(arrow), one);
        h.cmd(Command::Undo);
        assert_eq!(h.whole(arrow), start);
        assert_eq!(chosen(&h), Some(1), "an undo that keeps the shape keeps the segment");
    }
    let (mut h, arrow) = selected(&Z);
    let start = h.t_of(arrow);
    assert!(h.press("ArrowDown"));
    assert_eq!(h.t_of(arrow).y, start.y + 1.0, "with none chosen the arrow moves");
}

#[test]
fn a_first_segment_moved_out_and_back_leaves_the_arrow_automatic() {
    let mut h = H::new();
    let arrow = h.arrow(Tool::Arrow, &[(0.0, 0.0), (300.0, 200.0)]);
    h.click_select(&[arrow]);
    let auto = h.path(arrow);
    h.tab_to(0);
    let level = auto[0].y == auto[1].y;
    let (out, back, axis) = if level { ("ArrowDown", "ArrowUp", "y") } else { ("ArrowRight", "ArrowLeft", "x") };
    h.press(out);
    // The piece next to the end is new, so the moved one is now the third.
    assert_eq!(chosen(&h), Some(2));
    assert!(!h.el(arrow).waypoints.is_empty());
    assert!(h.said()[0].contains(&format!("moved to {axis} 1")));
    h.press(out);
    assert_eq!(chosen(&h), Some(2), "moving again adds no more pieces");
    h.press(back);
    assert!(!h.el(arrow).waypoints.is_empty(), "1 unit out is not automatic");
    h.said();
    h.press(back);
    assert!(h.el(arrow).waypoints.is_empty());
    assert_eq!(h.path(arrow), auto);
    assert_eq!(chosen(&h), Some(0));
    assert_eq!(h.said(), ["Path is automatic again"]);
}

#[test]
fn a_segment_stops_at_a_shape_and_says_so() {
    let mut h = H::new();
    h.add(0.0, 0.0, 100.0, 100.0);
    h.add(400.0, 60.0, 100.0, 100.0);
    let arrow = h.arrow(Tool::Arrow, &[(50.0, 50.0), (450.0, 110.0)]);
    h.click_select(&[arrow]);
    h.tab_to(1);
    for _ in 0..14 {
        h.key("ArrowLeft", SHIFT, false);
    }
    assert_eq!(h.path(arrow)[1].x, 116.0);
    let stopped = h.whole(arrow);
    h.said();
    h.press("ArrowLeft");
    assert_eq!(h.whole(arrow), stopped);
    assert_eq!(h.said(), ["Segment can't move further"]);
    h.cmd(Command::Undo);
    assert_ne!(h.whole(arrow), stopped, "the blocked press added no step");
}

#[test]
fn backspace_resets_only_the_chosen_segment() {
    for (n, left) in [(0, true), (2, true), (4, true)] {
        let (mut h, arrow) = selected(&STEPS);
        h.tab_to(n);
        let before = h.whole(arrow);
        assert!(h.press("Backspace"));
        assert_eq!(h.tools.selection, vec![arrow]);
        assert!(h.el(arrow).is_live());
        h.assert_square(arrow);
        let path = h.path(arrow);
        assert_eq!((path[0], path[path.len() - 1]), (pt(0.0, 0.0), pt(300.0, 200.0)));
        assert!(path.len() < STEPS.len(), "{n}: {path:?}");
        assert_eq!(!h.el(arrow).waypoints.is_empty(), left);
        let count = path.len() - 1;
        assert_eq!(chosen(&h), Some(n.min(count - 1)), "{n}");
        assert_eq!(h.said(), [format!("Segment {} reset, {count} segments", n + 1)]);
        h.cmd(Command::Undo);
        assert_eq!(h.whole(arrow), before);
    }
    // A middle segment's two bends both go; the others stay.
    let (mut h, arrow) = selected(&STEPS);
    h.tab_to(2);
    h.press("Backspace");
    let (bends, path) = (h.el(arrow).waypoints, h.path(arrow));
    let through = |p: Point| path.windows(2).any(|w| geom::dist_to_segment(p, w[0], w[1]) < 0.1);
    assert!(through(pt(100.0, 0.0)) && through(pt(200.0, 200.0)), "{path:?}");
    assert!(!bends.contains(&pt(100.0, 100.0)) && !bends.contains(&pt(200.0, 100.0)), "{bends:?}");
    // With no bends left the arrow is automatic.
    let (mut h, arrow) = selected(&Z);
    h.tab_to(1);
    h.press("Backspace");
    assert!(h.el(arrow).waypoints.is_empty());
    h.assert_elbow(arrow);
}

#[test]
fn backspace_and_delete_without_bends_or_a_chosen_segment() {
    let mut h = H::new();
    let arrow = h.arrow(Tool::Arrow, &[(0.0, 0.0), (300.0, 200.0)]);
    h.click_select(&[arrow]);
    h.tab_to(0);
    let before = h.whole(arrow);
    h.press("Backspace");
    assert_eq!(h.said(), ["Nothing to reset"]);
    assert_eq!(h.whole(arrow), before);
    assert!(h.el(arrow).is_live());
    // Held down, it neither resets nor deletes.
    assert!(h.key("Backspace", NONE, true));
    assert!(h.said().is_empty() && h.el(arrow).is_live());
    h.press("Delete");
    assert!(!h.el(arrow).is_live(), "Delete deletes with a segment chosen");
    assert_eq!(chosen(&h), None);
    let (mut h, arrow) = selected(&Z);
    h.press("Backspace");
    assert!(!h.el(arrow).is_live(), "Backspace deletes with none chosen");
}

#[test]
fn escape_lets_go_of_the_segment_then_deselects() {
    let (mut h, arrow) = selected(&Z);
    h.tab_to(1);
    h.press("Escape");
    assert_eq!((chosen(&h), h.tools.selection.clone()), (None, vec![arrow]));
    assert_eq!(h.said(), ["Arrow selected"]);
    h.press("Escape");
    assert!(h.tools.selection.is_empty());
}

#[test]
fn the_tool_the_selection_and_a_changed_shape_let_go_of_the_segment() {
    let (mut h, arrow) = selected(&Z);
    h.tab_to(1);
    h.tool(Tool::Rectangle);
    assert_eq!(chosen(&h), None);
    h.click_select(&[arrow]);
    h.tab_to(1);
    h.tools.select(Vec::new());
    assert_eq!(chosen(&h), None);
    // A re-route from outside that keeps the count and direction keeps the number.
    h.click_select(&[arrow]);
    h.tab_to(1);
    let moved = Transform { x: 5.0, ..h.t_of(arrow) };
    h.remote(arrow, Field::Transform(moved));
    h.tools.prune(&h.store);
    assert_eq!(chosen(&h), Some(1));
    h.remote(arrow, Field::Points(at(&[(0.0, 0.0), (400.0, 0.0), (400.0, 200.0)])));
    h.tools.prune(&h.store);
    assert_eq!(chosen(&h), None);
    assert_eq!(h.said(), ["Arrow selected"]);
}

#[test]
fn choosing_an_off_screen_segment_pans_its_handle_into_view() {
    let (mut h, _) = selected(&[(100.0, 100.0), (600.0, 100.0), (600.0, 2000.0), (2500.0, 2000.0)]);
    h.cam.zoom = 2.0;
    assert!(h.press("Tab"));
    for (n, middle) in [pt(350.0, 100.0), pt(600.0, 1050.0), pt(1550.0, 2000.0)].into_iter().enumerate() {
        assert!(h.press("Tab"));
        assert_eq!(chosen(&h), Some(n));
        let s = h.cam.world_to_screen(middle);
        assert!(s.x >= 0.0 && s.x <= h.cam.width && s.y >= 0.0 && s.y <= h.cam.height, "{n}: {s:?}");
        assert_eq!(h.cam.zoom, 2.0);
        let mut overlay = Overlay::default();
        h.tools.fill_overlay(&h.store, &mut overlay);
        assert!(overlay.chosen_segment.is_some());
    }
}
