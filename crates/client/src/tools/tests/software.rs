//! The UML and database packs (XTT-45, XTT-46, XTT-47): placing, arrows and text.

use super::avoid::crosses;
use super::*;
use crate::render::frame::TextSink;
use crate::render::text::TextLayout;
use xtt_doc::geom::{LABEL_PADDING, label_box, section_layout, section_lines, sections_size};
use xtt_doc::shapes;

/// An entry at its default size, or `w` by `h`, with its top left at `(x, y)`.
fn lib_sized(h: &mut H, id: &str, x: f32, y: f32, w: f32, height: f32) -> ElementId {
    let def = shapes::get(id).unwrap();
    let mut fields = vec![
        Field::Transform(Transform { x, y, w, h: height, rotation: 0.0 }),
        Field::Shape(id.into()),
        Field::FontSize(20.0),
        Field::Z(xtt_doc::zindex::between(h.store.doc.top_z(), None)),
    ];
    if !def.starting_text.is_empty() {
        fields.push(Field::Text(def.starting_text.into()));
    }
    let op = xtt_doc::ops::create(&mut h.store.doc, OTHER, ElementKind::Shape, fields);
    h.store.apply(&op);
    op.id()
}

fn lib(h: &mut H, id: &str, x: f32, y: f32) -> ElementId {
    let def = shapes::get(id).unwrap();
    lib_sized(h, id, x, y, def.width, def.height)
}

fn placed(h: &mut H, id: &str, font: f32) -> ElementId {
    h.tools.style.font_size = font;
    let d = shapes::get(id).unwrap();
    let mut ctx = Ctx { store: &mut h.store, camera: &mut h.cam };
    h.tools.place_shape(d, Some(pt(400.0, 400.0)), true, &mut ctx);
    h.tools.selection[0]
}

fn retype(h: &mut H, id: ElementId, text: &str) {
    h.tools.edit_element(&h.store, id);
    h.commit(text, Some(pt(1.0, 1.0)));
}

fn set_font(h: &mut H, id: ElementId, size: f32) {
    h.tools.select(vec![id]);
    let mut ctx = Ctx { store: &mut h.store, camera: &mut h.cam };
    h.tools.set_style(&mut ctx, Field::FontSize(size));
}

/// Whether all of a sectioned element's text is inside its box.
fn fits(e: &Element) -> bool {
    let mut fonts = TextLayout::new();
    let widest =
        section_lines(e).into_iter().map(|(l, i)| fonts.measure(l, e.font_size) + i).fold(0.0, f32::max);
    widest + 2.0 * LABEL_PADDING + e.stroke_width <= e.transform.w && sections_size(e, 0.0).y <= e.transform.h
}

#[test]
fn starting_text_fits_at_every_font_size_in_the_style_panel() {
    for id in ["uml.class", "uml.interface", "uml.enumeration", "uml.object", "uml.fragment", "db.table"] {
        for font in [16.0, 20.0, 28.0, 36.0] {
            let mut h = H::new();
            let el = placed(&mut h, id, font);
            let e = h.el(el);
            assert_eq!(e.text, shapes::get(id).unwrap().starting_text);
            assert!(fits(&e), "{id} at {font}: {:?}", e.transform);
            if font == 20.0 {
                let d = shapes::get(id).unwrap();
                assert_eq!((e.transform.w, e.transform.h), (d.width, d.height), "{id}");
            }
        }
    }
}

#[test]
fn a_new_row_makes_a_table_taller_and_a_long_name_wider_from_its_top_left() {
    let mut h = H::new();
    let id = placed(&mut h, "db.table", 20.0);
    let before = h.t_of(id);
    let start = h.el(id).text;
    retype(&mut h, id, &format!("{start}\ntotal\nplaced_at\nnotes"));
    let taller = h.t_of(id);
    assert_eq!((taller.x, taller.y, taller.w), (before.x, before.y, before.w));
    assert!(taller.h > before.h);
    retype(&mut h, id, &format!("{start}\na_rather_long_column_name_for_the_table"));
    let wider = h.t_of(id);
    assert_eq!((wider.x, wider.y), (before.x, before.y));
    assert!(wider.w > taller.w && fits(&h.el(id)));
}

#[test]
fn a_tables_blank_lines_are_rows_and_stay_on_save() {
    let mut h = H::new();
    let id = placed(&mut h, "db.table", 20.0);
    let before = h.t_of(id).h;
    let text = "table\n---\nPK id\n\n\n\n\n";
    retype(&mut h, id, text);
    assert_eq!(h.el(id).text, text);
    assert_eq!(section_layout(&h.el(id)).unwrap().sections[1].lines.len(), 6);
    assert!(h.t_of(id).h > before);
    // A class still loses them.
    let class = placed(&mut h, "uml.class", 20.0);
    retype(&mut h, class, "A\n\n\n");
    assert_eq!(h.el(class).text, "A");
}

#[test]
fn a_one_line_label_does_not_resize_a_relationship_or_an_attribute() {
    for id in ["db.relationship", "db.identifying", "db.attribute", "db.key", "db.multivalued"] {
        let mut h = H::new();
        let el = placed(&mut h, id, 20.0);
        let before = h.t_of(el);
        h.tools.edit_element(&h.store, el);
        let (_, size) = label_box(&h.el(el)).unwrap();
        let width = TextLayout::new().measure("contains", 20.0);
        assert!(width < size.x, "{id}: {width} in {}", size.x);
        h.commit("contains", Some(pt(width, 25.0)));
        assert_eq!(h.t_of(el), before, "{id}");
    }
}

#[test]
fn shapes_with_sections_have_no_rotate_handle() {
    for id in ["db.table", "uml.interface", "uml.fragment", "uml.composite-state", "uml.lifeline"] {
        let mut h = H::new();
        let el = placed(&mut h, id, 20.0);
        h.click_select(&[el]);
        let mut overlay = Overlay::default();
        h.tools.fill_overlay(&h.store, &mut overlay);
        assert_eq!(overlay.selection[0].rotate_handle, id == "uml.lifeline", "{id}");
    }
}

#[test]
fn an_arrow_dropped_inside_a_node_or_component_attaches_and_an_actor_takes_a_point() {
    for id in ["uml.node", "uml.component"] {
        let mut h = H::new();
        let shape = lib(&mut h, id, 400.0, 200.0);
        let a = h.arrow(Tool::Arrow, &[(100.0, 250.0), (460.0, 250.0)]);
        assert_eq!(h.ends(a).1, Some(shape), "{id}");
    }
    let mut h = H::new();
    let actor = lib(&mut h, "uml.actor", 400.0, 200.0);
    // Among the legs, away from every line.
    let a = h.arrow(Tool::Arrow, &[(424.0, 500.0), (424.0, 281.0)]);
    assert_eq!(h.ends(a).1, Some(actor));
    let tip = *h.path(a).last().unwrap();
    let points = [pt(424.0, 201.0), pt(446.0, 234.0), pt(402.0, 234.0)];
    assert!(points.iter().any(|p| dist(*p, tip) <= 0.1), "{tip:?}");
}

/// Three lifelines, their lines at x = 80, 380 and 680.
fn lifelines(h: &mut H) -> [ElementId; 3] {
    [0.0, 300.0, 600.0].map(|x| lib(h, "uml.lifeline", x, 0.0))
}

#[test]
fn a_message_runs_straight_past_a_lifeline_between() {
    let mut h = H::new();
    let [a, _, c] = lifelines(&mut h);
    let m = h.arrow(Tool::Arrow, &[(80.0, 150.0), (680.0, 150.0)]);
    assert_eq!(h.ends(m), (Some(a), Some(c)));
    let path = h.path(m);
    assert_eq!(path.len(), 2, "{path:?}");
    assert!(dist(path[0], pt(80.0, 150.0)) < 0.1 && dist(path[1], pt(680.0, 150.0)) < 0.1, "{path:?}");
}

#[test]
fn a_message_to_its_own_lifeline_loops_on_the_right() {
    let mut h = H::new();
    let [a, ..] = lifelines(&mut h);
    let m = h.arrow(Tool::Arrow, &[(80.0, 150.0), (200.0, 175.0), (80.0, 200.0)]);
    assert_eq!(h.ends(m), (Some(a), Some(a)));
    let path = h.path(m);
    assert!(path.iter().all(|p| p.x >= 80.0 - 0.1), "{path:?}");
    assert!(path.iter().any(|p| p.x > 100.0), "{path:?}");
    assert!((path[0].y - 150.0).abs() < 0.1 && (path.last().unwrap().y - 200.0).abs() < 0.1, "{path:?}");
}

#[test]
fn an_end_takes_a_line_inside_a_fragment_and_nothing_beside_it() {
    let mut h = H::new();
    lib_sized(&mut h, "uml.fragment", -20.0, 80.0, 600.0, 300.0);
    let [a, b, _] = lifelines(&mut h);
    let m = h.arrow(Tool::Arrow, &[(80.0, 200.0), (380.0, 200.0)]);
    assert_eq!(h.ends(m), (Some(a), Some(b)));
    let beside = h.arrow(Tool::Arrow, &[(80.0, 250.0), (340.0, 250.0)]);
    assert_eq!(h.ends(beside), (Some(a), None));
}

#[test]
fn a_bar_over_a_line_takes_the_end_even_behind_it() {
    let mut h = H::new();
    let bar = lib_sized(&mut h, "uml.activation", 372.0, 100.0, 16.0, 92.0);
    let [a, ..] = lifelines(&mut h);
    let m = h.arrow(Tool::Arrow, &[(80.0, 150.0), (380.0, 150.0)]);
    assert_eq!(h.ends(m), (Some(a), Some(bar)));
}

/// Resize `shape` by its bottom edge, holding the pointer at each `y` in turn, and give the
/// height of the message's end after each.
fn stretch(h: &mut H, shape: ElementId, message: ElementId, ys: &[f32]) -> Vec<f32> {
    h.click_select(&[shape]);
    let p = h.tools.selection_frame(&h.store).unwrap().handle_pos(Handle::S, h.cam.zoom);
    h.down(p.x, p.y, NONE);
    let ends = ys
        .iter()
        .map(|&y| {
            h.mv(p.x, y, NONE);
            h.path(message).last().unwrap().y
        })
        .collect();
    h.up(p.x, *ys.last().unwrap(), NONE);
    ends
}

#[test]
fn messages_keep_their_height_when_a_line_or_bar_is_resized() {
    for (id, w, height) in [("uml.lifeline", 160.0, 320.0), ("uml.activation", 60.0, 320.0)] {
        let mut h = H::new();
        let from = lib(&mut h, "uml.lifeline", 0.0, 0.0);
        let to = lib_sized(&mut h, id, 300.0, 0.0, w, height);
        let line = 300.0 + if id == "uml.lifeline" { 80.0 } else { 0.0 };
        let m = h.arrow(Tool::Arrow, &[(80.0, 160.0), (line, 160.0)]);
        assert_eq!(h.ends(m), (Some(from), Some(to)), "{id}");
        let before = h.path(m);
        // Longer: the same height. Shorter than the end: its end. Back again in one drag.
        let ends = stretch(&mut h, to, m, &[500.0, 100.0, 480.0]);
        for (got, want) in ends.iter().zip([160.0, 100.0, 160.0]) {
            assert!((got - want).abs() < 0.2, "{id}: {ends:?}");
        }
        assert_eq!(h.t_of(to).h, 480.0);
        h.cmd(Command::Undo);
        assert_eq!(h.t_of(to).h, height, "{id}");
        assert!(h.path(m).iter().zip(&before).all(|(a, b)| dist(*a, *b) < 0.1), "{id}: {:?}", h.path(m));
    }
}

#[test]
fn messages_stay_level_when_both_their_ends_are_resized_together() {
    for (id, w) in [("uml.lifeline", 160.0), ("uml.activation", 60.0)] {
        let mut h = H::new();
        let from = lib(&mut h, "uml.lifeline", 0.0, 0.0);
        let to = lib_sized(&mut h, id, 300.0, 0.0, w, 320.0);
        let line = 300.0 + if id == "uml.lifeline" { 80.0 } else { 0.0 };
        // One message each way, so each shape is at the start of one and the end of one.
        let there = h.arrow(Tool::Arrow, &[(80.0, 160.0), (line, 160.0)]);
        let back = h.arrow(Tool::Arrow, &[(line, 240.0), (80.0, 240.0)]);
        assert_eq!(h.ends(there), (Some(from), Some(to)), "{id}");
        assert_eq!(h.ends(back), (Some(to), Some(from)), "{id}");
        h.click_select(&[from, to]);
        let p = h.tools.selection_frame(&h.store).unwrap().handle_pos(Handle::S, h.cam.zoom);
        h.drag((p.x, p.y), (p.x, p.y + 160.0), NONE);
        assert_eq!((h.t_of(from).h, h.t_of(to).h), (480.0, 480.0), "{id}");
        for (m, y) in [(there, 160.0), (back, 240.0)] {
            let path = h.path(m);
            assert_eq!(path.len(), 2, "{id}: {path:?}");
            assert!(path.iter().all(|p| (p.y - y).abs() < 0.2), "{id}: {path:?}");
        }
    }
}

#[test]
fn a_lifelines_head_follows_its_text() {
    let mut h = H::new();
    let id = placed(&mut h, "uml.lifeline", 20.0);
    let before = h.t_of(id);
    assert_eq!((before.w, before.h), (160.0, 320.0));
    retype(&mut h, id, "a_very_long_participant_name: OrderService");
    let wide = h.t_of(id);
    assert!(wide.w > 160.0 && wide.h == 320.0 && wide.y == before.y, "{wide:?}");
    assert!((wide.x + wide.w / 2.0 - (before.x + 80.0)).abs() < 1e-3, "{wide:?}");
    retype(&mut h, id, "a\nb\nc");
    let tall = h.t_of(id);
    let head = shapes::head_height(&h.el(id));
    assert!(head > 44.0 && tall.h == 320.0 + head - 44.0 && tall.y == before.y, "{tall:?} {head}");
    set_font(&mut h, id, 36.0);
    let head36 = shapes::head_height(&h.el(id));
    assert!(head36 > head && h.t_of(id).h == 320.0 + head36 - 44.0);
}

#[test]
fn elbow_arrows_go_through_crossable_shapes() {
    for id in ["uml.lifeline", "uml.activation", "uml.destroy"] {
        let mut h = H::new();
        let a = h.add(0.0, 100.0, 100.0, 100.0);
        let b = h.add(600.0, 100.0, 100.0, 100.0);
        let mid = lib_sized(&mut h, id, 300.0, 100.0, 60.0, 100.0);
        let arrow = h.arrow(Tool::Arrow, &[(50.0, 150.0), (650.0, 150.0)]);
        assert_eq!(h.ends(arrow), (Some(a), Some(b)));
        assert!(crosses(&h.path(arrow), h.t_of(mid)), "{id}");
    }
}
