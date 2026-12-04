use super::geom::pt;
use super::*;
use xtt_doc::{Op, Stamp};

const ME: ClientId = 7;
const OTHER: ClientId = 9;

struct H {
    tools: Tools,
    store: Store,
    cam: Camera,
    t: f64,
}

impl H {
    fn new() -> Self {
        Self {
            tools: Tools::new(ME),
            store: Store::default(),
            cam: Camera { width: 1000.0, height: 800.0, ..Default::default() },
            t: 1000.0,
        }
    }
    fn ev(&mut self, e: InputEvent) {
        let mut ctx = Ctx { store: &mut self.store, camera: &mut self.cam };
        self.tools.handle(e, &mut ctx);
    }
    fn cmd(&mut self, c: Command) {
        let mut ctx = Ctx { store: &mut self.store, camera: &mut self.cam };
        self.tools.exec(c, &mut ctx);
    }
    fn tool(&mut self, t: Tool) {
        self.cmd(Command::SetTool(t));
    }
    fn info(&mut self, x: f32, y: f32, mods: Modifiers) -> PointerInfo {
        self.t += 500.0; // far apart: no accidental double clicks
        PointerInfo { screen: pt(x, y), mods, time_ms: self.t, ..Default::default() }
    }
    fn down(&mut self, x: f32, y: f32, mods: Modifiers) {
        let i = self.info(x, y, mods);
        self.ev(InputEvent::PointerDown(i));
    }
    fn mv(&mut self, x: f32, y: f32, mods: Modifiers) {
        let i = self.info(x, y, mods);
        self.ev(InputEvent::PointerMove(i));
    }
    fn up(&mut self, x: f32, y: f32, mods: Modifiers) {
        let i = self.info(x, y, mods);
        self.ev(InputEvent::PointerUp(i));
    }
    fn drag(&mut self, from: (f32, f32), to: (f32, f32), mods: Modifiers) {
        self.down(from.0, from.1, mods);
        let steps = 4;
        for i in 1..=steps {
            let f = i as f32 / steps as f32;
            self.mv(from.0 + (to.0 - from.0) * f, from.1 + (to.1 - from.1) * f, mods);
        }
        self.up(to.0, to.1, mods);
    }
    fn live(&self) -> Vec<&Element> {
        self.store.doc.visible_sorted()
    }
    fn rect(&mut self, x: f32, y: f32, w: f32, h: f32) -> ElementId {
        self.tool(Tool::Rectangle);
        self.drag((x, y), (x + w, y + h), NONE);
        let id = self.tools.selection[0];
        self.tools.take_ops();
        id
    }
    fn t_of(&self, id: ElementId) -> Transform {
        self.store.doc.get(id).unwrap().transform
    }
}

const NONE: Modifiers = Modifiers { shift: false, ctrl: false, alt: false, meta: false };
const SHIFT: Modifiers = Modifiers { shift: true, ctrl: false, alt: false, meta: false };
const ALT: Modifiers = Modifiers { shift: false, ctrl: false, alt: true, meta: false };

fn approx(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-3
}

#[test]
fn draw_rect_produces_create_with_transform() {
    let mut h = H::new();
    h.tool(Tool::Rectangle);
    h.drag((100.0, 100.0), (300.0, 250.0), NONE);
    let ops = h.tools.take_ops();
    let create = ops.iter().find(|o| matches!(o, Op::Create { .. })).expect("create op");
    let Op::Create { kind, id, stamp, .. } = create else { unreachable!() };
    assert_eq!(*kind, ElementKind::Rectangle);
    assert_eq!(stamp.client, ME);
    let t = h.t_of(*id);
    assert_eq!((t.x, t.y, t.w, t.h), (100.0, 100.0, 200.0, 150.0));
    // Live growth was coalesced: at most one Set Transform for the element survives.
    let sets = ops.iter().filter(|o| matches!(o, Op::Set { field: Field::Transform(_), .. })).count();
    assert_eq!(sets, 1);
    // Tool returns to select with the new shape selected.
    assert_eq!(h.tools.tool, Tool::Select);
    assert_eq!(h.tools.selection, vec![*id]);
}

#[test]
fn draw_respects_camera() {
    let mut h = H::new();
    h.cam.zoom = 2.0;
    h.cam.x = 50.0;
    let id = h.rect(100.0, 100.0, 200.0, 100.0);
    let t = h.t_of(id);
    assert_eq!((t.x, t.y, t.w, t.h), (100.0, 50.0, 100.0, 50.0));
}

#[test]
fn shift_draws_square_and_click_creates_nothing() {
    let mut h = H::new();
    h.tool(Tool::Ellipse);
    h.drag((0.0, 0.0), (100.0, 40.0), SHIFT);
    let id = h.tools.selection[0];
    let t = h.t_of(id);
    assert_eq!((t.w, t.h), (100.0, 100.0));
    // Click without drag places a 100×100 default centred on the click.
    h.tool(Tool::Rectangle);
    h.down(500.0, 500.0, NONE);
    h.up(500.0, 500.0, NONE);
    assert_eq!(h.live().len(), 2);
    let t = h.t_of(h.tools.selection[0]);
    assert_eq!((t.x, t.y, t.w, t.h), (450.0, 450.0, 100.0, 100.0));
}

#[test]
fn move_with_drag_is_one_undo_step() {
    let mut h = H::new();
    let id = h.rect(100.0, 100.0, 100.0, 100.0);
    h.drag((150.0, 150.0), (250.0, 180.0), NONE);
    let t = h.t_of(id);
    assert_eq!((t.x, t.y), (200.0, 130.0));
    h.cmd(Command::Undo);
    let t = h.t_of(id);
    assert_eq!((t.x, t.y), (100.0, 100.0));
    h.cmd(Command::Redo);
    assert_eq!(h.t_of(id).x, 200.0);
    h.cmd(Command::Undo);
    h.cmd(Command::Undo); // undo the creation
    assert!(h.live().is_empty());
    h.cmd(Command::Redo);
    assert_eq!(h.live().len(), 1);
}

#[test]
fn undo_emits_fresh_set_ops() {
    let mut h = H::new();
    let id = h.rect(0.0, 0.0, 50.0, 50.0);
    h.cmd(Command::Undo);
    let ops = h.tools.take_ops();
    assert!(ops.iter().any(|o| matches!(o, Op::Set { id: i, field: Field::Deleted(true), .. } if *i == id)));
    assert!(ops.iter().all(|o| o.stamp().client == ME));
}

#[test]
fn undo_never_reverts_other_users_edits() {
    let mut h = H::new();
    let id = h.rect(0.0, 0.0, 50.0, 50.0);
    h.drag((25.0, 25.0), (125.0, 25.0), NONE); // we move it to x=100
    // Peer then moves it to x=500 (higher stamp).
    let lamport = h.store.doc.next_stamp(OTHER).lamport + 5;
    let remote_t = Transform { x: 500.0, ..h.t_of(id) };
    h.store.apply(&Op::Set { id, stamp: Stamp { lamport, client: OTHER }, field: Field::Transform(remote_t) });
    h.cmd(Command::Undo);
    assert_eq!(h.t_of(id).x, 500.0, "peer's move must survive our undo");
}

#[test]
fn shift_click_and_marquee() {
    let mut h = H::new();
    let a = h.rect(0.0, 0.0, 50.0, 50.0);
    let b = h.rect(100.0, 0.0, 50.0, 50.0);
    let c = h.rect(300.0, 300.0, 50.0, 50.0);
    h.down(1.0, 25.0, NONE); // outline of unfilled a
    h.up(1.0, 25.0, NONE);
    assert_eq!(h.tools.selection, vec![a]);
    h.down(101.0, 25.0, SHIFT);
    h.up(101.0, 25.0, SHIFT);
    assert_eq!(h.tools.selection, vec![a, b]);
    h.down(101.0, 25.0, SHIFT);
    h.up(101.0, 25.0, SHIFT);
    assert_eq!(h.tools.selection, vec![a]);
    // Click on empty space clears.
    h.down(700.0, 700.0, NONE);
    h.up(700.0, 700.0, NONE);
    assert!(h.tools.selection.is_empty());
    // Marquee fully containing a and b, not c.
    h.drag((-10.0, -10.0), (200.0, 100.0), NONE);
    let mut sel = h.tools.selection.clone();
    sel.sort();
    let mut want = vec![a, b];
    want.sort();
    assert_eq!(sel, want);
    assert!(!h.tools.selection.contains(&c));
}

#[test]
fn marquee_rerenders_on_every_move_even_without_selection_change() {
    let mut h = H::new();
    h.rect(0.0, 0.0, 50.0, 50.0);
    h.tool(Tool::Select);
    h.down(300.0, 300.0, NONE);
    for i in 1..=5 {
        let v = h.tools.version;
        h.mv(300.0 + i as f32 * 20.0, 300.0 + i as f32 * 10.0, NONE);
        assert!(h.tools.selection.is_empty());
        assert_ne!(h.tools.version, v, "marquee move {i} did not request a re-render");
    }
    h.up(400.0, 350.0, NONE);
}

#[test]
fn resize_corner_and_shift_keeps_aspect() {
    let mut h = H::new();
    let id = h.rect(100.0, 100.0, 200.0, 100.0);
    // Drag SE handle from (300,200) to (400,220).
    h.drag((300.0, 200.0), (400.0, 220.0), NONE);
    let t = h.t_of(id);
    assert!(approx(t.x, 100.0) && approx(t.y, 100.0) && approx(t.w, 300.0) && approx(t.h, 120.0), "{t:?}");
    h.cmd(Command::Undo);
    // With shift: aspect 2:1 kept, larger scale wins (1.5).
    h.drag((300.0, 200.0), (400.0, 220.0), SHIFT);
    let t = h.t_of(id);
    assert!(approx(t.w, 300.0) && approx(t.h, 150.0), "{t:?}");
    assert!(approx(t.x, 100.0) && approx(t.y, 100.0));
}

#[test]
fn resize_alt_from_center() {
    let mut h = H::new();
    let id = h.rect(100.0, 100.0, 100.0, 100.0);
    h.drag((200.0, 150.0), (250.0, 150.0), ALT); // E handle, +50
    let t = h.t_of(id);
    assert!(approx(t.x, 50.0) && approx(t.w, 200.0) && approx(t.h, 100.0), "{t:?}");
}

#[test]
fn resize_math_rotated_element_keeps_anchor() {
    let mut e = Element::new(ElementId::new(), ElementKind::Rectangle);
    e.transform = Transform { x: 0.0, y: 0.0, w: 100.0, h: 50.0, rotation: std::f32::consts::FRAC_PI_2 };
    let f = Frame { c: pt(50.0, 25.0), w: 100.0, h: 50.0, rot: e.transform.rotation };
    let anchor_before = f.handle_pos(Handle::NW, 1.0);
    let se = f.handle_pos(Handle::SE, 1.0);
    let target = add(se, rotate(pt(20.0, 10.0), f.rot));
    let map = select::resize_map(&f, Handle::SE, target, false, false);
    let (t, _) = select::resized(&e, &f, &map);
    assert!(approx(t.w, 120.0) && approx(t.h, 60.0));
    let nf = Frame { c: center(&t), w: t.w, h: t.h, rot: t.rotation };
    let anchor_after = nf.handle_pos(Handle::NW, 1.0);
    assert!(dist(anchor_before, anchor_after) < 1e-3);
}

#[test]
fn rotate_with_shift_snaps_to_15_degrees() {
    let mut h = H::new();
    let id = h.rect(100.0, 100.0, 100.0, 100.0);
    // Rotate handle sits ROTATE_HANDLE_OFFSET_PX above top-center (150, 100).
    h.down(150.0, 100.0 - ROTATE_HANDLE_OFFSET_PX, NONE);
    // Move to the right of center → ~+90°, plus a bit.
    h.mv(260.0, 160.0, SHIFT);
    h.up(260.0, 160.0, SHIFT);
    let r = h.t_of(id).rotation;
    let step = std::f32::consts::PI / 12.0;
    assert!(approx((r / step).round() * step, r), "rotation {r} not snapped");
    assert!(r > 1.2 && r < 2.0, "{r}");
}

#[test]
fn eraser_deletes_swept_elements_as_one_step() {
    let mut h = H::new();
    let a = h.rect(0.0, 0.0, 50.0, 50.0);
    let b = h.rect(100.0, 0.0, 50.0, 50.0);
    let c = h.rect(0.0, 300.0, 50.0, 50.0);
    h.tool(Tool::Eraser);
    h.down(25.0, 25.0, NONE);
    h.mv(125.0, 25.0, NONE);
    assert_eq!(h.tools.erase_preview().len(), 2);
    let mut ov = crate::render::Overlay::default();
    h.tools.fill_overlay(&h.store, &mut ov);
    assert_eq!(ov.erasing.len(), 2);
    assert!(ov.selection.is_empty(), "no boxes for erase preview");
    h.up(125.0, 25.0, NONE);
    let live: Vec<ElementId> = h.live().iter().map(|e| e.id).collect();
    assert_eq!(live, vec![c]);
    h.cmd(Command::Undo);
    assert_eq!(h.live().len(), 3);
    let _ = (a, b);
}

#[test]
fn pen_simplifies_on_commit() {
    let mut h = H::new();
    h.tool(Tool::Pen);
    h.down(0.0, 0.0, NONE);
    for i in 1..=50 {
        h.mv(i as f32 * 4.0, 0.0, NONE);
    }
    h.up(200.0, 0.0, NONE);
    let e = h.live()[0];
    assert_eq!(e.kind, ElementKind::Freehand);
    assert_eq!(e.points.len(), 2);
    assert_eq!(h.tools.tool, Tool::Pen, "pen stays active");
}

#[test]
fn arrow_binds_and_follows_shape() {
    let mut h = H::new();
    let a = h.rect(0.0, 0.0, 100.0, 100.0);
    let b = h.rect(300.0, 0.0, 100.0, 100.0);
    h.tool(Tool::Arrow);
    h.drag((50.0, 50.0), (350.0, 50.0), NONE);
    let arrow = h.tools.selection[0];
    let e = h.store.doc.get(arrow).unwrap().clone();
    assert_eq!(e.bindings.start, Some(a));
    assert_eq!(e.bindings.end, Some(b));
    let pts = geom::abs_points(&e);
    assert!(approx(pts[0].x, 100.0 + arrows::BIND_GAP), "{pts:?}");
    assert!(approx(pts[1].x, 300.0 - arrows::BIND_GAP), "{pts:?}");
    // Move b down 200: the arrow end follows.
    h.drag((399.0, 50.0), (399.0, 250.0), NONE); // grab b by its right edge
    let e = h.store.doc.get(arrow).unwrap();
    let pts = geom::abs_points(e);
    assert!(pts[1].y > 150.0, "end should follow b: {pts:?}");
    // Undo the move restores the arrow too.
    h.cmd(Command::Undo);
    let e = h.store.doc.get(arrow).unwrap();
    assert!(approx(geom::abs_points(e)[1].y, 50.0));
}

#[test]
fn double_arrow_tool_binds_both_ends_and_heads_are_editable() {
    use xtt_doc::Arrowheads;
    let mut h = H::new();
    let a = h.rect(0.0, 0.0, 100.0, 100.0);
    let b = h.rect(300.0, 0.0, 100.0, 100.0);
    // 6 picks the arrow; pressing it again switches to the double arrow.
    for _ in 0..2 {
        h.ev(InputEvent::KeyDown { key: "6".into(), code: "Digit6".into(), mods: NONE, repeat: false });
    }
    assert_eq!(h.tools.tool, Tool::DoubleArrow);
    h.drag((50.0, 50.0), (350.0, 50.0), NONE);
    let ops = h.tools.take_ops();
    let Some(Op::Create { kind, fields, .. }) = ops.iter().find(|o| matches!(o, Op::Create { .. })) else {
        panic!("create op")
    };
    assert_eq!(*kind, ElementKind::Arrow);
    assert!(fields.contains(&Field::Arrowheads(Arrowheads::BOTH)), "{fields:?}");
    let arrow = h.tools.selection[0];
    assert_eq!(h.tools.tool, Tool::Select);
    let e = h.store.doc.get(arrow).unwrap().clone();
    assert_eq!(e.arrowheads, Arrowheads::BOTH);
    // Bindings and re-routing are the same as a one-headed arrow.
    assert_eq!((e.bindings.start, e.bindings.end), (Some(a), Some(b)));
    h.drag((399.0, 50.0), (399.0, 250.0), NONE);
    assert!(geom::abs_points(h.store.doc.get(arrow).unwrap())[1].y > 150.0, "end follows b");
    h.cmd(Command::Undo);

    // The style panel changes the heads of selected arrows only, one undo step each.
    h.tools.select(vec![arrow, a]);
    {
        let mut ctx = Ctx { store: &mut h.store, camera: &mut h.cam };
        h.tools.set_style(&mut ctx, Field::Arrowheads(Arrowheads::START));
    }
    assert_eq!(h.store.doc.get(arrow).unwrap().arrowheads, Arrowheads::START);
    assert!(!h.store.doc.get(a).unwrap().stamps.contains(xtt_doc::FieldTag::Arrowheads), "rect untouched");
    let (style, mixed) = crate::ui::selection_style(&h.tools.selected_elements(&h.store), h.tools.style);
    assert_eq!((style.arrowheads, mixed.arrowheads), (Arrowheads::START, false));
    h.cmd(Command::Undo);
    assert_eq!(h.store.doc.get(arrow).unwrap().arrowheads, Arrowheads::BOTH);
    h.cmd(Command::Redo);
    assert_eq!(h.store.doc.get(arrow).unwrap().arrowheads, Arrowheads::START);

    // The panel doesn't change what the arrow tools draw.
    h.tool(Tool::Arrow);
    h.drag((50.0, 300.0), (200.0, 300.0), NONE);
    let plain = h.tools.selection[0];
    assert_eq!(h.store.doc.get(plain).unwrap().arrowheads, Arrowheads::END);
    // Two arrows with different heads read as mixed.
    let els: Vec<_> = [arrow, plain].iter().map(|id| h.store.doc.get(*id).unwrap()).collect();
    assert!(crate::ui::selection_style(&els, h.tools.style).1.arrowheads);

    // Copy / paste and duplicate keep the heads.
    h.tools.select(vec![arrow]);
    let json = h.tools.copy_selection(&h.store).unwrap();
    {
        let mut ctx = Ctx { store: &mut h.store, camera: &mut h.cam };
        h.tools.paste(&mut ctx, &json);
    }
    let pasted = h.tools.selection[0];
    assert_ne!(pasted, arrow);
    assert_eq!(h.store.doc.get(pasted).unwrap().arrowheads, Arrowheads::START);
    // Clipboards from before the field paste as an end head.
    let old = json.replace(r#","arrowheads":{"start":"Arrow","end":"None"}"#, "");
    assert_ne!(old, json);
    {
        let mut ctx = Ctx { store: &mut h.store, camera: &mut h.cam };
        h.tools.paste(&mut ctx, &old);
    }
    assert_eq!(h.store.doc.get(h.tools.selection[0]).unwrap().arrowheads, Arrowheads::END);
}

#[test]
fn arrow_key_cycles_variants_and_remembers_the_last() {
    let mut h = H::new();
    let press = |h: &mut H| h.cmd(Command::CycleArrow);
    press(&mut h);
    assert_eq!(h.tools.tool, Tool::Arrow, "first press: the default variant");
    press(&mut h);
    assert_eq!(h.tools.tool, Tool::DoubleArrow);
    press(&mut h);
    assert_eq!(h.tools.tool, Tool::Arrow, "wraps around");
    press(&mut h);
    h.tool(Tool::Rectangle);
    assert_eq!((h.tools.arrow_variant, h.tools.rect_variant), (Tool::DoubleArrow, Tool::Rectangle));
    press(&mut h);
    assert_eq!(h.tools.tool, Tool::DoubleArrow);
    // The rectangle key keeps its own memory.
    h.cmd(Command::CycleRect);
    assert_eq!(h.tools.tool, Tool::Rectangle);
    h.tool(Tool::Arrow);
    h.tool(Tool::Select);
    press(&mut h);
    assert_eq!(h.tools.tool, Tool::Arrow);
}

#[test]
fn rounded_rect_tool_draws_styles_resizes_and_rotates() {
    let mut h = H::new();
    // 2 picks the rectangle; pressing it again switches to the rounded one.
    for _ in 0..2 {
        h.ev(InputEvent::KeyDown { key: "2".into(), code: "Digit2".into(), mods: NONE, repeat: false });
    }
    assert_eq!(h.tools.tool, Tool::RoundedRectangle);
    h.drag((100.0, 100.0), (300.0, 200.0), NONE);
    let ops = h.tools.take_ops();
    let Some(Op::Create { kind, id, .. }) = ops.iter().find(|o| matches!(o, Op::Create { .. })) else {
        panic!("create op")
    };
    assert_eq!(*kind, ElementKind::RoundedRectangle);
    let id = *id;
    assert_eq!(h.tools.tool, Tool::Select);
    assert_eq!(h.tools.selection, vec![id]);
    let t = h.t_of(id);
    assert_eq!((t.x, t.y, t.w, t.h), (100.0, 100.0, 200.0, 100.0));

    // Fill and stroke style, one undo step each.
    let fill = xtt_doc::Color([0, 200, 0, 255]);
    {
        let mut ctx = Ctx { store: &mut h.store, camera: &mut h.cam };
        h.tools.set_style(&mut ctx, Field::FillColor(fill));
        h.tools.set_style(&mut ctx, Field::StrokeStyle(xtt_doc::StrokeStyle::Dashed));
    }
    let e = h.store.doc.get(id).unwrap();
    assert_eq!((e.fill_color, e.stroke_style), (fill, xtt_doc::StrokeStyle::Dashed));
    h.cmd(Command::Undo);
    assert_eq!(h.store.doc.get(id).unwrap().stroke_style, xtt_doc::StrokeStyle::Solid);
    h.cmd(Command::Redo);

    // Selection respects the rounded corner: the box corner is empty space.
    h.tools.select(vec![]);
    h.down(102.0, 102.0, NONE);
    h.up(102.0, 102.0, NONE);
    assert!(h.tools.selection.is_empty(), "click in the cut-off corner");
    h.down(200.0, 150.0, NONE);
    h.up(200.0, 150.0, NONE);
    assert_eq!(h.tools.selection, vec![id], "filled interior");

    // Resize from the SE handle, then undo.
    h.drag((300.0, 200.0), (400.0, 250.0), NONE);
    let t = h.t_of(id);
    assert!(approx(t.w, 300.0) && approx(t.h, 150.0), "{t:?}");
    h.cmd(Command::Undo);
    assert_eq!(h.t_of(id).w, 200.0);

    // Rotate with shift snaps like any shape.
    h.down(200.0, 100.0 - ROTATE_HANDLE_OFFSET_PX, NONE);
    h.mv(320.0, 160.0, SHIFT);
    h.up(320.0, 160.0, SHIFT);
    let r = h.t_of(id).rotation;
    let step = std::f32::consts::PI / 12.0;
    assert!(approx((r / step).round() * step, r) && r > 1.2 && r < 2.0, "{r}");
    assert_eq!(h.store.doc.get(id).unwrap().kind, ElementKind::RoundedRectangle);
}

#[test]
fn rect_key_cycles_variants_and_remembers_the_last() {
    let mut h = H::new();
    let press = |h: &mut H| h.cmd(Command::CycleRect);
    press(&mut h);
    assert_eq!(h.tools.tool, Tool::Rectangle, "first press: the default variant");
    press(&mut h);
    assert_eq!(h.tools.tool, Tool::RoundedRectangle);
    press(&mut h);
    assert_eq!(h.tools.tool, Tool::Rectangle, "wraps around");
    press(&mut h);
    // Another tool, then back: R / 2 returns to the last variant, not the first.
    h.tool(Tool::Ellipse);
    assert_eq!(h.tools.rect_variant, Tool::RoundedRectangle);
    press(&mut h);
    assert_eq!(h.tools.tool, Tool::RoundedRectangle);
    // Drawing hands back to select; the variant sticks for the next press.
    h.drag((100.0, 100.0), (200.0, 200.0), NONE);
    assert_eq!(h.tools.tool, Tool::Select);
    press(&mut h);
    assert_eq!(h.tools.tool, Tool::RoundedRectangle);
    // Picking a variant directly (the dropdown) also updates it.
    h.tool(Tool::Rectangle);
    h.tool(Tool::Select);
    press(&mut h);
    assert_eq!(h.tools.tool, Tool::Rectangle);
}

#[test]
fn arrow_binds_to_rounded_rect_outline() {
    let mut h = H::new();
    h.tool(Tool::RoundedRectangle);
    h.drag((0.0, 0.0), (100.0, 100.0), NONE);
    let a = h.tools.selection[0];
    let b = h.rect(300.0, 0.0, 100.0, 100.0);
    // Straight across: leaves through the flat right edge.
    h.tool(Tool::Arrow);
    h.drag((50.0, 50.0), (350.0, 50.0), NONE);
    let e = h.store.doc.get(h.tools.selection[0]).unwrap().clone();
    assert_eq!((e.bindings.start, e.bindings.end), (Some(a), Some(b)));
    assert!(approx(geom::abs_points(&e)[0].x, 100.0 + arrows::BIND_GAP), "{:?}", e.points);
    // Diagonal into empty space: the start sits BIND_GAP off the rounded corner, not the box corner.
    h.tool(Tool::Arrow);
    h.drag((50.0, 50.0), (600.0, 600.0), NONE);
    let e = h.store.doc.get(h.tools.selection[0]).unwrap().clone();
    assert_eq!((e.bindings.start, e.bindings.end), (Some(a), None));
    let s = geom::abs_points(&e)[0];
    let half = pt(50.0, 50.0);
    let d =
        xtt_doc::geom::sd_round_box(pt(s.x - 50.0, s.y - 50.0), half, xtt_doc::geom::round_rect_radius(100.0, 100.0));
    assert!((d - arrows::BIND_GAP).abs() < 1e-2, "start {s:?} is {d} off the outline");
    assert!(s.x < 100.0 + arrows::BIND_GAP, "inside the sharp corner: {s:?}");
}

#[test]
fn text_tool_commit_and_empty_deletes() {
    let mut h = H::new();
    h.tool(Tool::Text);
    h.down(100.0, 100.0, NONE);
    h.up(100.0, 100.0, NONE);
    let reqs = h.tools.take_requests();
    assert!(matches!(reqs[0], UiRequest::BeginTextEdit(_)));
    assert!(h.live().is_empty(), "nothing created before commit");
    {
        let mut ctx = Ctx { store: &mut h.store, camera: &mut h.cam };
        h.tools.commit_text(&mut ctx, "hello", Some(pt(50.0, 25.0)));
    }
    let e = h.live()[0].clone();
    assert_eq!(e.text, "hello");
    // Re-edit and clear → deleted.
    h.tools.edit_element(&h.store, e.id);
    {
        let mut ctx = Ctx { store: &mut h.store, camera: &mut h.cam };
        h.tools.commit_text(&mut ctx, "   ", None);
    }
    assert!(h.live().is_empty());
}

#[test]
fn double_click_sticky_edits() {
    let mut h = H::new();
    h.tool(Tool::Sticky);
    h.down(300.0, 300.0, NONE);
    h.up(300.0, 300.0, NONE);
    assert!(h.tools.editing.is_some());
    let id = h.tools.editing.as_ref().unwrap().id;
    {
        let mut ctx = Ctx { store: &mut h.store, camera: &mut h.cam };
        h.tools.commit_text(&mut ctx, "note", None);
    }
    h.tools.take_requests();
    let t0 = 10_000.0;
    let p = PointerInfo { screen: pt(300.0, 300.0), time_ms: t0, ..Default::default() };
    h.ev(InputEvent::PointerDown(p));
    h.ev(InputEvent::PointerUp(p));
    let p2 = PointerInfo { time_ms: t0 + 150.0, ..p };
    h.ev(InputEvent::PointerDown(p2));
    assert_eq!(h.tools.editing.as_ref().map(|e| e.id), Some(id));
}

impl H {
    /// Two quick clicks at screen (x, y).
    fn dbl(&mut self, x: f32, y: f32) {
        self.t += 1000.0;
        let p = PointerInfo { screen: pt(x, y), time_ms: self.t, ..Default::default() };
        self.ev(InputEvent::PointerDown(p));
        self.ev(InputEvent::PointerUp(p));
        let p2 = PointerInfo { time_ms: self.t + 150.0, ..p };
        self.ev(InputEvent::PointerDown(p2));
        self.ev(InputEvent::PointerUp(p2));
    }
    fn commit(&mut self, text: &str, measured: Option<Point>) {
        let mut ctx = Ctx { store: &mut self.store, camera: &mut self.cam };
        self.tools.commit_text(&mut ctx, text, measured);
    }
}

#[test]
fn double_click_labels_a_shape() {
    let mut h = H::new();
    let id = h.rect(100.0, 100.0, 200.0, 100.0);
    h.tools.take_requests();
    h.dbl(150.0, 150.0);
    let edit = h.tools.editing.clone().expect("editing the label");
    let e = h.store.doc.get(id).unwrap().clone();
    let (o, s) = xtt_doc::geom::label_box(&e).unwrap();
    assert_eq!((edit.id, edit.kind, edit.is_new), (id, ElementKind::Rectangle, false));
    assert_eq!((edit.origin, edit.size, edit.rotation), (o, s, 0.0));
    assert!(h.tools.take_requests().iter().any(|r| matches!(r, UiRequest::BeginTextEdit(_))));
    h.commit("Hello", Some(pt(40.0, 25.0)));
    let e = h.store.doc.get(id).unwrap();
    assert_eq!(e.text, "Hello");
    assert_eq!(e.transform, Transform { x: 100.0, y: 100.0, w: 200.0, h: 100.0, rotation: 0.0 }, "fits: no resize");
    assert_eq!(h.live().len(), 1, "no separate text element");
    assert_eq!(h.tools.take_ops().len(), 1);
    // Undo removes the label in one step.
    h.cmd(Command::Undo);
    assert_eq!(h.store.doc.get(id).unwrap().text, "");
    h.cmd(Command::Redo);
    assert_eq!(h.store.doc.get(id).unwrap().text, "Hello");
    // Clearing the label removes it but keeps the shape.
    h.dbl(150.0, 150.0);
    assert_eq!(h.tools.editing.as_ref().map(|e| e.text.as_str()), Some("Hello"));
    h.commit("  \n", None);
    let e = h.store.doc.get(id).unwrap();
    assert!(e.is_live() && e.text.is_empty());
    // Double-clicking empty canvas still makes a text element.
    h.dbl(600.0, 600.0);
    let edit = h.tools.editing.clone().unwrap();
    assert!(edit.is_new && edit.kind == ElementKind::Text);
    h.tools.cancel_text_edit();
}

#[test]
fn label_editing_reaches_unfilled_shapes_and_grows_them() {
    let mut h = H::new();
    let id = h.rect(100.0, 100.0, 200.0, 100.0);
    {
        let mut ctx = Ctx { store: &mut h.store, camera: &mut h.cam };
        h.tools.set_style(&mut ctx, Field::FillColor(Color::TRANSPARENT));
    }
    let b = h.rect(150.0, 400.0, 100.0, 100.0);
    h.tool(Tool::Arrow);
    h.drag((200.0, 450.0), (200.0, 150.0), NONE); // into the bottom edge
    let arrow = h.tools.selection[0];
    assert_eq!(h.store.doc.get(arrow).unwrap().bindings, xtt_doc::Bindings { start: Some(b), end: Some(id) });
    h.tool(Tool::Select);
    h.tools.take_ops();
    // Inside the unfilled rectangle (not on its outline): still its label.
    h.dbl(200.0, 160.0);
    assert_eq!(h.tools.editing.as_ref().map(|e| e.id), Some(id));
    // A label taller than its box grows the shape about its centre, and bound arrows follow,
    // all in one undo step.
    let before = h.t_of(id);
    let arrow_before = h.store.doc.get(arrow).unwrap().clone();
    h.commit("one\ntwo\nthree\nfour\nfive", Some(pt(60.0, 150.0)));
    let t = h.t_of(id);
    let e = h.store.doc.get(id).unwrap().clone();
    let (_, s) = xtt_doc::geom::label_box(&e).unwrap();
    assert!(approx(s.y, 150.0), "{s:?}");
    assert!(approx(t.y + t.h / 2.0, before.y + before.h / 2.0) && t.w == before.w, "{t:?}");
    assert_ne!(h.store.doc.get(arrow).unwrap().transform, arrow_before.transform, "arrow re-routed");
    // The label is now part of the shape for clicks, fill or not.
    assert_eq!(h.store.hit_test(pt(200.0, 150.0), 0.0), Some(id));
    h.cmd(Command::Undo);
    assert_eq!(h.t_of(id), before);
    assert_eq!(h.store.doc.get(id).unwrap().text, "");
    assert_eq!(h.store.doc.get(arrow).unwrap().transform, arrow_before.transform);
}

#[test]
fn text_tool_and_enter_edit_shape_labels() {
    let mut h = H::new();
    let id = h.rect(100.0, 100.0, 200.0, 100.0);
    h.tool(Tool::Text);
    h.down(200.0, 150.0, NONE);
    h.up(200.0, 150.0, NONE);
    assert_eq!(h.tools.editing.as_ref().map(|e| (e.id, e.is_new)), Some((id, false)));
    h.commit("via tool", None);
    h.tools.selection = vec![id];
    h.cmd(Command::EditSelected);
    assert_eq!(h.tools.editing.as_ref().map(|e| e.text.as_str()), Some("via tool"));
    h.tools.cancel_text_edit();
    // Locked shapes aren't edited.
    h.cmd(Command::ToggleLock);
    h.cmd(Command::EditSelected);
    assert!(h.tools.editing.is_none());
}

#[test]
fn font_size_applies_to_a_label_without_resizing_the_shape() {
    let mut h = H::new();
    let id = h.rect(100.0, 100.0, 200.0, 100.0);
    let before = h.t_of(id);
    let mut ctx = Ctx { store: &mut h.store, camera: &mut h.cam };
    h.tools.set_style(&mut ctx, Field::FontSize(36.0));
    let e = h.store.doc.get(id).unwrap();
    assert_eq!((e.font_size, e.transform), (36.0, before));
}

#[test]
fn copy_paste_and_duplicate_new_ids() {
    let mut h = H::new();
    let a = h.rect(0.0, 0.0, 50.0, 50.0);
    h.tools.select(vec![a]);
    let json = h.tools.copy_selection(&h.store).unwrap();
    assert!(json.contains(clipboard::MARKER));
    h.mv(500.0, 500.0, NONE);
    {
        let mut ctx = Ctx { store: &mut h.store, camera: &mut h.cam };
        h.tools.paste(&mut ctx, &json);
    }
    assert_eq!(h.live().len(), 2);
    let pasted = h.tools.selection[0];
    assert_ne!(pasted, a);
    let t = h.t_of(pasted);
    assert_eq!((t.x + t.w / 2.0, t.y + t.h / 2.0), (500.0, 500.0));
    h.cmd(Command::Duplicate);
    assert_eq!(h.live().len(), 3);
    // Plain text pastes as a text element.
    {
        let mut ctx = Ctx { store: &mut h.store, camera: &mut h.cam };
        h.tools.paste(&mut ctx, "plain words");
    }
    assert!(h.live().iter().any(|e| e.kind == ElementKind::Text && e.text == "plain words"));
}

#[test]
fn z_order_commands() {
    let mut h = H::new();
    let a = h.rect(0.0, 0.0, 50.0, 50.0);
    let b = h.rect(10.0, 10.0, 50.0, 50.0);
    let c = h.rect(20.0, 20.0, 50.0, 50.0);
    let order = |h: &H| h.live().iter().map(|e| e.id).collect::<Vec<_>>();
    assert_eq!(order(&h), vec![a, b, c]);
    h.tools.select(vec![a]);
    h.cmd(Command::BringForward);
    assert_eq!(order(&h), vec![b, a, c]);
    h.cmd(Command::BringToFront);
    assert_eq!(order(&h), vec![b, c, a]);
    h.cmd(Command::SendToBack);
    assert_eq!(order(&h), vec![a, b, c]);
    h.tools.select(vec![c]);
    h.cmd(Command::SendBackward);
    assert_eq!(order(&h), vec![a, c, b]);
}

#[test]
fn delete_lock_and_select_all() {
    let mut h = H::new();
    let a = h.rect(0.0, 0.0, 50.0, 50.0);
    let b = h.rect(100.0, 0.0, 50.0, 50.0);
    h.tools.select(vec![a]);
    h.cmd(Command::ToggleLock);
    assert!(h.store.doc.get(a).unwrap().locked);
    // Locked elements don't move.
    h.drag((1.0, 25.0), (201.0, 25.0), NONE);
    assert_eq!(h.t_of(a).x, 0.0);
    h.cmd(Command::SelectAll);
    assert_eq!(h.tools.selection, vec![b]);
    h.cmd(Command::Delete);
    assert_eq!(h.live().len(), 1);
}

#[test]
fn panning_and_wheel_zoom() {
    let mut h = H::new();
    h.tool(Tool::Hand);
    h.drag((100.0, 100.0), (150.0, 120.0), NONE);
    assert_eq!((h.cam.x, h.cam.y), (-50.0, -20.0));
    // Middle-drag pans in any tool.
    h.tool(Tool::Rectangle);
    let mut p = h.info(0.0, 0.0, NONE);
    p.button = 1;
    h.ev(InputEvent::PointerDown(p));
    h.ev(InputEvent::PointerMove(PointerInfo { screen: pt(10.0, 0.0), ..p }));
    h.ev(InputEvent::PointerUp(PointerInfo { screen: pt(10.0, 0.0), ..p }));
    assert_eq!(h.cam.x, -60.0);
    assert!(h.live().is_empty());
    // Ctrl+wheel zooms at the cursor.
    let anchor = pt(300.0, 200.0);
    let before = h.cam.screen_to_world(anchor);
    h.ev(InputEvent::Wheel { screen: anchor, dx: 0.0, dy: -40.0, mods: Modifiers { ctrl: true, ..NONE } });
    assert!(h.cam.zoom > 1.0);
    let after = h.cam.screen_to_world(anchor);
    assert!(dist(before, after) < 1e-3);
    // Plain wheel pans.
    let x = h.cam.x;
    h.ev(InputEvent::Wheel { screen: anchor, dx: 30.0, dy: 0.0, mods: NONE });
    assert!(h.cam.x > x);
}

#[test]
fn space_drag_pans_without_selecting() {
    let mut h = H::new();
    h.rect(0.0, 0.0, 100.0, 100.0);
    h.tools.select(vec![]);
    h.ev(InputEvent::KeyDown { key: " ".into(), code: "Space".into(), mods: NONE, repeat: false });
    h.drag((50.0, 50.0), (80.0, 50.0), NONE);
    h.ev(InputEvent::KeyUp { key: " ".into(), code: "Space".into(), mods: NONE });
    assert_eq!(h.cam.x, -30.0);
    assert!(h.tools.selection.is_empty());
}

#[test]
fn style_change_applies_to_selection_as_one_step() {
    let mut h = H::new();
    let a = h.rect(0.0, 0.0, 50.0, 50.0);
    let b = h.rect(100.0, 0.0, 50.0, 50.0);
    h.tools.select(vec![a, b]);
    let red = xtt_doc::Color([255, 0, 0, 255]);
    {
        let mut ctx = Ctx { store: &mut h.store, camera: &mut h.cam };
        h.tools.set_style(&mut ctx, Field::StrokeColor(red));
    }
    assert_eq!(h.store.doc.get(a).unwrap().stroke_color, red);
    assert_eq!(h.store.doc.get(b).unwrap().stroke_color, red);
    h.cmd(Command::Undo);
    assert_eq!(h.store.doc.get(a).unwrap().stroke_color, xtt_doc::Color::BLACK);
    assert_eq!(h.store.doc.get(b).unwrap().stroke_color, xtt_doc::Color::BLACK);
}

#[test]
fn escape_cancels_move() {
    let mut h = H::new();
    let a = h.rect(0.0, 0.0, 50.0, 50.0);
    h.down(25.0, 25.0, NONE);
    h.mv(125.0, 25.0, NONE);
    assert_eq!(h.t_of(a).x, 100.0);
    h.ev(InputEvent::KeyDown { key: "Escape".into(), code: "Escape".into(), mods: NONE, repeat: false });
    assert_eq!(h.t_of(a).x, 0.0);
    h.up(125.0, 25.0, NONE);
    assert_eq!(h.t_of(a).x, 0.0);
}

#[test]
fn keymap_basics() {
    let cmd = Modifiers { ctrl: true, ..NONE };
    assert_eq!(command_for_key("z", "KeyZ", cmd), Some(Command::Undo));
    assert_eq!(command_for_key("Z", "KeyZ", Modifiers { shift: true, ..cmd }), Some(Command::Redo));
    assert_eq!(command_for_key("r", "KeyR", NONE), Some(Command::CycleRect));
    assert_eq!(command_for_key("2", "Digit2", NONE), Some(Command::CycleRect));
    assert_eq!(command_for_key("u", "KeyU", NONE), None);
    assert_eq!(command_for_key("a", "KeyA", NONE), Some(Command::CycleArrow));
    assert_eq!(command_for_key("6", "Digit6", NONE), Some(Command::CycleArrow));
    assert_eq!(command_for_key("]", "BracketRight", cmd), Some(Command::BringToFront));
    assert_eq!(command_for_key("c", "KeyC", cmd), None, "copy handled by DOM copy event");
    // DOM contract action names (DESIGN.md §Actions).
    for a in [
        "undo",
        "redo",
        "zoom-in",
        "zoom-out",
        "zoom-reset",
        "zoom-fit",
        "toggle-grid",
        "toggle-tool-lock",
        "delete",
        "duplicate",
        "copy",
        "cut",
        "paste",
        "select-all",
        "bring-forward",
        "send-backward",
        "bring-to-front",
        "send-to-back",
        "toggle-lock",
        "zoom-selection",
        "export-png",
    ] {
        assert!(Command::from_action(a).is_some(), "{a}");
    }
    assert_eq!(Command::from_action("toggle-tool-lock"), Some(Command::ToggleToolLock));
    assert_eq!(Command::from_action("share"), None, "JS-owned");
}

#[test]
fn coalesce_keeps_latest_set_per_field() {
    let id = ElementId::new();
    let s = |l| Stamp { lamport: l, client: ME };
    let ops = vec![
        Op::Create { id, kind: ElementKind::Rectangle, stamp: s(1), fields: vec![] },
        Op::Set { id, stamp: s(2), field: Field::Opacity(0.1) },
        Op::Set { id, stamp: s(3), field: Field::Opacity(0.2) },
        Op::Set { id, stamp: s(4), field: Field::Text("x".into()) },
    ];
    let out = edit::coalesce(ops);
    assert_eq!(out.len(), 3);
    assert!(matches!(out[1], Op::Set { field: Field::Opacity(v), .. } if v == 0.2));
}

#[test]
fn undo_survives_snapshot_resync() {
    let mut h = H::new();
    let a = h.rect(0.0, 0.0, 50.0, 50.0);
    let b = h.rect(100.0, 0.0, 50.0, 50.0);
    h.tools.select(vec![a]);
    h.drag((25.0, 25.0), (125.0, 125.0), NONE);
    // Server rolled back b's Create (Nack → resync): snapshot without b.
    let snap: Vec<Element> = h.store.doc.snapshot().into_iter().filter(|e| e.id != b).collect();
    h.store.replace_with_snapshot(snap);
    h.tools.prune(&h.store);
    h.cmd(Command::Undo); // undo the move of a
    assert_eq!(h.t_of(a).x, 0.0);
    h.cmd(Command::Undo); // creation of b: element gone → skipped, falls through to a's creation
    assert!(h.store.doc.get(b).is_none());
    assert!(h.live().is_empty(), "a's creation undone instead");
}

#[test]
fn duplicate_and_delete_use_doc_builders_with_undo() {
    let mut h = H::new();
    let a = h.rect(0.0, 0.0, 50.0, 50.0);
    h.tools.select(vec![a]);
    h.cmd(Command::Duplicate);
    let d = h.tools.selection[0];
    assert_ne!(d, a);
    assert_eq!(h.t_of(d).x, 10.0);
    h.cmd(Command::Delete);
    assert_eq!(h.live().len(), 1);
    h.cmd(Command::Undo);
    assert_eq!(h.live().len(), 2);
    h.cmd(Command::Undo);
    assert_eq!(h.live().len(), 1);
}

/// BUG-2: a very long, wiggly pen stroke must stay within the server's point cap,
/// both while drawing and after commit.
#[test]
fn long_pen_stroke_is_capped() {
    let mut h = H::new();
    h.cam.zoom = 20.0; // high zoom → tiny simplification epsilon
    h.tool(Tool::Pen);
    let m = Modifiers::default();
    h.down(10.0, 10.0, m);
    let mut max_live = 0;
    for i in 0..25_000 {
        let x = 10.0 + (i % 900) as f32 + (i as f32 * 0.37).sin() * 3.0;
        let y = 10.0 + (i / 900) as f32 * 25.0 + if i % 2 == 0 { 4.0 } else { -4.0 };
        h.mv(x, y, m);
        if let Some(e) = h.live().first() {
            max_live = max_live.max(e.points.len());
        }
    }
    h.up(500.0, 500.0, m);
    let e = h.live()[0].clone();
    assert!(max_live <= xtt_doc::validate::MAX_POINTS, "live stroke had {max_live} points");
    assert!(e.points.len() <= xtt_doc::validate::MAX_POINTS, "committed {} points", e.points.len());
    assert!(e.points.len() > 100, "stroke over-simplified to {} points", e.points.len());
}

/// The live pen stroke stays in tool state (drawn as the overlay preview); the store only
/// gets a throttled, simplified copy, and the final points on pointer-up.
#[test]
fn pen_stroke_is_previewed_and_synced_on_a_throttle() {
    let mut h = H::new();
    h.tool(Tool::Pen);
    let t0 = 10_000.0;
    let y = |x: f32| (x * 0.1).sin() * 30.0 + 100.0;
    let at = |x: f32, t: f64| PointerInfo { screen: pt(x, y(x)), time_ms: t, ..Default::default() };
    h.ev(InputEvent::PointerDown(at(0.0, t0)));
    let id = h.live()[0].id;
    h.tools.take_ops();
    // 20 moves in 100 ms: no store writes, but the preview grows and re-renders.
    for i in 1..=20 {
        let v = h.tools.version;
        h.ev(InputEvent::PointerMove(at(i as f32 * 5.0, t0 + i as f64 * 5.0)));
        assert!(h.tools.version > v, "each new point re-renders");
    }
    assert!(h.tools.take_ops().is_empty(), "nothing sent inside the throttle window");
    assert_eq!(h.store.doc.get(id).unwrap().points.len(), 1);
    let mut ov = Overlay::default();
    h.tools.fill_overlay(&h.store, &mut ov);
    let pv = ov.preview.as_ref().expect("preview");
    assert_eq!((pv.id, pv.points.len(), pv.transform), (id, 21, Transform::default()));
    assert_eq!(pv.points[20], pt(100.0, y(100.0)), "world-space points");
    // Past the throttle: one simplified Transform + Points update.
    h.ev(InputEvent::PointerMove(at(105.0, t0 + 200.0)));
    let ops = h.tools.take_ops();
    assert_eq!(ops.len(), 2);
    let live = h.store.doc.get(id).unwrap().points.len();
    assert!(live > 1 && live <= 22, "simplified live copy, got {live}");
    h.ev(InputEvent::PointerUp(at(110.0, t0 + 210.0)));
    let mut ov = Overlay::default();
    h.tools.fill_overlay(&h.store, &mut ov);
    assert!(ov.preview.is_none(), "preview cleared on commit");
    let t = h.t_of(id);
    assert!(approx(t.x, 0.0) && approx(t.x + t.w, 110.0), "final stroke spans the whole drag: {t:?}");
}

#[test]
fn pen_cancel_removes_the_stroke() {
    let mut h = H::new();
    h.tool(Tool::Pen);
    h.down(0.0, 0.0, NONE);
    h.mv(50.0, 50.0, NONE);
    h.ev(InputEvent::KeyDown { key: "Escape".into(), code: "Escape".into(), mods: NONE, repeat: false });
    assert!(h.live().is_empty());
    let mut ov = Overlay::default();
    h.tools.fill_overlay(&h.store, &mut ov);
    assert!(ov.preview.is_none());
}

#[test]
fn arrows_follow_targets_via_the_reverse_index() {
    let mut h = H::new();
    let a = h.rect(0.0, 0.0, 100.0, 100.0);
    h.rect(300.0, 0.0, 100.0, 100.0);
    h.rect(0.0, 300.0, 50.0, 50.0);
    h.tool(Tool::Arrow);
    h.drag((50.0, 50.0), (350.0, 50.0), NONE);
    let arrow = h.tools.selection[0];
    assert_eq!(h.store.arrows_bound_to(a).collect::<Vec<_>>(), vec![arrow]);
    let before = h.t_of(arrow);
    h.tool(Tool::Select);
    h.drag((400.0, 50.0), (400.0, 250.0), NONE); // grab b by its outline
    assert!(h.t_of(arrow).h > before.h + 100.0, "arrow follows the moved target");
    let after = h.t_of(arrow);
    h.drag((0.0, 325.0), (100.0, 425.0), NONE);
    assert_eq!(h.t_of(arrow), after, "moving an unrelated shape leaves the arrow alone");
}

#[test]
fn merge_input_rules() {
    let mv = |id: i32, buttons: u16, x: f32| {
        InputEvent::PointerMove(PointerInfo { screen: pt(x, 0.0), pointer_id: id, buttons, ..Default::default() })
    };
    assert_eq!(merge_input(&mv(1, 1, 0.0), &mv(1, 1, 5.0), true), Some(mv(1, 1, 5.0)));
    assert_eq!(merge_input(&mv(1, 1, 0.0), &mv(1, 1, 5.0), false), None, "pen/eraser keep every sample");
    assert_eq!(merge_input(&mv(1, 1, 0.0), &mv(2, 1, 5.0), true), None, "different pointers");
    assert_eq!(merge_input(&mv(1, 0, 0.0), &mv(1, 1, 5.0), true), None, "buttons changed");
    let wheel = |x: f32, dx: f32, dy: f32, mods: Modifiers| InputEvent::Wheel { screen: pt(x, 0.0), dx, dy, mods };
    assert_eq!(
        merge_input(&wheel(0.0, 1.0, 2.0, NONE), &wheel(9.0, 3.0, 4.0, NONE), true),
        Some(wheel(9.0, 4.0, 6.0, NONE))
    );
    assert_eq!(merge_input(&wheel(0.0, 0.0, 2.0, NONE), &wheel(0.0, 0.0, 2.0, SHIFT), true), None, "different mods");
    assert_eq!(merge_input(&wheel(0.0, 0.0, 2.0, SHIFT), &wheel(0.0, 1.0, 2.0, SHIFT), true), None);
    let ctrl = Modifiers { ctrl: true, ..NONE };
    assert_eq!(
        merge_input(&wheel(5.0, 0.0, 10.0, ctrl), &wheel(5.0, 0.0, 20.0, ctrl), true),
        Some(wheel(5.0, 0.0, 30.0, ctrl))
    );
    assert_eq!(
        merge_input(&wheel(5.0, 0.0, 10.0, ctrl), &wheel(6.0, 0.0, 20.0, ctrl), true),
        None,
        "zoom anchor moved"
    );
    assert_eq!(
        merge_input(&wheel(5.0, 0.0, 40.0, ctrl), &wheel(5.0, 0.0, 40.0, ctrl), true),
        None,
        "past the zoom clamp"
    );
    assert_eq!(merge_input(&mv(1, 1, 0.0), &wheel(0.0, 0.0, 1.0, NONE), true), None);
}

/// Merged wheel events move the camera like replaying them one by one.
#[test]
fn merged_wheel_matches_sequential_replay() {
    let ctrl = Modifiers { ctrl: true, ..NONE };
    let evs = [
        InputEvent::Wheel { screen: pt(300.0, 200.0), dx: 0.0, dy: 12.0, mods: ctrl },
        InputEvent::Wheel { screen: pt(300.0, 200.0), dx: 0.0, dy: -7.0, mods: ctrl },
        InputEvent::Wheel { screen: pt(0.0, 0.0), dx: 3.0, dy: 40.0, mods: NONE },
        InputEvent::Wheel { screen: pt(9.0, 9.0), dx: -1.0, dy: 25.0, mods: NONE },
    ];
    let mut seq = H::new();
    for e in &evs {
        seq.ev(e.clone());
    }
    let mut merged = H::new();
    merged.ev(merge_input(&evs[0], &evs[1], true).unwrap());
    merged.ev(merge_input(&evs[2], &evs[3], true).unwrap());
    assert!(approx(seq.cam.zoom, merged.cam.zoom));
    assert!((seq.cam.x - merged.cam.x).abs() < 1e-2 && (seq.cam.y - merged.cam.y).abs() < 1e-2);
}

#[test]
fn ui_key_tracks_ui_visible_state() {
    // The app skips sync_ui while this key (plus store version and zoom) is unchanged, so
    // everything the toolbar, style panel and canvas cursor reflect has to show up in it.
    let mut h = H::new();
    let k0 = h.tools.ui_key();
    assert_eq!(h.tools.ui_key(), k0, "stable when nothing happens");
    h.mv(10.0, 10.0, NONE);
    let k1 = h.tools.ui_key();
    assert_ne!(k1, k0, "pointer position (cursor over handles)");
    h.cmd(Command::ToggleToolLock);
    let k2 = h.tools.ui_key();
    assert_ne!(k2, k1, "tool lock");
    h.cmd(Command::ToggleToolLock);
    h.cmd(Command::ToggleGrid);
    let k3 = h.tools.ui_key();
    assert_ne!(k3, k2, "grid");
    h.ev(InputEvent::KeyDown { key: " ".into(), code: "Space".into(), mods: NONE, repeat: false });
    let k4 = h.tools.ui_key();
    assert_ne!(k4, k3, "space held → grab cursor");
    h.ev(InputEvent::KeyUp { key: " ".into(), code: "Space".into(), mods: NONE });
    h.rect(100.0, 100.0, 50.0, 50.0);
    let k5 = h.tools.ui_key();
    assert_ne!(k5, k4, "selection / undo stack");
    h.cmd(Command::Undo);
    assert_ne!(h.tools.ui_key(), k5, "undo");
}

#[test]
fn new_box_shapes_get_the_default_fill_and_no_fill_sticks() {
    let mut h = H::new();
    for (i, t) in [Tool::Rectangle, Tool::Ellipse, Tool::Diamond].into_iter().enumerate() {
        h.tool(t);
        let x = i as f32 * 200.0;
        h.drag((x, 0.0), (x + 100.0, 100.0), NONE);
        let id = h.tools.selection[0];
        assert_eq!(h.store.doc.get(id).unwrap().fill_color, DEFAULT_FILL, "{t:?}");
    }
    // Lines, arrows and pen strokes start without a fill (a closed line would otherwise fill).
    for (i, t) in [Tool::Line, Tool::Arrow, Tool::Pen].into_iter().enumerate() {
        h.tool(t);
        let y = 300.0 + i as f32 * 100.0;
        h.drag((0.0, y), (100.0, y + 50.0), NONE);
        let kind = [ElementKind::Line, ElementKind::Arrow, ElementKind::Freehand][i];
        let e = h.live().into_iter().find(|e| e.kind == kind).unwrap();
        assert_eq!(e.fill_color, xtt_doc::Color::TRANSPARENT, "{t:?}");
    }
    // "No fill" is a stored value: it sticks on the element and for the next shape.
    let id = h.rect(0.0, 600.0, 50.0, 50.0);
    h.tools.select(vec![id]);
    {
        let mut ctx = Ctx { store: &mut h.store, camera: &mut h.cam };
        h.tools.set_style(&mut ctx, Field::FillColor(xtt_doc::Color::TRANSPARENT));
    }
    assert_eq!(h.store.doc.get(id).unwrap().fill_color, xtt_doc::Color::TRANSPARENT);
    let next = h.rect(200.0, 600.0, 50.0, 50.0);
    assert_eq!(h.store.doc.get(next).unwrap().fill_color, xtt_doc::Color::TRANSPARENT);
}

// ───────────────────────────── coverage: input & state machine ─────────────────────────────

const CTRL: Modifiers = Modifiers { shift: false, ctrl: true, alt: false, meta: false };

impl H {
    /// Dispatch an event and return whether the tools consumed it.
    fn ev_ret(&mut self, e: InputEvent) -> bool {
        let mut ctx = Ctx { store: &mut self.store, camera: &mut self.cam };
        self.tools.handle(e, &mut ctx)
    }
    fn key(&mut self, key: &str, mods: Modifiers, repeat: bool) -> bool {
        let code = match key {
            " " => "Space".to_string(),
            k if k.len() == 1 => format!("Key{}", k.to_ascii_uppercase()),
            k => k.to_string(),
        };
        self.ev_ret(InputEvent::KeyDown { key: key.into(), code, mods, repeat })
    }
    fn key_up(&mut self, key: &str, mods: Modifiers) -> bool {
        let code = if key == " " { "Space".to_string() } else { key.to_string() };
        self.ev_ret(InputEvent::KeyUp { key: key.into(), code, mods })
    }
    fn style(&mut self, f: Field) {
        let mut ctx = Ctx { store: &mut self.store, camera: &mut self.cam };
        self.tools.set_style(&mut ctx, f);
    }
    fn touch_ev(&mut self, phase: u8, id: i32, x: f32, y: f32) {
        self.t += 16.0;
        let p = PointerInfo { screen: pt(x, y), pointer_id: id, is_touch: true, time_ms: self.t, ..Default::default() };
        self.ev(match phase {
            0 => InputEvent::PointerDown(p),
            1 => InputEvent::PointerMove(p),
            _ => InputEvent::PointerUp(p),
        });
    }
    fn overlay(&self) -> Overlay {
        let mut ov = Overlay::default();
        self.tools.fill_overlay(&self.store, &mut ov);
        ov
    }
    fn cursor(&self) -> Option<&'static str> {
        self.tools.cursor(&self.store, &self.cam)
    }
    /// A peer writes `field` on `id` (newer stamp than anything local).
    fn remote_set(&mut self, id: ElementId, field: Field) {
        let lamport = self.store.doc.next_stamp(OTHER).lamport + 5;
        self.store.apply(&Op::Set { id, stamp: Stamp { lamport, client: OTHER }, field });
    }
    fn remote_delete(&mut self, id: ElementId) {
        self.remote_set(id, Field::Deleted(true));
    }
    fn el(&self, id: ElementId) -> &Element {
        self.store.doc.get(id).unwrap()
    }
}

#[test]
fn tool_names_groups_and_small_accessors() {
    for t in Tool::ALL {
        assert_eq!(Tool::from_name(t.name()), Some(t));
    }
    assert_eq!(Tool::from_name("lasso"), None);
    assert_eq!((ToolGroup::Rect.name(), ToolGroup::Arrow.name()), ("rect", "arrow"));
    assert_eq!(Tool::Pen.next_in_group(), Tool::Pen, "ungrouped tools don't cycle");
    assert_eq!(Tool::Line.arrowheads(), None);
    assert_eq!(Handle::Rotate.dir(), (0.0, 0.0));
    assert!(Modifiers { meta: true, ..NONE }.cmd() && CTRL.cmd() && !SHIFT.cmd());
    // Style::apply takes the style fields and ignores the rest.
    let mut s = Style::default();
    s.apply(&Field::StrokeWidth(7.0));
    s.apply(&Field::StrokeStyle(StrokeStyle::Dashed));
    s.apply(&Field::Opacity(0.25));
    let before = s;
    s.apply(&Field::Text("not a style".into()));
    assert_eq!(s, before);
    assert_eq!((s.stroke_width, s.stroke_style), (7.0, StrokeStyle::Dashed));
    // The server-assigned client id stamps later ops.
    let mut h = H::new();
    h.tools.set_client(42);
    h.rect(0.0, 0.0, 10.0, 10.0);
    h.cmd(Command::Nudge(1.0, 0.0));
    let ops = h.tools.take_ops();
    assert!(!ops.is_empty() && ops.iter().all(|o| o.stamp().client == 42));
}

#[test]
fn canvas_cursor_follows_handles_hover_and_gestures() {
    let mut h = H::new();
    assert_eq!(h.cursor(), None, "no pointer yet");
    let id = h.rect(100.0, 100.0, 200.0, 100.0);
    for ((x, y), want) in [
        ((300.0, 200.0), "nwse-resize"),
        ((100.0, 100.0), "nwse-resize"),
        ((300.0, 100.0), "nesw-resize"),
        ((300.0, 150.0), "ew-resize"),
        ((200.0, 100.0), "ns-resize"),
        ((200.0, 84.0), "grab"),
        ((200.0, 150.0), "move"),
    ] {
        h.mv(x, y, NONE);
        assert_eq!(h.cursor(), Some(want), "at ({x}, {y})");
    }
    // A rotated frame turns the resize cursors with it.
    h.remote_set(id, Field::Transform(Transform { rotation: std::f32::consts::FRAC_PI_2, ..h.t_of(id) }));
    let f = h.tools.selection_frame(&h.store).unwrap();
    let e = h.cam.world_to_screen(f.handle_pos(Handle::E, 1.0));
    h.mv(e.x, e.y, NONE);
    assert_eq!(h.cursor(), Some("ns-resize"));
    h.mv(900.0, 700.0, NONE);
    assert_eq!(h.cursor(), None, "empty canvas: the stylesheet's cursor");
    // During gestures.
    h.down(e.x, e.y, NONE);
    h.mv(e.x, e.y + 30.0, NONE);
    assert_eq!(h.cursor(), Some("ns-resize"), "resizing keeps the handle's cursor");
    h.up(e.x, e.y + 30.0, NONE);
    let c = h.cam.world_to_screen(center(&h.t_of(id)));
    h.down(c.x, c.y, NONE);
    h.mv(c.x + 20.0, c.y, NONE);
    assert_eq!(h.cursor(), Some("move"));
    h.up(c.x + 20.0, c.y, NONE);
    let r = h.cam.world_to_screen(h.tools.selection_frame(&h.store).unwrap().handle_pos(Handle::Rotate, 1.0));
    h.down(r.x, r.y, NONE);
    h.mv(r.x + 30.0, r.y, NONE);
    assert_eq!(h.cursor(), Some("grabbing"), "rotating");
    h.up(r.x + 30.0, r.y, NONE);
    h.down(900.0, 700.0, NONE);
    h.mv(950.0, 750.0, NONE);
    assert_eq!(h.cursor(), None, "marquee");
    h.up(950.0, 750.0, NONE);
    assert!(h.key(" ", NONE, false));
    assert_eq!(h.cursor(), Some("grab"));
    h.down(10.0, 10.0, NONE);
    assert_eq!(h.cursor(), Some("grabbing"));
    assert!(h.tools.is_panning() && h.tools.is_dragging());
    h.up(10.0, 10.0, NONE);
    assert!(!h.tools.is_panning() && !h.tools.is_dragging());
}

#[test]
fn pointer_leave_hides_the_hover_only_when_idle() {
    let mut h = H::new();
    h.rect(0.0, 0.0, 100.0, 100.0);
    h.tools.select(vec![]);
    h.mv(50.0, 50.0, NONE);
    assert!(h.overlay().hover.is_some());
    let v = h.tools.version;
    assert!(!h.ev_ret(InputEvent::PointerLeave), "not consumed");
    assert!(h.overlay().hover.is_none() && h.tools.cursor_world().is_none());
    assert!(h.tools.version > v);
    let v = h.tools.version;
    h.ev(InputEvent::PointerLeave);
    assert_eq!(h.tools.version, v, "nothing left to clear");
    // Mid-drag the pointer is still tracked (the drag continues off-canvas).
    h.down(50.0, 50.0, NONE);
    h.ev(InputEvent::PointerLeave);
    assert!(h.tools.cursor_world().is_some());
    h.up(50.0, 50.0, NONE);
}

#[test]
fn pointer_cancel_and_blur_keep_the_gesture_result() {
    let mut h = H::new();
    let a = h.rect(0.0, 0.0, 100.0, 100.0);
    h.down(50.0, 50.0, NONE);
    h.mv(150.0, 50.0, NONE);
    let p = h.info(150.0, 50.0, NONE);
    assert!(h.ev_ret(InputEvent::PointerCancel(p)));
    assert!(!h.tools.is_dragging());
    assert_eq!(h.t_of(a).x, 100.0, "the move is kept");
    h.cmd(Command::Undo);
    assert_eq!(h.t_of(a).x, 0.0, "as one undo step");
    // Blur mid-draw finishes the shape and releases held keys.
    h.tool(Tool::Ellipse);
    h.down(300.0, 300.0, NONE);
    h.mv(400.0, 400.0, NONE);
    h.key(" ", NONE, false);
    assert!(!h.ev_ret(InputEvent::Blur));
    assert_ne!(h.cursor(), Some("grab"), "space released");
    assert_eq!(h.live().len(), 2);
    assert_eq!(h.tools.tool, Tool::Select);
    // Blur and cancel while idle are harmless.
    h.ev(InputEvent::Blur);
    h.ev(InputEvent::PointerCancel(PointerInfo::default()));
    assert_eq!(h.live().len(), 2);
}

#[test]
fn two_finger_pinch_zooms_and_pans() {
    let mut h = H::new();
    let a = h.rect(0.0, 0.0, 100.0, 100.0);
    // The first finger starts a move; the second aborts it and pinches.
    h.touch_ev(0, 1, 50.0, 50.0);
    h.touch_ev(1, 1, 60.0, 50.0);
    assert_eq!(h.t_of(a).x, 10.0);
    h.touch_ev(0, 2, 160.0, 50.0);
    assert_eq!(h.t_of(a).x, 0.0, "move reverted");
    assert!(!h.tools.can_coalesce_moves(), "pinch consumes every sample");
    // Spread to twice the distance around the same midpoint: zoom ×2 there.
    h.touch_ev(1, 1, 10.0, 50.0);
    h.touch_ev(1, 2, 210.0, 50.0);
    assert!(approx(h.cam.zoom, 2.0), "zoom {}", h.cam.zoom);
    assert!(approx(h.cam.screen_to_world(pt(110.0, 50.0)).x, 110.0), "midpoint fixed");
    // One finger up: the other alone doesn't zoom or pan.
    h.touch_ev(2, 2, 210.0, 50.0);
    let cam = h.cam;
    h.touch_ev(1, 1, 50.0, 80.0);
    assert_eq!(h.cam, cam);
    h.touch_ev(2, 1, 50.0, 80.0);
    assert!(!h.tools.is_dragging() && h.tools.can_coalesce_moves());
    assert_eq!(h.live().len(), 1, "no stray elements");
}

/// Regression: a hand-tool pan started by the first finger outlived the pinch, leaving the
/// canvas "grabbing" (and dragging) after both fingers lifted.
#[test]
fn pinch_ends_a_hand_tool_pan() {
    let mut h = H::new();
    h.tool(Tool::Hand);
    h.touch_ev(0, 1, 100.0, 100.0);
    assert!(h.tools.is_panning());
    h.touch_ev(0, 2, 200.0, 100.0);
    h.touch_ev(1, 2, 300.0, 100.0);
    assert!(approx(h.cam.zoom, 2.0), "the pinch zooms, zoom {}", h.cam.zoom);
    h.touch_ev(2, 2, 300.0, 100.0);
    h.touch_ev(2, 1, 100.0, 100.0);
    assert!(!h.tools.is_panning() && !h.tools.is_dragging());
    assert_eq!(h.cursor(), None);
}

#[test]
fn pointer_down_is_ignored_while_editing_busy_or_secondary() {
    let mut h = H::new();
    // Right button: no shape.
    h.tool(Tool::Rectangle);
    let mut p = h.info(10.0, 10.0, NONE);
    p.button = 2;
    h.ev(InputEvent::PointerDown(p));
    h.ev(InputEvent::PointerUp(p));
    assert!(h.live().is_empty());
    // A second press during a drag doesn't restart it.
    h.down(10.0, 10.0, NONE);
    h.mv(60.0, 60.0, NONE);
    h.down(200.0, 200.0, NONE);
    h.up(60.0, 60.0, NONE);
    assert_eq!(h.live().len(), 1);
    assert_eq!(h.t_of(h.tools.selection[0]).w, 50.0);
    // While the text editor is open, a canvas press waits for its blur to commit.
    h.tool(Tool::Text);
    h.down(400.0, 400.0, NONE);
    h.up(400.0, 400.0, NONE);
    let editing = h.tools.editing.clone();
    assert!(editing.is_some());
    h.down(600.0, 600.0, NONE);
    h.up(600.0, 600.0, NONE);
    assert_eq!(h.tools.editing, editing);
    // Hovering with a drawing tool re-renders once the pointer appears.
    let mut h = H::new();
    h.tool(Tool::Pen);
    let v = h.tools.version;
    h.mv(5.0, 5.0, NONE);
    assert!(h.tools.version > v);
    let v = h.tools.version;
    h.mv(6.0, 5.0, NONE);
    assert_eq!(h.tools.version, v);
}

#[test]
fn wheel_shift_pans_sideways_and_keeps_drags_in_sync() {
    let mut h = H::new();
    h.ev(InputEvent::Wheel { screen: pt(0.0, 0.0), dx: 0.0, dy: 30.0, mods: SHIFT });
    assert_eq!((h.cam.x, h.cam.y), (30.0, 0.0));
    h.cam = Camera { width: 1000.0, height: 800.0, ..Default::default() };
    let a = h.rect(0.0, 0.0, 100.0, 100.0);
    h.down(50.0, 50.0, NONE);
    h.mv(100.0, 50.0, NONE);
    assert_eq!(h.t_of(a).x, 50.0);
    // Scrolling mid-drag moves the world under the pointer: the element follows.
    h.ev(InputEvent::Wheel { screen: pt(100.0, 50.0), dx: 0.0, dy: 40.0, mods: NONE });
    assert_eq!((h.t_of(a).x, h.t_of(a).y), (50.0, 40.0));
    h.up(100.0, 50.0, NONE);
}

#[test]
fn keyboard_dispatch_rules() {
    let mut h = H::new();
    // Space: consumed, held once.
    assert!(h.key(" ", NONE, false));
    let v = h.tools.version;
    assert!(h.key(" ", NONE, true));
    assert_eq!(h.tools.version, v, "auto-repeat doesn't re-render");
    assert!(h.key_up(" ", NONE));
    // Unknown keys and alt-chords fall through to the browser.
    assert!(!h.key("u", NONE, false));
    assert!(!h.key("v", ALT, false));
    assert!(!h.key("q", CTRL, false));
    // Non-repeatable commands ignore auto-repeat but still swallow the key.
    h.tool(Tool::Rectangle);
    assert!(h.key("v", NONE, true));
    assert_eq!(h.tools.tool, Tool::Rectangle);
    assert!(h.key("v", NONE, false));
    assert_eq!(h.tools.tool, Tool::Select);
    // Escape: deselect first, then back to the select tool.
    let a = h.rect(0.0, 0.0, 50.0, 50.0);
    h.tool(Tool::Hand);
    h.tools.select(vec![a]);
    assert!(h.key("Escape", NONE, false));
    assert!(h.tools.selection.is_empty() && h.tools.tool == Tool::Hand);
    assert!(h.key("Escape", NONE, false));
    assert_eq!(h.tools.tool, Tool::Select);
    assert!(h.key("Escape", NONE, false), "nothing left to escape, still consumed");
    // Mid-drag, shortcuts are ignored (but modifiers still re-run the drag).
    h.tools.select(vec![a]);
    h.down(25.0, 25.0, NONE);
    h.mv(75.0, 35.0, NONE);
    assert!(!h.key("Delete", NONE, false));
    assert_eq!(h.live().len(), 1);
    assert!(!h.key("Shift", SHIFT, false));
    assert_eq!((h.t_of(a).x, h.t_of(a).y), (50.0, 0.0), "shift locks the move to an axis");
    assert!(!h.key_up("Shift", NONE));
    assert_eq!((h.t_of(a).x, h.t_of(a).y), (50.0, 10.0));
    h.up(75.0, 35.0, NONE);
    assert!(!h.key_up("x", NONE));
    // Modifier keys while idle change nothing.
    assert!(!h.key("Control", CTRL, false));
    // The textarea owns the keyboard while editing.
    h.tool(Tool::Text);
    h.down(400.0, 400.0, NONE);
    assert!(h.tools.editing.is_some());
    assert!(!h.key("Delete", NONE, false));
    assert!(!h.key(" ", NONE, false));
    assert!(!h.key_up(" ", NONE), "space typed into the editor");
}

#[test]
fn escape_reverts_resize_rotate_and_marquee() {
    let mut h = H::new();
    h.tool(Tool::Line);
    h.drag((100.0, 100.0), (300.0, 200.0), NONE);
    let line = h.tools.selection[0];
    let before = h.el(line).clone();
    // SE corner of the line's frame.
    h.down(300.0, 200.0, NONE);
    h.mv(400.0, 300.0, NONE);
    assert_ne!(h.el(line).transform, before.transform);
    h.key("Escape", NONE, false);
    h.up(400.0, 300.0, NONE);
    assert_eq!((h.el(line).transform, &h.el(line).points), (before.transform, &before.points));
    // Rotation.
    let r = h.rect(500.0, 100.0, 100.0, 100.0);
    h.down(550.0, 84.0, NONE);
    h.mv(650.0, 150.0, NONE);
    assert_ne!(h.t_of(r).rotation, 0.0);
    h.key("Escape", NONE, false);
    assert_eq!(h.t_of(r).rotation, 0.0);
    h.up(650.0, 150.0, NONE);
    // A shift-marquee restores the selection it started from.
    h.tools.select(vec![r]);
    h.down(0.0, 400.0, SHIFT);
    h.mv(700.0, 50.0, SHIFT);
    assert_eq!(h.tools.selection.len(), 2);
    h.key("Escape", NONE, false);
    assert_eq!(h.tools.selection, vec![r]);
    h.up(700.0, 50.0, SHIFT);
}

#[test]
fn set_tool_drops_an_open_text_edit() {
    let mut h = H::new();
    h.tool(Tool::Text);
    h.down(100.0, 100.0, NONE);
    h.tools.take_requests();
    h.tool(Tool::Pen);
    assert!(h.tools.editing.is_none());
    assert_eq!(h.tools.take_requests(), vec![UiRequest::EndTextEdit]);
    h.tools.cancel_text_edit();
    assert!(h.tools.take_requests().is_empty(), "nothing to cancel");
}

#[test]
fn prune_drops_remotely_deleted_selection_and_hover() {
    let mut h = H::new();
    let a = h.rect(0.0, 0.0, 50.0, 50.0);
    let b = h.rect(100.0, 0.0, 50.0, 50.0);
    h.tools.select(vec![a]);
    h.mv(125.0, 25.0, NONE);
    assert_eq!(h.overlay().hover, Some(b));
    let v = h.tools.version;
    h.tools.prune(&h.store);
    assert_eq!(h.tools.version, v, "nothing gone");
    h.remote_delete(a);
    h.remote_delete(b);
    h.tools.prune(&h.store);
    assert!(h.tools.selection.is_empty() && h.overlay().hover.is_none());
    assert!(h.tools.version > v);
}

#[test]
fn style_panel_shows_selection_style_and_font_size_scales_text() {
    let mut h = H::new();
    let a = h.rect(0.0, 0.0, 50.0, 50.0);
    h.tools.select(vec![]);
    h.style(Field::StrokeWidth(5.0));
    assert_eq!(h.tools.effective_style(&h.store), h.tools.style);
    h.tools.select(vec![a]);
    assert_eq!(h.tools.effective_style(&h.store).stroke_width, 2.0, "the selected element's");
    // Text grows with its font size; a shape keeps its box (its label grows).
    h.tool(Tool::Text);
    h.down(300.0, 300.0, NONE);
    h.commit("hi", Some(pt(30.0, 25.0)));
    let t = h.tools.selection[0];
    let before = h.t_of(t);
    h.tools.select(vec![t, a]);
    h.style(Field::FontSize(40.0));
    assert!(approx(h.t_of(t).w, before.w * 2.0) && approx(h.t_of(t).h, before.h * 2.0));
    assert_eq!(h.t_of(a), Transform { x: 0.0, y: 0.0, w: 50.0, h: 50.0, rotation: 0.0 });
    assert_eq!((h.el(t).font_size, h.el(a).font_size), (40.0, 40.0));
    // Locked elements and (for arrowheads) non-arrows are left alone.
    h.tools.select(vec![a]);
    h.cmd(Command::ToggleLock);
    h.style(Field::StrokeWidth(9.0));
    h.style(Field::Arrowheads(xtt_doc::Arrowheads::BOTH));
    assert_eq!(h.el(a).stroke_width, 2.0);
    assert_eq!(h.tools.style.arrowheads, xtt_doc::Arrowheads::BOTH, "the current style still changes");
}

#[test]
fn overlay_reflects_selection_marquee_hover_and_eraser() {
    let mut h = H::new();
    let a = h.rect(0.0, 0.0, 50.0, 50.0);
    let b = h.rect(100.0, 0.0, 50.0, 50.0);
    let ov = h.overlay();
    assert_eq!(ov.selection.len(), 1);
    assert!(ov.selection[0].show_handles && ov.selection[0].id == Some(b));
    h.tools.select(vec![a, b]);
    let ov = h.overlay();
    assert_eq!(ov.selection.len(), 3, "one box each plus the group frame");
    let group = ov.selection.iter().find(|s| s.id.is_none()).unwrap();
    assert!(group.show_handles && approx(group.rect.w, 150.0));
    assert!(ov.selection.iter().filter(|s| s.id.is_some()).all(|s| !s.show_handles));
    // While moving, handles hide.
    h.down(25.0, 25.0, NONE);
    h.mv(35.0, 25.0, NONE);
    assert!(h.overlay().selection.iter().all(|s| !s.show_handles));
    h.up(35.0, 25.0, NONE);
    // Marquee.
    h.down(500.0, 500.0, NONE);
    h.mv(600.0, 550.0, NONE);
    assert_eq!(h.overlay().marquee, Some(Rect { x: 500.0, y: 500.0, w: 100.0, h: 50.0 }));
    h.up(600.0, 550.0, NONE);
    // Hover outlines unselected elements only.
    h.mv(130.0, 25.0, NONE);
    assert_eq!(h.overlay().hover, Some(b));
    h.tools.select(vec![b]);
    assert_eq!(h.overlay().hover, None);
    // The eraser previews hits instead of hovering.
    h.tool(Tool::Eraser);
    h.mv(130.0, 25.0, NONE);
    assert_eq!(h.overlay().hover, Some(b));
    h.down(130.0, 25.0, NONE);
    let ov = h.overlay();
    assert_eq!((ov.hover, ov.erasing.clone()), (None, vec![b]));
    h.up(130.0, 25.0, NONE);
    assert_eq!(h.live().len(), 1);
}

#[test]
fn handles_shrink_to_corners_for_small_selections_and_lines_cant_rotate() {
    let mut h = H::new();
    let a = h.rect(100.0, 100.0, 20.0, 20.0);
    let f = h.tools.selection_frame(&h.store).unwrap();
    let at = |hd| f.handle_pos(hd, 1.0);
    assert_eq!(h.tools.handle_at(&h.store, &h.cam, at(Handle::SE)).map(|x| x.0), Some(Handle::SE));
    assert_eq!(h.tools.handle_at(&h.store, &h.cam, pt(120.0, 110.0)), None, "no edge handles");
    assert!(h.tools.handle_at(&h.store, &h.cam, at(Handle::Rotate)).is_some());
    h.tool(Tool::Line);
    h.drag((300.0, 300.0), (500.0, 400.0), NONE);
    let f = h.tools.selection_frame(&h.store).unwrap();
    assert_eq!(h.tools.handle_at(&h.store, &h.cam, f.handle_pos(Handle::Rotate, 1.0)), None);
    // Locked selections have no handles.
    h.tools.select(vec![a]);
    h.cmd(Command::ToggleLock);
    assert_eq!(h.tools.handle_at(&h.store, &h.cam, pt(120.0, 120.0)), None);
}

#[test]
fn committing_text_edits() {
    let mut h = H::new();
    // New text without a DOM measurement gets an estimated box and is selected.
    h.tool(Tool::Text);
    h.down(100.0, 100.0, NONE);
    h.commit("hello\n", None);
    let t = h.tools.selection[0];
    assert_eq!(h.el(t).text, "hello");
    assert!(approx(h.t_of(t).w, 5.0 * 20.0 * 0.6));
    // Editing existing text resizes it to the measurement.
    h.tools.edit_element(&h.store, t);
    h.commit("hello world", Some(pt(100.0, 25.0)));
    assert!(approx(h.t_of(t).w, 100.0 * TEXT_WIDTH_SLACK + 10.0) && approx(h.t_of(t).h, 25.0));
    h.tools.edit_element(&h.store, t);
    h.commit("again", None);
    assert_eq!(h.el(t).text, "again");
    // Blank existing text is deleted.
    h.tools.edit_element(&h.store, t);
    h.commit("  ", None);
    assert!(h.store.doc.get_live(t).is_none() && h.tools.selection.is_empty());
    // A sticky grows to fit taller text, never shrinks.
    h.tool(Tool::Sticky);
    h.down(500.0, 500.0, NONE);
    h.up(500.0, 500.0, NONE);
    let s = h.tools.editing.as_ref().unwrap().id;
    h.commit("short", Some(pt(100.0, 50.0)));
    assert_eq!(h.t_of(s).h, STICKY_SIZE);
    h.tools.edit_element(&h.store, s);
    h.commit("tall", Some(pt(100.0, 300.0)));
    assert_eq!(h.t_of(s).h, 300.0);
    h.tools.edit_element(&h.store, s);
    h.commit("", None);
    assert!(h.store.doc.get_live(s).is_some(), "an empty sticky stays");
    // Committing with no session is a no-op; locked elements aren't editable.
    h.commit("ignored", None);
    h.tools.select(vec![s]);
    h.cmd(Command::ToggleLock);
    h.tools.edit_element(&h.store, s);
    assert!(h.tools.editing.is_none());
}

// ───────────────────────────── coverage: commands ─────────────────────────────

#[test]
fn key_map_covers_every_shortcut() {
    let k = command_for_key;
    let cs = Modifiers { shift: true, ..CTRL };
    let meta = Modifiers { meta: true, ..NONE };
    for (key, m, want) in [
        ("y", CTRL, Command::Redo),
        ("d", CTRL, Command::Duplicate),
        ("a", meta, Command::SelectAll),
        ("}", cs, Command::BringToFront),
        ("[", CTRL, Command::SendToBack),
        ("{", cs, Command::SendToBack),
        ("L", cs, Command::ToggleLock),
        ("=", CTRL, Command::ZoomIn),
        ("+", cs, Command::ZoomIn),
        ("-", CTRL, Command::ZoomOut),
        ("_", cs, Command::ZoomOut),
        ("0", CTRL, Command::ZoomReset),
        ("'", CTRL, Command::ToggleGrid),
        ("E", cs, Command::ExportPng),
        ("ArrowLeft", NONE, Command::Nudge(-1.0, 0.0)),
        ("ArrowRight", SHIFT, Command::Nudge(10.0, 0.0)),
        ("ArrowUp", NONE, Command::Nudge(0.0, -1.0)),
        ("ArrowDown", SHIFT, Command::Nudge(0.0, 10.0)),
        ("Delete", NONE, Command::Delete),
        ("Backspace", NONE, Command::Delete),
        ("Enter", NONE, Command::EditSelected),
        ("]", NONE, Command::BringForward),
        ("[", NONE, Command::SendBackward),
        ("1", SHIFT, Command::ZoomToFit),
        ("2", SHIFT, Command::ZoomToSelection),
        ("v", NONE, Command::SetTool(Tool::Select)),
        ("1", NONE, Command::SetTool(Tool::Select)),
        ("h", NONE, Command::SetTool(Tool::Hand)),
        ("o", NONE, Command::SetTool(Tool::Ellipse)),
        ("3", NONE, Command::SetTool(Tool::Ellipse)),
        ("d", NONE, Command::SetTool(Tool::Diamond)),
        ("4", NONE, Command::SetTool(Tool::Diamond)),
        ("l", NONE, Command::SetTool(Tool::Line)),
        ("5", NONE, Command::SetTool(Tool::Line)),
        ("p", NONE, Command::SetTool(Tool::Pen)),
        ("7", NONE, Command::SetTool(Tool::Pen)),
        ("t", NONE, Command::SetTool(Tool::Text)),
        ("8", NONE, Command::SetTool(Tool::Text)),
        ("s", NONE, Command::SetTool(Tool::Sticky)),
        ("9", NONE, Command::SetTool(Tool::Sticky)),
        ("e", NONE, Command::SetTool(Tool::Eraser)),
        ("0", NONE, Command::SetTool(Tool::Eraser)),
        ("q", NONE, Command::ToggleToolLock),
        ("g", NONE, Command::ToggleGrid),
        ("+", SHIFT, Command::ZoomIn),
        ("=", NONE, Command::ZoomIn),
        ("-", NONE, Command::ZoomOut),
    ] {
        assert_eq!(k(key, "", m), Some(want), "{key} {m:?}");
    }
    // Shifted digits arrive as their symbol on most layouts: matched by physical key.
    assert_eq!(k("!", "Digit1", SHIFT), Some(Command::ZoomToFit));
    assert_eq!(k("@", "Digit2", SHIFT), Some(Command::ZoomToSelection));
    assert_eq!(k("\"", "Digit2", SHIFT), Some(Command::ZoomToSelection), "UK layout");
    assert_eq!(k("!", "Digit8", SHIFT), None);
    assert_eq!(k("l", "KeyL", CTRL), None, "lock needs shift");
    assert_eq!(k("e", "KeyE", CTRL), None, "export needs shift");
    for c in [Command::Undo, Command::Redo, Command::Nudge(1.0, 0.0), Command::ZoomIn, Command::ZoomOut] {
        assert!(c.repeatable(), "{c:?}");
    }
    assert!(!Command::Delete.repeatable() && !Command::Duplicate.repeatable());
}

/// Every Rust-owned `data-action` in the DOM contract (DESIGN.md §Actions) maps to a command,
/// and no JS-owned one does.
#[test]
fn design_doc_actions_map_to_commands() {
    let doc = include_str!("../../../../docs/DESIGN.md");
    let span = |marker: &str| -> Vec<&str> {
        let rest = &doc[doc.find(marker).expect(marker) + marker.len()..];
        let rest = &rest[rest.find('`').unwrap() + 1..];
        rest[..rest.find('`').unwrap()].split_whitespace().collect()
    };
    let rust = span("**Rust-owned** `data-action` values:");
    assert!(rust.len() >= 20, "{rust:?}");
    for a in rust {
        assert!(Command::from_action(a).is_some(), "{a}");
    }
    let js = span("**JS-owned** (Rust ignores):");
    assert!(js.contains(&"share"), "{js:?}");
    for a in js {
        assert_eq!(Command::from_action(a), None, "{a}");
    }
}

#[test]
fn view_commands_zoom_fit_grid_and_export() {
    let mut h = H::new();
    let mid = pt(500.0, 400.0);
    let w = h.cam.screen_to_world(mid);
    h.cmd(Command::ZoomIn);
    assert!(approx(h.cam.zoom, 1.25) && dist(h.cam.screen_to_world(mid), w) < 1e-3);
    h.cmd(Command::ZoomOut);
    assert!(approx(h.cam.zoom, 1.0));
    h.cmd(Command::ZoomIn);
    h.cmd(Command::ZoomIn);
    h.cmd(Command::ZoomReset);
    assert!(approx(h.cam.zoom, 1.0) && dist(h.cam.screen_to_world(mid), w) < 1e-3);
    // Fitting an empty board centres the origin.
    h.cmd(Command::ZoomToFit);
    assert_eq!((h.cam.x, h.cam.y), (-500.0, -400.0));
    h.cam = Camera { width: 1000.0, height: 800.0, ..Default::default() };
    let a = h.rect(0.0, 0.0, 100.0, 100.0);
    h.rect(900.0, 700.0, 100.0, 100.0);
    h.cmd(Command::ZoomToFit);
    let z = (800.0 - 96.0) / 800.0;
    assert!(approx(h.cam.zoom, z) && approx(h.cam.x, 500.0 - 500.0 / z));
    // A small selection zooms in, but no further than 200 %.
    h.tools.select(vec![a]);
    h.cmd(Command::ZoomToSelection);
    assert_eq!((h.cam.zoom, h.cam.x, h.cam.y), (2.0, -200.0, -150.0));
    h.tools.select(vec![]);
    let cam = h.cam;
    h.cmd(Command::ZoomToSelection);
    assert_eq!(h.cam, cam, "nothing selected: nothing to zoom to");
    h.cmd(Command::ToggleGrid);
    assert!(h.tools.show_grid && h.overlay().show_grid);
    h.cmd(Command::ToggleGrid);
    assert!(!h.tools.show_grid);
    h.cmd(Command::ExportPng);
    assert_eq!(h.tools.take_requests(), vec![UiRequest::ExportPng]);
}

#[test]
fn clipboard_commands_write_read_and_cut() {
    let mut h = H::new();
    h.cmd(Command::Copy);
    h.cmd(Command::Cut);
    assert!(h.tools.take_requests().is_empty() && h.tools.clipboard_fallback.is_none(), "nothing selected");
    assert_eq!(h.tools.copy_selection(&h.store), None);
    let a = h.rect(0.0, 0.0, 50.0, 50.0);
    h.cmd(Command::Copy);
    let json = h.tools.clipboard_fallback.clone().expect("fallback copy");
    assert_eq!(h.tools.take_requests(), vec![UiRequest::WriteClipboard(json.clone())]);
    assert_eq!(h.live().len(), 1);
    h.cmd(Command::Cut);
    assert!(h.store.doc.get_live(a).is_none() && h.tools.selection.is_empty());
    assert_eq!(h.tools.take_requests(), vec![UiRequest::WriteClipboard(json)]);
    h.cmd(Command::Paste);
    assert_eq!(h.tools.take_requests(), vec![UiRequest::ReadClipboard]);
    h.cmd(Command::Duplicate);
    assert!(h.live().is_empty(), "duplicate needs a selection");
}

#[test]
fn lock_undo_delete_and_reorder_edge_cases() {
    let mut h = H::new();
    // Nothing selected: no-ops.
    use Command::*;
    for c in [ToggleLock, BringForward, Delete, Undo, Redo, EditSelected] {
        h.cmd(c);
    }
    assert!(h.tools.take_ops().is_empty());
    let a = h.rect(0.0, 0.0, 50.0, 50.0);
    let b = h.rect(100.0, 0.0, 50.0, 50.0);
    h.tools.select(vec![a]);
    h.cmd(Command::ToggleLock);
    // Mixed: lock all; all locked: unlock all.
    h.tools.select(vec![a, b]);
    h.cmd(Command::ToggleLock);
    assert!(h.el(a).locked && h.el(b).locked);
    h.cmd(Command::Delete);
    assert_eq!(h.live().len(), 2, "locked elements aren't deleted");
    h.cmd(Command::ToggleLock);
    assert!(!h.el(a).locked && !h.el(b).locked);
    // Undo is ignored mid-gesture.
    h.down(125.0, 25.0, NONE);
    h.mv(175.0, 25.0, NONE);
    h.cmd(Command::Undo);
    assert!(!h.el(a).locked);
    h.up(175.0, 25.0, NONE);
    // Undoing a creation leaves nothing of it selected.
    for _ in 0..5 {
        h.cmd(Command::Undo); // the move, the three lock toggles, b's creation
    }
    assert!(h.store.doc.get_live(b).is_none());
    assert_eq!(h.tools.selection, vec![], "{:?}", h.tools.selection);
    // Cycling arrows and rectangles from inside the group.
    h.tool(Tool::DoubleArrow);
    h.cmd(Command::CycleArrow);
    assert_eq!(h.tools.tool, Tool::Arrow);
    h.cmd(Command::CycleRect);
    assert_eq!(h.tools.tool, Tool::Rectangle);
    h.cmd(Command::CycleRect);
    assert_eq!(h.tools.tool, Tool::RoundedRectangle);
    h.tool(Tool::Pen);
    h.cmd(Command::CycleArrow);
    assert_eq!(h.tools.tool, Tool::Arrow, "the last arrow variant");
}

#[test]
fn tool_lock_toasts_and_keeps_the_tool() {
    let mut h = H::new();
    h.cmd(Command::ToggleToolLock);
    assert_eq!(h.tools.take_requests(), vec![UiRequest::Toast("Tool lock on".into())]);
    h.tool(Tool::Rectangle);
    h.drag((0.0, 0.0), (50.0, 50.0), NONE);
    assert_eq!(h.tools.tool, Tool::Rectangle);
    h.tool(Tool::Text);
    h.down(300.0, 300.0, NONE);
    assert_eq!(h.tools.tool, Tool::Text, "the text tool stays too");
    h.commit("", None);
    h.cmd(Command::ToggleToolLock);
    assert_eq!(h.tools.take_requests().last(), Some(&UiRequest::Toast("Tool lock off".into())));
    assert_eq!(h.live().len(), 1, "a blank new text is dropped");
}

#[test]
fn nudge_moves_the_selection_with_bound_arrows_or_pans() {
    let mut h = H::new();
    h.cmd(Command::Nudge(1.0, 0.0));
    assert_eq!(h.cam.x, 10.0, "no selection: arrow keys pan");
    h.cam.x = 0.0;
    let a = h.rect(0.0, 0.0, 100.0, 100.0);
    h.rect(300.0, 0.0, 100.0, 100.0);
    h.tool(Tool::Arrow);
    h.drag((50.0, 50.0), (350.0, 50.0), NONE);
    let arrow = h.tools.selection[0];
    let before = h.t_of(arrow);
    h.tools.select(vec![a]);
    h.cmd(Command::Nudge(0.0, 10.0));
    assert_eq!(h.t_of(a).y, 10.0);
    assert_ne!(h.t_of(arrow), before, "the bound arrow follows");
    h.cmd(Command::Undo);
    assert_eq!((h.t_of(a).y, h.t_of(arrow)), (0.0, before), "one undo step for both");
    h.cmd(Command::ToggleLock);
    h.cmd(Command::Nudge(0.0, 1.0));
    assert_eq!((h.t_of(a).y, h.cam.y), (0.0, 10.0), "a locked selection doesn't move: the canvas pans");
}

#[test]
fn enter_edits_a_single_selected_text_or_sticky() {
    let mut h = H::new();
    h.tool(Tool::Sticky);
    h.down(100.0, 100.0, NONE);
    h.up(100.0, 100.0, NONE);
    let s = h.tools.editing.as_ref().unwrap().id;
    h.commit("note", None);
    let r = h.rect(400.0, 400.0, 50.0, 50.0);
    h.tools.select(vec![s, r]);
    h.cmd(Command::EditSelected);
    assert!(h.tools.editing.is_none(), "not for a multi-selection");
    h.tools.select(vec![s]);
    h.cmd(Command::EditSelected);
    assert_eq!(h.tools.editing.as_ref().map(|e| (e.id, e.text.as_str())), Some((s, "note")));
}

// ───────────────────────────── coverage: select tool ─────────────────────────────

#[test]
fn double_click_on_a_line_just_selects_it() {
    let mut h = H::new();
    h.tool(Tool::Line);
    h.drag((100.0, 100.0), (300.0, 100.0), NONE);
    let line = h.tools.selection[0];
    h.tools.select(vec![]);
    h.dbl(150.0, 100.0);
    assert!(h.tools.editing.is_none());
    assert_eq!(h.tools.selection, vec![line]);
}

#[test]
fn pressing_inside_an_unfilled_selection_grabs_it() {
    let mut h = H::new();
    let a = h.rect(100.0, 100.0, 200.0, 200.0);
    h.style(Field::FillColor(xtt_doc::Color::TRANSPARENT));
    // A wobble under the drag threshold is still a click.
    h.down(200.0, 200.0, NONE);
    h.mv(201.0, 201.0, NONE);
    h.up(201.0, 201.0, NONE);
    assert_eq!((h.t_of(a).x, h.tools.selection.clone()), (100.0, vec![a]));
    h.drag((200.0, 200.0), (250.0, 200.0), NONE);
    assert_eq!(h.t_of(a).x, 150.0);
    // Shift starts a marquee instead.
    h.drag((200.0, 200.0), (210.0, 210.0), SHIFT);
    assert_eq!((h.t_of(a).x, h.tools.selection.clone()), (150.0, vec![a]));
    // Shift-dragging vertically locks the move to the y axis.
    h.down(150.0, 150.0, NONE);
    h.mv(155.0, 210.0, SHIFT);
    h.up(155.0, 210.0, SHIFT);
    assert_eq!((h.t_of(a).x, h.t_of(a).y), (150.0, 160.0));
}

#[test]
fn alt_marquee_selects_what_it_touches() {
    let mut h = H::new();
    let a = h.rect(0.0, 0.0, 100.0, 100.0);
    h.tools.select(vec![]);
    h.drag((150.0, 150.0), (50.0, 50.0), NONE);
    assert!(h.tools.selection.is_empty(), "not fully contained");
    h.drag((150.0, 150.0), (50.0, 50.0), ALT);
    assert_eq!(h.tools.selection, vec![a]);
    // Alt at the start is enough.
    h.tools.select(vec![]);
    h.down(150.0, 150.0, ALT);
    h.mv(50.0, 50.0, NONE);
    h.up(50.0, 50.0, NONE);
    assert_eq!(h.tools.selection, vec![a]);
}

#[test]
fn moving_an_arrow_without_its_targets_unbinds_it() {
    let mut h = H::new();
    let a = h.rect(0.0, 0.0, 100.0, 100.0);
    let b = h.rect(300.0, 0.0, 100.0, 100.0);
    h.tool(Tool::Arrow);
    h.drag((50.0, 50.0), (350.0, 50.0), NONE);
    let arrow = h.tools.selection[0];
    assert_eq!(h.el(arrow).bindings, xtt_doc::Bindings { start: Some(a), end: Some(b) });
    // With its start target: only the end lets go.
    h.tools.select(vec![arrow, a]);
    h.drag((200.0, 50.0), (200.0, 80.0), NONE);
    assert_eq!(h.el(arrow).bindings, xtt_doc::Bindings { start: Some(a), end: None });
    // Alone: free.
    h.tools.select(vec![arrow]);
    h.drag((150.0, 80.0), (150.0, 120.0), NONE); // not mid-line: that's its N/S handle
    assert_eq!(h.el(arrow).bindings, xtt_doc::Bindings::default());
    h.drag((150.0, 120.0), (150.0, 140.0), NONE);
    assert_eq!(h.t_of(arrow).y, 140.0, "a free arrow just moves");
}

#[test]
fn shift_resize_from_an_edge_keeps_the_aspect_ratio() {
    let mut h = H::new();
    let a = h.rect(100.0, 100.0, 200.0, 100.0);
    h.drag((300.0, 150.0), (400.0, 150.0), SHIFT); // E: ×1.5, height follows about the middle
    assert_eq!(h.t_of(a), Transform { x: 100.0, y: 75.0, w: 300.0, h: 150.0, rotation: 0.0 });
    h.cmd(Command::Undo);
    h.drag((200.0, 200.0), (200.0, 250.0), SHIFT); // S: ×1.5, width follows
    assert_eq!(h.t_of(a), Transform { x: 50.0, y: 100.0, w: 300.0, h: 150.0, rotation: 0.0 });
}

#[test]
fn group_resize_scales_paths_text_and_rotated_members() {
    let mut h = H::new();
    h.tool(Tool::Text);
    h.down(0.0, 10.0, NONE);
    h.commit("label", Some(pt(80.0, 25.0)));
    let text = h.tools.selection[0];
    h.tool(Tool::Line);
    h.drag((0.0, 100.0), (100.0, 150.0), NONE);
    let line = h.tools.selection[0];
    let r = h.rect(200.0, 0.0, 100.0, 50.0);
    h.tool(Tool::Line);
    h.drag((200.0, 200.0), (300.0, 200.0), NONE);
    let tilted = h.tools.selection[0];
    h.remote_set(r, Field::Transform(Transform { rotation: 0.5, ..h.t_of(r) }));
    h.remote_set(tilted, Field::Transform(Transform { rotation: 0.5, ..h.t_of(tilted) }));
    let (r0, line0, tilted0) = (h.t_of(r), h.el(line).points.clone(), h.el(tilted).points.clone());
    h.tools.select(vec![text, line, r, tilted]);
    let f = h.tools.selection_frame(&h.store).unwrap();
    let nw = f.handle_pos(Handle::NW, 1.0);
    let se = f.handle_pos(Handle::SE, 1.0);
    // Drag SE out to double the frame (text in the group keeps the aspect: the larger scale wins).
    h.drag((se.x, se.y), (se.x + f.w, se.y + f.h * 0.5), NONE);
    let f2 = h.tools.selection_frame(&h.store).unwrap();
    assert!(dist(f2.handle_pos(Handle::NW, 1.0), nw) < 0.1, "anchored at NW");
    assert!(approx(h.el(text).font_size, 40.0));
    let scaled = |pts: &[Point]| pts.iter().map(|p| pt(p.x * 2.0, p.y * 2.0)).collect::<Vec<_>>();
    let close = |a: &[Point], b: &[Point]| a.len() == b.len() && a.iter().zip(b).all(|(p, q)| dist(*p, *q) < 1e-2);
    assert!(close(&h.el(line).points, &scaled(&line0)), "aligned path points scale");
    assert!(close(&h.el(tilted).points, &scaled(&tilted0)), "tilted path points scale too");
    let r2 = h.t_of(r);
    assert!(approx(r2.w, r0.w * 2.0) && approx(r2.h, r0.h * 2.0) && r2.rotation == 0.5, "{r2:?}");
}

#[test]
fn rotating_past_half_a_turn_wraps_the_angle() {
    let mut h = H::new();
    let a = h.rect(500.0, 100.0, 100.0, 100.0);
    h.drag((550.0, 84.0), (540.0, 250.0), NONE);
    let want = -std::f32::consts::PI + (10.0f32).atan2(100.0);
    assert!(approx(h.t_of(a).rotation, want), "{}", h.t_of(a).rotation);
}

// ───────────────────────────── coverage: clipboard ─────────────────────────────

#[test]
fn paste_edge_cases() {
    let mut src = H::new();
    let a = src.rect(0.0, 0.0, 100.0, 100.0);
    let b = src.rect(300.0, 0.0, 100.0, 100.0);
    src.tool(Tool::Arrow);
    src.drag((50.0, 50.0), (350.0, 50.0), NONE);
    let arrow = src.tools.selection[0];
    src.tools.select(vec![a, b, arrow]);
    let all = src.tools.copy_selection(&src.store).unwrap();
    src.tools.select(vec![arrow]);
    let lone_arrow = src.tools.copy_selection(&src.store).unwrap();
    let paste = |h: &mut H, text: &str| {
        let mut ctx = Ctx { store: &mut h.store, camera: &mut h.cam };
        h.tools.paste(&mut ctx, text);
    };
    // No pointer yet: centred in the viewport. Bindings follow the pasted copies.
    let mut h = H::new();
    h.tool(Tool::Rectangle);
    paste(&mut h, &all);
    assert_eq!(h.tools.tool, Tool::Select);
    assert_eq!(h.live().len(), 3);
    let els = h.tools.selected_elements(&h.store);
    let pasted = els.iter().find(|e| e.kind == ElementKind::Arrow).unwrap();
    let r = bounds_of(els.iter().copied()).unwrap();
    assert!(approx(r.x + r.w / 2.0, 500.0) && approx(r.y + r.h / 2.0, 400.0), "{r:?}");
    let ids: Vec<ElementId> = els.iter().map(|e| e.id).collect();
    let ours = |b: Option<ElementId>| b.is_some_and(|s| ids.contains(&s));
    assert!(ours(pasted.bindings.start) && ours(pasted.bindings.end));
    // Without its targets an arrow pastes unbound.
    paste(&mut h, &lone_arrow);
    assert_eq!(h.el(h.tools.selection[0]).bindings, xtt_doc::Bindings::default());
    // Whitespace pastes nothing; foreign or empty JSON pastes as text.
    let n = h.live().len();
    paste(&mut h, "  \n\n");
    assert_eq!(h.live().len(), n);
    let foreign = r#"{"type":"other","version":1,"elements":[]}"#;
    let empty = r#"{"type":"xtt/elements","version":1,"elements":[]}"#;
    for text in [foreign, empty] {
        paste(&mut h, text);
        assert_eq!(h.el(h.tools.selection[0]).text, text);
    }
}

// ───────────────────────────── coverage: drawing tools ─────────────────────────────

#[test]
fn small_shape_drags_get_the_default_size() {
    let mut h = H::new();
    h.tool(Tool::Rectangle);
    h.down(100.0, 100.0, NONE);
    h.mv(101.0, 101.0, NONE);
    assert!(h.live().is_empty(), "under the drag threshold: nothing yet");
    h.up(101.0, 101.0, NONE);
    assert_eq!(h.t_of(h.tools.selection[0]), Transform { x: 50.0, y: 50.0, w: 100.0, h: 100.0, rotation: 0.0 });
    h.tool(Tool::Rectangle);
    h.drag((300.0, 300.0), (305.0, 305.0), NONE);
    assert_eq!(h.t_of(h.tools.selection[0]), Transform { x: 250.0, y: 250.0, w: 100.0, h: 100.0, rotation: 0.0 });
    assert_eq!(h.live().len(), 2);
    // Sticky defaults are bigger, and take a sticky color from the style.
    h.tools.style.fill_color = crate::render::tokens::STICKY_PALETTE[2].1;
    h.tool(Tool::Sticky);
    h.drag((600.0, 600.0), (604.0, 604.0), NONE);
    let s = h.tools.editing.as_ref().unwrap().id;
    assert_eq!((h.t_of(s).w, h.el(s).fill_color), (STICKY_SIZE, crate::render::tokens::STICKY_PALETTE[2].1));
    assert!(draw::is_sticky_color(h.el(s).fill_color) && !draw::is_sticky_color(xtt_doc::Color::BLACK));
}

#[test]
fn line_shift_snaps_angle_and_tiny_lines_vanish() {
    let mut h = H::new();
    h.tool(Tool::Line);
    h.drag((0.0, 0.0), (100.0, 6.0), SHIFT);
    let l = h.tools.selection[0];
    assert!(approx(h.t_of(l).h, 0.0) && approx(h.t_of(l).w, 100.0f32.hypot(6.0)), "{:?}", h.t_of(l));
    h.tool(Tool::Line);
    h.drag((500.0, 500.0), (501.0, 500.0), NONE);
    assert_eq!(h.live().len(), 1, "a click with the line tool draws nothing");
    assert_eq!(h.tools.tool, Tool::Line);
    assert!(!h.tools.editor.can_redo());
}

#[test]
fn pen_skips_sub_pixel_jitter() {
    let mut h = H::new();
    h.tool(Tool::Pen);
    h.down(10.0, 10.0, NONE);
    let v = h.tools.version;
    h.mv(10.3, 10.2, NONE);
    assert_eq!(h.tools.version, v);
    h.up(10.4, 10.2, NONE);
    let id = h.live()[0].id;
    assert_eq!(h.el(id).points.len(), 1);
}

#[test]
fn eraser_misses_cost_nothing() {
    let mut h = H::new();
    h.rect(0.0, 0.0, 50.0, 50.0);
    h.tool(Tool::Eraser);
    h.down(500.0, 500.0, NONE);
    let v = h.tools.version;
    h.mv(520.0, 500.0, NONE);
    assert_eq!(h.tools.version, v, "no new hits: no re-render");
    h.up(520.0, 500.0, NONE);
    assert_eq!(h.live().len(), 1);
    assert!(h.tools.take_ops().is_empty());
    // Erased elements leave the selection (a right-click selects in any tool).
    let b = h.rect(100.0, 0.0, 50.0, 50.0);
    let a = h.live()[0].id;
    h.tool(Tool::Eraser);
    h.tools.select(vec![a, b]);
    h.drag((25.0, 25.0), (30.0, 25.0), NONE);
    assert_eq!(h.tools.selection, vec![b]);
}

#[test]
fn overlay_reuses_the_pen_preview_and_hides_edited_text() {
    let mut h = H::new();
    h.tool(Tool::Pen);
    h.down(10.0, 10.0, NONE);
    h.mv(40.0, 30.0, NONE);
    let mut ov = h.overlay();
    h.mv(80.0, 30.0, NONE);
    h.tools.fill_overlay(&h.store, &mut ov);
    assert_eq!(ov.preview.as_ref().map(|p| p.points.len()), Some(3), "the kept preview is refilled");
    h.up(80.0, 30.0, NONE);
    h.tool(Tool::Sticky);
    h.down(300.0, 300.0, NONE);
    h.up(300.0, 300.0, NONE);
    let s = h.tools.editing.as_ref().unwrap().id;
    assert_eq!(h.overlay().editing_text, Some(s), "the renderer skips the text under the editor");
    // A cancelled touch forgets that finger.
    h.commit("", None);
    h.touch_ev(0, 3, 600.0, 600.0);
    h.ev(InputEvent::PointerCancel(PointerInfo { pointer_id: 3, is_touch: true, ..Default::default() }));
    h.touch_ev(0, 4, 700.0, 600.0);
    assert!(!matches!(h.tools.state, State::Pinch), "one finger down: no pinch");
    h.touch_ev(2, 4, 700.0, 600.0);
}

#[test]
fn one_finger_tap_selects() {
    let mut h = H::new();
    let a = h.rect(0.0, 0.0, 100.0, 100.0);
    h.tools.select(vec![]);
    h.touch_ev(0, 5, 50.0, 50.0);
    h.touch_ev(2, 5, 50.0, 50.0);
    assert_eq!(h.tools.selection, vec![a]);
    assert!(!h.tools.is_dragging());
}

// ───────────────────────────── coverage: arrows & history ─────────────────────────────

#[test]
fn arrow_routing_edge_cases() {
    let mut h = H::new();
    let a = h.rect(0.0, 0.0, 200.0, 100.0);
    // Both ends inside one shape: only the start snaps to it.
    h.tool(Tool::Arrow);
    h.drag((40.0, 50.0), (160.0, 50.0), NONE);
    let self_arrow = h.tools.selection[0];
    assert_eq!(h.el(self_arrow).bindings, xtt_doc::Bindings { start: Some(a), end: Some(a) });
    // End-only binding: from empty canvas onto b.
    let b = h.rect(400.0, 300.0, 100.0, 100.0);
    h.tool(Tool::Arrow);
    h.drag((400.0, 500.0), (450.0, 350.0), NONE);
    let end_only = h.tools.selection[0];
    assert_eq!(h.el(end_only).bindings, xtt_doc::Bindings { start: None, end: Some(b) });
    let start0 = abs_points(h.el(end_only))[0];
    h.tools.select(vec![b]);
    h.cmd(Command::Nudge(10.0, 0.0));
    assert_eq!(abs_points(h.el(end_only))[0], start0, "the free end stays put");
    // Moving both targets together translates the arrow without reshaping it.
    let c = h.rect(700.0, 0.0, 100.0, 100.0);
    h.tool(Tool::Arrow);
    h.drag((600.0, 50.0), (750.0, 50.0), NONE);
    h.tool(Tool::Arrow);
    let d = h.rect(700.0, 300.0, 100.0, 100.0);
    h.tool(Tool::Arrow);
    h.drag((750.0, 50.0), (750.0, 350.0), NONE);
    let cd = h.tools.selection[0];
    assert_eq!(h.el(cd).bindings, xtt_doc::Bindings { start: Some(c), end: Some(d) });
    let pts = h.el(cd).points.clone();
    h.tools.select(vec![c, d]);
    h.cmd(Command::Nudge(5.0, 0.0));
    assert_eq!(h.el(cd).points, pts);
    // A peer leaves a bound arrow with a single point: nothing to route.
    h.remote_set(cd, Field::Points(vec![pt(0.0, 0.0)]));
    let t = h.t_of(cd);
    h.cmd(Command::Nudge(5.0, 0.0));
    assert_eq!(h.t_of(cd), t);
    // Moving the shared target re-routes the self-bound arrow.
    let before = h.t_of(self_arrow);
    h.tools.select(vec![a]);
    h.cmd(Command::Nudge(0.0, 10.0));
    assert_ne!(h.t_of(self_arrow), before);
}

#[test]
fn derived_arrow_updates_after_undo_keep_redo() {
    let mut h = H::new();
    let a = h.rect(0.0, 0.0, 100.0, 100.0);
    h.rect(300.0, 0.0, 100.0, 100.0);
    h.tool(Tool::Arrow);
    h.drag((50.0, 50.0), (350.0, 50.0), NONE);
    let arrow = h.tools.selection[0];
    let before = h.t_of(arrow);
    h.tools.select(vec![a]);
    h.drag((50.0, 50.0), (50.0, 150.0), NONE);
    // A peer moves b meanwhile; undoing our move re-routes the arrow to b's new place.
    let b = h.el(arrow).bindings.end.unwrap();
    h.remote_set(b, Field::Transform(Transform { y: 300.0, ..h.t_of(b) }));
    h.cmd(Command::Undo);
    assert_eq!(h.t_of(a).y, 0.0);
    assert!(h.t_of(arrow).h > before.h + 150.0, "re-routed to the moved target: {:?}", h.t_of(arrow));
    assert!(h.tools.editor.can_redo(), "the re-route isn't a new action");
    h.cmd(Command::Redo);
    assert_eq!(h.t_of(a).y, 100.0);
}

#[test]
fn editor_history_edges() {
    let mut h = H::new();
    let a = h.rect(0.0, 0.0, 10.0, 10.0);
    // A write outside a transaction is its own undo step.
    h.tools.editor.set(&mut h.store, a, Field::Opacity(0.5));
    assert_eq!(h.el(a).opacity, 0.5);
    // Builder ops inside an open transaction join it.
    h.tools.editor.begin();
    let ops = xtt_doc::ops::delete(&mut h.store.doc, ME, &[a]);
    h.tools.editor.apply_ops(&mut h.store, ops);
    assert!(h.tools.editor.undo(&mut h.store).is_empty(), "no undo while a transaction is open");
    h.tools.editor.commit();
    h.tools.editor.undo(&mut h.store);
    assert!(h.store.doc.get_live(a).is_some());
    h.tools.editor.undo(&mut h.store);
    assert_eq!(h.el(a).opacity, 1.0);
    // History keeps the last 200 steps.
    for _ in 0..205 {
        h.cmd(Command::Nudge(1.0, 0.0));
    }
    let mut n = 0;
    while !h.tools.editor.undo(&mut h.store).is_empty() {
        n += 1;
    }
    assert_eq!(n, 200);
}
