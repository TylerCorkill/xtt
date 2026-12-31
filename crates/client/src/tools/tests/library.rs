//! Library shapes: placing from the shapes panel, labelling and hovering by outline.

use super::*;
use xtt_doc::geom::LabelAlign;
use xtt_doc::shapes::{self, ShapeDef, testing};

fn def(id: &str) -> &'static ShapeDef {
    shapes::get(id).unwrap()
}

impl H {
    /// Place `d` as the panel does: see [`Tools::place_shape`].
    fn place(&mut self, d: &'static ShapeDef, at: Option<Point>, exact: bool) -> ElementId {
        let mut ctx = Ctx { store: &mut self.store, camera: &mut self.cam };
        self.tools.place_shape(d, at, exact, &mut ctx);
        self.tools.selection[0]
    }
    /// A shape with its top left at (100, 100).
    pub(super) fn added(&mut self, id: &str) -> ElementId {
        let d = def(id);
        self.place(
            d,
            Some(pt(100.0 + d.width / 2.0, 100.0 + d.height / 2.0)),
            true,
        )
    }
    fn centre_of(&self, id: ElementId) -> Point {
        let t = self.t_of(id);
        pt(t.x + t.w / 2.0, t.y + t.h / 2.0)
    }
}

#[test]
fn double_click_edits_inside_the_outline_and_writes_in_an_empty_corner() {
    let mut h = H::new();
    let id = h.added("flow.decision");
    h.tools.select(vec![]);
    assert_ne!(h.store.doc.get(id).unwrap().fill_color, Color::TRANSPARENT);
    let mut ctx = Ctx { store: &mut h.store, camera: &mut h.cam };
    h.tools.select(vec![id]);
    h.tools.set_style(&mut ctx, Field::FillColor(Color::TRANSPARENT));
    h.tools.select(vec![]);
    // Inside, away from the label box and the outline.
    h.dbl(172.0, 116.0);
    let edit = h.tools.editing.clone().expect("the label");
    assert_eq!((edit.id, edit.is_new), (id, false));
    h.commit("", None);
    h.tools.select(vec![]);
    h.dbl(108.0, 108.0);
    let edit = h.tools.editing.clone().expect("new text");
    assert!(edit.is_new);
    assert_eq!(edit.kind, ElementKind::Text);
}

#[test]
fn hovering_and_erasing_an_empty_corner_leave_the_shape_alone() {
    let mut h = H::new();
    let id = h.added("flow.decision");
    h.tools.select(vec![]);
    h.tool(Tool::Select);
    h.mv(106.0, 106.0, NONE);
    assert_eq!(h.tools.hover, None);
    h.mv(172.0, 148.0, NONE);
    assert_eq!(h.tools.hover, Some(id));
    h.tool(Tool::Eraser);
    h.drag((104.0, 104.0), (112.0, 108.0), NONE);
    assert!(h.store.doc.get_live(id).is_some());
    h.drag((172.0, 148.0), (180.0, 150.0), NONE);
    assert!(h.store.doc.get_live(id).is_none());
}

#[test]
fn a_tall_label_grows_every_entry_about_its_centre() {
    for d in shapes::all().chain(testing::SHAPES) {
        // Shapes with sections grow by their own rule (tests/sections.rs).
        let fixed = d.own_label_sizing || d.band != shapes::Band::None || d.sections.is_some();
        // Shapes with cells keep their size (tests/theory.rs).
        let fixed = fixed || d.cells.is_some();
        if fixed || matches!(d.label, shapes::Label::Below | shapes::Label::None) {
            continue;
        }
        let mut h = H::new();
        h.added("flow.process");
        let id = h.tools.selection[0];
        let ctx = Ctx { store: &mut h.store, camera: &mut h.cam };
        h.tools.editor.begin();
        h.tools.editor.set(ctx.store, id, Field::Shape(d.id.into()));
        h.tools.editor.commit();
        h.tools.edit_element(ctx.store, id);
        let before = h.t_of(id);
        h.commit("tall", Some(pt(20.0, 500.0)));
        let e = h.store.doc.get(id).unwrap().clone();
        let t = e.transform;
        let (_, s) = xtt_doc::geom::label_box(&e).unwrap();
        assert!(approx(s.y, 500.0), "{}: {s:?}", d.id);
        assert!(approx(t.w, before.w) && approx(t.y + t.h / 2.0, before.y + before.h / 2.0), "{}: {t:?}", d.id);
        h.cmd(Command::Undo);
        assert_eq!(h.t_of(id), before, "{}", d.id);
    }
}

#[test]
fn a_label_below_or_none_never_resizes() {
    let mut h = H::new();
    let id = h.added("flow.process");
    let ctx = Ctx { store: &mut h.store, camera: &mut h.cam };
    h.tools.editor.begin();
    h.tools.editor.set(ctx.store, id, Field::Shape("test.below".into()));
    h.tools.editor.commit();
    h.tools.edit_element(ctx.store, id);
    let align = h.tools.editing.as_ref().unwrap().align;
    assert_eq!(align, (LabelAlign::Middle, LabelAlign::Start));
    let before = h.t_of(id);
    h.commit("one\ntwo\nthree\nfour", Some(pt(40.0, 300.0)));
    assert_eq!(h.t_of(id), before);
    // A shape without a label has no editor.
    let ctx = Ctx { store: &mut h.store, camera: &mut h.cam };
    h.tools.editor.begin();
    h.tools.editor.set(ctx.store, id, Field::Shape("test.lines".into()));
    h.tools.editor.commit();
    assert!(!Tools::is_editable_text(ctx.store, id));
}

#[test]
fn every_entry_is_placed_at_its_size_in_the_current_style_as_one_undo_step() {
    for d in shapes::all() {
        let mut h = H::new();
        h.tool(Tool::Pen);
        h.cmd(Command::ToggleToolLock);
        h.tools.open_shapes(Some(pt(300.0, 200.0)));
        let id = h.place(d, None, false);
        let e = h.store.doc.get(id).unwrap().clone();
        assert_eq!((e.kind, e.shape.as_str()), (ElementKind::Shape, d.id));
        assert_eq!((h.tools.tool, &h.tools.selection), (Tool::Select, &vec![id]));
        assert!(h.tools.editing.is_none());
        assert_eq!((e.transform.w, e.transform.h), (d.width, d.height));
        assert_eq!(h.centre_of(id), pt(300.0, 200.0), "{}", d.id);
        let fill = if d.no_fill { Color::TRANSPARENT } else { Style::default().fill_color };
        assert_eq!(e.fill_color, fill, "{}", d.id);
        assert_eq!((e.stroke_color, e.stroke_width), (Style::default().stroke_color, 2.0));
        h.cmd(Command::Undo);
        assert!(h.store.doc.get_live(id).is_none() && h.live().is_empty(), "{}", d.id);
    }
}

#[test]
fn placements_land_on_the_insert_point_or_mid_view_and_step_aside() {
    let d = def("flow.process");
    let mut h = H::new();
    h.tools.take_requests();
    // No pointer on the board: the middle of the view.
    h.tools.open_shapes(None);
    let a = h.place(d, None, false);
    let b = h.place(d, None, false);
    assert_eq!(
        (h.centre_of(a), h.centre_of(b)),
        (pt(500.0, 400.0), pt(516.0, 416.0))
    );
    let said: Vec<_> = h
        .tools
        .take_requests()
        .into_iter()
        .filter(|r| matches!(r, UiRequest::Announce(_)))
        .collect();
    assert_eq!(said, vec![UiRequest::Announce("Process added".into()); 2]);
    // The same insert point twice.
    h.tools.open_shapes(Some(pt(100.0, 100.0)));
    let c = h.place(d, None, false);
    let e = h.place(d, None, false);
    assert_eq!(
        (h.centre_of(c), h.centre_of(e)),
        (pt(100.0, 100.0), pt(116.0, 116.0))
    );
    // A given point (a phone's visible middle) steps aside too; a drop lands where it is.
    let f = h.place(d, Some(pt(100.0, 100.0)), false);
    let g = h.place(d, Some(pt(100.0, 100.0)), true);
    assert_eq!(
        (h.centre_of(f), h.centre_of(g)),
        (pt(132.0, 132.0), pt(100.0, 100.0))
    );
}

#[test]
fn a_starting_style_applies_to_the_shape_and_not_to_the_current_style() {
    let mut h = H::new();
    assert_ne!(h.tools.style.fill_color, Color::TRANSPARENT);
    let before = h.tools.style;
    let id = h.place(def("test.open-sides"), None, false);
    let e = h.store.doc.get(id).unwrap();
    assert_eq!((e.fill_color, e.stroke_style), (Color::TRANSPARENT, StrokeStyle::Dashed));
    assert_eq!(h.tools.style, before);
}

#[test]
fn copies_keep_the_shape_and_style_groups_match_a_rectangle() {
    let mut h = H::new();
    let id = h.added("flow.database");
    h.cmd(Command::Duplicate);
    let dup = h.tools.selection[0];
    let json = h.tools.copy_selection(&h.store).unwrap();
    let mut ctx = Ctx { store: &mut h.store, camera: &mut h.cam };
    h.tools.paste(&mut ctx, &json);
    let pasted = h.tools.selection[0];
    for copy in [id, dup, pasted] {
        assert_eq!(h.store.doc.get(copy).unwrap().shape, "flow.database");
    }
    for selected in [false, true] {
        assert_eq!(
            crate::ui::format::style_groups(&[ElementKind::Shape], selected, false),
            crate::ui::format::style_groups(&[ElementKind::Rectangle], selected, false)
        );
    }
    assert_eq!(crate::ui::format::element_label(h.store.doc.get(id).unwrap()), "Database");
}
