//! The "Process and wireframe" shapes on the board (XTT-33, XTT-34).

use super::*;
use xtt_doc::geom::label_box;
use xtt_doc::shapes::{self, Label, ShapeDef};
use xtt_doc::title::on_title;

fn pack() -> &'static [ShapeDef] {
    shapes::PACKS.iter().find(|p| p.id == "bp").unwrap().shapes
}

fn placed(d: &ShapeDef) -> (H, ElementId) {
    let mut h = H::new();
    let id = h.added(d.id);
    (h, id)
}

#[test]
fn each_is_labelled_connected_resized_rotated_copied_and_duplicated() {
    for d in pack() {
        let (mut h, id) = placed(d);
        let e = h.el(id);
        assert_eq!((e.text.as_str(), e.transform.w, e.transform.h), (d.starting_text, d.width, d.height), "{}", d.id);
        assert_eq!(e.fill_color == Color::TRANSPARENT, d.no_fill, "{}", d.id);

        h.cmd(Command::EditSelected);
        assert!(h.tools.editing.is_some(), "{}", d.id);
        h.commit("Label", None);
        assert_eq!(h.el(id).text, "Label", "{}", d.id);

        // An arrow from far to the left ends on it.
        let pin = d.pins.iter().find(|p| p.side == shapes::Side::Left).unwrap();
        let arrow = h.arrow(Tool::Arrow, &[(-200.0, 100.0 + pin.y), (100.0 + pin.x + 2.0, 100.0 + pin.y)]);
        assert_eq!(h.ends(arrow).1, Some(id), "{}", d.id);

        h.tools.select(vec![id]);
        let t = h.t_of(id);
        h.drag((t.x + t.w, t.y + t.h), (t.x + t.w + 60.0, t.y + t.h + 40.0), NONE);
        let sized = h.t_of(id);
        assert!(sized.w > t.w && sized.h > t.h, "{}", d.id);
        assert_eq!(h.ends(arrow).1, Some(id), "{}", d.id);

        let top = sized.y - ROTATE_HANDLE_OFFSET_PX;
        h.drag((sized.x + sized.w / 2.0, top), (sized.x + sized.w + 80.0, sized.y + sized.h / 2.0), NONE);
        // A menu's sections keep it upright.
        assert_eq!(h.t_of(id).rotation.abs() > 0.1, d.sections.is_none(), "{}", d.id);

        h.tools.select(vec![id]);
        h.cmd(Command::Duplicate);
        let dup = h.tools.selection[0];
        let json = h.tools.copy_selection(&h.store).unwrap();
        let mut ctx = Ctx { store: &mut h.store, camera: &mut h.cam };
        h.tools.paste(&mut ctx, &json);
        for copy in [dup, h.tools.selection[0]] {
            let e = h.el(copy);
            assert_eq!((e.shape.as_str(), e.text.as_str()), (d.id, h.el(id).text.as_str()), "{}", d.id);
        }
    }
}

#[test]
fn an_arrow_ends_on_a_circle_or_diamond_not_on_the_label_below() {
    for d in pack().iter().filter(|d| d.label == Label::Below) {
        let (mut h, id) = placed(d);
        h.tools.editor.derived(|ed| ed.set(&mut h.store, id, Field::Text("A rather long label".into())));
        // Up to the bottom point from below the label.
        let bottom = 100.0 + d.height;
        let arrow = h.arrow(Tool::Arrow, &[(100.0 + d.width / 2.0, 400.0), (100.0 + d.width / 2.0, bottom - 3.0)]);
        assert_eq!(h.ends(arrow).1, Some(id), "{}", d.id);
        let tip = arrows::path_ends(&h.el(arrow)).unwrap()[1];
        assert!((tip.y - bottom).abs() < 8.0, "{}: {tip:?}", d.id);
    }
}

#[test]
fn only_the_band_edits_a_pools_or_lanes_title() {
    for id in ["bp.pool", "bp.lane"] {
        let d = shapes::get(id).unwrap();
        for text in ["", "Sales"] {
            let (mut h, shape) = placed(d);
            h.tools.editor.derived(|ed| ed.set(&mut h.store, shape, Field::Text(text.into())));
            h.tools.select(vec![]);
            let y = 100.0 + d.height / 2.0;
            h.dbl(122.0, y);
            let edit = h.tools.editing.clone().expect("the title");
            assert_eq!((edit.id, edit.is_new, edit.rotation), (shape, false, 0.0), "{id}");
            h.commit(text, None);
            h.tools.select(vec![]);
            h.dbl(300.0, y);
            assert!(h.tools.editing.as_ref().is_some_and(|e| e.is_new && e.kind == ElementKind::Text), "{id}");
            h.commit("", None);
        }
        // Enter edits it too.
        let (mut h, shape) = placed(d);
        h.cmd(Command::EditSelected);
        assert_eq!(h.tools.editing.as_ref().unwrap().id, shape);
    }
}

#[test]
fn a_windows_title_is_edited_from_its_bar() {
    let (mut h, id) = placed(shapes::get("bp.window").unwrap());
    h.tools.select(vec![]);
    assert_eq!(on_title(&h.el(id), pt(120.0, 116.0)), Some(true));
    h.dbl(120.0, 116.0);
    assert_eq!(h.tools.editing.as_ref().unwrap().id, id);
    h.commit("Window", None);
    h.tools.select(vec![]);
    h.dbl(170.0, 180.0);
    assert!(h.tools.editing.as_ref().is_some_and(|e| e.is_new));
}

#[test]
fn the_label_of_a_checkbox_or_input_selects_it_and_a_double_click_edits() {
    for (id, at) in [("bp.checkbox", pt(200.0, 122.0)), ("bp.input", pt(130.0, 112.0))] {
        let (mut h, shape) = placed(shapes::get(id).unwrap());
        h.tools.select(vec![]);
        h.down(at.x, at.y, NONE);
        h.up(at.x, at.y, NONE);
        assert_eq!(h.tools.selection, [shape], "{id}");
        h.tools.select(vec![]);
        h.dbl(at.x, at.y);
        let edit = h.tools.editing.clone().expect("the text");
        assert_eq!((edit.id, edit.text.as_str()), (shape, shapes::get(id).unwrap().starting_text), "{id}");
    }
}

#[test]
fn typing_grows_some_and_cuts_off_the_rest() {
    let long = "one\ntwo\nthree\nfour\nfive\nsix";
    for d in pack().iter().filter(|d| d.id >= "bp" && !matches!(d.label, Label::Below)) {
        let (mut h, id) = placed(d);
        let before = h.t_of(id);
        h.cmd(Command::EditSelected);
        h.commit(long, Some(pt(400.0, 500.0)));
        let grows = ["bp.task", "bp.subprocess", "bp.button", "bp.checkbox", "bp.menu", "bp.image", "bp.phone-screen"];
        assert_eq!(h.t_of(id).h > before.h, grows.contains(&d.id), "{}: {:?}", d.id, h.t_of(id));
        assert_eq!(h.el(id).text, long, "{}", d.id);
        if !d.label_turned && d.id != "bp.menu" {
            assert!(label_box(&h.el(id)).is_some(), "{}", d.id);
        }
    }
}

#[test]
fn inputs_and_grids_are_typed_as_lines() {
    for (id, sections) in [("bp.input", true), ("bp.table", true), ("bp.menu", true), ("bp.button", false)] {
        let (mut h, _) = placed(shapes::get(id).unwrap());
        h.cmd(Command::EditSelected);
        assert_eq!(h.tools.editing.as_ref().unwrap().sections, sections, "{id}");
    }
}
