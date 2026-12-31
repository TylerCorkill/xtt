//! The head of a lifeline is as tall as its text, so there is one entry for each head height,
//! made when first asked for.

use super::Seg::{self, Arc, Close, Line, Move};
use super::{Label, Pin, Rect, ShapeDef, Side};
use crate::Element;
use crate::geom::{LABEL_PADDING, SECTION_LINE_HEIGHT};
use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};

/// A head with up to one line of text at the usual sizes.
pub const LIFELINE_HEAD: f32 = 44.0;
/// Head heights are whole steps of this, and no more than [`TALLEST`], so that there are few
/// entries to make.
const STEP: f32 = 4.0;
const TALLEST: f32 = 2048.0;

/// How tall the head of the lifeline `el` is: [`LIFELINE_HEAD`], or what its lines need.
pub fn head_height(el: &Element) -> f32 {
    let lines = el.text.split('\n').count() as f32;
    let need = lines * el.font_size.max(0.1) * SECTION_LINE_HEIGHT + LABEL_PADDING + el.stroke_width.max(0.0);
    if need > LIFELINE_HEAD { (need / STEP).ceil().min(TALLEST / STEP) * STEP } else { LIFELINE_HEAD }
}

/// `def` with the head `el` needs.
pub(super) fn sized(def: &'static ShapeDef, el: &Element) -> &'static ShapeDef {
    static MADE: Mutex<Option<HashMap<u32, &'static ShapeDef>>> = Mutex::new(None);
    let head = head_height(el);
    if head == LIFELINE_HEAD {
        return def;
    }
    let mut made = MADE.lock().unwrap_or_else(PoisonError::into_inner);
    made.get_or_insert_with(HashMap::new).entry(head as u32).or_insert_with(|| Box::leak(Box::new(build(def, head))))
}

/// The head's outline: a box `w` by `h` with 2-unit corners.
pub(super) fn head_box(w: f32, h: f32) -> [Seg; 10] {
    [
        Move(2.0, 0.0),
        Line(w - 2.0, 0.0),
        Arc(2.0, 2.0, false, true, w, 2.0),
        Line(w, h - 2.0),
        Arc(2.0, 2.0, false, true, w - 2.0, h),
        Line(2.0, h),
        Arc(2.0, 2.0, false, true, 0.0, h - 2.0),
        Line(0.0, 2.0),
        Arc(2.0, 2.0, false, true, 2.0, 0.0),
        Close,
    ]
}

fn leak<T>(v: Vec<T>) -> &'static [T] {
    Box::leak(v.into_boxed_slice())
}

/// The entry for a head `head` tall. The line keeps its default length.
fn build(def: &ShapeDef, head: f32) -> ShapeDef {
    let (w, height) = (def.width, def.height + head - LIFELINE_HEAD);
    let middle = w / 2.0;
    ShapeDef {
        height,
        outline: leak(head_box(w, head).to_vec()),
        lines: leak(vec![Move(middle, head), Line(middle, height)]),
        label: Label::Centred(Rect { x: 0.0, y: 0.0, w, h: head }),
        fixed_y: leak(vec![(0.0, head)]),
        pins: leak(vec![
            Pin { x: middle, y: 0.0, side: Side::Top },
            Pin { x: w, y: head / 2.0, side: Side::Right },
            Pin { x: middle, y: (head + height) / 2.0, side: Side::Right },
            Pin { x: 0.0, y: head / 2.0, side: Side::Left },
        ]),
        ..*def
    }
}
