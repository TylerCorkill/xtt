//! The phase 2 finish line (XTT-69): a flowchart of library shapes with labelled arrows and
//! two of the new heads, before and after its decision moves.

use super::*;
use crate::render::content_bounds;
use xtt_doc::Arrowhead;
use xtt_doc::geom::{arrow_heads, dist_to_polyline, label_box};
use xtt_doc::shapes::{self, Rect};

/// The flowchart, by the names its arrows are asked for.
struct Chart {
    shapes: Vec<ElementId>,
    arrows: Vec<ElementId>,
}

impl H {
    fn labelled_shape(&mut self, id: &str, at: (f32, f32), text: &str) -> ElementId {
        let mut ctx = Ctx { store: &mut self.store, camera: &mut self.cam };
        self.tools.place_shape(shapes::get(id).unwrap(), Some(pt(at.0, at.1)), true, &mut ctx);
        let id = self.tools.selection[0];
        self.tools.edit_element(ctx.store, id);
        self.commit(text, None);
        id
    }
    fn join(&mut self, from: (f32, f32), to: (f32, f32), label: &str) -> ElementId {
        self.tools.select(vec![]);
        self.tool(Tool::Arrow);
        self.drag(from, to, NONE);
        let id = self.tools.selection[0];
        if !label.is_empty() {
            self.tools.edit_element(&self.store, id);
            self.commit(label, None);
        }
        id
    }
    fn head(&mut self, id: ElementId, start: bool, head: Arrowhead) {
        self.tools.select(vec![id]);
        let mut ctx = Ctx { store: &mut self.store, camera: &mut self.cam };
        self.tools.set_head(&mut ctx, start, head);
    }
}

const TERMINATOR: (f32, f32) = (650.0, 130.0);
const PROCESS: (f32, f32) = (650.0, 260.0);
const DECISION: (f32, f32) = (650.0, 410.0);
const YES: (f32, f32) = (650.0, 580.0);
const NO: (f32, f32) = (900.0, 410.0);
const DATABASE: (f32, f32) = (380.0, 260.0);
/// Where the decision is dragged to: left of and above the "yes" step, so that the longest
/// segment of "yes" turns from upright to level.
const MOVED: (f32, f32) = (380.0, 450.0);

fn chart(h: &mut H) -> Chart {
    let shapes = vec![
        h.labelled_shape("flow.terminator", TERMINATOR, "Order placed"),
        h.labelled_shape("flow.process", PROCESS, "Check stock"),
        h.labelled_shape("flow.decision", DECISION, "In stock?"),
        h.labelled_shape("flow.process", YES, "Charge card"),
        h.labelled_shape("flow.process", NO, "Wait for delivery"),
        h.labelled_shape("flow.database", DATABASE, "Inventory"),
    ];
    let arrows = vec![
        h.join(TERMINATOR, PROCESS, ""),
        h.join(PROCESS, DECISION, ""),
        h.join(DECISION, YES, "yes"),
        h.join(DECISION, NO, "no"),
        h.join(NO, PROCESS, ""),
        h.join(DATABASE, PROCESS, ""),
    ];
    h.head(arrows[0], true, Arrowhead::FilledDiamond);
    h.head(arrows[5], true, Arrowhead::OneOrMany);
    h.tools.select(vec![]);
    Chart { shapes, arrows }
}

/// Whether segment `a`–`b` passes through the box `(o, size)` (both axis-parallel here).
fn meets(a: Point, b: Point, o: Point, size: Point) -> bool {
    a.x.max(b.x) > o.x && a.x.min(b.x) < o.x + size.x && a.y.max(b.y) > o.y && a.y.min(b.y) < o.y + size.y
}

fn check(h: &H, c: &Chart, step: &str) {
    let get = |id: ElementId| h.store.doc.get(id).unwrap();
    let path = |id: ElementId| -> Vec<Point> {
        let e = get(id);
        e.points.iter().map(|&p| e.local_to_world(p)).collect()
    };
    let all: Vec<&Element> = h.live();
    let bounds = content_bounds(&all, 24.0).unwrap();
    let inside = |p: Point| p.x >= bounds.x && p.x <= bounds.x + bounds.w && p.y >= bounds.y && p.y <= bounds.y + bounds.h;

    for &id in &c.shapes {
        let t = get(id).transform;
        assert!(inside(pt(t.x, t.y)) && inside(pt(t.x + t.w, t.y + t.h)), "{step}: shape out of the export");
    }
    for &id in &c.arrows {
        let e = get(id);
        assert!(e.bindings.start.is_some() && e.bindings.end.is_some(), "{step}: detached");
        for head in arrow_heads(&path(id), true, e.arrowheads, e.stroke_width).iter().flatten() {
            assert!(head.outline.iter().chain(head.lines.iter().flatten()).all(|&p| inside(p)), "{step}: head out");
        }
        if e.text.is_empty() {
            continue;
        }
        let (o, size) = label_box(e).unwrap();
        assert!(inside(o) && inside(pt(o.x + size.x, o.y + size.y)), "{step}: label out of the export");
        for &other in &c.arrows {
            for s in path(other).windows(2) {
                assert!(!meets(s[0], s[1], o, size), "{step}: \"{}\" crosses a line {s:?} {o:?} {size:?}", e.text);
            }
        }
        for &shape in &c.shapes {
            let t = get(shape).transform;
            let (a, b) = (pt(t.x, t.y), pt(t.x + t.w, t.y + t.h));
            assert!(
                !(o.x < b.x && o.x + size.x > a.x && o.y < b.y && o.y + size.y > a.y),
                "{step}: \"{}\" covers {}", e.text, get(shape).text
            );
        }
    }
    // The filled diamond at the terminator and the one-or-many head at the database: each
    // head's tip is the arrow's end, which lies on the shape's outline.
    for (arrow, shape, head) in [(c.arrows[0], c.shapes[0], Arrowhead::FilledDiamond), (c.arrows[5], c.shapes[5], Arrowhead::OneOrMany)] {
        assert_eq!(get(arrow).arrowheads.start, head, "{step}");
        let e = get(shape);
        let def = shapes::get(&e.shape).unwrap();
        let g = def.geometry(Rect::from(&e.transform), 0.1).unwrap();
        let tip = path(arrow)[0];
        let gap = g.outline.iter().map(|p| {
            let mut pts = p.points.clone();
            pts.push(pts[0]);
            dist_to_polyline(tip, &pts)
        });
        let gap = gap.fold(f32::INFINITY, f32::min);
        assert!(gap < 0.5, "{step}: {head:?} is {gap} from {}", e.shape);
    }
}

#[test]
fn a_labelled_flowchart_stays_clear_and_whole_when_its_decision_moves() {
    let mut h = H::new();
    h.cam.width = 1280.0;
    let c = chart(&mut h);
    check(&h, &c, "drawn");
    h.tool(Tool::Select);
    h.drag(DECISION, MOVED, NONE);
    let t = h.t_of(c.shapes[2]);
    assert!(approx(t.x + t.w / 2.0, MOVED.0) && approx(t.y + t.h / 2.0, MOVED.1), "moved: {t:?}");
    check(&h, &c, "moved");
}
