//! Binds the designer's DOM shell (frontend/src/pages/index.astro) to app state. OWNER: Eng 4.
//! DOM contract (ids, data-attributes) is defined in docs/DESIGN.md §DOM contract.
//!
//! * `format` — pure helpers (colour parsing, labels, style-panel rules), native-tested.
//! * `dom`    — web-sys bindings: element lookup, diffed state reflection, text editor,
//!   presence avatars, context menu, toasts (wasm only).

pub mod format;
#[cfg(target_arch = "wasm32")]
pub mod dom;

use crate::store::Store;
use crate::tools::{Style, arrows};
use xtt_doc::Element;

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
    pub routing: bool,
}

/// Whether the Straight button is disabled: there are selected arrows, all self-loops.
pub fn straight_disabled(store: &Store, els: &[&Element]) -> bool {
    let mut arrows = els.iter().filter(|e| e.kind == xtt_doc::ElementKind::Arrow).peekable();
    arrows.peek().is_some() && arrows.all(|e| arrows::is_self_loop(store, e))
}

/// Style shown by the panel for a selection: first element's values + mixed flags.
pub fn selection_style(els: &[&Element], fallback: Style) -> (Style, Mixed) {
    let Some(first) = els.first() else { return (fallback, Mixed::default()) };
    let mut s = Style::from_element(first);
    let mut m = Mixed::default();
    // Arrowheads and routing: the first arrow's, mixed only among arrows.
    let mut arrows = els.iter().filter(|e| e.kind == xtt_doc::ElementKind::Arrow);
    if let Some(a) = arrows.next() {
        s.arrowheads = a.arrowheads;
        s.routing = a.routing;
        for e in arrows {
            m.head_start |= e.arrowheads.start != a.arrowheads.start;
            m.head_end |= e.arrowheads.end != a.arrowheads.end;
            m.routing |= e.routing != a.routing;
        }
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
    use xtt_doc::{Arrowhead, Arrowheads, ElementId, ElementKind};

    #[test]
    fn each_end_of_the_selected_arrows_has_its_own_value_and_mixed_state() {
        let el = |kind, start, end| {
            let mut e = Element::new(ElementId::new(), kind);
            e.arrowheads = Arrowheads { start, end };
            e
        };
        let rect = el(ElementKind::Rectangle, Arrowhead::None, Arrowhead::None);
        let a = el(ElementKind::Arrow, Arrowhead::Circle, Arrowhead::Bar);
        let mut b = el(ElementKind::Arrow, Arrowhead::Circle, Arrowhead::Arrow);
        let shown = |els: &[&Element]| {
            let (s, m) = selection_style(els, Style::default());
            (s.arrowheads.start, m.head_start, s.arrowheads.end, m.head_end)
        };
        // Shapes in the selection don't count.
        assert_eq!(shown(&[&rect, &a]), (Arrowhead::Circle, false, Arrowhead::Bar, false));
        assert_eq!(shown(&[&rect, &a, &b]), (Arrowhead::Circle, false, Arrowhead::Bar, true));
        // Locked arrows count.
        b.locked = true;
        b.arrowheads = Arrowheads { start: Arrowhead::None, end: Arrowhead::Bar };
        assert_eq!(shown(&[&a, &b]), (Arrowhead::Circle, true, Arrowhead::Bar, false));
    }
}
