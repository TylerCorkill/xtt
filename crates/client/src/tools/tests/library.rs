//! Library shapes: labelling and hovering by outline, and the Shapes menu's tool.

use super::*;
use xtt_doc::geom::LabelAlign;
use xtt_doc::shapes::{self, ShapeDef, testing};

const ALT: Modifiers = Modifiers { alt: true, ..NONE };
const SHIFT: Modifiers = Modifiers { shift: true, ..NONE };

fn def(id: &str) -> &'static ShapeDef {
    shapes::get(id).unwrap()
}

impl H {
    fn arm(&mut self, d: &'static ShapeDef) {
        let mut ctx = Ctx { store: &mut self.store, camera: &mut self.cam };
        self.tools.arm_shape(d, &mut ctx);
    }
    fn place(&mut self, d: &'static ShapeDef) -> ElementId {
        let mut ctx = Ctx { store: &mut self.store, camera: &mut self.cam };
        self.tools.place_shape(d, &mut ctx);
        self.tools.selection[0]
    }
    fn added(&mut self, id: &str) -> ElementId {
        self.arm(def(id));
        self.drag((100.0, 100.0), (244.0, 196.0), NONE);
        self.tools.selection[0]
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
        if d.own_label_sizing || matches!(d.label, shapes::Label::Below | shapes::Label::None) {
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
fn every_entry_is_drawn_by_dragging_or_clicking() {
    for d in shapes::all() {
        let mut h = H::new();
        h.arm(d);
        assert_eq!((h.tools.tool, h.tools.library_shape), (Tool::Shape, d.id));
        h.drag((100.0, 100.0), (300.0, 250.0), NONE);
        let id = h.tools.selection[0];
        let e = h.store.doc.get(id).unwrap();
        assert_eq!((e.kind, e.shape.as_str(), h.tools.tool), (ElementKind::Shape, d.id, Tool::Select));
        assert_eq!(e.fill_color, Style::default().fill_color);
        assert_eq!((e.stroke_color, e.stroke_width), (Style::default().stroke_color, 2.0));
        assert_eq!((e.transform.w, e.transform.h), (200.0, 150.0));
        // A click, or a drag under 8 px both ways, places the catalogue size on the pointer.
        for end in [(500.0, 400.0), (506.0, 405.0)] {
            h.arm(d);
            h.drag((500.0, 400.0), end, NONE);
            let t = h.t_of(h.tools.selection[0]);
            assert!(approx(t.w, d.width) && approx(t.h, d.height), "{}: {t:?}", d.id);
            assert!(approx(t.x + t.w / 2.0, 500.0) && approx(t.y + t.h / 2.0, 400.0), "{}: {t:?}", d.id);
        }
    }
}

#[test]
fn shift_alt_lock_escape_undo_and_copies() {
    let d = def("flow.database");
    let mut h = H::new();
    h.arm(d);
    h.drag((100.0, 100.0), (200.0, 150.0), SHIFT);
    let t = h.t_of(h.tools.selection[0]);
    assert_eq!((t.w, t.h), (100.0, 100.0));
    h.arm(d);
    h.drag((500.0, 500.0), (550.0, 530.0), ALT);
    let t = h.t_of(h.tools.selection[0]);
    assert_eq!((t.x, t.y, t.w, t.h), (450.0, 470.0, 100.0, 60.0));
    // One undo removes it.
    let id = h.tools.selection[0];
    h.cmd(Command::Undo);
    assert!(h.store.doc.get_live(id).is_none());

    // Tool lock: stays armed, nothing selected.
    h.cmd(Command::ToggleToolLock);
    h.arm(d);
    let before = h.live().len();
    h.drag((600.0, 100.0), (700.0, 200.0), NONE);
    assert_eq!((h.tools.tool, h.live().len()), (Tool::Shape, before + 1));
    assert!(h.tools.selection.is_empty());
    h.cmd(Command::ToggleToolLock);

    // Escape abandons a shape being dragged out.
    h.arm(d);
    let before = h.live().len();
    h.down(300.0, 600.0, NONE);
    h.mv(400.0, 700.0, NONE);
    h.ev(InputEvent::KeyDown { key: "Escape".into(), code: "Escape".into(), mods: NONE, repeat: false });
    h.up(400.0, 700.0, NONE);
    assert_eq!(h.live().len(), before);

    // Duplicate, copy and paste keep the id.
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
}

#[test]
fn keyboard_placement_lands_mid_view_selected_and_steps_aside() {
    let d = def("flow.process");
    for lock in [false, true] {
        let mut h = H::new();
        if lock {
            h.cmd(Command::ToggleToolLock);
        }
        h.tools.take_requests();
        let a = h.place(d);
        let b = h.place(d);
        let centre = |h: &H, id| {
            let t = h.t_of(id);
            pt(t.x + t.w / 2.0, t.y + t.h / 2.0)
        };
        assert_eq!(centre(&h, a), pt(500.0, 400.0));
        assert_eq!(centre(&h, b), pt(516.0, 416.0));
        assert_eq!(h.tools.selection, vec![b]);
        assert_eq!(h.tools.tool, if lock { Tool::Shape } else { Tool::Select });
        let said: Vec<_> = h.tools.take_requests().into_iter().filter(|r| matches!(r, UiRequest::Announce(_))).collect();
        assert_eq!(said, vec![UiRequest::Announce("Process selected".into()); 2]);
    }
}

#[test]
fn arming_says_the_name_and_styles_match_a_rectangle() {
    let mut h = H::new();
    h.tools.take_requests();
    h.arm(def("flow.database"));
    assert!(h.tools.take_requests().contains(&UiRequest::Announce("Database".into())));
    for selected in [false, true] {
        assert_eq!(
            crate::ui::format::style_groups(&[ElementKind::Shape], selected, false),
            crate::ui::format::style_groups(&[ElementKind::Rectangle], selected, false)
        );
    }
    assert_eq!(crate::ui::format::tool_kind(Tool::Shape), Some(ElementKind::Shape));
    assert_eq!(crate::ui::format::tool_activity(Some("shape")), Some("drawing shapes"));
    let id = h.place(def("flow.database"));
    assert_eq!(crate::ui::format::element_label(h.store.doc.get(id).unwrap()), "Database");
}
