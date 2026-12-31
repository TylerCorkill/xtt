//! Frames (XTT-35): arrows run through them, attach only near their outline, and only the
//! title area edits the title.

use super::avoid::crosses;
use super::*;
use xtt_doc::title::title_area;

impl H {
    fn frame(&mut self, x: f32, y: f32, w: f32, h: f32, filled: bool) -> ElementId {
        let fill = if filled { crate::tools::DEFAULT_FILL } else { Color::TRANSPARENT };
        let fields = vec![
            Field::Transform(Transform { x, y, w, h, rotation: 0.0 }),
            Field::Shape("test.frame".into()),
            Field::FillColor(fill),
            Field::FontSize(20.0),
        ];
        let op = xtt_doc::ops::create(&mut self.store.doc, OTHER, ElementKind::Shape, fields);
        self.store.apply(&op);
        op.id()
    }
}

/// Two level boxes with their facing sides at x = 100 and x = 600.
fn level() -> (H, ElementId, ElementId) {
    let mut h = H::new();
    let a = h.add(0.0, 100.0, 100.0, 100.0);
    let b = h.add(600.0, 100.0, 100.0, 100.0);
    (h, a, b)
}

#[test]
fn an_arrow_runs_straight_through_a_frame() {
    // Clear of both ends, then partly over one of them.
    for (x, w) in [(250.0, 200.0), (70.0, 400.0)] {
        let (mut h, _, b) = level();
        h.frame(x, 50.0, w, 200.0, true);
        h.tool(Tool::Arrow);
        h.down(50.0, 150.0, NONE);
        h.mv(650.0, 150.0, NONE);
        let id = h.tools.selection.first().copied().unwrap_or_else(|| h.live().last().unwrap().id);
        let straight = [pt(100.0, 150.0), pt(600.0, 150.0)];
        assert_eq!(h.path(id), straight, "drawing");
        h.up(650.0, 150.0, NONE);
        assert_eq!(h.path(id), straight, "released");

        h.click_select(&[b]);
        h.down(650.0, 150.0, NONE);
        h.mv(550.0, 150.0, NONE);
        let shorter = [pt(100.0, 150.0), pt(500.0, 150.0)];
        assert_eq!(h.path(id), shorter, "dragging");
        h.up(550.0, 150.0, NONE);
        assert_eq!(h.path(id), shorter, "dropped");
    }
}

#[test]
fn an_arrow_into_a_frame_still_goes_around_the_shapes_in_it() {
    let (mut h, _, b) = level();
    h.frame(200.0, 0.0, 550.0, 300.0, true);
    let inner = h.add(300.0, 100.0, 100.0, 100.0);
    let id = h.arrow(Tool::Arrow, &[(50.0, 150.0), (650.0, 150.0)]);
    assert_eq!(h.ends(id).1, Some(b));
    let path = h.path(id);
    assert!(path.first().unwrap().x <= 100.0 && path.last().unwrap().x >= 600.0, "{path:?}");
    assert!(!crosses(&path, h.t_of(inner)), "{path:?}");
}

#[test]
fn a_frame_dropped_on_an_arrow_leaves_it_alone() {
    let mut h = H::new();
    let arrow = h.arrow(Tool::Arrow, &[(100.0, 200.0), (600.0, 200.0)]);
    let before = h.geometry(arrow);
    let frame = h.frame(250.0, 400.0, 200.0, 100.0, true);
    h.click_select(&[frame]);
    h.drag((350.0, 450.0), (350.0, 200.0), NONE);
    assert_eq!(h.t_of(frame).y, 150.0);
    assert_eq!(h.geometry(arrow), before);
}

/// The frame's title area, in the middle.
fn title(h: &H, id: ElementId) -> (f32, f32) {
    let (o, s) = title_area(h.store.doc.get(id).unwrap()).unwrap();
    (o.x + s.x / 2.0, o.y + s.y / 2.0)
}

#[track_caller]
fn assert_edits(h: &mut H, id: ElementId) {
    let edit = h.tools.editing.clone().expect("the title");
    assert_eq!((edit.id, edit.is_new), (id, false));
    let text = edit.text;
    h.commit(&text, None);
    h.tools.select(vec![]);
}

#[test]
fn only_the_title_area_of_a_frame_edits_its_title() {
    for filled in [true, false] {
        for text in ["Zone", ""] {
            let mut h = H::new();
            let id = h.frame(100.0, 100.0, 400.0, 300.0, filled);
            h.tools.editor.derived(|ed| ed.set(&mut h.store, id, Field::Text(text.into())));
            let at = title(&h, id);

            h.dbl(at.0, at.1);
            assert_edits(&mut h, id);
            h.click_select(&[id]);
            h.cmd(Command::EditSelected);
            assert_edits(&mut h, id);

            // Away from the title, inside and on the outline: new text, as on an empty board.
            for (x, y) in [(300.0, 300.0), (at.0, at.1 + 40.0), (100.0, 300.0)] {
                h.tools.select(vec![]);
                h.dbl(x, y);
                let edit = h.tools.editing.clone().expect("new text");
                assert_eq!((edit.is_new, edit.kind), (true, ElementKind::Text), "{filled} {x} {y}");
                h.commit("", None);
            }
            h.tool(Tool::Text);
            h.down(300.0, 300.0, NONE);
            h.up(300.0, 300.0, NONE);
            assert!(h.tools.editing.as_ref().is_some_and(|e| e.is_new));
            h.commit("", None);

            // A click: the title selects it, filled or not; the rest only when filled.
            h.tool(Tool::Select);
            h.tools.select(vec![]);
            h.down(at.0, at.1, NONE);
            h.up(at.0, at.1, NONE);
            assert_eq!(h.tools.selection, [id]);
            h.tools.select(vec![]);
            h.down(300.0, 300.0, NONE);
            h.up(300.0, 300.0, NONE);
            assert_eq!(h.tools.selection, if filled { vec![id] } else { vec![] });
        }
    }
}

/// Draw from (50, 50) to `to` and say what the far end is attached to.
fn attached(h: &mut H, to: (f32, f32)) -> Option<ElementId> {
    let id = h.arrow(Tool::Arrow, &[(50.0, 50.0), to]);
    let end = h.ends(id).1;
    h.cmd(Command::Undo);
    end
}

#[test]
fn an_end_attaches_to_a_frame_only_near_its_outline() {
    for filled in [true, false] {
        let mut h = H::new();
        let under = h.add(300.0, 300.0, 100.0, 80.0);
        // In front of the box.
        let frame = h.frame(200.0, 200.0, 400.0, 300.0, filled);
        for x in [194.0, 200.0, 206.0] {
            assert_eq!(attached(&mut h, (x, 450.0)), Some(frame), "{filled} {x}");
        }
        for x in [185.0, 215.0, 500.0] {
            assert_eq!(attached(&mut h, (x, 450.0)), None, "{filled} {x}");
        }
        // In the title too.
        let (x, y) = title(&h, frame);
        assert_eq!(attached(&mut h, (x, y + 4.0)), None);
        assert_eq!(attached(&mut h, (350.0, 340.0)), Some(under), "{filled}");
    }
}

#[test]
fn a_drag_from_near_a_frames_outline_starts_on_it() {
    let mut h = H::new();
    let frame = h.frame(100.0, 100.0, 500.0, 400.0, true);
    let inner = h.add(300.0, 250.0, 100.0, 80.0);
    let id = h.arrow(Tool::Arrow, &[(596.0, 290.0), (350.0, 290.0)]);
    assert_eq!(h.ends(id), (Some(frame), Some(inner)));
}

#[test]
fn an_arrow_between_a_frame_and_a_shape_outside_stays_out_of_it() {
    let mut h = H::new();
    let a = h.add(0.0, 150.0, 100.0, 100.0);
    let frame = h.frame(300.0, 100.0, 300.0, 200.0, false);
    for to in [(600.0, 200.0), (450.0, 300.0), (300.0, 200.0)] {
        let id = h.arrow(Tool::Arrow, &[(50.0, 200.0), to]);
        assert_eq!(h.ends(id), (Some(a), Some(frame)));
        let path = h.path(id);
        assert!(!crosses(&path, h.t_of(frame)), "{to:?} {path:?}");
        h.cmd(Command::Undo);
    }
}

#[test]
fn an_arrow_between_a_frame_and_a_shape_inside_stays_inside() {
    let sides = [(600.0, 290.0), (100.0, 290.0), (350.0, 100.0), (350.0, 500.0), (600.0, 150.0)];
    // Alone, with a box in the way, and with the shape right by the side it attaches to.
    for (x, blocker) in [(300.0, false), (200.0, true), (480.0, false), (110.0, false)] {
        for to in sides {
            let mut h = H::new();
            let frame = h.frame(100.0, 100.0, 500.0, 400.0, false);
            let inner = h.add(x, 250.0, 100.0, 80.0);
            let other = blocker.then(|| h.add(400.0, 240.0, 40.0, 100.0));
            let id = h.arrow(Tool::Arrow, &[(x + 50.0, 290.0), to]);
            assert_eq!(h.ends(id), (Some(inner), Some(frame)), "{x} {to:?}");
            let path = h.path(id);
            let inside = |p: &Point| (99.99..=600.01).contains(&p.x) && (99.99..=500.01).contains(&p.y);
            assert!(path.iter().all(inside), "{x} {to:?} {path:?}");
            if let Some(other) = other {
                assert!(!crosses(&path, h.t_of(other)), "{x} {to:?} {path:?}");
            }
        }
    }
}
