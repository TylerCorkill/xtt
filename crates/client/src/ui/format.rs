//! Pure formatting/parsing helpers for the DOM shell (unit-tested natively).

use crate::net::{ConnState, Denied};
use crate::tools::Tool;
use std::fmt::Write as _;
use xtt_doc::shapes::ShapeDef;
use xtt_doc::{Arrowhead, Color, Element, ElementKind, Field, Routing, StrokeStyle};

/// `#rrggbbaa` / `#rrggbb` → Color.
pub fn parse_hex_color(s: &str) -> Option<Color> {
    let h = s.strip_prefix('#')?;
    let byte = |i: usize| u8::from_str_radix(h.get(i..i + 2)?, 16).ok();
    match h.len() {
        8 => Some(Color([byte(0)?, byte(2)?, byte(4)?, byte(6)?])),
        6 => Some(Color([byte(0)?, byte(2)?, byte(4)?, 255])),
        _ => None,
    }
}

/// Color → lowercase `#rrggbbaa` (the `data-value` format of swatches).
pub fn color_to_hex(c: Color) -> String {
    let [r, g, b, a] = c.0;
    format!("#{r:02x}{g:02x}{b:02x}{a:02x}")
}

pub fn css_rgba(c: [u8; 4]) -> String {
    let [r, g, b, a] = c;
    format!("rgba({r},{g},{b},{:.3})", a as f32 / 255.0)
}

/// Text colour on a peer colour (DESIGN.md §9.1), picked in OKLab (`render::style::ink_for`).
pub fn ink_for(c: [u8; 4]) -> [u8; 4] {
    crate::render::style::ink_for(Color(c)).0
}

/// 1–2 letter initials for avatars.
pub fn initials(name: &str) -> String {
    let words: Vec<&str> = name.split_whitespace().collect();
    let first = |w: &str| w.chars().next().map(|c| c.to_uppercase().collect::<String>()).unwrap_or_default();
    match words.as_slice() {
        [] => "?".into(),
        [one] => one.chars().take(2).collect::<String>().to_uppercase(),
        [a, .., b] => format!("{}{}", first(a), first(b)),
    }
}

pub fn zoom_label(zoom: f32) -> String {
    format!("{}%", (zoom * 100.0).round() as i32)
}

/// "Ada · drawing rectangles" style tooltip suffix from a peer's tool name.
pub fn tool_activity(tool: Option<&str>) -> Option<&'static str> {
    Some(match Tool::from_name(tool?)? {
        Tool::Select => "selecting",
        Tool::Hand => "looking around",
        Tool::Rectangle => "drawing rectangles",
        Tool::RoundedRectangle => "drawing rounded rectangles",
        Tool::Ellipse => "drawing ellipses",
        Tool::Diamond => "drawing diamonds",
        Tool::Line => "drawing lines",
        Tool::Arrow => "drawing arrows",
        Tool::DoubleArrow => "drawing double arrows",
        Tool::Pen => "sketching",
        Tool::Text => "writing",
        Tool::Sticky => "adding stickies",
        Tool::Eraser => "erasing",
    })
}

/// `#conn-status[data-state]`.
pub fn conn_state_attr(state: ConnState, ever_online: bool) -> &'static str {
    match state {
        ConnState::Online => "online",
        ConnState::Connecting if ever_online => "reconnecting",
        ConnState::Connecting => "connecting",
        ConnState::Offline => "offline",
    }
}

/// `body[data-gate]` while the access gate is shown.
pub fn gate_attr(d: Denied) -> &'static str {
    match d {
        Denied::SignInRequired => "sign-in",
        Denied::Forbidden => "forbidden",
    }
}

/// `#access-gate` (title, message) for a refusal.
pub fn gate_text(d: Denied) -> (&'static str, &'static str) {
    match d {
        Denied::SignInRequired => (
            "Sign in to view this board",
            "This board is private. Sign in with an account that has access.",
        ),
        Denied::Forbidden => (
            "You don’t have access to this board",
            "This board is private. Ask its owner to invite you, or start a new board.",
        ),
    }
}

/// `/login?next=<path>`, with `next` percent-encoded (everything but unreserved chars and `/`).
pub fn login_href(next: &str) -> String {
    let mut out = String::from("/login?next=");
    for b in next.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~' | b'/') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Parse a `data-style` / `data-value` pair into a style field.
pub fn style_field(style: &str, value: &str) -> Option<Field> {
    Some(match style {
        "stroke" => Field::StrokeColor(parse_hex_color(value)?),
        "fill" => Field::FillColor(parse_hex_color(value)?),
        "width" => Field::StrokeWidth(value.parse().ok()?),
        "dash" => Field::StrokeStyle(match value {
            "solid" => StrokeStyle::Solid,
            "dashed" => StrokeStyle::Dashed,
            "dotted" => StrokeStyle::Dotted,
            _ => return None,
        }),
        "font" => Field::FontSize(value.parse().ok()?),
        "opacity" => Field::Opacity((value.parse::<f32>().ok()? / 100.0).clamp(0.0, 1.0)),
        "routing" => Field::Routing(match value {
            "straight" => Routing::Straight,
            "elbow" => Routing::Elbow,
            _ => return None,
        }),
        _ => return None,
    })
}

/// `data-value` and name of each arrowhead, in the order the style panel offers them.
const HEADS: [(Arrowhead, &str, &str); 12] = [
    (Arrowhead::None, "none", "No head"),
    (Arrowhead::Arrow, "arrow", "Arrow"),
    (Arrowhead::FilledTriangle, "filled-triangle", "Filled triangle"),
    (Arrowhead::OpenTriangle, "open-triangle", "Open triangle"),
    (Arrowhead::FilledDiamond, "filled-diamond", "Filled diamond"),
    (Arrowhead::OpenDiamond, "open-diamond", "Open diamond"),
    (Arrowhead::Circle, "circle", "Circle"),
    (Arrowhead::Bar, "bar", "Bar"),
    (Arrowhead::ExactlyOne, "exactly-one", "Exactly one"),
    (Arrowhead::ZeroOrOne, "zero-or-one", "Zero or one"),
    (Arrowhead::OneOrMany, "one-or-many", "One or many"),
    (Arrowhead::ZeroOrMany, "zero-or-many", "Zero or many"),
];

/// Which end of an arrow a `data-style` of `head-start` or `head-end` sets (true: the start,
/// the first point), and the head its `data-value` names.
pub fn head_choice(style: &str, value: &str) -> Option<(bool, Arrowhead)> {
    let start = match style {
        "head-start" => true,
        "head-end" => false,
        _ => return None,
    };
    HEADS.iter().find(|h| h.1 == value).map(|h| (start, h.0))
}

fn head_entry(head: Arrowhead) -> &'static (Arrowhead, &'static str, &'static str) {
    HEADS.iter().find(|h| h.0 == head).unwrap_or(&HEADS[0])
}

/// `data-value` of the choice showing `head`.
pub fn head_value(head: Arrowhead) -> &'static str {
    head_entry(head).1
}

/// The name of `head` on screen.
pub fn head_name(head: Arrowhead) -> &'static str {
    head_entry(head).2
}

/// `data-value` of the arrow type segment showing `r`.
pub fn routing_value(r: Routing) -> &'static str {
    match r {
        Routing::Straight => "straight",
        Routing::Elbow => "elbow",
    }
}

pub fn dash_value(s: StrokeStyle) -> &'static str {
    match s {
        StrokeStyle::Solid => "solid",
        StrokeStyle::Dashed => "dashed",
        StrokeStyle::Dotted => "dotted",
    }
}

/// Number formatting matching `data-value` for widths / font sizes ("2", "20").
pub fn num_value(v: f32) -> String {
    if (v - v.round()).abs() < 1e-3 { format!("{}", v.round() as i64) } else { format!("{v}") }
}

/// Style-panel groups relevant to these element kinds (DESIGN.md: `font` only for
/// text/sticky, selected shapes and selected labelled arrows, for their label; `fill` not for line/arrow/pen/text). `layers`/`actions` need a selection, and
/// so do `routing` and `arrowheads` (selected arrows; new arrows are elbow, and the arrow
/// tool's variant decides their heads).
pub fn style_groups(kinds: &[ElementKind], has_selection: bool, labelled_arrow: bool) -> Vec<&'static str> {
    let mut g = Vec::new();
    let all = |f: fn(ElementKind) -> bool| !kinds.is_empty() && kinds.iter().all(|k| f(*k));
    let any = |f: fn(ElementKind) -> bool| kinds.iter().any(|k| f(*k));
    let stickies_only = all(|k| k == ElementKind::Sticky);
    if !stickies_only {
        g.push("stroke");
    }
    if any(|k| matches!(
        k,
        ElementKind::Rectangle | ElementKind::RoundedRectangle | ElementKind::Ellipse | ElementKind::Diamond | ElementKind::Sticky | ElementKind::Shape
    )) {
        g.push("fill");
    }
    if any(|k| !matches!(k, ElementKind::Text | ElementKind::Sticky)) {
        g.push("width");
        g.push("dash");
    }
    if has_selection && any(|k| k == ElementKind::Arrow) {
        g.push("routing");
        g.push("arrowheads");
    }
    // Selected shapes size their label (drawing a shape doesn't need the control).
    if any(|k| matches!(k, ElementKind::Text | ElementKind::Sticky))
        || (has_selection && (any(ElementKind::has_label) || labelled_arrow))
    {
        g.push("font");
    }
    g.push("opacity");
    if has_selection {
        g.push("layers");
        g.push("actions");
    }
    g
}

/// Whether every one of `els` is a library shape that takes no label, so there is no font size
/// to set.
pub fn labelless<'a>(els: impl IntoIterator<Item = &'a Element>) -> bool {
    let mut els = els.into_iter().peekable();
    els.peek().is_some()
        && els.all(|e| xtt_doc::shapes::of(e).is_some_and(|d| d.label == xtt_doc::shapes::Label::None))
}

/// Accessible name of a tool's toolbar button.
pub fn tool_label(t: Tool) -> &'static str {
    match t {
        Tool::Rectangle => "Rectangle",
        Tool::RoundedRectangle => "Rounded rectangle",
        Tool::Arrow => "Arrow",
        Tool::DoubleArrow => "Double arrow",
        _ => t.name(),
    }
}

/// Element kind a drawing tool creates (for the style panel before anything is selected).
pub fn tool_kind(t: Tool) -> Option<ElementKind> {
    Some(match t {
        Tool::Rectangle => ElementKind::Rectangle,
        Tool::RoundedRectangle => ElementKind::RoundedRectangle,
        Tool::Ellipse => ElementKind::Ellipse,
        Tool::Diamond => ElementKind::Diamond,
        Tool::Line => ElementKind::Line,
        Tool::Arrow | Tool::DoubleArrow => ElementKind::Arrow,
        Tool::Pen => ElementKind::Freehand,
        Tool::Text => ElementKind::Text,
        Tool::Sticky => ElementKind::Sticky,
        _ => return None,
    })
}

/// Spoken name of an element: a library shape's catalogue name, else its kind.
pub fn element_label(e: &Element) -> &'static str {
    xtt_doc::shapes::of(e).map_or_else(|| kind_label(e.kind), |d| d.name)
}

/// SVG `viewBox` and path data of a library shape's menu picture, at its catalogue size:
/// the stroked outline and the extra lines, and (filled) its details.
pub fn shape_icon(def: &ShapeDef) -> (String, String, String) {
    let bx = xtt_doc::shapes::Rect { x: 0.0, y: 0.0, w: def.width, h: def.height };
    let d = |paths: &[xtt_doc::shapes::Path]| {
        let mut out = String::new();
        for path in paths {
            for (i, p) in path.points.iter().enumerate() {
                let _ = write!(out, "{}{} {}", if i == 0 { 'M' } else { 'L' }, num_value(p.x), num_value(p.y));
            }
            if path.closed {
                out.push('Z');
            }
        }
        out
    };
    let pad = 4.0;
    let view = format!("{} {} {} {}", -pad, -pad, def.width + 2.0 * pad, def.height + 2.0 * pad);
    match def.geometry_with(bx, 0.5, def.starting_text) {
        Some(g) => {
            let letters: String = g.letters.iter().map(|l| d(&l.paths)).collect();
            let lines = d(g.stroked()) + &d(&g.lines) + &d(&g.heavy) + &d(&g.boxes) + &letters;
            (view, lines + &section_lines(def), d(&g.details))
        }
        None => (view, String::new(), String::new()),
    }
}

/// The dividers of an entry's starting text, as path data, at its catalogue size and the
/// default font size.
fn section_lines(def: &ShapeDef) -> String {
    let mut e = Element::new(xtt_doc::ElementId::new(), ElementKind::Shape);
    e.shape = def.id.into();
    e.text = def.starting_text.into();
    e.transform = xtt_doc::Transform { x: 0.0, y: 0.0, w: def.width, h: def.height, rotation: 0.0 };
    let mut out = String::new();
    for y in xtt_doc::geom::section_layout(&e).map(|l| l.dividers).unwrap_or_default() {
        let _ = write!(out, "M0 {}L{} {}", num_value(y), num_value(def.width), num_value(y));
    }
    for (a, b) in xtt_doc::shape_text::column_dividers(&e) {
        let _ = write!(out, "M{} {}L{} {}", num_value(a.x), num_value(a.y), num_value(b.x), num_value(b.y));
    }
    out
}

pub fn kind_label(k: ElementKind) -> &'static str {
    match k {
        ElementKind::Rectangle => "Rectangle",
        ElementKind::RoundedRectangle => "Rounded rectangle",
        ElementKind::Shape => "Shape",
        ElementKind::Ellipse => "Ellipse",
        ElementKind::Diamond => "Diamond",
        ElementKind::Line => "Line",
        ElementKind::Arrow => "Arrow",
        ElementKind::Freehand => "Drawing",
        ElementKind::Text => "Text",
        ElementKind::Sticky => "Sticky note",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rect_button_labels() {
        assert_eq!(tool_label(Tool::RoundedRectangle), "Rounded rectangle");
        assert_eq!(tool_label(Tool::Rectangle), "Rectangle");
        assert_eq!(tool_label(Tool::Arrow), "Arrow");
        assert_eq!(tool_label(Tool::DoubleArrow), "Double arrow");
        assert_eq!(tool_kind(Tool::DoubleArrow), Some(ElementKind::Arrow));
        assert_eq!(tool_activity(Some("double-arrow")), Some("drawing double arrows"));
    }

    #[test]
    fn arrowhead_choices() {
        for head in Arrowhead::ALL {
            let v = head_value(head);
            assert_eq!(head_choice("head-start", v), Some((true, head)));
            assert_eq!(head_choice("head-end", v), Some((false, head)));
            assert!(!head_name(head).is_empty());
        }
        assert_eq!(HEADS.map(|h| h.0), Arrowhead::ALL, "offered in the ticket's order");
        assert_eq!((head_value(Arrowhead::ZeroOrOne), head_name(Arrowhead::None)), ("zero-or-one", "No head"));
        assert_eq!(head_choice("head-end", "left"), None);
        assert_eq!(head_choice("width", "none"), None);
        assert_eq!(style_field("head-end", "none"), None, "an end is not a whole field");
        assert!(style_groups(&[ElementKind::Arrow], true, false).contains(&"arrowheads"));
        assert!(style_groups(&[ElementKind::Rectangle, ElementKind::Arrow], true, false).contains(&"arrowheads"));
        assert!(!style_groups(&[ElementKind::Arrow], false, false).contains(&"arrowheads"));
        assert!(!style_groups(&[ElementKind::Line], true, false).contains(&"arrowheads"));
    }

    #[test]
    fn routing_style() {
        for (v, r) in [("straight", Routing::Straight), ("elbow", Routing::Elbow)] {
            assert_eq!(style_field("routing", v), Some(Field::Routing(r)));
            assert_eq!(routing_value(r), v);
        }
        assert_eq!(style_field("routing", "curved"), None);
        // Only for a selection that has an arrow: not for the arrow tool alone.
        assert!(style_groups(&[ElementKind::Arrow], true, false).contains(&"routing"));
        assert!(style_groups(&[ElementKind::Rectangle, ElementKind::Arrow], true, false).contains(&"routing"));
        assert!(!style_groups(&[ElementKind::Arrow], false, false).contains(&"routing"));
        assert!(!style_groups(&[ElementKind::Line], true, false).contains(&"routing"));
    }

    #[test]
    fn routing_panel_states() {
        use crate::store::Store;
        use crate::tools::Style;
        use crate::ui::{selection_style, straight_disabled};
        use xtt_doc::{Bindings, Document, Element, ops};

        let mut store = Store::default();
        let mut d = Document::new();
        let mut make = |kind, fields| {
            let op = ops::create(&mut d, 1, kind, fields);
            store.apply(&op);
            op.id()
        };
        let rect = make(ElementKind::Rectangle, vec![]);
        let straight = make(ElementKind::Arrow, vec![]);
        let elbow = make(ElementKind::Arrow, vec![Field::Routing(Routing::Elbow)]);
        let on_rect = Field::Bindings(Bindings { start: Some(rect), end: Some(rect) });
        let looped = make(ElementKind::Arrow, vec![on_rect.clone(), Field::Routing(Routing::Elbow)]);
        // Straight already, with both ends on one shape: not a self-loop.
        let flat = make(ElementKind::Arrow, vec![on_rect]);
        let els = |ids: &[_]| ids.iter().map(|&id| store.doc.get_live(id).unwrap()).collect::<Vec<&Element>>();

        let (s, m) = selection_style(&els(&[rect, elbow]), Style::default());
        assert_eq!((s.routing, m.routing), (Routing::Elbow, false), "the first arrow's, other kinds ignored");
        assert!(selection_style(&els(&[straight, elbow]), Style::default()).1.routing);
        assert_eq!(selection_style(&els(&[straight]), Style::default()).0.routing, Routing::Straight);

        assert!(straight_disabled(&store, &els(&[looped])));
        assert!(straight_disabled(&store, &els(&[rect, looped])));
        for ids in [vec![looped, elbow], vec![looped, straight], vec![flat], vec![elbow], vec![rect], vec![]] {
            assert!(!straight_disabled(&store, &els(&ids)), "{ids:?}");
        }
    }

    #[test]
    fn access_gate_strings() {
        assert_eq!(login_href("/b/abc-1_2"), "/login?next=/b/abc-1_2");
        assert_eq!(login_href("/b/x?a=1&b=2#h"), "/login?next=/b/x%3Fa%3D1%26b%3D2%23h");
        assert_eq!(login_href("/b/é"), "/login?next=/b/%C3%A9");
        assert_eq!(gate_attr(Denied::SignInRequired), "sign-in");
        assert_eq!(gate_attr(Denied::Forbidden), "forbidden");
        assert!(gate_text(Denied::SignInRequired).0.starts_with("Sign in"));
    }

    #[test]
    fn hex_roundtrip() {
        let c = parse_hex_color("#e03131ff").unwrap();
        assert_eq!(c, Color([224, 49, 49, 255]));
        assert_eq!(color_to_hex(c), "#e03131ff");
        assert_eq!(parse_hex_color("#00000000"), Some(Color::TRANSPARENT));
        assert_eq!(parse_hex_color("nope"), None);
    }

    #[test]
    fn ink_matches_palette() {
        use crate::render::style::{LIGHT_INK, PALE_INK};
        assert_eq!(ink_for([224, 49, 49, 255]), PALE_INK.0);
        assert_eq!(ink_for([250, 176, 5, 255]), LIGHT_INK.0);
        assert_eq!(ink_for([77, 171, 247, 255]), LIGHT_INK.0);
        assert_eq!(ink_for([141, 90, 43, 255]), PALE_INK.0);
    }

    #[test]
    fn initials_and_zoom() {
        assert_eq!(initials("Curious Otter"), "CO");
        assert_eq!(initials("ada"), "AD");
        assert_eq!(initials("  "), "?");
        assert_eq!(zoom_label(1.0), "100%");
        assert_eq!(zoom_label(0.333), "33%");
    }

    #[test]
    fn style_fields_parse() {
        assert_eq!(style_field("width", "4"), Some(Field::StrokeWidth(4.0)));
        assert_eq!(style_field("opacity", "50"), Some(Field::Opacity(0.5)));
        assert_eq!(style_field("dash", "dotted"), Some(Field::StrokeStyle(StrokeStyle::Dotted)));
        assert_eq!(num_value(2.0), "2");
    }

    #[test]
    fn groups() {
        let g = style_groups(&[ElementKind::Text], false, false);
        assert!(g.contains(&"font") && !g.contains(&"fill") && !g.contains(&"width"));
        let g = style_groups(&[ElementKind::Rectangle], true, false);
        assert!(g.contains(&"fill") && g.contains(&"layers") && g.contains(&"font"));
        // The rectangle tool with nothing selected: no label to size yet.
        assert!(!style_groups(&[ElementKind::Rectangle], false, false).contains(&"font"));
        assert!(!style_groups(&[ElementKind::Arrow, ElementKind::Line], true, false).contains(&"font"));
        assert!(style_groups(&[ElementKind::Arrow], true, true).contains(&"font"), "a labelled arrow");
        assert!(!style_groups(&[ElementKind::Arrow], true, false).contains(&"font"));
    }

    #[test]
    fn unknown_shape_has_the_rectangle_panel_and_its_own_name() {
        for selected in [false, true] {
            assert_eq!(style_groups(&[ElementKind::Shape], selected, false), style_groups(&[ElementKind::Rectangle], selected, false));
        }
        assert_eq!(kind_label(ElementKind::Shape), "Shape");
    }
}

#[cfg(test)]
mod section_tests {
    #[test]
    fn a_class_preview_has_its_two_dividers() {
        let (_, stroked, _) = super::shape_icon(xtt_doc::shapes::get("uml.class").unwrap());
        for divider in ["M0 37L160 37", "M0 74L160 74"] {
            assert!(stroked.contains(divider), "{stroked}");
        }
    }
}
