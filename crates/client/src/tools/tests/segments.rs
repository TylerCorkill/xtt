//! Segment handles (XTT-6).

use super::*;
use crate::tools::segments::SegmentHit;

const ZOOMS: [f32; 3] = [0.5, 1.0, 4.0];

impl H {
    /// An elbow arrow someone else put on the board, along `path`.
    pub(super) fn bent(&mut self, path: &[(f32, f32)]) -> ElementId {
        let abs: Vec<Point> = path.iter().map(|&(x, y)| pt(x, y)).collect();
        let (t, pts) = geom::path_from_abs(&abs, 0.0);
        let fields = vec![Field::Transform(t), Field::Points(pts), Field::Routing(Routing::Elbow)];
        let op = xtt_doc::ops::create(&mut self.store.doc, OTHER, ElementKind::Arrow, fields);
        self.store.apply(&op);
        op.id()
    }
    /// The segment found `(dx, dy)` screen px from the world point `at`.
    fn segment(&self, at: (f32, f32), dx: f32, dy: f32, touch: bool) -> Option<SegmentHit> {
        let z = self.cam.zoom;
        self.tools.segment_at(&self.store, &self.cam, pt(at.0 + dx / z, at.1 + dy / z), touch)
    }
    /// The cursor with the pointer over the world point `at`.
    fn cursor_at(&mut self, at: Point) -> Option<&'static str> {
        let s = self.cam.world_to_screen(at);
        self.mv(s.x, s.y, NONE);
        self.tools.cursor(&self.store, &self.cam)
    }
    fn dots(&self) -> usize {
        let mut o = Overlay::default();
        self.tools.fill_overlay(&self.store, &mut o);
        let z = self.cam.zoom;
        o.segments.iter().filter(|s| dist(s[0], s[1]) * z >= SEGMENT_HANDLE_MIN_PX).count()
    }
}

/// Right, down, right: segments 400, 200 and 400 long.
const Z_PATH: [(f32, f32); 4] = [(0.0, 0.0), (400.0, 0.0), (400.0, 200.0), (800.0, 200.0)];

fn z_arrow(zoom: f32) -> (H, ElementId) {
    let mut h = H::new();
    h.cam.zoom = zoom;
    let arrow = h.bent(&Z_PATH);
    h.click_select(&[arrow]);
    (h, arrow)
}

fn hit(index: usize, horizontal: bool, dot: bool) -> Option<SegmentHit> {
    Some(SegmentHit { index, horizontal, dot })
}

#[test]
fn finds_the_segment_under_the_pointer() {
    for zoom in ZOOMS {
        let (h, _) = z_arrow(zoom);
        assert_eq!(h.segment((100.0, 0.0), 0.0, 2.0, false), hit(0, true, false), "{zoom}");
        assert_eq!(h.segment((200.0, 0.0), 0.0, 0.0, false), hit(0, true, true), "{zoom}");
        assert_eq!(h.segment((400.0, 100.0), -3.0, 0.0, false), hit(1, false, true), "{zoom}");
        // Near a bend: the nearer segment, and the earlier one on a tie.
        assert_eq!(h.segment((400.0, 0.0), -5.0, 3.0, false), hit(0, true, false), "{zoom}");
        assert_eq!(h.segment((400.0, 0.0), -3.0, 5.0, false), hit(1, false, false), "{zoom}");
        assert_eq!(h.segment((400.0, 0.0), -3.0, 3.0, false), hit(0, true, false), "{zoom}");
        assert_eq!(h.segment((100.0, 100.0), 0.0, 0.0, false), None, "{zoom}");
    }
}

#[test]
fn a_finger_reaches_further_than_a_mouse() {
    for zoom in ZOOMS {
        let (h, _) = z_arrow(zoom);
        for (touch, reach) in [(false, 7.0), (true, 20.0)] {
            assert_eq!(h.segment((100.0, 0.0), 0.0, reach, touch), hit(0, true, false), "{zoom} {touch}");
            assert_eq!(h.segment((100.0, 0.0), 0.0, reach + 1.0, touch), None, "{zoom} {touch}");
        }
    }
}

#[test]
fn the_cursor_matches_the_segment() {
    for zoom in ZOOMS {
        let (mut h, _) = z_arrow(zoom);
        assert_eq!(h.cursor_at(pt(100.0, 0.0)), Some("ns-resize"), "{zoom}");
        assert_eq!(h.cursor_at(pt(400.0, 40.0)), Some("ew-resize"), "{zoom}");
    }
}

#[test]
fn dots_beat_resize_handles_and_handles_beat_the_rest() {
    for zoom in ZOOMS {
        let mut h = H::new();
        h.cam.zoom = zoom;
        // An L: both segments' middles sit on edge handles of the resize box.
        let arrow = h.bent(&[(0.0, 0.0), (200.0, 0.0), (200.0, 200.0)]);
        h.click_select(&[arrow]);
        assert_eq!(h.cursor_at(pt(100.0, 0.0)), Some("ns-resize"), "{zoom}");
        assert_eq!(h.cursor_at(pt(200.0, 100.0)), Some("ew-resize"), "{zoom}");
        // The corner: a resize handle.
        assert_eq!(h.cursor_at(pt(200.0, 0.0)), Some("nesw-resize"), "{zoom}");
        // A step whose bbox handles lie on a segment, away from its middle: the handle wins.
        let step = h.bent(&[(0.0, 400.0), (50.0, 400.0), (50.0, 500.0), (400.0, 500.0)]);
        h.click_select(&[step]);
        assert_eq!(h.cursor_at(pt(200.0, 500.0)), Some("ns-resize"), "{zoom}: the bottom handle");
        assert_eq!(h.cursor_at(pt(0.0, 400.0)), Some("nwse-resize"), "{zoom}");
        assert_eq!(h.cursor_at(pt(400.0, 500.0)), Some("nwse-resize"), "{zoom}");
    }
}

#[test]
fn a_short_segment_is_still_found() {
    for zoom in ZOOMS {
        let mut h = H::new();
        h.cam.zoom = zoom;
        let w = 10.0 / zoom;
        let arrow = h.bent(&[(0.0, 0.0), (300.0, 0.0), (300.0, w), (600.0, w)]);
        h.click_select(&[arrow]);
        let found = h.segment((300.0, w / 2.0), 1.0, 0.0, false);
        assert_eq!(found, hit(1, false, false), "{zoom}");
        assert_eq!(h.dots(), 2, "{zoom}");
    }
}

#[test]
fn a_selected_segment_wins_over_an_element_on_top() {
    let (mut h, _) = z_arrow(1.0);
    let over = h.add(50.0, -50.0, 100.0, 100.0);
    h.remote(over, Field::FillColor(Color::BLACK));
    assert_eq!(h.cursor_at(pt(100.0, 0.0)), Some("ns-resize"));
}

#[test]
fn nothing_for_other_arrows_and_selections() {
    for zoom in ZOOMS {
        let (mut h, arrow) = z_arrow(zoom);
        assert_eq!(h.dots(), 3);
        let at = (100.0, 0.0);
        let none = |h: &H, what: &str| {
            assert_eq!(h.segment(at, 0.0, 0.0, false), None, "{what} at {zoom}");
            assert_eq!(h.dots(), 0, "{what} at {zoom}");
        };

        h.remote(arrow, Field::Routing(Routing::Straight));
        none(&h, "straight");
        h.remote(arrow, Field::Routing(Routing::Elbow));
        h.remote(arrow, Field::Locked(true));
        none(&h, "locked");
        h.remote(arrow, Field::Locked(false));
        let t = h.t_of(arrow);
        h.remote(arrow, Field::Transform(Transform { rotation: 0.3, ..t }));
        none(&h, "rotated");
        h.remote(arrow, Field::Transform(t));
        assert_eq!(h.dots(), 3);
        let other = h.bent(&[(0.0, 600.0), (400.0, 600.0)]);
        h.click_select(&[arrow, other]);
        none(&h, "multiple");

        let fields = vec![Field::Points(vec![pt(0.0, 0.0), pt(400.0, 0.0)]), Field::Routing(Routing::Elbow)];
        let line = xtt_doc::ops::create(&mut h.store.doc, OTHER, ElementKind::Line, fields);
        h.store.apply(&line);
        h.click_select(&[line.id()]);
        none(&h, "line");
    }
}
