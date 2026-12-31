// Shapes with sections (`uml.class`): placing, growing to fit and staying upright.

use super::*;
use crate::render::frame::TextSink;
use crate::render::text::TextLayout;
use xtt_doc::geom::{LABEL_PADDING, is_divider, label_box, section_layout, sections_size};
use xtt_doc::shapes;

const START: &str = "ClassName\n---\n+ field: Type\n---\n+ method()";

/// A class placed by the panel with its top left at (100, 100), at font size `font`.
fn class(h: &mut H, font: f32) -> ElementId {
    h.tools.style.font_size = font;
    let d = shapes::get("uml.class").unwrap();
    let mut ctx = Ctx { store: &mut h.store, camera: &mut h.cam };
    h.tools.place_shape(d, Some(pt(180.0, 156.0)), true, &mut ctx);
    h.tools.selection[0]
}

fn retype(h: &mut H, id: ElementId, text: &str) {
    h.tools.edit_element(&h.store, id);
    // What the DOM measured doesn't count.
    h.commit(text, Some(pt(1.0, 1.0)));
}

fn set_font(h: &mut H, id: ElementId, size: f32) {
    h.tools.select(vec![id]);
    let mut ctx = Ctx { store: &mut h.store, camera: &mut h.cam };
    h.tools.set_style(&mut ctx, Field::FontSize(size));
}

/// Whether every line and section of `e` is inside its box.
fn fits(e: &Element) -> bool {
    let mut fonts = TextLayout::new();
    let widest =
        e.text.split('\n').filter(|l| !is_divider(l)).map(|l| fonts.measure(l, e.font_size)).fold(0.0, f32::max);
    let need = sections_size(e, 0.0);
    widest + 2.0 * LABEL_PADDING + e.stroke_width <= e.transform.w && need.y <= e.transform.h
}

#[test]
fn placed_with_its_starting_text_which_fits_at_any_font_size() {
    for font in [20.0, 36.0] {
        let mut h = H::new();
        let id = class(&mut h, font);
        let e = h.el(id);
        assert_eq!((e.text.as_str(), e.font_size), (START, font));
        assert!(fits(&e), "{font}: {:?}", e.transform);
        let t = e.transform;
        assert_eq!((t.x + t.w / 2.0, t.y + t.h / 2.0), (180.0, 156.0));
        // At 20 px it is the catalogue's size; at 36 px it is placed larger.
        assert_eq!((t.w, t.h) == (160.0, 112.0), font == 20.0, "{t:?}");
        h.cmd(Command::Undo);
        assert!(h.live().is_empty());
    }
}

#[test]
fn a_new_line_makes_the_box_taller_and_moves_later_sections_down() {
    let mut h = H::new();
    let id = class(&mut h, 20.0);
    let (before, layout_before) = (h.t_of(id), section_layout(&h.el(id)).unwrap().dividers);
    retype(&mut h, id, "ClassName\n---\n+ field: Type\n+ other: u8\n---\n+ method()");
    let after = h.t_of(id);
    assert_eq!((after.x, after.y, after.w), (before.x, before.y, before.w));
    assert!(after.h > before.h);
    let e = h.el(id);
    let dividers = section_layout(&e).unwrap().dividers;
    assert_eq!((dividers[0], dividers[1]), (layout_before[0], layout_before[1] + 25.0));
    assert!(fits(&e));
    // One undo step.
    h.cmd(Command::Undo);
    assert_eq!((h.t_of(id), h.el(id).text.as_str()), (before, START));
}

#[test]
fn deleting_lines_does_not_shrink_it_and_a_long_line_widens_it_to_the_right() {
    let mut h = H::new();
    let id = class(&mut h, 20.0);
    let before = h.t_of(id);
    retype(&mut h, id, "A");
    assert_eq!(h.t_of(id), before);
    retype(&mut h, id, "A\n---\n+ a_rather_long_method_name(argument: Type) -> Result");
    let after = h.t_of(id);
    assert_eq!((after.x, after.y, after.h), (before.x, before.y, before.h));
    assert!(after.w > before.w);
    assert!(fits(&h.el(id)));
}

#[test]
fn a_larger_font_size_leaves_nothing_cut_off() {
    let mut h = H::new();
    let id = class(&mut h, 20.0);
    let before = h.t_of(id);
    set_font(&mut h, id, 48.0);
    let after = h.t_of(id);
    assert_eq!((after.x, after.y), (before.x, before.y));
    assert!(fits(&h.el(id)), "{after:?}");
    // And a smaller one doesn't shrink it.
    set_font(&mut h, id, 12.0);
    assert_eq!(h.t_of(id), after);
}

#[test]
fn a_box_made_too_small_grows_only_when_the_text_or_font_changes() {
    let mut h = H::new();
    let id = class(&mut h, 20.0);
    let small = Transform { x: 100.0, y: 100.0, w: 60.0, h: 40.0, rotation: 0.0 };
    h.tools.editor.begin();
    h.tools.editor.set(&mut h.store, id, Field::Transform(small));
    h.tools.editor.commit();
    // Saved unchanged, and the same font size again.
    retype(&mut h, id, START);
    set_font(&mut h, id, 20.0);
    assert_eq!(h.t_of(id), small);
    set_font(&mut h, id, 21.0);
    assert!(fits(&h.el(id)));
}

#[test]
fn the_editor_holds_the_raw_text_from_the_top_left_of_the_box() {
    let mut h = H::new();
    let id = class(&mut h, 20.0);
    h.tools.edit_element(&h.store, id);
    let edit = h.tools.editing.clone().unwrap();
    assert!(edit.sections);
    assert_eq!((edit.text.as_str(), edit.rotation), (START, 0.0));
    assert_eq!(edit.align, (xtt_doc::geom::LabelAlign::Start, xtt_doc::geom::LabelAlign::Start));
    assert_eq!((edit.origin, edit.size), label_box(&h.el(id)).unwrap());
}

#[test]
fn attached_arrows_follow_the_box_as_it_grows() {
    let mut h = H::new();
    let id = class(&mut h, 20.0);
    let arrow = h.arrow(Tool::Arrow, &[(500.0, 156.0), (200.0, 156.0)]);
    assert_eq!(h.el(arrow).bindings.end, Some(id));
    let tip = |h: &H| h.el(arrow).local_to_world(*h.el(arrow).points.last().unwrap());
    let before = tip(&h);
    retype(&mut h, id, "A_very_long_class_name_that_widens_the_box");
    assert!(tip(&h).x > before.x + 100.0, "{before:?} {:?}", tip(&h));
}

#[test]
fn it_has_no_rotate_handle_and_a_group_turning_leaves_it_upright() {
    let mut h = H::new();
    let id = class(&mut h, 20.0);
    h.tools.select(vec![id]);
    let frame = h.tools.selection_frame(&h.store).unwrap();
    let knob = frame.handle_pos(Handle::Rotate, h.cam.zoom);
    assert!(h.tools.handle_at(&h.store, &h.cam, knob, false).is_none());
    let mut overlay = Overlay::default();
    h.tools.fill_overlay(&h.store, &mut overlay);
    assert!(overlay.selection[0].show_handles && !overlay.selection[0].rotate_handle);

    let other = h.rect(400.0, 100.0, 80.0, 80.0);
    h.tools.select(vec![id, other]);
    let frame = h.tools.selection_frame(&h.store).unwrap();
    let knob = frame.handle_pos(Handle::Rotate, h.cam.zoom);
    let centre = |h: &H| {
        let t = h.t_of(id);
        pt(t.x + t.w / 2.0, t.y + t.h / 2.0)
    };
    let was = centre(&h);
    h.drag((knob.x, knob.y), (knob.x + 120.0, knob.y + 40.0), NONE);
    assert!(h.t_of(other).rotation != 0.0);
    assert_eq!(h.t_of(id).rotation, 0.0);
    assert!(dist(centre(&h), was) > 10.0, "it moved");
}
