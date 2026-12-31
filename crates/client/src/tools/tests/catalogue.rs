//! Catalogue options: title bands, label areas outside the outline, left alignment and parts
//! that keep their size.

use super::*;
use xtt_doc::geom::{LabelAlign, label_box};
use xtt_doc::shapes;

/// `id` at its default size with its top left at (100, 100), unfilled and not selected.
fn unfilled(h: &mut H, id: &str) -> ElementId {
    let d = shapes::get(id).unwrap();
    let mut ctx = Ctx { store: &mut h.store, camera: &mut h.cam };
    h.tools.place_shape(d, Some(pt(100.0 + d.width / 2.0, 100.0 + d.height / 2.0)), true, &mut ctx);
    let id = h.tools.selection[0];
    h.tools.set_style(&mut ctx, Field::FillColor(Color::TRANSPARENT));
    h.tools.select(vec![]);
    id
}

fn click(h: &mut H, x: f32, y: f32) -> Vec<ElementId> {
    h.tools.select(vec![]);
    h.down(x, y, NONE);
    h.up(x, y, NONE);
    h.tools.selection.clone()
}

fn enter(h: &mut H) {
    h.ev(InputEvent::KeyDown { key: "Enter".into(), code: "Enter".into(), mods: NONE, repeat: false });
}

/// Double-click and take the editor: the element it is on, or None for new text.
fn dbl_edits(h: &mut H, x: f32, y: f32) -> Option<ElementId> {
    h.tools.select(vec![]);
    h.dbl(x, y);
    let edit = h.tools.editing.clone().expect("an editor");
    h.tools.cancel_text_edit();
    (!edit.is_new).then_some(edit.id)
}

#[test]
fn only_the_title_band_edits_the_title() {
    let mut h = H::new();
    // Band (100, 100) to (236, 132); the body goes down to 200.
    let id = unfilled(&mut h, "test.title");
    for filled in [false, true] {
        if filled {
            h.tools.select(vec![id]);
            let mut ctx = Ctx { store: &mut h.store, camera: &mut h.cam };
            h.tools.set_style(&mut ctx, Field::FillColor(Color([255, 0, 0, 255])));
        }
        assert_eq!(click(&mut h, 180.0, 116.0), [id], "the band, {filled}");
        assert_eq!(dbl_edits(&mut h, 180.0, 116.0), Some(id), "the band, {filled}");
        assert_eq!(dbl_edits(&mut h, 130.0, 160.0), None, "the body, {filled}");
        // The text tool too.
        h.tool(Tool::Text);
        h.down(130.0, 160.0, NONE);
        h.up(130.0, 160.0, NONE);
        assert!(h.tools.editing.as_ref().is_some_and(|e| e.is_new), "{filled}");
        h.tools.cancel_text_edit();
        h.tool(Tool::Select);
        assert_eq!(click(&mut h, 130.0, 160.0) == [id], filled, "the body, {filled}");
    }
    h.tools.select(vec![id]);
    enter(&mut h);
    let edit = h.tools.editing.clone().expect("Enter");
    assert_eq!((edit.id, edit.is_new), (id, false));
    // One line, left-aligned, where the board draws it; a long title doesn't grow the shape.
    let (origin, size) = label_box(&h.el(id)).unwrap();
    assert_eq!((edit.origin, edit.size, edit.one_line), (origin, size, true));
    assert_eq!((origin, size.y), (pt(109.0, 100.0), 32.0));
    assert_eq!(edit.align, (LabelAlign::Start, LabelAlign::Middle));
    let before = h.t_of(id);
    h.commit("a very long title\nover two lines", Some(pt(400.0, 60.0)));
    assert_eq!(h.t_of(id), before);
}

#[test]
fn a_label_outside_the_outline_is_clicked_and_edited_with_or_without_text() {
    let mut h = H::new();
    // The square is (100, 112) to (120, 132); the label area (128, 100) to (280, 144).
    let id = unfilled(&mut h, "test.checkbox");
    for text in ["", "Remember me"] {
        h.tools.edit_element(&h.store, id);
        h.commit(text, Some(pt(100.0, 25.0)));
        assert_eq!(click(&mut h, 270.0, 104.0), [id], "{text:?}");
        assert_eq!(dbl_edits(&mut h, 270.0, 104.0), Some(id), "{text:?}");
    }
    h.tools.select(vec![id]);
    enter(&mut h);
    let edit = h.tools.editing.clone().unwrap();
    let (origin, size) = label_box(&h.el(id)).unwrap();
    assert_eq!((edit.origin, edit.size, edit.one_line), (origin, size, false));
    assert_eq!((origin.x, edit.align), (137.0, (LabelAlign::Start, LabelAlign::Middle)));
    // Turned a quarter, the area's centre turns with the shape and the area stays upright.
    let mut turned = h.el(id);
    turned.transform.rotation = std::f32::consts::FRAC_PI_2;
    let (o, s) = xtt_doc::geom::outside_label_area(&turned).unwrap();
    assert!(approx(o.x + s.x / 2.0, 190.0) && approx(o.y + s.y / 2.0, 136.0) && s == pt(152.0, 44.0), "{o:?} {s:?}");
    assert!(crate::store::hit_element(&turned, pt(120.0, 136.0), 0.0));
}

#[test]
fn a_wrapping_label_outside_the_outline_grows_the_shape_and_not_the_square() {
    let mut h = H::new();
    let id = unfilled(&mut h, "test.checkbox");
    h.tools.edit_element(&h.store, id);
    h.commit("a label that wraps over\nseveral\nlines", Some(pt(150.0, 80.0)));
    let e = h.el(id);
    let (_, size) = label_box(&e).unwrap();
    assert!(approx(size.y, 80.0) && e.transform.h > 44.0, "{size:?}");
    let g = shapes::of(&e).unwrap().geometry((&e.transform).into(), 0.1).unwrap();
    let square = &g.outline[0].points;
    assert!(approx(square[2].y - square[0].y, 20.0));
}

#[test]
fn an_arrow_ends_on_the_outline_and_not_on_the_label_area() {
    let mut h = H::new();
    let id = unfilled(&mut h, "test.checkbox");
    h.tool(Tool::Arrow);
    h.drag((250.0, 300.0), (250.0, 122.0), NONE);
    let free = h.tools.selection[0];
    assert_eq!(h.el(free).bindings.end, None);
    // Near the square it takes its one point, on the outline.
    h.tool(Tool::Arrow);
    h.drag((20.0, 122.0), (108.0, 122.0), NONE);
    let bound = h.tools.selection[0];
    let e = h.el(bound);
    assert_eq!(e.bindings.end, Some(id));
    let tip = e.local_to_world(*e.points.last().unwrap());
    assert!((tip.x - 100.0).abs() < 8.0 && approx(tip.y, 122.0), "{tip:?}");
}

#[test]
fn pins_stay_on_the_outline_when_parts_keep_their_size() {
    use crate::tools::pins::{dot_anchors, point, settle};
    let mut h = H::new();
    let id = unfilled(&mut h, "test.checkbox");
    let mut e = h.el(id);
    // The pin's fraction was saved at the default width.
    let saved = dot_anchors(&e, &e.transform)[0];
    e.transform.w = 600.0;
    e.transform.h = 200.0;
    let now = dot_anchors(&e, &e.transform)[0];
    assert_eq!(point(&e.transform, now), pt(100.0, 200.0));
    assert_eq!(point(&e.transform, settle(&e, &e.transform, saved)), pt(100.0, 200.0));

    let id = unfilled(&mut h, "test.title");
    let mut e = h.el(id);
    e.transform.h = 400.0;
    // A spot a resize left off the outline goes back onto it.
    let back = settle(&e, &e.transform, pt(0.5, 0.1));
    assert_eq!(back, pt(0.5, 0.0));
}
