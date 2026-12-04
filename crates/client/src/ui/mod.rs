//! Binds the designer's DOM shell (frontend/src/pages/index.astro) to app state. OWNER: Eng 4.
//! DOM contract (ids, data-attributes) is defined in docs/DESIGN.md §DOM contract.
//!
//! * `format` — pure helpers (colour parsing, labels, style-panel rules), native-tested.
//! * `dom`    — web-sys bindings: element lookup, diffed state reflection, text editor,
//!   presence avatars, context menu, toasts (wasm only).

#[cfg(target_arch = "wasm32")]
pub mod dom;
pub mod format;

use crate::tools::Style;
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
    pub arrowheads: bool,
}

/// Style shown by the panel for a selection: first element's values + mixed flags.
pub fn selection_style(els: &[&Element], fallback: Style) -> (Style, Mixed) {
    let Some(first) = els.first() else { return (fallback, Mixed::default()) };
    let mut s = Style::from_element(first);
    let mut m = Mixed::default();
    // Arrowheads: the first arrow's, mixed only among arrows.
    let mut arrows = els.iter().filter(|e| e.kind == xtt_doc::ElementKind::Arrow);
    if let Some(a) = arrows.next() {
        s.arrowheads = a.arrowheads;
        m.arrowheads = arrows.any(|e| e.arrowheads != a.arrowheads);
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
