//! Pure formatting/parsing helpers for the DOM shell (unit-tested natively).

use crate::net::{ConnState, Denied};
use crate::tools::Tool;
use xtt_doc::{Arrowheads, Color, ElementKind, Field, StrokeStyle};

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
        Denied::SignInRequired => {
            ("Sign in to view this board", "This board is private. Sign in with an account that has access.")
        }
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
        "arrowheads" => Field::Arrowheads(match value {
            "none" => Arrowheads::NONE,
            "start" => Arrowheads::START,
            "end" => Arrowheads::END,
            "both" => Arrowheads::BOTH,
            _ => return None,
        }),
        _ => return None,
    })
}

/// `data-value` of the arrowheads segment showing `a`.
pub fn arrowheads_value(a: Arrowheads) -> &'static str {
    match a {
        Arrowheads::NONE => "none",
        Arrowheads::START => "start",
        Arrowheads::BOTH => "both",
        _ => "end",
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
/// text/sticky and selected shapes, for their label; `fill` not for line/arrow/pen/text). `layers`/`actions` need a selection, and
/// so does `arrowheads` (selected arrows; the arrow tool's variant decides new arrows' heads).
pub fn style_groups(kinds: &[ElementKind], has_selection: bool) -> Vec<&'static str> {
    let mut g = Vec::new();
    let all = |f: fn(ElementKind) -> bool| !kinds.is_empty() && kinds.iter().all(|k| f(*k));
    let any = |f: fn(ElementKind) -> bool| kinds.iter().any(|k| f(*k));
    let stickies_only = all(|k| k == ElementKind::Sticky);
    if !stickies_only {
        g.push("stroke");
    }
    if any(|k| {
        matches!(
            k,
            ElementKind::Rectangle
                | ElementKind::RoundedRectangle
                | ElementKind::Ellipse
                | ElementKind::Diamond
                | ElementKind::Sticky
        )
    }) {
        g.push("fill");
    }
    if any(|k| !matches!(k, ElementKind::Text | ElementKind::Sticky)) {
        g.push("width");
        g.push("dash");
    }
    if has_selection && any(|k| k == ElementKind::Arrow) {
        g.push("arrowheads");
    }
    // Selected shapes size their label (drawing a shape doesn't need the control).
    if any(|k| matches!(k, ElementKind::Text | ElementKind::Sticky)) || (has_selection && any(ElementKind::has_label)) {
        g.push("font");
    }
    g.push("opacity");
    if has_selection {
        g.push("layers");
        g.push("actions");
    }
    g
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

pub fn kind_label(k: ElementKind) -> &'static str {
    match k {
        ElementKind::Rectangle => "Rectangle",
        ElementKind::RoundedRectangle => "Rounded rectangle",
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
    fn arrowheads_style() {
        for (v, a) in [
            ("none", Arrowheads::NONE),
            ("start", Arrowheads::START),
            ("end", Arrowheads::END),
            ("both", Arrowheads::BOTH),
        ] {
            assert_eq!(style_field("arrowheads", v), Some(Field::Arrowheads(a)));
            assert_eq!(arrowheads_value(a), v);
        }
        assert_eq!(style_field("arrowheads", "left"), None);
        // Only for selected arrows: not for the tool alone, nor for other kinds.
        assert!(style_groups(&[ElementKind::Arrow], true).contains(&"arrowheads"));
        assert!(style_groups(&[ElementKind::Rectangle, ElementKind::Arrow], true).contains(&"arrowheads"));
        assert!(!style_groups(&[ElementKind::Arrow], false).contains(&"arrowheads"));
        assert!(!style_groups(&[ElementKind::Line], true).contains(&"arrowheads"));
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
        let g = style_groups(&[ElementKind::Text], false);
        assert!(g.contains(&"font") && !g.contains(&"fill") && !g.contains(&"width"));
        let g = style_groups(&[ElementKind::Rectangle], true);
        assert!(g.contains(&"fill") && g.contains(&"layers") && g.contains(&"font"));
        // The rectangle tool with nothing selected: no label to size yet.
        assert!(!style_groups(&[ElementKind::Rectangle], false).contains(&"font"));
        assert!(!style_groups(&[ElementKind::Arrow, ElementKind::Line], true).contains(&"font"));
        // Stickies have no stroke, width or dash; nothing selected: no layers/actions.
        assert_eq!(style_groups(&[ElementKind::Sticky], false), vec!["fill", "font", "opacity"]);
        assert_eq!(style_groups(&[], false), vec!["stroke", "opacity"]);
    }

    #[test]
    fn colors_parse_and_print() {
        assert_eq!(parse_hex_color("#e03131"), Some(Color([224, 49, 49, 255])), "#rrggbb is opaque");
        for bad in ["#e0313", "#e03131f", "e03131ff", "#gg3131", "#e03131zz", "#é03131"] {
            assert_eq!(parse_hex_color(bad), None, "{bad}");
        }
        assert_eq!(css_rgba([255, 0, 10, 128]), "rgba(255,0,10,0.502)");
        assert_eq!(css_rgba([0, 0, 0, 255]), "rgba(0,0,0,1.000)");
    }

    #[test]
    fn labels_for_every_tool_and_kind() {
        use crate::tools::Tool;
        for t in Tool::ALL {
            assert!(tool_activity(Some(t.name())).is_some_and(|a| !a.is_empty()), "{t:?}");
            assert!(!tool_label(t).is_empty());
        }
        assert_eq!(tool_activity(None), None);
        assert_eq!(tool_activity(Some("lasso")), None);
        assert_eq!(tool_label(Tool::Pen), "pen");
        let kinds: Vec<ElementKind> = Tool::ALL.into_iter().filter_map(tool_kind).collect();
        assert_eq!(kinds.len(), 10, "every drawing tool, not select/hand/eraser");
        assert_eq!((tool_kind(Tool::Select), tool_kind(Tool::Hand), tool_kind(Tool::Eraser)), (None, None, None));
        for k in [
            ElementKind::Rectangle,
            ElementKind::RoundedRectangle,
            ElementKind::Ellipse,
            ElementKind::Diamond,
            ElementKind::Line,
            ElementKind::Arrow,
            ElementKind::Freehand,
            ElementKind::Text,
            ElementKind::Sticky,
        ] {
            assert!(kind_label(k).chars().next().is_some_and(char::is_uppercase), "{k:?}");
        }
        assert_eq!(kind_label(ElementKind::Freehand), "Drawing");
    }

    #[test]
    fn connection_and_gate_states() {
        assert_eq!(conn_state_attr(ConnState::Online, false), "online");
        assert_eq!(conn_state_attr(ConnState::Connecting, true), "reconnecting");
        assert_eq!(conn_state_attr(ConnState::Connecting, false), "connecting");
        assert_eq!(conn_state_attr(ConnState::Offline, true), "offline");
        assert!(gate_text(Denied::Forbidden).0.contains("access"));
    }

    #[test]
    fn every_style_field_parses_and_prints_back() {
        let c = Color([1, 2, 3, 4]);
        assert_eq!(style_field("stroke", "#01020304"), Some(Field::StrokeColor(c)));
        assert_eq!(style_field("fill", "#01020304"), Some(Field::FillColor(c)));
        assert_eq!(style_field("font", "28"), Some(Field::FontSize(28.0)));
        assert_eq!(style_field("opacity", "250"), Some(Field::Opacity(1.0)), "clamped");
        for s in [StrokeStyle::Solid, StrokeStyle::Dashed, StrokeStyle::Dotted] {
            assert_eq!(style_field("dash", dash_value(s)), Some(Field::StrokeStyle(s)));
        }
        let bad = [("dash", "wavy"), ("width", "x"), ("font", ""), ("opacity", "x"), ("stroke", "red"), ("blur", "1")];
        for (style, value) in bad {
            assert_eq!(style_field(style, value), None, "{style}={value}");
        }
        assert_eq!(num_value(2.5), "2.5");
    }

    use proptest::prelude::*;

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(64))]

        #[test]
        fn hex_round_trips(c in any::<[u8; 4]>()) {
            let hex = color_to_hex(Color(c));
            prop_assert_eq!(parse_hex_color(&hex), Some(Color(c)));
            prop_assert_eq!(parse_hex_color(&hex[..7]), Some(Color([c[0], c[1], c[2], 255])));
            prop_assert_eq!(&hex, &hex.to_lowercase());
        }

        /// `num_value` prints what `style_field` parses back (the swatch `data-value`s).
        #[test]
        fn numbers_print_and_parse_back(v in 0f32..500.0, whole in 0i32..500) {
            let Some(Field::StrokeWidth(w)) = style_field("width", &num_value(v)) else { panic!() };
            prop_assert!((w - v).abs() < 1e-3);
            prop_assert_eq!(num_value(whole as f32), whole.to_string());
        }

        #[test]
        fn zoom_label_is_a_rounded_percentage(z in 0.1f32..30.0) {
            let l = zoom_label(z);
            let n: i32 = l.strip_suffix('%').unwrap().parse().unwrap();
            prop_assert!((n as f32 - z * 100.0).abs() <= 0.5 + 1e-3);
        }

        /// The `next` query value decodes back to the path and needs no further escaping.
        #[test]
        fn login_href_percent_encodes(next in "\\PC{0,24}") {
            let href = login_href(&next);
            let q = href.strip_prefix("/login?next=").unwrap();
            prop_assert!(q.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.~/%".contains(&b)), "{q}");
            let mut bytes = Vec::new();
            let mut it = q.bytes();
            while let Some(b) = it.next() {
                if b == b'%' {
                    let hex = [it.next().unwrap(), it.next().unwrap()];
                    bytes.push(u8::from_str_radix(std::str::from_utf8(&hex).unwrap(), 16).unwrap());
                } else {
                    bytes.push(b);
                }
            }
            prop_assert_eq!(String::from_utf8(bytes).unwrap(), next);
        }

        #[test]
        fn initials_are_one_or_two_upper_chars(name in "[a-zA-Z ]{0,30}") {
            let i = initials(&name);
            if name.trim().is_empty() {
                prop_assert_eq!(i, "?");
            } else {
                prop_assert!((1..=2).contains(&i.chars().count()));
                prop_assert_eq!(&i, &i.to_uppercase());
            }
        }
    }
}
