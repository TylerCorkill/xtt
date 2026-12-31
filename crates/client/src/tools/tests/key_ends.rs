//! Moving and pinning an arrow's ends from the keyboard (XTT-17).

use super::*;
use crate::tools::pins;
use xtt_doc::Bindings;
use crate::tools::keys::PathItem;

impl H {
    fn tap(&mut self, key: &str) -> bool {
        self.key(key, NONE, false)
    }
    fn heard(&mut self) -> Vec<String> {
        let said = |r| match r {
            UiRequest::Announce(m) => Some(m),
            _ => None,
        };
        self.tools.take_requests().into_iter().filter_map(said).collect()
    }
    /// Select `arrow` alone and Tab to end `end`.
    fn on_end(&mut self, arrow: ElementId, end: usize) {
        self.tool(Tool::Select);
        self.tools.select(vec![arrow]);
        assert!(self.tap("Tab"));
        while self.tools.chosen() != Some(PathItem::End(end)) {
            assert!(self.tap("Tab"));
        }
        self.heard();
    }
    fn pin(&self, arrow: ElementId, end: usize) -> Option<Point> {
        [self.el(arrow).anchors.start, self.el(arrow).anchors.end][end]
    }
    /// Box `a` (`kind`, 0,0 200 by 100), box `b` to the right, and an elbow arrow between.
    fn joined(kind: ElementKind) -> (H, ElementId, ElementId, ElementId) {
        let mut h = H::new();
        let a = h.shape(kind, 0.0, 0.0, 200.0, 100.0);
        let b = h.add(500.0, 0.0, 200.0, 100.0);
        let arrow = h.arrow(Tool::Arrow, &[(100.0, 50.0), (600.0, 50.0)]);
        (h, a, b, arrow)
    }
}

#[test]
fn an_attached_end_is_pinned_and_slides_and_backspace_steps_back_one_thing_at_a_time() {
    let (mut h, a, _, arrow) = H::joined(ElementKind::Rectangle);
    h.on_end(arrow, 0);
    assert_eq!(h.pin(arrow, 0), None);
    let before = h.whole(arrow);

    // Its own side is the right one; up slides along it and pins.
    assert!(h.tap("ArrowUp"));
    assert_eq!(h.heard(), ["End pinned. Right side, 49%"]);
    assert_eq!(h.pin(arrow, 0), Some(pt(1.0, 0.49)));
    let one = h.whole(arrow);
    assert!(h.key("ArrowUp", SHIFT, true));
    assert_eq!(h.heard(), ["Right side, 39%"]);
    // Across the side it can't go.
    let held = h.whole(arrow);
    assert!(h.tap("ArrowRight"));
    assert_eq!((h.whole(arrow), h.heard()), (held, Vec::<String>::new()));
    h.cmd(Command::Undo);
    assert_eq!(h.whole(arrow), one);
    h.cmd(Command::Undo);
    assert_eq!(h.whole(arrow), before);

    h.on_end(arrow, 0);
    h.tap("ArrowUp");
    h.heard();
    assert!(h.tap("Backspace"));
    assert_eq!((h.heard(), h.pin(arrow, 0), h.bound(arrow, 0)), (vec!["End unpinned".to_owned()], None, Some(a)));
    let at = h.tip(arrow, 0);
    assert!(h.tap("Backspace"));
    assert_eq!((h.heard(), h.bound(arrow, 0)), (vec!["Detached".to_owned()], None));
    assert!(dist(h.tip(arrow, 0), at) < 1e-3);
    let free = h.whole(arrow);
    assert!(h.tap("Backspace"));
    assert_eq!((h.whole(arrow), h.heard()), (free, Vec::<String>::new()));
    assert!(h.el(arrow).is_live());
    assert!(h.tap("Delete"));
    assert!(!h.el(arrow).is_live());
}

#[test]
fn a_long_step_stops_at_a_corner_and_the_next_key_carries_on() {
    let (mut h, _, _, arrow) = H::joined(ElementKind::Rectangle);
    h.on_end(arrow, 0);
    for _ in 0..6 {
        h.key("ArrowUp", SHIFT, false);
    }
    assert_eq!(h.pin(arrow, 0), Some(pt(1.0, 0.0)));
    h.heard();
    h.key("ArrowLeft", SHIFT, false);
    assert_eq!(h.pin(arrow, 0), Some(pt(0.95, 0.0)));
    assert_eq!(h.heard(), ["Top side, 95%"]);
}

#[test]
fn a_pinned_end_stays_on_the_outline_of_every_shape_turned_too() {
    use ElementKind::*;
    for kind in [Rectangle, RoundedRectangle, Ellipse, Diamond, Sticky] {
        for turn in [0.0, 0.5] {
            let (mut h, a, _, arrow) = H::joined(kind);
            let t = Transform { rotation: turn, ..h.t_of(a) };
            h.remote(a, Field::Transform(t));
            h.on_end(arrow, 0);
            h.tap("ArrowDown");
            let mut seen = vec![h.pin(arrow, 0).unwrap()];
            for key in ["ArrowDown", "ArrowLeft", "ArrowUp", "ArrowRight"] {
                for _ in 0..30 {
                    h.key(key, SHIFT, false);
                    let anchor = h.pin(arrow, 0).unwrap();
                    let on = pins::point(&t, anchor);
                    let off = dist(crate::tools::bends::closest((kind, t), on), on);
                    assert!(off < 0.1, "{kind:?} {turn} {key} {anchor:?} {off}");
                    seen.push(anchor);
                }
            }
            // Right round: every side was visited.
            let visits = |f: fn(&Point) -> bool| seen.iter().any(f);
            assert!(visits(|a| a.x < 0.2) && visits(|a| a.x > 0.8), "{kind:?} {turn}");
            assert!(visits(|a| a.y < 0.2) && visits(|a| a.y > 0.8), "{kind:?} {turn}");
        }
    }
}

#[test]
fn a_free_end_moves_by_1_and_10_without_attaching() {
    let mut h = H::new();
    h.add(300.0, 0.0, 100.0, 100.0);
    let arrow = h.arrow(Tool::Arrow, &[(0.0, 50.0), (295.0, 50.0)]);
    h.remote(arrow, Field::Bindings(Bindings::default()));
    h.straighten(arrow);
    h.on_end(arrow, 1);
    let from = h.tip(arrow, 1);
    h.tap("ArrowRight");
    h.key("ArrowDown", SHIFT, false);
    assert_eq!(h.tip(arrow, 1), pt(from.x + 1.0, from.y + 10.0));
    h.key("ArrowRight", SHIFT, false);
    assert!(h.tip(arrow, 1).x > 300.0);
    assert_eq!(h.bound(arrow, 1), None);
    assert_eq!(h.heard(), ["Moved right 1", "Moved down 10", "Moved right 10"]);
}

#[test]
fn enter_picks_a_shape_nearest_first_and_escape_backs_out_one_level_at_a_time() {
    let (mut h, a, b, arrow) = H::joined(ElementKind::Rectangle);
    let c = h.shape(ElementKind::Ellipse, 500.0, 300.0, 100.0, 100.0);
    h.on_end(arrow, 1);
    let before = h.whole(arrow);
    let depth = h.tools.can_undo();

    assert!(h.tap("Enter"));
    // Not the shape the end is on; the other end's shape counts for an elbow.
    assert_eq!(h.heard(), ["Arrow end, attached to Ellipse, 1 of 2"]);
    let overlay = h.overlay();
    assert_eq!(overlay.attach.map(|x| (x.id, x.dots)), Some((c, false)));
    assert!(overlay.preview.is_some() && overlay.segments.is_empty());
    assert!(h.tap("Tab"));
    assert_eq!(h.heard(), ["Arrow end, attached to Rectangle, 2 of 2"]);
    assert!(h.tap("Tab"));
    assert!(h.key("Tab", SHIFT, false));
    h.heard();
    assert_eq!(h.whole(arrow), before, "nothing is written until Enter");

    assert!(h.tap("Escape"));
    assert_eq!(h.heard(), ["Arrow end, attached to Rectangle"]);
    assert!(h.overlay().preview.is_none());
    assert_eq!((h.whole(arrow), h.tools.can_undo()), (before, depth));
    assert!(h.tap("Escape"));
    assert_eq!((h.tools.chosen(), h.tools.selection.clone()), (None, vec![arrow]));
    assert!(h.tap("Escape"));
    assert!(h.tools.selection.is_empty());

    h.on_end(arrow, 1);
    h.tap("Enter");
    h.tap("Enter");
    assert_eq!((h.bound(arrow, 1), h.pin(arrow, 1)), (Some(c), None));
    assert_eq!(h.tools.chosen(), Some(PathItem::End(1)));
    // A loop.
    h.tap("Enter");
    h.heard();
    while h.overlay().attach.map(|x| x.id) != Some(a) {
        h.tap("Tab");
    }
    h.tap("Enter");
    assert_eq!(h.ends(arrow), (Some(a), Some(a)));
    assert!(b != a);
}

#[test]
fn enter_attaches_a_free_end_and_says_when_there_is_nothing_in_view() {
    let mut h = H::new();
    let arrow = h.arrow(Tool::Arrow, &[(0.0, 0.0), (200.0, 0.0)]);
    h.on_end(arrow, 1);
    h.tap("Enter");
    assert_eq!(h.heard(), ["No shapes in view"]);
    assert!(!h.tap("Tab") && h.tools.chosen().is_none(), "not in pick mode");

    let a = h.add(300.0, 100.0, 100.0, 100.0);
    h.remote(a, Field::Text("Server".into()));
    h.on_end(arrow, 1);
    h.tap("Enter");
    assert_eq!(h.heard(), ["Arrow end, attached to Rectangle \"Server\", 1 of 1"]);
    h.tap("Enter");
    assert_eq!(h.bound(arrow, 1), Some(a));
}

#[test]
fn each_press_is_one_undo_step_and_bends_stay() {
    let (mut h, _, _, arrow) = H::joined(ElementKind::Rectangle);
    h.remote(arrow, Field::Waypoints(vec![pt(300.0, 50.0), pt(300.0, 200.0), pt(450.0, 200.0), pt(450.0, 50.0)]));
    h.on_end(arrow, 0);
    let mut states = vec![h.whole(arrow)];
    for key in ["ArrowUp", "ArrowUp", "Backspace", "Backspace"] {
        h.tap(key);
        assert!(h.el(arrow).waypoints.len() >= 2, "{key}");
        states.push(h.whole(arrow));
    }
    for want in states.iter().rev().skip(1) {
        h.cmd(Command::Undo);
        assert_eq!(&h.whole(arrow), want);
    }
}
