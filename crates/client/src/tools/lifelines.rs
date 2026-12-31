//! UML lifelines and activation bars (XTT-46): an end on a lifeline's line leaves it sideways,
//! messages keep their height when the line or bar is resized, and a lifeline follows its head.

use super::geom::*;
use super::pins;
use super::router::End;
use super::*;
use crate::render::frame::TextSink;
use std::collections::HashSet;
use xtt_doc::geom::LABEL_PADDING;
use xtt_doc::shapes::{ShapeDef, head_height};
use xtt_doc::{Anchors, FieldTag};

/// Widths this small only give an end on a line two sides to leave by.
const THIN: f32 = 0.04;
/// Slack for "on the line", in world units and fractions.
const ON: f32 = 1e-2;
/// How far a message to its own lifeline loops out, and drops when both ends are level.
const LOOP_OUT: f32 = 32.0;
const LOOP_DROP: f32 = 16.0;

/// The height of `def`'s head in a box `h` tall.
fn head_in(def: &ShapeDef, h: f32) -> f32 {
    def.fixed_y.first().map_or(0.0, |s| s.1).min(h.abs())
}

/// Whether the pin `anchor` of a shape of this entry is on a lifeline's line.
pub(crate) fn on_stem(def: &ShapeDef, t: &Transform, anchor: Point) -> bool {
    def.lifeline && (anchor.x - 0.5).abs() * t.w.abs() <= ON && anchor.y * t.h.abs() >= head_in(def, t.h) - ON
}

/// Replace each end on an upright lifeline's line by one that leaves it left or right,
/// towards the other end; a tie goes right. Such an end is a box of almost no width and of
/// kind `Line`, which no arrow can be bound to, so the router knows it.
pub(crate) fn orient(ends: &mut [End; 2]) {
    let spot = |e: &End| match *e {
        End::Free(p) => p,
        End::Shape { transform: t, pin: Some(a), .. } => pins::point(&t, a),
        End::Shape { transform: t, .. } => center(&t),
    };
    let spots = [spot(&ends[0]), spot(&ends[1])];
    for i in 0..2 {
        let End::Shape { form: Form { def: Some(def), .. }, transform: t, pin: Some(a) } = ends[i] else { continue };
        if !on_stem(def, &t, a) || t.rotation.abs() > 1e-3 {
            continue;
        }
        let (p, right) = (spots[i], spots[1 - i].x >= spots[i].x - ON);
        ends[i] = End::Shape {
            form: ElementKind::Line.into(),
            transform: Transform { x: p.x - THIN / 2.0, y: p.y - 0.5, w: THIN, h: 1.0, rotation: 0.0 },
            pin: Some(pt(if right { 1.0 } else { 0.0 }, 0.5)),
        };
    }
}

/// The loop of an arrow with both ends on one lifeline's line, on its right; `None` for any
/// other pair of ends.
pub(crate) fn stem_loop(start: &End, end: &End) -> Option<Vec<Point>> {
    let at = |e: &End| match *e {
        End::Shape { form, transform: t, .. } if form.kind == ElementKind::Line => Some(center(&t)),
        _ => None,
    };
    let (a, mut b) = (at(start)?, at(end)?);
    if (a.y - b.y).abs() < 1.0 {
        b.y = a.y + LOOP_DROP;
    }
    let out = a.x.max(b.x) + LOOP_OUT;
    Some(vec![pt(a.x + THIN / 2.0, a.y), pt(out, a.y), pt(out, b.y), pt(b.x + THIN / 2.0, b.y)])
}

/// An activation bar covering a lifeline's line takes the arrow end, whichever is in front.
pub(crate) fn prefer_bar(store: &Store, ids: &mut [ElementId]) {
    let def = |id: &ElementId| store.doc.get_live(*id).and_then(shapes::of);
    if ids.first().and_then(def).is_some_and(|d| d.lifeline)
        && let Some(i) = ids.iter().position(|id| def(id).is_some_and(|d| d.level_pins && !d.lifeline))
    {
        ids[..=i].rotate_right(1);
    }
}

impl Tools {
    /// After a resize from `origins`: ends pinned to a lifeline's line, or to an activation
    /// bar's sides, keep their height on the board, as far as the line or bar reaches. Worked
    /// out from where things were when the drag started.
    pub(crate) fn keep_levels(&mut self, ctx: &mut Ctx, origins: &[Element]) {
        let selected: HashSet<ElementId> = origins.iter().map(|e| e.id).collect();
        for origin in origins {
            let Some(def) = shapes::of(origin).filter(|d| d.level_pins) else { continue };
            let Some(now) = ctx.store.doc.get_live(origin.id).map(|e| e.transform) else { continue };
            let was = origin.transform;
            if was.rotation.abs() > 1e-3 || was.h.abs() < ON || now.h.abs() < ON {
                continue;
            }
            let arrows: Vec<ElementId> =
                ctx.store.arrows_bound_to(origin.id).filter(|a| !selected.contains(a)).collect();
            for id in arrows {
                let Some(arrow) = ctx.store.doc.get_live(id) else { continue };
                let bindings = arrow.bindings;
                let start = match self.editor.tx_before(id, FieldTag::Anchors) {
                    Some(&Field::Anchors(a)) => a,
                    _ => arrow.anchors,
                };
                let level = |bound: Option<ElementId>, anchor: Option<Point>| {
                    let a = anchor.filter(|_| bound == Some(origin.id))?;
                    let kept = if def.lifeline { on_stem(def, &was, a) } else { a.y > ON && a.y < 1.0 - ON };
                    if !kept {
                        return anchor;
                    }
                    let y = was.y.min(was.y + was.h) + a.y * was.h.abs();
                    let (top, h) = (now.y.min(now.y + now.h), now.h.abs());
                    let lowest = if def.lifeline { head_in(def, h) } else { 0.0 };
                    Some(pt(a.x, (y - top).clamp(lowest, h) / h))
                };
                // The other end keeps what it has now: its line or bar may have been
                // resized too, and levelled by its own turn of this loop.
                let anchors = Anchors {
                    start: level(bindings.start, start.start).or(arrow.anchors.start),
                    end: level(bindings.end, start.end).or(arrow.anchors.end),
                };
                arrows::attach(&mut self.editor, ctx.store, id, bindings, anchors);
            }
        }
    }

    /// Make a lifeline's box follow a change of its head from `old` tall: taller or shorter
    /// by as much, so that the line keeps its length, and wider about its centre to fit its
    /// longest line. It never narrows. Call inside a transaction; returns whether it changed.
    pub(crate) fn fit_head(&mut self, ctx: &mut Ctx, id: ElementId, old: f32) -> bool {
        let Some(e) = ctx.store.doc.get_live(id) else { return false };
        if e.locked || !shapes::of(e).is_some_and(|d| d.lifeline) {
            return false;
        }
        let t = e.transform;
        let h = (t.h.abs() + head_height(e) - old).max(1.0);
        let w = t.w.abs().max(self.head_width(e));
        if (w - t.w.abs()).abs() < ON && (h - t.h.abs()).abs() < ON {
            return false;
        }
        let x = t.x.min(t.x + t.w) - (w - t.w.abs()) / 2.0;
        let fitted = Transform { x, y: t.y.min(t.y + t.h), w, h, ..t };
        self.editor.set(ctx.store, id, Field::Transform(fitted));
        true
    }

    /// The width a lifeline's head needs for its longest line, measured in the board's font.
    pub(crate) fn head_width(&mut self, e: &Element) -> f32 {
        let fonts = self.fonts.get_or_insert_with(Default::default);
        let widest = e.text.split('\n').map(|l| fonts.measure(l, e.font_size)).fold(0.0, f32::max);
        if widest > 0.0 { widest + 2.0 * LABEL_PADDING + e.stroke_width.max(0.0) + 1.0 } else { 0.0 }
    }
}
