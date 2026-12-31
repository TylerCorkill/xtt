use super::geom::pt;
use super::*;
use xtt_doc::{Anchors, Op, Routing, Stamp};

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
    /// Give a drawn arrow straight routing and geometry, outside the undo history.
    fn straighten(&mut self, id: ElementId) {
        let mut e = self.store.doc.get(id).unwrap().clone();
        e.routing = Routing::Straight;
        (e.transform, e.points) = geom::path_from_abs(&arrows::path_ends(&e).unwrap(), 0.0);
        let (t, pts) = arrows::routed(&self.store, &e, arrows::RELEASE_OBSTACLE_LIMIT).unwrap_or((e.transform, e.points.clone()));
        let store = &mut self.store;
        self.tools.editor.derived(|ed| {
            ed.set(store, id, Field::Routing(Routing::Straight));
            ed.set(store, id, Field::Transform(t));
            ed.set(store, id, Field::Points(pts));
        });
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
    h.straighten(arrow);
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
    let Some(Op::Create { kind, fields, .. }) = ops.iter().find(|o| matches!(o, Op::Create { .. })) else { panic!("create op") };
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
    assert_eq!((style.arrowheads, mixed.head_start, mixed.head_end), (Arrowheads::START, false, false));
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
    let mixed = crate::ui::selection_style(&els, h.tools.style).1;
    assert!(mixed.head_start && mixed.head_end);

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
fn copy_paste_and_duplicate_keep_new_heads_at_both_ends() {
    use xtt_doc::{Arrowhead, Arrowheads};
    let mut h = H::new();
    h.tool(Tool::Arrow);
    h.drag((0.0, 0.0), (200.0, 0.0), NONE);
    let arrow = h.tools.selection[0];
    let heads = Arrowheads { start: Arrowhead::FilledDiamond, end: Arrowhead::ZeroOrMany };
    {
        let mut ctx = Ctx { store: &mut h.store, camera: &mut h.cam };
        h.tools.set_style(&mut ctx, Field::Arrowheads(heads));
    }
    let json = h.tools.copy_selection(&h.store).unwrap();
    {
        let mut ctx = Ctx { store: &mut h.store, camera: &mut h.cam };
        h.tools.paste(&mut ctx, &json);
    }
    let pasted = h.tools.selection[0];
    h.cmd(Command::Duplicate);
    let copy = h.tools.selection[0];
    assert!(pasted != arrow && copy != pasted);
    for id in [arrow, pasted, copy] {
        assert_eq!(h.store.doc.get(id).unwrap().arrowheads, heads);
    }
}

#[test]
fn the_panel_sets_one_end_and_leaves_each_arrows_other_end() {
    use xtt_doc::{Arrowhead, Arrowheads};
    let mut h = H::new();
    let rect = h.rect(0.0, 0.0, 100.0, 100.0);
    let arrow = |h: &mut H, y: f32, tool| {
        h.tool(tool);
        h.drag((200.0, y), (400.0, y), NONE);
        h.tools.selection[0]
    };
    let one = arrow(&mut h, 0.0, Tool::Arrow);
    let two = arrow(&mut h, 200.0, Tool::DoubleArrow);
    let locked = arrow(&mut h, 400.0, Tool::Arrow);
    h.tools.select(vec![locked]);
    h.cmd(Command::ToggleLock);
    let heads = |h: &H, id| h.store.doc.get(id).unwrap().arrowheads;
    let set = |h: &mut H, start, head| {
        let mut ctx = Ctx { store: &mut h.store, camera: &mut h.cam };
        h.tools.set_head(&mut ctx, start, head);
    };
    h.tools.select(vec![rect, one, two, locked]);
    set(&mut h, true, Arrowhead::FilledDiamond);
    let diamond = |end| Arrowheads { start: Arrowhead::FilledDiamond, end };
    assert_eq!(heads(&h, one), diamond(Arrowhead::Arrow));
    assert_eq!(heads(&h, two), diamond(Arrowhead::Arrow));
    assert_eq!(heads(&h, locked), Arrowheads::END, "locked arrows are left alone");
    assert!(!h.store.doc.get(rect).unwrap().stamps.contains(xtt_doc::FieldTag::Arrowheads));

    set(&mut h, false, Arrowhead::None);
    assert_eq!(heads(&h, one), diamond(Arrowhead::None));
    assert_eq!(heads(&h, two), diamond(Arrowhead::None));
    // Picking what is already there adds nothing to undo.
    set(&mut h, false, Arrowhead::None);

    // One undo per change, each giving every arrow back its own other end.
    h.cmd(Command::Undo);
    assert_eq!(heads(&h, one), diamond(Arrowhead::Arrow));
    h.cmd(Command::Undo);
    assert_eq!(heads(&h, one), Arrowheads::END);
    assert_eq!(heads(&h, two), Arrowheads::BOTH);
    h.cmd(Command::Redo);
    assert_eq!(heads(&h, two), diamond(Arrowhead::Arrow));

    // Different heads at either end stay apart.
    h.tools.select(vec![one]);
    set(&mut h, false, Arrowhead::Circle);
    assert_eq!(heads(&h, one), diamond(Arrowhead::Circle));
    // The next arrow drawn takes its heads from its tool, not the last pick.
    let next = arrow(&mut h, 600.0, Tool::Arrow);
    assert_eq!(heads(&h, next), Arrowheads::END);
}

/// Copy and paste keeps the fields that have no tool yet, and clipboards copied before they
/// existed paste with the defaults.
#[test]
fn copy_paste_keeps_routing_anchors_and_shape() {
    let mut h = H::new();
    h.tool(Tool::Arrow);
    h.drag((10.0, 10.0), (110.0, 90.0), NONE);
    let id = h.live()[0].id;
    let anchors = Anchors { start: Some(Point { x: 0.25, y: 0.0 }), end: Some(Point { x: 1.0, y: 0.5 }) };
    for field in [Field::Routing(Routing::Elbow), Field::Anchors(anchors), Field::Shape("test.unknown".into())] {
        let op = xtt_doc::ops::set(&mut h.store.doc, 2, id, field);
        h.store.apply(&op);
    }
    h.tools.selection = vec![id];
    let clip = h.tools.copy_selection(&h.store).unwrap();
    let paste = |h: &mut H, text: &str| {
        let mut ctx = Ctx { store: &mut h.store, camera: &mut h.cam };
        assert!(h.tools.paste_json(&mut ctx, text, None));
        h.store.doc.get(h.tools.selection[0]).unwrap().clone()
    };
    let copy = paste(&mut h, &clip);
    assert_ne!(copy.id, id);
    assert_eq!((copy.routing, copy.anchors, copy.shape.as_str()), (Routing::Elbow, anchors, "test.unknown"));

    let mut old: serde_json::Value = serde_json::from_str(&clip).unwrap();
    let el = old["elements"][0].as_object_mut().unwrap();
    for key in ["routing", "anchors", "shape"] {
        assert!(el.remove(key).is_some(), "{key}");
    }
    let copy = paste(&mut h, &old.to_string());
    assert_eq!((copy.routing, copy.anchors, copy.shape.as_str()), (Routing::Straight, Anchors::default(), ""));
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
    let Some(Op::Create { kind, id, .. }) = ops.iter().find(|o| matches!(o, Op::Create { .. })) else { panic!("create op") };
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
    h.straighten(h.tools.selection[0]);
    let e = h.store.doc.get(h.tools.selection[0]).unwrap().clone();
    assert_eq!((e.bindings.start, e.bindings.end), (Some(a), Some(b)));
    assert!(approx(geom::abs_points(&e)[0].x, 100.0 + arrows::BIND_GAP), "{:?}", e.points);
    // Diagonal into empty space: the start sits BIND_GAP off the rounded corner, not the box corner.
    h.tool(Tool::Arrow);
    h.drag((50.0, 50.0), (600.0, 600.0), NONE);
    h.straighten(h.tools.selection[0]);
    let e = h.store.doc.get(h.tools.selection[0]).unwrap().clone();
    assert_eq!((e.bindings.start, e.bindings.end), (Some(a), None));
    let s = geom::abs_points(&e)[0];
    let half = pt(50.0, 50.0);
    let d = xtt_doc::geom::sd_round_box(pt(s.x - 50.0, s.y - 50.0), half, xtt_doc::geom::round_rect_radius(100.0, 100.0));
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
    for a in ["undo", "redo", "zoom-in", "zoom-out", "zoom-reset", "zoom-fit", "toggle-grid", "toggle-tool-lock",
        "delete", "duplicate", "copy", "cut", "paste", "select-all", "bring-forward", "send-backward",
        "bring-to-front", "send-to-back", "toggle-lock", "zoom-selection", "export-png"] {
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
    assert_eq!(merge_input(&wheel(0.0, 1.0, 2.0, NONE), &wheel(9.0, 3.0, 4.0, NONE), true), Some(wheel(9.0, 4.0, 6.0, NONE)));
    assert_eq!(merge_input(&wheel(0.0, 0.0, 2.0, NONE), &wheel(0.0, 0.0, 2.0, SHIFT), true), None, "different mods");
    assert_eq!(merge_input(&wheel(0.0, 0.0, 2.0, SHIFT), &wheel(0.0, 1.0, 2.0, SHIFT), true), None);
    let ctrl = Modifiers { ctrl: true, ..NONE };
    assert_eq!(merge_input(&wheel(5.0, 0.0, 10.0, ctrl), &wheel(5.0, 0.0, 20.0, ctrl), true), Some(wheel(5.0, 0.0, 30.0, ctrl)));
    assert_eq!(merge_input(&wheel(5.0, 0.0, 10.0, ctrl), &wheel(6.0, 0.0, 20.0, ctrl), true), None, "zoom anchor moved");
    assert_eq!(merge_input(&wheel(5.0, 0.0, 40.0, ctrl), &wheel(5.0, 0.0, 40.0, ctrl), true), None, "past the zoom clamp");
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

// ───────────────────────── elbow arrows ─────────────────────────

impl H {
    fn el(&self, id: ElementId) -> Element {
        self.store.doc.get(id).unwrap().clone()
    }
    fn path(&self, id: ElementId) -> Vec<Point> {
        geom::abs_points(&self.el(id))
    }
    fn ends(&self, id: ElementId) -> (Option<ElementId>, Option<ElementId>) {
        let b = self.el(id).bindings;
        (b.start, b.end)
    }
    /// Draw with the current tool through `via`, releasing on the last point.
    fn arrow(&mut self, tool: Tool, via: &[(f32, f32)]) -> ElementId {
        self.tool(tool);
        self.down(via[0].0, via[0].1, NONE);
        for &(x, y) in &via[1..] {
            self.mv(x, y, NONE);
        }
        let &(x, y) = via.last().unwrap();
        self.up(x, y, NONE);
        self.tools.selection[0]
    }
    /// The arrow is exactly what the router gives for its bindings, upright, with
    /// horizontal and vertical segments only.
    #[track_caller]
    fn assert_elbow(&self, id: ElementId) {
        let e = self.el(id);
        assert!(arrows::is_elbow(&e));
        assert_eq!(e.transform.rotation, 0.0);
        let path = self.path(id);
        assert!(path.windows(2).all(|w| approx(w[0].x, w[1].x) || approx(w[0].y, w[1].y)), "{path:?}");
        let (t, pts) = arrows::elbow(&self.store, &e, arrows::RELEASE_OBSTACLE_LIMIT).unwrap();
        let want: Vec<Point> = pts.iter().map(|p| pt(t.x + p.x, t.y + p.y)).collect();
        assert_eq!(path.len(), want.len(), "{path:?} != {want:?}");
        assert!(path.iter().zip(&want).all(|(a, b)| dist(*a, *b) < 1e-2), "{path:?} != {want:?}");
    }
    fn click_select(&mut self, ids: &[ElementId]) {
        self.tool(Tool::Select);
        self.tools.select(ids.to_vec());
    }
    /// Drag a handle of the selection frame by `(dx, dy)`.
    fn drag_handle(&mut self, handle: Handle, dx: f32, dy: f32) {
        let p = self.tools.selection_frame(&self.store).unwrap().handle_pos(handle, self.cam.zoom);
        self.drag((p.x, p.y), (p.x + dx, p.y + dy), NONE);
    }
}

const ARROW_TOOLS: [Tool; 2] = [Tool::Arrow, Tool::DoubleArrow];

/// Two boxes, far apart on both axes, and an elbow arrow between them.
fn linked() -> (H, ElementId, ElementId, ElementId) {
    let mut h = H::new();
    let a = h.rect(0.0, 0.0, 100.0, 100.0);
    let b = h.rect(300.0, 200.0, 100.0, 100.0);
    let arrow = h.arrow(Tool::Arrow, &[(50.0, 50.0), (350.0, 250.0)]);
    h.tools.take_ops();
    (h, a, b, arrow)
}

#[test]
fn draw_elbow_arrows_between_shapes_and_empty_board() {
    for tool in ARROW_TOOLS {
        let mut h = H::new();
        let a = h.rect(0.0, 0.0, 100.0, 100.0);
        let b = h.rect(300.0, 200.0, 100.0, 100.0);
        let both = h.arrow(tool, &[(50.0, 50.0), (200.0, 100.0), (350.0, 250.0)]);
        assert_eq!(h.ends(both), (Some(a), Some(b)));
        assert_eq!(h.path(both), vec![pt(50.0, 100.0), pt(50.0, 250.0), pt(300.0, 250.0)], "tips touch");
        let out = h.arrow(tool, &[(50.0, 50.0), (200.0, 400.0)]);
        assert_eq!(h.ends(out), (Some(a), None));
        assert_eq!(*h.path(out).last().unwrap(), pt(200.0, 400.0));
        let free = h.arrow(tool, &[(500.0, 500.0), (600.0, 560.0)]);
        assert_eq!(h.ends(free), (None, None));
        assert_eq!(h.path(free), vec![pt(500.0, 500.0), pt(500.0, 560.0), pt(600.0, 560.0)]);
        for id in [both, out, free] {
            h.assert_elbow(id);
            assert_eq!(h.el(id).arrowheads, tool.arrowheads().unwrap());
        }
    }
    // The Line tool stays straight.
    let mut h = H::new();
    let line = h.arrow(Tool::Line, &[(0.0, 0.0), (100.0, 60.0)]);
    assert_eq!((h.el(line).routing, h.path(line).len()), (Routing::Straight, 2));
}

#[test]
fn self_loop_needs_the_pointer_to_leave_and_come_back() {
    for tool in ARROW_TOOLS {
        let mut h = H::new();
        let a = h.rect(0.0, 0.0, 200.0, 100.0);
        h.tool(tool);
        h.down(100.0, 50.0, NONE);
        h.mv(207.0, 50.0, NONE); // within 8 px of the outline: not left yet
        let arrow = h.live().into_iter().find(|e| e.kind == ElementKind::Arrow).unwrap().id;
        assert_eq!(h.ends(arrow), (None, None), "a free arrow until it leaves");
        h.mv(260.0, 50.0, NONE);
        assert_eq!(h.ends(arrow), (Some(a), None));
        h.mv(100.0, 50.0, NONE);
        h.up(100.0, 50.0, NONE); // released where it began
        assert_eq!(h.ends(arrow), (Some(a), Some(a)));
        let want = [(100.0, 0.0), (100.0, -32.0), (232.0, -32.0), (232.0, 50.0), (200.0, 50.0)];
        assert_eq!(h.path(arrow), want.map(|(x, y)| pt(x, y)));
        h.assert_elbow(arrow);
    }
}

#[test]
fn a_drag_that_never_leaves_a_shape_attaches_nothing() {
    let mut h = H::new();
    h.rect(0.0, 0.0, 200.0, 100.0);
    let arrow = h.arrow(Tool::Arrow, &[(20.0, 20.0), (207.0, 80.0), (150.0, 80.0)]);
    assert_eq!(h.ends(arrow), (None, None));
    assert_eq!((h.path(arrow)[0], *h.path(arrow).last().unwrap()), (pt(20.0, 20.0), pt(150.0, 80.0)));
}

#[test]
fn inside_a_container_only_the_box_end_attaches() {
    let mut h = H::new();
    h.rect(0.0, 0.0, 600.0, 400.0);
    let b = h.rect(50.0, 50.0, 100.0, 100.0);
    let out = h.arrow(Tool::Arrow, &[(100.0, 100.0), (400.0, 300.0)]);
    assert_eq!(h.ends(out), (Some(b), None));
    let into = h.arrow(Tool::Arrow, &[(400.0, 200.0), (100.0, 100.0)]);
    assert_eq!(h.ends(into), (None, Some(b)));
}

#[test]
fn a_slip_under_2px_leaves_no_arrow() {
    let mut h = H::new();
    h.rect(0.0, 0.0, 100.0, 100.0);
    for from in [(50.0, 50.0), (500.0, 500.0), (107.5, 50.0)] {
        h.tool(Tool::Arrow);
        h.drag(from, (from.0 + 1.0, from.1), NONE);
    }
    assert_eq!(h.live().len(), 1);
}

#[test]
fn shift_does_not_change_an_elbow_path() {
    let mut h = H::new();
    h.tool(Tool::Arrow);
    h.drag((10.0, 10.0), (200.0, 37.0), SHIFT);
    assert_eq!(h.path(h.tools.selection[0]), vec![pt(10.0, 10.0), pt(10.0, 37.0), pt(200.0, 37.0)]);
}

#[test]
fn elbow_arrows_follow_move_resize_rotate_and_growth_in_one_undo_step() {
    let (mut h, a, b, arrow) = linked();
    let check = |h: &mut H, what: &str, change: &dyn Fn(&mut H)| {
        let shape = h.t_of(b);
        let path = h.path(arrow);
        change(h);
        assert_ne!(h.t_of(b), shape, "{what}: shape unchanged");
        assert_ne!(h.path(arrow), path, "{what}: arrow unchanged");
        assert_eq!(h.ends(arrow), (Some(a), Some(b)), "{what}");
        h.assert_elbow(arrow);
        h.cmd(Command::Undo);
        assert_eq!((h.t_of(b), h.path(arrow)), (shape, path), "{what}: one undo");
    };
    check(&mut h, "move", &|h| {
        h.click_select(&[b]);
        h.drag((370.0, 270.0), (370.0, 420.0), NONE);
    });
    check(&mut h, "nudge", &|h| {
        h.click_select(&[b]);
        h.cmd(Command::Nudge(0.0, 10.0));
    });
    check(&mut h, "resize", &|h| {
        h.click_select(&[b]);
        h.drag_handle(Handle::SE, 0.0, 120.0);
    });
    check(&mut h, "rotate", &|h| {
        h.click_select(&[b]);
        let f = h.tools.selection_frame(&h.store).unwrap();
        let p = f.handle_pos(Handle::Rotate, 1.0);
        h.drag((p.x, p.y), (f.c.x + 90.0, f.c.y - 40.0), NONE);
    });
    // Growing with a label, a sticky's growth and a text's font size.
    check(&mut h, "label", &|h| {
        h.tools.edit_element(&h.store, b);
        h.commit("a\nb\nc\nd\ne\nf", Some(pt(60.0, 180.0)));
    });
    for (tool, what) in [(Tool::Sticky, "sticky"), (Tool::Text, "font size")] {
        let mut h = H::new();
        h.tool(tool);
        h.down(400.0, 300.0, NONE);
        h.up(400.0, 300.0, NONE);
        h.commit("hi", Some(pt(80.0, 30.0)));
        let target = h.live()[0].id;
        let c = geom::center(&h.t_of(target));
        let arrow = h.arrow(Tool::Arrow, &[(0.0, 0.0), (c.x, c.y)]);
        assert_eq!(h.ends(arrow), (None, Some(target)));
        let (shape, path) = (h.t_of(target), h.path(arrow));
        if tool == Tool::Sticky {
            h.tools.edit_element(&h.store, target);
            h.commit("tall", Some(pt(100.0, 500.0)));
        } else {
            h.click_select(&[target]);
            let mut ctx = Ctx { store: &mut h.store, camera: &mut h.cam };
            h.tools.set_style(&mut ctx, Field::FontSize(96.0));
        }
        assert_ne!(h.path(arrow), path, "{what}");
        h.assert_elbow(arrow);
        h.cmd(Command::Undo);
        assert_eq!((h.t_of(target), h.path(arrow)), (shape, path), "{what}: one undo");
    }
}

#[test]
fn deleting_an_attached_shape_keeps_the_end_and_undo_reattaches() {
    let (mut h, a, b, arrow) = linked();
    let path = h.path(arrow);
    h.click_select(&[b]);
    h.cmd(Command::Delete);
    h.assert_elbow(arrow);
    assert_eq!(h.path(arrow).last(), path.last(), "the end stays where it was");
    assert_eq!(h.ends(arrow), (Some(a), Some(b)), "the binding stays stored");
    h.cmd(Command::Undo);
    assert_eq!(h.path(arrow), path);
    // Attached again: it follows.
    h.click_select(&[b]);
    h.drag((370.0, 270.0), (370.0, 420.0), NONE);
    assert_ne!(h.path(arrow), path);
    h.assert_elbow(arrow);
}

#[test]
fn dragging_an_elbow_arrow_alone_detaches_it_and_keeps_its_path() {
    let (mut h, _, _, arrow) = linked();
    let path = h.path(arrow);
    // Unselected: on a selected arrow the drag would move the segment.
    h.click_select(&[]);
    h.drag((50.0, 220.0), (70.0, 230.0), NONE);
    assert_eq!(h.ends(arrow), (None, None));
    let want: Vec<Point> = path.iter().map(|p| pt(p.x + 20.0, p.y + 10.0)).collect();
    assert_eq!(h.path(arrow), want);
}

#[test]
fn resizing_or_rotating_an_elbow_arrow_routes_it_again() {
    // Without its shapes (a single arrow has no resize box, so with a box it isn't attached
    // to): both ends detach and the free arrow is routed between its new ends.
    let (mut h, a, b, arrow) = linked();
    let before = h.el(arrow);
    let far = h.rect(600.0, 400.0, 50.0, 50.0);
    h.click_select(&[arrow, far]);
    h.drag_handle(Handle::SE, 60.0, 40.0);
    assert_eq!(h.ends(arrow), (None, None));
    assert_ne!(h.path(arrow), geom::abs_points(&before));
    h.assert_elbow(arrow);
    h.cmd(Command::Undo);
    assert_eq!((h.path(arrow), h.ends(arrow)), (geom::abs_points(&before), (Some(a), Some(b))));

    // With one of its shapes: only the other end detaches.
    h.click_select(&[arrow, a]);
    h.drag_handle(Handle::SE, 60.0, 40.0);
    assert_eq!(h.ends(arrow), (Some(a), None));
    h.assert_elbow(arrow);
    h.cmd(Command::Undo);
    assert_eq!((h.path(arrow), h.ends(arrow)), (geom::abs_points(&before), (Some(a), Some(b))));

    // With both, resized then rotated: it stays attached and upright.
    for handle in [Handle::SE, Handle::Rotate] {
        h.click_select(&[a, b, arrow]);
        let shape = h.t_of(b);
        h.drag_handle(handle, 80.0, 60.0);
        assert_ne!(h.t_of(b), shape);
        assert_eq!(h.ends(arrow), (Some(a), Some(b)), "{handle:?}");
        h.assert_elbow(arrow);
        h.cmd(Command::Undo);
        assert_eq!((h.t_of(b), h.path(arrow)), (shape, geom::abs_points(&before)), "{handle:?}");
    }

    // Rotated in a group without its shapes: detached, ends turned, routed with no rotation.
    let other = h.rect(600.0, 0.0, 50.0, 50.0);
    h.click_select(&[arrow, other]);
    h.drag_handle(Handle::Rotate, 120.0, 90.0);
    assert_eq!(h.ends(arrow), (None, None));
    assert_ne!(h.path(arrow).first(), geom::abs_points(&before).first());
    h.assert_elbow(arrow);

    // Escape puts the bindings back too.
    h.cmd(Command::Undo);
    h.click_select(&[arrow, other]);
    let p = h.tools.selection_frame(&h.store).unwrap().handle_pos(Handle::SE, 1.0);
    h.down(p.x, p.y, NONE);
    h.mv(p.x + 50.0, p.y + 50.0, NONE);
    h.ev(InputEvent::KeyDown { key: "Escape".into(), code: "Escape".into(), mods: NONE, repeat: false });
    assert_eq!((h.path(arrow), h.ends(arrow)), (geom::abs_points(&before), (Some(a), Some(b))));
}

#[test]
fn copied_and_duplicated_elbow_arrows_follow_the_copies() {
    for duplicate in [true, false] {
        let (mut h, a, b, arrow) = linked();
        h.click_select(&[a, b, arrow]);
        if duplicate {
            h.cmd(Command::Duplicate);
        } else {
            let json = h.tools.copy_selection(&h.store).unwrap();
            let mut ctx = Ctx { store: &mut h.store, camera: &mut h.cam };
            h.tools.paste(&mut ctx, &json);
        }
        let copies = h.tools.selection.clone();
        let copy = *copies.iter().find(|id| h.el(**id).kind == ElementKind::Arrow).unwrap();
        assert_ne!(copy, arrow);
        let (start, end) = h.ends(copy);
        assert!(copies.contains(&start.unwrap()) && copies.contains(&end.unwrap()));
        h.assert_elbow(copy);
        let (original, path) = (h.path(arrow), h.path(copy));
        h.click_select(&[end.unwrap()]);
        let t = h.t_of(end.unwrap());
        h.drag((t.x + t.w, t.y + 30.0), (t.x + t.w, t.y + 200.0), NONE);
        assert_ne!(h.path(copy), path);
        assert_eq!(h.path(arrow), original);
        h.assert_elbow(copy);
    }
}

#[test]
fn moving_a_shape_routes_only_its_own_arrows() {
    let (mut h, _, b, arrow) = linked();
    h.rect(0.0, 500.0, 100.0, 100.0);
    h.rect(300.0, 700.0, 100.0, 100.0);
    let other = h.arrow(Tool::Arrow, &[(50.0, 550.0), (350.0, 750.0)]);
    // A path the router would never give: it survives only if it isn't routed.
    let op = xtt_doc::ops::set(&mut h.store.doc, OTHER, other, Field::Points(vec![pt(0.0, 0.0), pt(7.0, 9.0)]));
    h.store.apply(&op);
    h.tools.take_ops();
    h.click_select(&[b]);
    h.drag((370.0, 270.0), (370.0, 320.0), NONE);
    let ops = h.tools.take_ops();
    assert!(ops.iter().any(|o| matches!(o, Op::Set { id, field: Field::Points(_), .. } if *id == arrow)));
    assert!(ops.iter().all(|o| !matches!(o, Op::Set { id, .. } if *id == other)));
}

/// A `Shape` made by some other client: this one has no tool for it.
fn unknown_shape(h: &mut H, x: f32, y: f32) -> ElementId {
    let fields = vec![
        Field::Transform(Transform { x, y, w: 200.0, h: 100.0, rotation: 0.0 }),
        Field::Shape("test.unknown".into()),
    ];
    let op = xtt_doc::ops::create(&mut h.store.doc, OTHER, ElementKind::Shape, fields);
    h.store.apply(&op);
    op.id()
}

/// The element is still an unknown shape with its id.
fn assert_unknown_shape(h: &H, id: ElementId) {
    let e = h.store.doc.get(id).unwrap();
    assert_eq!((e.kind, e.shape.as_str()), (ElementKind::Shape, "test.unknown"));
}

#[test]
fn unknown_shape_gets_the_rectangle_default_fill() {
    let style = Style::default();
    assert_eq!(style.fields(ElementKind::Shape), style.fields(ElementKind::Rectangle));
}

#[test]
fn unknown_shape_selects_moves_resizes_rotates_and_duplicates() {
    let mut h = H::new();
    let id = unknown_shape(&mut h, 100.0, 100.0);
    // Hit like an unfilled rectangle: the sharp corner and edges, not the middle.
    assert_eq!(h.store.hit_test(pt(100.0, 100.0), 1.0), Some(id));
    assert_eq!(h.store.hit_test(pt(200.0, 150.0), 1.0), None);
    h.drag((100.0, 150.0), (150.0, 150.0), NONE);
    assert_eq!(h.tools.selection, vec![id]);
    assert_eq!((h.t_of(id).x, h.t_of(id).y), (150.0, 100.0));
    assert_unknown_shape(&h, id);
    h.drag((350.0, 200.0), (450.0, 220.0), NONE);
    assert!(approx(h.t_of(id).w, 300.0) && approx(h.t_of(id).h, 120.0), "{:?}", h.t_of(id));
    assert_unknown_shape(&h, id);
    h.down(300.0, 100.0 - ROTATE_HANDLE_OFFSET_PX, NONE);
    h.mv(600.0, 160.0, NONE);
    h.up(600.0, 160.0, NONE);
    assert!(h.t_of(id).rotation > 1.0);
    assert_unknown_shape(&h, id);
    h.cmd(Command::Duplicate);
    let copy = h.tools.selection[0];
    assert_ne!(copy, id);
    assert_unknown_shape(&h, copy);
    assert_unknown_shape(&h, id);
}

#[test]
fn arrow_binds_to_unknown_shape_as_to_a_rectangle() {
    let mut h = H::new();
    let a = unknown_shape(&mut h, 0.0, 0.0);
    let b = h.rect(400.0, 0.0, 100.0, 100.0);
    h.tool(Tool::Arrow);
    h.drag((100.0, 50.0), (450.0, 50.0), NONE);
    let arrow = h.tools.selection[0];
    let e = h.store.doc.get(arrow).unwrap();
    assert_eq!((e.bindings.start, e.bindings.end), (Some(a), Some(b)));
    // Elbow tips touch the shapes.
    assert_eq!(geom::abs_points(e), [pt(200.0, 50.0), pt(400.0, 50.0)]);
    h.assert_elbow(arrow);
    assert_unknown_shape(&h, a);
}

#[test]
fn unknown_shape_labels_copies_pastes_deletes_and_undoes() {
    let mut h = H::new();
    let id = unknown_shape(&mut h, 100.0, 100.0);
    h.dbl(200.0, 150.0);
    let edit = h.tools.editing.clone().expect("editing the label");
    assert_eq!((edit.id, edit.kind, edit.is_new), (id, ElementKind::Shape, false));
    h.commit("Hello", Some(pt(40.0, 25.0)));
    assert_eq!(h.store.doc.get(id).unwrap().text, "Hello");
    assert_unknown_shape(&h, id);
    h.tools.select(vec![id]);
    let json = h.tools.copy_selection(&h.store).unwrap();
    {
        let mut ctx = Ctx { store: &mut h.store, camera: &mut h.cam };
        h.tools.paste(&mut ctx, &json);
    }
    let pasted = h.tools.selection[0];
    assert_ne!(pasted, id);
    assert_unknown_shape(&h, pasted);
    assert_eq!(h.store.doc.get(pasted).unwrap().text, "Hello");
    h.tools.select(vec![id]);
    h.cmd(Command::Delete);
    assert!(!h.store.doc.get(id).unwrap().is_live());
    h.cmd(Command::Undo);
    assert!(h.store.doc.get(id).unwrap().is_live());
    assert_unknown_shape(&h, id);
}

/// An elbow arrow from (100, 100), 200 right then 200 down: its corner is at (300, 100).
fn elbow_arrow(h: &mut H) -> ElementId {
    let fields = vec![
        Field::Transform(Transform { x: 100.0, y: 100.0, w: 200.0, h: 200.0, rotation: 0.0 }),
        Field::Points(vec![pt(0.0, 0.0), pt(200.0, 0.0), pt(200.0, 200.0)]),
        Field::Routing(Routing::Elbow),
    ];
    let op = xtt_doc::ops::create(&mut h.store.doc, OTHER, ElementKind::Arrow, fields);
    h.store.apply(&op);
    op.id()
}

/// The middle of the radius 14 curve that replaces that corner.
fn mid_curve() -> Point {
    let k = 14.0 * (1.0 - std::f32::consts::FRAC_1_SQRT_2);
    pt(300.0 - k, 100.0 + k)
}

#[test]
fn clicks_follow_the_curve_of_an_elbow_arrow() {
    let mut h = H::new();
    let id = elbow_arrow(&mut h);
    let tol = HIT_TOLERANCE_PX / 8.0;
    assert_eq!(h.store.hit_test(mid_curve(), tol), Some(id));
    assert_eq!(h.store.hit_test(pt(300.0, 100.0), tol), None);
}

#[test]
fn eraser_hits_the_curve_of_an_elbow_arrow() {
    let mut h = H::new();
    let id = elbow_arrow(&mut h);
    h.cam.zoom = 8.0;
    h.tool(Tool::Eraser);
    let at = |h: &H, p: Point| h.cam.world_to_screen(p);
    let corner = at(&h, pt(300.0, 100.0));
    h.down(corner.x, corner.y, NONE);
    h.up(corner.x, corner.y, NONE);
    assert!(h.store.doc.get(id).unwrap().is_live(), "the sharp corner isn't drawn");
    let mid = at(&h, mid_curve());
    h.down(mid.x, mid.y, NONE);
    h.up(mid.x, mid.y, NONE);
    assert!(!h.store.doc.get(id).unwrap().is_live());
}

// ───────────────────────── Straight / Elbow ─────────────────────────

impl H {
    fn choose(&mut self, routing: Routing) {
        let mut ctx = Ctx { store: &mut self.store, camera: &mut self.cam };
        self.tools.set_style(&mut ctx, Field::Routing(routing));
    }
    /// A straight arrow with no bends, its points on the two on-screen ends given.
    fn assert_straight(&self, id: ElementId) -> [Point; 2] {
        let e = self.el(id);
        assert_eq!((e.routing, e.points.len(), e.transform.rotation), (Routing::Straight, 2, 0.0), "{e:?}");
        arrows::path_ends(&e).unwrap()
    }
}

#[test]
fn switching_an_attached_arrow_each_way() {
    let (mut h, a, b, arrow) = linked();
    h.click_select(&[arrow]);
    let elbow = h.el(arrow);
    h.choose(Routing::Straight);
    let [from, to] = h.assert_straight(arrow);
    // Both ends aimed at the other shape again, 4 units off each outline.
    assert!((from.x - (h.t_of(a).x + h.t_of(a).w)).abs() <= arrows::BIND_GAP + 0.5, "{from:?}");
    assert!((h.t_of(b).x - to.x).abs() <= arrows::BIND_GAP + 0.5, "{to:?}");
    assert_eq!(h.ends(arrow), (Some(a), Some(b)));
    h.choose(Routing::Elbow);
    h.assert_elbow(arrow);
    assert_eq!(h.el(arrow).points, elbow.points);
    assert_eq!(h.el(arrow).transform, elbow.transform);
}

#[test]
fn a_free_ended_arrow_keeps_its_ends() {
    let mut h = H::new();
    let id = h.arrow(Tool::Arrow, &[(100.0, 100.0), (400.0, 300.0)]);
    h.click_select(&[id]);
    let ends = arrows::path_ends(&h.el(id)).unwrap();
    h.choose(Routing::Straight);
    assert_eq!(h.assert_straight(id), ends);
    h.choose(Routing::Elbow);
    h.assert_elbow(id);
    assert_eq!(arrows::path_ends(&h.el(id)).unwrap(), ends);
}

#[test]
fn a_rotated_arrow_is_switched_from_its_on_screen_ends() {
    let mut h = H::new();
    let id = h.arrow(Tool::Arrow, &[(100.0, 100.0), (400.0, 100.0)]);
    h.click_select(&[id]);
    h.straighten(id);
    let turned = Transform { rotation: std::f32::consts::FRAC_PI_2, ..h.t_of(id) };
    h.tools.editor.set(&mut h.store, id, Field::Transform(turned));
    let ends = arrows::path_ends(&h.el(id)).unwrap();
    assert!((ends[0].x - ends[1].x).abs() < 1e-3, "upright on screen: {ends:?}");
    h.choose(Routing::Elbow);
    h.assert_elbow(id);
    assert_eq!(h.t_of(id).rotation, 0.0);
    for (got, want) in arrows::path_ends(&h.el(id)).unwrap().into_iter().zip(ends) {
        assert!(approx(got.x, want.x) && approx(got.y, want.y), "{got:?} {want:?}");
    }
}

#[test]
fn a_mixed_selection_changes_only_its_arrows_in_one_undo_step() {
    let (mut h, a, b, arrow) = linked();
    let other = h.arrow(Tool::Arrow, &[(100.0, 500.0), (400.0, 600.0)]);
    h.click_select(&[other]);
    h.choose(Routing::Straight);
    h.click_select(&[a, b, arrow, other]);
    h.tools.take_ops();
    let before = [a, b, arrow, other].map(|id| h.el(id));
    h.choose(Routing::Straight);
    let ops = h.tools.take_ops();
    assert!(!ops.is_empty() && ops.iter().all(|o| o.id() == arrow), "only the elbow arrow: {ops:?}");
    h.assert_straight(arrow);
    // One undo restores the old routing and points.
    h.cmd(Command::Undo);
    for old in before {
        let now = h.el(old.id);
        assert_eq!((now.routing, now.transform, &now.points), (old.routing, old.transform, &old.points));
    }
}

#[test]
fn a_locked_arrow_keeps_its_routing() {
    let (mut h, _, _, arrow) = linked();
    let other = h.arrow(Tool::Arrow, &[(100.0, 500.0), (400.0, 600.0)]);
    h.tools.editor.set(&mut h.store, arrow, Field::Locked(true));
    h.click_select(&[arrow, other]);
    let locked = h.el(arrow);
    h.choose(Routing::Straight);
    h.assert_straight(other);
    assert_eq!(h.el(arrow).routing, Routing::Elbow);
    assert_eq!(h.el(arrow).points, locked.points);
}

#[test]
fn a_self_loop_stays_elbow_while_other_arrows_switch() {
    let mut h = H::new();
    let a = h.rect(100.0, 100.0, 200.0, 200.0);
    let looped = h.arrow(Tool::Arrow, &[(200.0, 100.0), (500.0, 40.0), (300.0, 200.0)]);
    assert_eq!(h.ends(looped), (Some(a), Some(a)));
    assert!(arrows::is_self_loop(&h.store, &h.el(looped)));
    let other = h.arrow(Tool::Arrow, &[(500.0, 500.0), (700.0, 600.0)]);
    h.click_select(&[looped, other]);
    let before = h.el(looped);
    h.choose(Routing::Straight);
    h.assert_straight(other);
    assert_eq!((h.el(looped).routing, h.el(looped).points), (Routing::Elbow, before.points));
}

#[test]
fn choosing_the_routing_an_arrow_already_has_does_nothing() {
    let (mut h, _, _, arrow) = linked();
    h.click_select(&[arrow]);
    h.cmd(Command::Undo);
    h.cmd(Command::Redo);
    h.tools.take_ops();
    h.choose(Routing::Elbow);
    assert!(h.tools.take_ops().is_empty());
    // No step of its own: one undo still takes back the drawing.
    h.cmd(Command::Undo);
    assert!(h.store.doc.get_live(arrow).is_none());
}

#[test]
fn the_arrow_type_is_not_remembered_for_new_arrows() {
    let mut h = H::new();
    let first = h.arrow(Tool::Arrow, &[(100.0, 100.0), (400.0, 300.0)]);
    h.click_select(&[first]);
    h.choose(Routing::Straight);
    let next = h.arrow(Tool::Arrow, &[(100.0, 500.0), (400.0, 700.0)]);
    assert_eq!(h.el(next).routing, Routing::Elbow);
}

#[test]
fn switching_to_elbow_goes_around_a_shape() {
    let mut h = H::new();
    let id = h.arrow(Tool::Arrow, &[(100.0, 100.0), (600.0, 100.0)]);
    h.click_select(&[id]);
    h.choose(Routing::Straight);
    h.rect(300.0, 50.0, 100.0, 100.0);
    h.click_select(&[id]);
    h.choose(Routing::Elbow);
    let path = h.path(id);
    assert!(path.len() > 2, "{path:?}");
    h.assert_elbow(id);
}

#[test]
fn duplicate_with_nothing_selected_keeps_the_tool() {
    let mut h = H::new();
    h.rect(0.0, 0.0, 50.0, 50.0);
    for tool in [Tool::Rectangle, Tool::Hand] {
        h.tool(tool);
        h.tools.select(Vec::new());
        h.cmd(Command::Duplicate);
        assert_eq!(h.tools.tool, tool);
    }
}

#[test]
fn a_path_with_too_many_bends_to_save_is_written_without_them() {
    let mut h = H::new();
    let a = h.rect(0.0, 0.0, 50.0, 50.0);
    h.tools.editor.begin();
    let bends: Vec<Point> = (0..65).map(|i| pt(i as f32, i as f32)).collect();
    let t = h.t_of(a);
    arrows::write_path(&mut h.tools.editor, &mut h.store, a, t, vec![pt(0.0, 0.0), pt(1.0, 1.0)], bends);
    h.tools.editor.commit();
    assert!(h.store.doc.get(a).unwrap().waypoints.is_empty());
    assert!(h.tools.take_ops().iter().all(|op| op.validate().is_ok()));
}

#[test]
fn pasted_pins_and_shape_ids_the_server_would_refuse_are_dropped() {
    let mut h = H::new();
    let a = h.rect(0.0, 0.0, 50.0, 50.0);
    h.tools.select(vec![a]);
    let mut json: serde_json::Value = serde_json::from_str(&h.tools.copy_selection(&h.store).unwrap()).unwrap();
    json["elements"][0]["anchors"] = serde_json::json!({ "start": { "x": 3.0, "y": 0.0 }, "end": null });
    json["elements"][0]["shape"] = "Not An Id".into();
    let mut ctx = Ctx { store: &mut h.store, camera: &mut h.cam };
    h.tools.paste(&mut ctx, &json.to_string());
    let copy = h.store.doc.get(h.tools.selection[0]).unwrap();
    assert_ne!(copy.id, a);
    assert!(copy.anchors.start.is_none() && copy.shape.is_empty());
    assert!(h.tools.take_ops().iter().all(|op| op.validate().is_ok()));
}

mod avoid;
mod carry;
mod catalogue;
mod dots;
mod drop;
mod ends;
mod finish;
mod pins;
mod follow;
mod hardware;
mod theory;
mod segment_drag;
mod segments;
mod shift;
mod systems_network;
mod budget;
mod reset;
mod keys;
mod keep;
mod key_ends;
mod labels;
mod library;
mod outline;
mod sections;
mod software;
mod frames;
mod process;
mod turned;
