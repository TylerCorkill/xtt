//! A pin holds through resize, rotation, copy, paste and deletion (XTT-13).

use super::*;
use crate::tools::pins::{point, settle};
use xtt_doc::Bindings;

const KINDS: [ElementKind; 5] = [
    ElementKind::Rectangle,
    ElementKind::RoundedRectangle,
    ElementKind::Ellipse,
    ElementKind::Diamond,
    ElementKind::Sticky,
];
const ROUTINGS: [Routing; 2] = [Routing::Straight, Routing::Elbow];
type Stored = (Transform, Vec<Point>, Vec<Point>, Bindings, Anchors);

/// The spot a quarter of the way down the right side of each kind's outline.
fn quarter(kind: ElementKind, t: &Transform) -> Point {
    let y = t.y + t.h / 4.0;
    let probe = Element { transform: *t, ..Element::new(ElementId(Default::default()), kind) };
    let mut x = (t.x + t.w / 2.0, t.x + t.w + 1.0);
    for _ in 0..40 {
        let mid = (x.0 + x.1) / 2.0;
        if geom::hit_element(&probe, pt(mid, y), 1e-3) { x.0 = mid } else { x.1 = mid }
    }
    pt(x.0, y)
}

impl H {
    pub(super) fn shape(&mut self, kind: ElementKind, x: f32, y: f32, w: f32, h: f32) -> ElementId {
        let t = Transform { x, y, w, h, rotation: 0.0 };
        let fields = vec![Field::Transform(t), Field::FillColor(crate::tools::DEFAULT_FILL)];
        let op = xtt_doc::ops::create(&mut self.store.doc, OTHER, kind, fields);
        self.store.apply(&op);
        op.id()
    }
    /// An arrow from a box on the far right to the spot a quarter down `b`'s right side.
    fn pinned_to(&mut self, b: ElementId, routing: Routing) -> ElementId {
        let e = self.el(b);
        let spot = quarter(e.kind, &e.transform);
        let arrow = self.arrow(Tool::Arrow, &[(700.0, 450.0), (spot.x, spot.y)]);
        assert_eq!(self.ends(arrow).1, Some(b));
        assert!(self.el(arrow).anchors.end.is_some());
        if routing == Routing::Straight {
            self.click_select(&[arrow]);
            let mut ctx = Ctx { store: &mut self.store, camera: &mut self.cam };
            self.tools.set_style(&mut ctx, Field::Routing(Routing::Straight));
        }
        arrow
    }
    /// The last point is on the pin: on the outline, or the 4-unit gap out from it.
    #[track_caller]
    fn on_pin(&self, arrow: ElementId) {
        let e = self.el(arrow);
        let shape = self.el(e.bindings.end.expect("attached"));
        let anchor = e.anchors.end.expect("pinned");
        let spot = point(&shape.transform, settle(shape.kind, &shape.transform, anchor));
        let edge = geom::outline_point(shape.kind, &shape.transform, spot, 0.0);
        let near = (0..16).any(|i| {
            let d = rotate(pt(0.2, 0.0), i as f32 * std::f32::consts::TAU / 16.0);
            let probe = add(spot, d);
            !geom::hit_element(&filled(&shape), probe, 0.0)
        }) && geom::hit_element(&filled(&shape), spot, 0.1);
        assert!(near, "{:?}: the pin {spot:?} is off the outline ({edge:?})", shape.kind);
        let tip = self.tip(arrow, 1);
        let gap = if arrows::is_elbow(&e) { 0.0 } else { 4.0 };
        assert!((dist(tip, spot) - gap).abs() <= 0.1, "{:?}: {tip:?} is not {gap} from {spot:?}", shape.kind);
    }
    /// No segment of an elbow path goes through the inside of the shape at its end.
    #[track_caller]
    fn clear_of(&self, arrow: ElementId, shape: ElementId) {
        let s = filled(&self.el(shape));
        let e = self.el(arrow);
        for w in e.points.windows(2) {
            let (a, b) = (e.local_to_world(w[0]), e.local_to_world(w[1]));
            for i in 1..50 {
                let f = i as f32 / 50.0;
                let p = pt(a.x + (b.x - a.x) * f, a.y + (b.y - a.y) * f);
                let deep = [(0.5, 0.0), (-0.5, 0.0), (0.0, 0.5), (0.0, -0.5)]
                    .iter()
                    .all(|d| geom::hit_element(&s, pt(p.x + d.0, p.y + d.1), 0.0));
                assert!(!deep, "{:?} cuts through at {p:?}", self.path(arrow));
            }
        }
    }
    fn resize(&mut self, ids: &[ElementId], handle: Handle, to: impl Fn(&Frame) -> Point) {
        self.click_select(ids);
        let f = self.tools.selection_frame(&self.store).unwrap();
        let from = f.handle_pos(handle, self.cam.zoom);
        let to = to(&f);
        self.drag((from.x, from.y), (to.x, to.y), NONE);
    }
    fn rotate_to(&mut self, ids: &[ElementId], angle: f32, steps: usize) {
        self.click_select(ids);
        let f = self.tools.selection_frame(&self.store).unwrap();
        let from = f.handle_pos(Handle::Rotate, self.cam.zoom);
        let at = |a: f32| geom::rotate_about(from, f.c, a);
        self.down(from.x, from.y, NONE);
        for i in 1..=steps {
            let p = at(angle * i as f32 / steps as f32);
            self.mv(p.x, p.y, NONE);
        }
        let p = at(angle);
        self.up(p.x, p.y, NONE);
    }
    fn everything(&self) -> Vec<Stored> {
        self.live()
            .into_iter()
            .map(|e| (e.transform, e.points.clone(), e.waypoints.clone(), e.bindings, e.anchors))
            .collect()
    }
    /// One undo puts back everything as it was.
    #[track_caller]
    fn one_undo(&mut self, before: &[Stored]) {
        self.cmd(Command::Undo);
        assert_eq!(self.everything(), before);
        self.cmd(Command::Redo);
    }
}

fn add(a: Point, b: Point) -> Point {
    pt(a.x + b.x, a.y + b.y)
}
fn rotate(p: Point, a: f32) -> Point {
    geom::rotate_about(p, pt(0.0, 0.0), a)
}
fn filled(e: &Element) -> Element {
    let mut e = e.clone();
    e.fill_color = crate::tools::DEFAULT_FILL;
    e.stroke_width = 0.0;
    e
}

#[test]
fn a_pin_keeps_its_proportion_and_spot_on_the_outline_through_every_resize() {
    for kind in KINDS {
        for routing in ROUTINGS {
            let mut h = H::new();
            let b = h.shape(kind, 100.0, 100.0, 200.0, 160.0);
            let arrow = h.pinned_to(b, routing);
            let saved = h.el(arrow).anchors;
            h.on_pin(arrow);
            for (handle, to) in [
                (Handle::NW, pt(-60.0, 20.0)),
                (Handle::NE, pt(80.0, -70.0)),
                (Handle::SE, pt(30.0, 90.0)),
                (Handle::SW, pt(-20.0, -90.0)),
                // Past the opposite side: the pin stays on the right of the box.
                (Handle::W, pt(500.0, 0.0)),
            ] {
                let before = h.everything();
                h.resize(&[b], handle, |f| add(f.handle_pos(handle, 1.0), to));
                assert_eq!(h.el(arrow).anchors, saved, "{kind:?} {handle:?}");
                h.on_pin(arrow);
                h.one_undo(&before);
            }
        }
    }
}

#[test]
fn a_rounded_corner_pin_stays_on_the_outline_and_its_saved_value_doesnt_change() {
    for routing in ROUTINGS {
        let mut h = H::new();
        let b = h.shape(ElementKind::RoundedRectangle, 100.0, 100.0, 200.0, 160.0);
        let e = h.el(b);
        let corner = geom::outline_point(e.kind, &e.transform, pt(300.0, 100.0), 0.0);
        let arrow = h.arrow(Tool::Arrow, &[(700.0, 450.0), (corner.x + 1.0, corner.y - 1.0)]);
        if routing == Routing::Straight {
            h.straighten(arrow);
        }
        let saved = h.el(arrow).anchors;
        for (w, height) in [(400.0, 40.0), (30.0, 300.0), (600.0, 500.0), (50.0, 24.0)] {
            h.resize(&[b], Handle::SE, |_| pt(100.0 + w, 100.0 + height));
            assert_eq!(h.el(arrow).anchors, saved);
            h.on_pin(arrow);
        }
    }
}

#[test]
fn a_group_resize_keeps_pins_with_their_shape_and_drops_them_without() {
    for kind in KINDS {
        for routing in ROUTINGS {
            for turned in [0.0, 0.5] {
                // With the other end's shape selected too, and without.
                for both in [true, false] {
                    let mut h = H::new();
                    let b = h.shape(kind, 100.0, 100.0, 200.0, 160.0);
                    let a = h.shape(ElementKind::Rectangle, 650.0, 420.0, 100.0, 60.0);
                    if turned != 0.0 {
                        h.remote(b, Field::Transform(Transform { rotation: turned, ..h.t_of(b) }));
                    }
                    let e = h.el(b);
                    let spot = geom::rotate_about(quarter(kind, &Transform { rotation: 0.0, ..e.transform }), geom::center(&e.transform), turned);
                    let arrow = h.arrow(Tool::Arrow, &[(700.0, 450.0), (spot.x, spot.y)]);
                    assert_eq!(h.ends(arrow), (Some(a), Some(b)), "{kind:?}");
                    if routing == Routing::Straight {
                        h.straighten(arrow);
                    }
                    let saved = h.el(arrow).anchors;
                    let ids = if both { vec![a, b, arrow] } else { vec![b, arrow] };
                    let before = h.everything();
                    // Unevenly.
                    h.resize(&ids, Handle::SE, |f| add(f.handle_pos(Handle::SE, 1.0), pt(150.0, -40.0)));
                    assert_eq!(h.ends(arrow), (both.then_some(a), Some(b)), "{kind:?} {routing:?}");
                    assert_eq!(h.el(arrow).anchors.end, saved.end);
                    assert_eq!(h.el(arrow).anchors.start, None);
                    h.on_pin(arrow);
                    h.one_undo(&before);
                }
            }
        }
    }
}

#[test]
fn rotating_a_shape_or_a_group_keeps_the_end_on_the_turned_outline() {
    for kind in KINDS {
        for routing in ROUTINGS {
            for angle in [std::f32::consts::FRAC_PI_2, std::f32::consts::FRAC_PI_6] {
                for group in [false, true] {
                    let mut h = H::new();
                    let b = h.shape(kind, 100.0, 100.0, 200.0, 160.0);
                    let arrow = h.pinned_to(b, routing);
                    let saved = h.el(arrow).anchors;
                    let before = h.everything();
                    let ids = if group { vec![b, arrow] } else { vec![b] };
                    h.rotate_to(&ids, angle, 3);
                    assert!((h.t_of(b).rotation - angle).abs() < 1e-3);
                    assert_eq!(h.el(arrow).anchors.end, saved.end, "{kind:?} {routing:?} {group}");
                    // The start's shape wasn't selected in the group.
                    assert_eq!(h.ends(arrow).1, Some(b));
                    h.on_pin(arrow);
                    if routing == Routing::Elbow {
                        h.clear_of(arrow, b);
                    }
                    h.one_undo(&before);
                }
            }
        }
    }
}

#[test]
fn a_group_rotate_in_several_moves_ends_as_one_move_does() {
    for routing in ROUTINGS {
        for bends in [false, true] {
            if bends && routing == Routing::Straight {
                continue;
            }
            let run = |steps: usize| {
                let mut h = H::new();
                let b = h.shape(ElementKind::Rectangle, 100.0, 100.0, 200.0, 160.0);
                let arrow = h.pinned_to(b, routing);
                if bends {
                    let path = h.path(arrow);
                    h.remote(arrow, Field::Waypoints(path[1..path.len() - 1].to_vec()));
                }
                h.rotate_to(&[b, arrow], 1.1, steps);
                assert_eq!(h.ends(arrow), (None, Some(b)));
                assert_eq!(h.el(arrow).anchors.start, None);
                h.on_pin(arrow);
                h.path(arrow)
            };
            let (one, many) = (run(1), run(6));
            assert_eq!(one.len(), many.len(), "{routing:?} {bends} {one:?} {many:?}");
            assert!(one.iter().zip(&many).all(|(a, b)| dist(*a, *b) < 0.1), "{routing:?} {bends} {one:?} {many:?}");
        }
    }
}

#[test]
fn a_label_or_note_that_grows_keeps_the_pins_proportion() {
    for kind in [ElementKind::Rectangle, ElementKind::Sticky] {
        let mut h = H::new();
        let b = h.shape(kind, 100.0, 100.0, 200.0, 160.0);
        let arrow = h.pinned_to(b, Routing::Elbow);
        let saved = h.el(arrow).anchors;
        let before = h.everything();
        h.tools.edit_element(&h.store, b);
        h.commit("a\nb\nc", Some(pt(100.0, 400.0)));
        assert!(h.t_of(b).h > 160.0);
        assert_eq!(h.el(arrow).anchors, saved);
        h.on_pin(arrow);
        h.one_undo(&before);
    }
}

#[test]
fn copies_keep_a_pin_only_with_their_shape() {
    for routing in ROUTINGS {
        for duplicate in [false, true] {
            for with_shape in [false, true] {
                let mut h = H::new();
                let b = h.shape(ElementKind::Ellipse, 100.0, 100.0, 200.0, 160.0);
                let arrow = h.pinned_to(b, routing);
                let saved = h.el(arrow).anchors;
                let before = h.everything();
                h.click_select(&if with_shape { vec![b, arrow] } else { vec![arrow] });
                if duplicate {
                    h.cmd(Command::Duplicate);
                } else {
                    let clip = h.tools.copy_selection(&h.store).unwrap();
                    let mut ctx = Ctx { store: &mut h.store, camera: &mut h.cam };
                    assert!(h.tools.paste_json(&mut ctx, &clip, None));
                }
                let new: Vec<Element> = h.tools.selected_elements(&h.store).into_iter().cloned().collect();
                let copy = new.iter().find(|e| e.kind == ElementKind::Arrow).unwrap().id;
                if with_shape {
                    let shape = new.iter().find(|e| e.kind == ElementKind::Ellipse).unwrap().id;
                    assert_eq!(h.ends(copy), (None, Some(shape)));
                    assert_eq!(h.el(copy).anchors.end, saved.end);
                    h.on_pin(copy);
                } else {
                    assert_eq!(h.el(copy).bindings, Bindings::default());
                    assert_eq!(h.el(copy).anchors, Anchors::default());
                }
                h.cmd(Command::Undo);
                assert_eq!(h.everything(), before);
            }
        }
    }
}

/// Clipboard text from before phase 1, and with bends but no anchors.
#[test]
fn older_clipboards_paste_with_every_stored_field_unchanged() {
    const OLD: &str = r#"{"type":"xtt/elements","version":1,"elements":[{"id":"00000000-0000-0000-0000-000000000001","kind":"Arrow",
        "transform":{"x":10.0,"y":20.0,"w":100.0,"h":50.0,"rotation":0.0},"points":[{"x":0.0,"y":0.0},{"x":100.0,"y":50.0}],
        "text":"","stroke_color":[30,30,30,255],"fill_color":[0,0,0,0],"stroke_width":2.0,"stroke_style":"Dashed","opacity":0.5,
        "font_size":20.0,"bindings":{"start":null,"end":null},"arrowheads":{"start":"Arrow","end":"Arrow"}}]}"#;
    const BENDS: &str = r#"{"type":"xtt/elements","version":1,"elements":[{"id":"00000000-0000-0000-0000-000000000002","kind":"Arrow",
        "transform":{"x":10.0,"y":20.0,"w":100.0,"h":50.0,"rotation":0.0},
        "points":[{"x":0.0,"y":0.0},{"x":30.0,"y":0.0},{"x":30.0,"y":50.0},{"x":100.0,"y":50.0}],
        "text":"","stroke_color":[30,30,30,255],"fill_color":[0,0,0,0],"stroke_width":2.0,"stroke_style":"Solid","opacity":1.0,
        "font_size":20.0,"bindings":{"start":null,"end":null},"arrowheads":{"start":"None","end":"Arrow"},"routing":"Elbow",
        "waypoints":[{"x":40.0,"y":20.0},{"x":40.0,"y":70.0}]}]}"#;
    for clip in [OLD, BENDS] {
        let want: serde_json::Value = serde_json::from_str(clip).unwrap();
        let mut h = H::new();
        let mut ctx = Ctx { store: &mut h.store, camera: &mut h.cam };
        assert!(h.tools.paste_json(&mut ctx, clip, None), "{clip}");
        let got: serde_json::Value = serde_json::from_str(&h.tools.copy_selection(&h.store).unwrap()).unwrap();
        let (mut want, got) = (want["elements"][0].clone(), got["elements"][0].clone());
        // A copy is 10 along and 10 down, with its own id.
        want["id"] = got["id"].clone();
        want["transform"]["x"] = serde_json::json!(20.0);
        want["transform"]["y"] = serde_json::json!(30.0);
        for bend in want.get_mut("waypoints").and_then(|w| w.as_array_mut()).into_iter().flatten() {
            bend["x"] = serde_json::json!(bend["x"].as_f64().unwrap() + 10.0);
            bend["y"] = serde_json::json!(bend["y"].as_f64().unwrap() + 10.0);
        }
        for (key, value) in want.as_object().unwrap() {
            assert_eq!(&got[key], value, "{key}");
        }
    }
}

#[test]
fn deleting_the_shape_leaves_the_end_and_undo_restores_the_pin_and_path() {
    for routing in ROUTINGS {
        for bends in [false, true] {
            if bends && routing == Routing::Straight {
                continue;
            }
            let mut h = H::new();
            let a = h.shape(ElementKind::Rectangle, 650.0, 420.0, 100.0, 60.0);
            let b = h.shape(ElementKind::Diamond, 100.0, 100.0, 200.0, 160.0);
            let arrow = h.pinned_to(b, routing);
            assert_eq!(h.ends(arrow), (Some(a), Some(b)));
            if bends {
                let path = h.path(arrow);
                h.remote(arrow, Field::Waypoints(path[1..path.len() - 1].to_vec()));
            }
            let (before, tip, path) = (h.everything(), h.tip(arrow, 1), h.path(arrow));
            h.click_select(&[b]);
            h.cmd(Command::Delete);
            assert!(dist(h.tip(arrow, 1), tip) < 1e-2, "{routing:?} {bends}");
            if bends || routing == Routing::Straight {
                assert_eq!(h.path(arrow), path);
            } else {
                h.assert_elbow(arrow);
            }
            h.cmd(Command::Undo);
            assert_eq!(h.everything(), before);
        }
    }
}
