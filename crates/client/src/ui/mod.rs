//! Binds the designer's DOM shell (web/index.html) to app state. OWNER: Eng 4.
//! DOM contract (ids, data-attributes) is defined in docs/DESIGN.md §DOM contract.
//!
//! * `format` — pure helpers (colour parsing, labels, style-panel rules), native-tested.
//! * `dom`    — web-sys bindings: element lookup, diffed state reflection, text editor,
//!   presence avatars, context menu, toasts (wasm only).

pub mod format;
#[cfg(target_arch = "wasm32")]
pub mod dom;

use crate::tools::Style;
use xtt_doc::{Element, ElementKind};

/// Which style properties differ across the selection (→ no swatch pressed).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mixed {
    pub stroke: bool,
    pub fill: bool,
    pub width: bool,
    pub dash: bool,
    pub font: bool,
    pub opacity: bool,
    pub head_start: bool,
    pub head_end: bool,
}

/// Style shown by the panel for a selection: first element's values + mixed flags.
/// Arrowheads come from the selected arrows only (other kinds don't draw them).
pub fn selection_style(els: &[&Element], fallback: Style) -> (Style, Mixed) {
    let Some(first) = els.first() else { return (fallback, Mixed::default()) };
    let mut s = Style::from_element(first);
    let mut m = Mixed::default();
    let mut arrows = els.iter().filter(|e| e.kind == ElementKind::Arrow);
    s.arrowheads = arrows.next().map_or(fallback.arrowheads, |a| a.arrowheads);
    for a in arrows {
        m.head_start |= a.arrowheads.start != s.arrowheads.start;
        m.head_end |= a.arrowheads.end != s.arrowheads.end;
    }
    for e in &els[1..] {
        m.stroke |= e.stroke_color != s.stroke_color;
        m.fill |= e.fill_color != s.fill_color;
        m.width |= e.stroke_width != s.stroke_width;
        m.dash |= e.stroke_style != s.stroke_style;
        m.font |= e.font_size != s.font_size;
        m.opacity |= e.opacity != s.opacity;
    }
    (s, m)
}

#[cfg(test)]
mod tests {
    use super::*;
    use xtt_doc::{Arrowhead, Arrowheads, ElementId};

    #[test]
    fn arrowheads_come_from_the_selected_arrows() {
        let rect = Element::new(ElementId::new(), ElementKind::Rectangle);
        let mut a = Element::new(ElementId::new(), ElementKind::Arrow);
        a.arrowheads = Arrowheads { start: Arrowhead::Arrow, end: Arrowhead::Arrow };
        let mut b = Element::new(ElementId::new(), ElementKind::Arrow);
        b.arrowheads = Arrowheads { start: Arrowhead::None, end: Arrowhead::Arrow };
        let fallback = Style { arrowheads: Arrowheads::NONE, ..Style::default() };
        let (s, m) = selection_style(&[&rect, &a], fallback);
        assert_eq!((s.arrowheads, m.head_start, m.head_end), (a.arrowheads, false, false));
        let (s, m) = selection_style(&[&a, &rect, &b], fallback);
        assert_eq!((s.arrowheads, m.head_start, m.head_end), (a.arrowheads, true, false));
        // No arrow selected: the current style's.
        assert_eq!(selection_style(&[&rect], fallback).0.arrowheads, Arrowheads::NONE);
    }
}
