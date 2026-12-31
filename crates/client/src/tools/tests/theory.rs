//! The theory pack and the shapes with cells on the board (XTT-52, XTT-61, XTT-64).

use super::*;
use crate::tools::pins;
use xtt_doc::geom::{label_box, point_in_polygon};
use xtt_doc::shapes::{self, ShapeDef};

const AT: f32 = 200.0;

fn def(id: &str) -> &'static ShapeDef {
    shapes::get(id).unwrap()
}

/// A board with `id` placed with its top left at (`AT`, `AT`), and the Select tool.
fn placed(id: &str) -> (H, ElementId) {
    let d = def(id);
    let mut h = H::new();
    let mut ctx = Ctx { store: &mut h.store, camera: &mut h.cam };
    h.tools.place_shape(d, Some(pt(AT + d.width / 2.0, AT + d.height / 2.0)), true, &mut ctx);
    let id = h.tools.selection[0];
    (h, id)
}

/// Open `id`'s editor and commit `text`, as typed into it.
fn retype(h: &mut H, id: ElementId, text: &str) {
    h.tools.edit_element(&h.store, id);
    assert!(h.tools.editing.is_some());
    h.commit(text, Some(pt(400.0, 400.0)));
}

#[test]
fn a_shape_starts_with_its_text_at_its_size() {
    for (id, text, size) in [
        ("th.operator", "×", 22.0),
        ("th.array", "7\n3\n9\n1\n4", 14.0),
        ("th.matrix", "1 0 0\n0 1 0\n0 0 1", 15.0),
        ("th.state", "", 14.0),
        ("hw.alu", "ALU", 14.0),
        ("hw.power", "VCC", 12.0),
    ] {
        let (h, shape) = placed(id);
        assert_eq!((h.el(shape).text.as_str(), h.el(shape).font_size), (text, size), "{id}");
    }
}

#[test]
fn an_unchanged_starting_text_never_grows_its_shape() {
    let (mut h, shape) = placed("th.operator");
    let before = h.t_of(shape);
    retype(&mut h, shape, "×");
    assert_eq!(h.t_of(shape), before);
}

#[test]
fn a_neuron_takes_arrows_at_its_points_and_no_text() {
    let d = def("th.neuron");
    let points: Vec<Point> = d.pins.iter().map(|p| pt(AT + p.x, AT + p.y)).collect();
    for q in [pt(AT + 56.0, AT + 36.0), pt(AT + 58.0, AT + 6.0), pt(AT + 3.0, AT + 12.0), pt(AT + 90.0, AT + 30.0)] {
        let (mut h, shape) = placed("th.neuron");
        let arrow = h.arrow(Tool::Arrow, &[(600.0, 500.0), (q.x, q.y)]);
        assert_eq!(h.ends(arrow).1, Some(shape), "{q:?}");
        let got = pins::point(&h.t_of(shape), h.el(arrow).anchors.end.expect("a pin"));
        let nearest = points.iter().copied().min_by(|a, b| dist(*a, q).total_cmp(&dist(*b, q))).unwrap();
        assert!(dist(got, nearest) < 1e-2, "{q:?}: {got:?}");
    }
    let (mut h, shape) = placed("th.neuron");
    h.tools.select(vec![]);
    h.tool(Tool::Select);
    h.dbl(AT + 56.0, AT + 36.0);
    assert!(h.tools.editing.is_none() && !Tools::is_editable_text(&h.store, shape));
}

#[test]
fn an_arrow_from_a_state_to_itself_loops_outside_it() {
    let (mut h, shape) = placed("th.state");
    let c = pt(AT + 34.0, AT + 34.0);
    let arrow = h.arrow(Tool::Arrow, &[(c.x, AT), (600.0, 500.0), (AT + 68.0, c.y)]);
    assert_eq!(h.ends(arrow), (Some(shape), Some(shape)));
    let path = h.path(arrow);
    assert!(path.len() >= 3, "{path:?}");
    for w in path.windows(2) {
        for i in 0..=100 {
            let f = i as f32 / 100.0;
            let q = pt(w[0].x + (w[1].x - w[0].x) * f, w[0].y + (w[1].y - w[0].y) * f);
            assert!(dist(q, c) > 33.0, "{q:?} in {path:?}");
        }
    }
}

#[test]
fn typing_accepting_places_an_accepting_state_that_can_be_labelled() {
    let found = shapes::search("accepting")[0];
    assert_eq!(found.id, "th.accepting");
    let (mut h, shape) = placed(found.id);
    retype(&mut h, shape, "q2");
    assert_eq!(h.el(shape).text, "q2");
}

#[test]
fn a_sixth_line_makes_a_sixth_cell_moves_nothing_and_undoes_in_one_step() {
    let (mut h, array) = placed("th.array");
    let right = pt(AT + 160.0, AT + 20.0);
    let arrow = h.arrow(Tool::Arrow, &[(600.0, 500.0), (right.x, right.y)]);
    assert_eq!(h.ends(arrow).1, Some(array));
    let (t, path, anchor) = (h.t_of(array), h.path(arrow), h.el(arrow).anchors.end);
    retype(&mut h, array, "7\n3\n9\n1\n4\n8");
    assert_eq!(shapes::cell_values(&h.el(array)).len(), 6);
    assert_eq!((h.t_of(array), h.path(arrow), h.el(arrow).anchors.end), (t, path.clone(), anchor));
    h.cmd(Command::Undo);
    assert_eq!(h.el(array).text, "7\n3\n9\n1\n4");
    assert_eq!((h.t_of(array), h.path(arrow)), (t, path));
}

#[test]
fn a_cell_shape_keeps_blank_lines_and_other_labels_are_still_trimmed() {
    let (mut h, array) = placed("th.array");
    for text in ["1\n2\n", "\n\n", ""] {
        retype(&mut h, array, text);
        assert_eq!(h.el(array).text, text);
    }
    let (mut h, state) = placed("th.state");
    retype(&mut h, state, "a\n\n");
    assert_eq!(h.el(state).text, "a");
    retype(&mut h, state, "\n\n");
    assert_eq!(h.el(state).text, "");
}

#[test]
fn the_cells_editor_is_upright_centred_on_the_cells_and_as_wide_as_the_shape() {
    let (mut h, array) = placed("th.array");
    h.tools.edit_element(&h.store, array);
    let edit = h.tools.editing.clone().unwrap();
    assert!(edit.cells && !edit.one_line && edit.rotation == 0.0);
    assert_eq!((edit.origin, edit.size), (pt(AT, AT), pt(160.0, 40.0)));
    assert_eq!(label_box(&h.el(array)).unwrap(), (edit.origin, edit.size));
}

#[test]
fn typing_stack_places_a_stack_whose_values_can_be_edited() {
    let found = shapes::search("stack")[0];
    assert_eq!(found.id, "th.stack");
    let (mut h, stack) = placed(found.id);
    retype(&mut h, stack, "a\nb");
    assert_eq!(h.el(stack).text, "a\nb");
    assert_eq!(h.t_of(stack).h, found.height);
}

#[test]
fn an_arrow_dropped_on_a_matrix_takes_the_nearer_of_its_two_points() {
    for (x, want) in [(20.0, 0.0), (90.0, 104.0)] {
        let (mut h, matrix) = placed("th.matrix");
        let arrow = h.arrow(Tool::Arrow, &[(600.0, 500.0), (AT + x, AT + 30.0)]);
        assert_eq!(h.ends(arrow).1, Some(matrix));
        let got = pins::point(&h.t_of(matrix), h.el(arrow).anchors.end.unwrap());
        assert!(dist(got, pt(AT + want, AT + 44.0)) < 1e-2, "{got:?}");
    }
}

#[test]
fn a_hash_entry_selects_its_table() {
    let (mut h, table) = placed("th.hash-table");
    let e = h.el(table);
    let entry = shapes::cell_values(&e)[0].clip;
    let q = pt(entry.x + 2.0, entry.y + 2.0);
    // The entry is outside the outline.
    let g = def("th.hash-table").geometry((&e.transform).into(), 0.1).unwrap();
    assert!(!g.outline.iter().any(|c| point_in_polygon(q, &c.points)));
    h.tools.select(vec![]);
    h.tool(Tool::Select);
    h.down(q.x, q.y, NONE);
    h.up(q.x, q.y, NONE);
    assert_eq!(h.tools.selection, vec![table]);
}
