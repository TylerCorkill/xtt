// Arrow labels: opening the editor (double-click, double-tap, text tool, Enter) and saving.

use super::*;
use crate::tools::keys::PathItem;
use xtt_doc::geom::arrow_label;

/// A straight, level arrow from (100, 300) to (500, 300), selected, with nothing to undo
/// but drawing it.
fn level() -> (H, ElementId) {
    let mut h = H::new();
    let id = h.arrow(Tool::Arrow, &[(100.0, 300.0), (500.0, 300.0)]);
    h.tools.take_ops();
    h.tools.take_requests();
    (h, id)
}

impl H {
    fn editing_id(&self) -> Option<ElementId> {
        self.tools.editing.as_ref().map(|e| e.id)
    }
    /// Type `text` into the arrow's editor and save it.
    fn label(&mut self, id: ElementId, text: &str) {
        self.tools.edit_element(&self.store, id);
        self.commit(text, Some(pt(80.0, 25.0)));
        self.tools.take_ops();
        self.tools.take_requests();
    }
    /// The middle of the arrow's label (the camera maps the board 1:1).
    fn on_label(&self, id: ElementId) -> Point {
        let l = arrow_label(&self.el(id)).unwrap();
        pt(l.origin.x + l.size.x / 2.0, l.origin.y + l.size.y / 2.0)
    }
    fn press_enter(&mut self) {
        self.ev(InputEvent::KeyDown { key: "Enter".into(), code: "Enter".into(), mods: NONE, repeat: false });
    }
    fn press_tab(&mut self) {
        self.ev(InputEvent::KeyDown { key: "Tab".into(), code: "Tab".into(), mods: NONE, repeat: false });
    }
}

#[test]
fn double_click_on_the_line_the_label_or_an_end_opens_the_editor() {
    let (mut h, id) = level();
    h.click_select(&[]);
    h.dbl(250.0, 300.0);
    let edit = h.tools.editing.clone().expect("on the line");
    let l = arrow_label(&h.el(id)).unwrap();
    assert_eq!((edit.id, edit.kind, edit.is_new, edit.text.as_str()), (id, ElementKind::Arrow, false, ""));
    assert_eq!((edit.origin, edit.size, edit.rotation, edit.align), (l.origin, l.size, 0.0, (l.align_x, l.align_y)));
    h.commit("places", Some(pt(50.0, 25.0)));
    assert_eq!(h.el(id).text, "places");

    h.click_select(&[]);
    let at = h.on_label(id);
    h.dbl(at.x, at.y);
    assert_eq!(h.editing_id(), Some(id), "on the label");
    assert_eq!(h.tools.selection, [id]);
    h.tools.cancel_text_edit();

    for end in [100.0, 500.0] {
        h.click_select(&[id]);
        h.dbl(end, 300.0);
        assert_eq!(h.editing_id(), Some(id), "on the end at {end}");
        h.tools.cancel_text_edit();
    }
    assert_eq!(h.live().len(), 1, "no text element was made");
}

#[test]
fn double_tap_the_text_tool_and_enter_open_it() {
    let (mut h, id) = level();
    let tap = PointerInfo { screen: pt(250.0, 302.0), time_ms: 50_000.0, is_touch: true, ..Default::default() };
    h.click_select(&[]);
    for p in [tap, PointerInfo { time_ms: 50_200.0, ..tap }] {
        h.ev(InputEvent::PointerDown(p));
        h.ev(InputEvent::PointerUp(p));
    }
    assert_eq!(h.editing_id(), Some(id), "double-tap");
    h.tools.cancel_text_edit();

    h.tool(Tool::Text);
    h.down(250.0, 300.0, NONE);
    h.up(250.0, 300.0, NONE);
    assert_eq!(h.editing_id(), Some(id), "text tool");
    assert_eq!(h.tools.tool, Tool::Select);
    h.tools.cancel_text_edit();

    h.click_select(&[id]);
    h.press_enter();
    assert_eq!(h.editing_id(), Some(id), "Enter");
}

#[test]
fn enter_edits_with_a_segment_chosen_but_not_with_an_end() {
    let mut h = H::new();
    let id = h.arrow(Tool::Arrow, &[(100.0, 100.0), (500.0, 400.0)]);
    h.press_tab(); // the start
    h.press_enter();
    assert!(h.tools.editing.is_none(), "an end keeps Enter");
    h.ev(InputEvent::KeyDown { key: "Escape".into(), code: "Escape".into(), mods: NONE, repeat: false });
    h.click_select(&[id]);
    h.press_tab();
    h.press_tab(); // the first segment
    assert!(matches!(h.tools.chosen(), Some(PathItem::Segment(0))));
    h.press_enter();
    assert_eq!(h.editing_id(), Some(id));
}

#[test]
fn a_locked_arrow_cannot_be_labelled() {
    let (mut h, id) = level();
    h.cmd(Command::ToggleLock);
    h.click_select(&[id]);
    h.dbl(250.0, 300.0);
    h.press_enter();
    assert!(h.tools.editing.is_none());
    h.tool(Tool::Text);
    h.down(250.0, 300.0, NONE);
    let edit = h.tools.editing.clone().unwrap();
    assert!(edit.is_new && edit.kind == ElementKind::Text);
}

#[test]
fn each_edit_is_one_undo_step_and_never_moves_the_arrow() {
    let mut h = H::new();
    let a = h.rect(0.0, 0.0, 100.0, 100.0);
    let b = h.rect(400.0, 200.0, 100.0, 100.0);
    let id = h.arrow(Tool::Arrow, &[(50.0, 100.0), (400.0, 250.0)]);
    let before = h.el(id);
    assert_eq!(h.ends(id), (Some(a), Some(b)));
    h.tools.take_ops();

    h.tools.edit_element(&h.store, id);
    h.commit("one\ntwo\n", Some(pt(30.0, 500.0)));
    assert_eq!(h.el(id).text, "one\ntwo");
    assert_eq!(h.tools.take_ops().len(), 1, "only the text");
    let now = h.el(id);
    assert_eq!(
        (now.transform, now.points, now.waypoints, now.bindings, now.anchors),
        (before.transform, before.points.clone(), before.waypoints.clone(), before.bindings, before.anchors)
    );

    // Closing without a change writes nothing.
    h.tools.edit_element(&h.store, id);
    h.commit("one\ntwo", None);
    assert!(h.tools.take_ops().is_empty());
    h.cmd(Command::Undo);
    assert_eq!(h.el(id).text, "", "one undo removes the label, the unchanged edit added none");
    h.cmd(Command::Redo);

    // Clearing the text removes the label, in one step.
    h.tools.edit_element(&h.store, id);
    h.commit("  \n ", None);
    assert_eq!(h.el(id).text, "");
    h.cmd(Command::Undo);
    assert_eq!(h.el(id).text, "one\ntwo");
}

#[test]
fn the_editor_follows_a_moved_arrow() {
    let mut h = H::new();
    h.rect(0.0, 0.0, 100.0, 100.0);
    let b = h.rect(400.0, 0.0, 100.0, 100.0);
    let id = h.arrow(Tool::Arrow, &[(100.0, 50.0), (400.0, 50.0)]);
    h.label(id, "places");
    let before = h.el(id);
    h.tools.edit_element(&h.store, id);
    let was = h.tools.editing.clone().unwrap();
    // Someone else moves the shape: their ops carry it and the re-routed arrow.
    let mut peer = H::new();
    peer.store.replace_with_snapshot(h.store.doc.all().cloned().collect());
    peer.tools = Tools::new(OTHER);
    peer.click_select(&[b]);
    peer.drag((450.0, 0.0), (450.0, 400.0), NONE);
    for op in peer.tools.take_ops() {
        h.store.apply(&op);
    }
    assert_ne!(h.el(id).points, before.points);
    h.tools.prune(&h.store);
    let now = h.tools.editing.clone().expect("still editing");
    assert_ne!(now.origin, was.origin);
    assert_eq!((now.origin, now.size), xtt_doc::geom::label_box(&h.el(id)).unwrap());
    assert_eq!(now.text, "places");
}

#[test]
fn a_remote_delete_or_lock_closes_the_editor_and_writes_nothing() {
    for field in [Field::Deleted(true), Field::Locked(true)] {
        let (mut h, id) = level();
        h.tools.edit_element(&h.store, id);
        h.tools.take_requests();
        let lamport = h.store.doc.next_stamp(OTHER).lamport + 5;
        h.store.apply(&Op::Set { id, stamp: Stamp { lamport, client: OTHER }, field });
        h.tools.prune(&h.store);
        assert!(h.tools.editing.is_none());
        assert!(h.tools.take_requests().contains(&UiRequest::EndTextEdit));
        h.commit("typed", None); // the textarea's blur
        assert!(h.tools.take_ops().is_empty());
        assert_eq!(h.el(id).text, "");
    }
}

#[test]
fn a_label_is_part_of_the_arrow_for_clicks_marquees_and_the_eraser() {
    let (mut h, id) = level();
    h.label(id, "places an order");
    let at = h.on_label(id);
    assert!(at.y < 285.0, "beside the line, outside the arrow's own reach: {at:?}");
    h.click_select(&[]);
    h.down(at.x, at.y, NONE);
    h.up(at.x, at.y, NONE);
    assert_eq!(h.tools.selection, [id]);
    h.tool(Tool::Eraser);
    h.down(at.x, at.y, NONE);
    h.up(at.x, at.y, NONE);
    assert!(h.el(id).deleted);
}

#[test]
fn a_moved_shape_takes_the_label_to_the_new_longest_segment() {
    let mut h = H::new();
    h.rect(0.0, 0.0, 100.0, 100.0);
    let b = h.rect(500.0, 0.0, 100.0, 100.0);
    let id = h.arrow(Tool::Arrow, &[(100.0, 50.0), (500.0, 50.0)]);
    h.label(id, "x");
    assert_eq!(arrow_label(&h.el(id)).unwrap().align_y, xtt_doc::geom::LabelAlign::End, "above a level arrow");
    h.click_select(&[b]);
    h.drag((550.0, 0.0), (130.0, 600.0), NONE);
    let l = arrow_label(&h.el(id)).unwrap();
    assert_eq!(l.align_y, xtt_doc::geom::LabelAlign::Middle, "beside a vertical segment");
    let path = h.path(id);
    let longest = path.windows(2).max_by(|a, b| dist(a[0], a[1]).total_cmp(&dist(b[0], b[1]))).unwrap();
    assert!((l.origin.y + l.size.y / 2.0 - (longest[0].y + longest[1].y) / 2.0).abs() < 1e-2);
}

#[test]
fn zoom_to_fit_shows_the_label() {
    let (mut h, id) = level();
    h.label(id, "one\ntwo\nthree\nfour\nfive\nsix\nseven\neight\nnine\nten\neleven\ntwelve");
    let l = arrow_label(&h.el(id)).unwrap();
    for select in [false, true] {
        h.click_select(if select { std::slice::from_ref(&id) } else { &[] });
        h.cmd(if select { Command::ZoomToSelection } else { Command::ZoomToFit });
        let view = h.cam.view_rect();
        assert!(view.y <= l.origin.y && view.y + view.h >= l.origin.y + l.size.y, "{view:?} {l:?}");
    }
}
