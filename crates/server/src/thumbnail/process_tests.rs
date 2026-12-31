//! The "Process and wireframe" shapes in a thumbnail.

use super::render;
use xtt_doc::shapes::{self, Label, ShapeDef};
use xtt_doc::{Element, ElementId, ElementKind, Transform};

fn placed(d: &ShapeDef, text: &str) -> Element {
    let mut e = Element::new(ElementId::new(), ElementKind::Shape);
    e.shape = d.id.into();
    e.transform = Transform { x: 100.0, y: 100.0, w: d.width, h: d.height, rotation: 0.0 };
    e.stroke_width = 2.0;
    e.font_size = 20.0;
    e.text = text.into();
    e
}

/// The number after `attr="` in `s`.
fn number(s: &str, attr: &str) -> f32 {
    let at = s.find(&format!(" {attr}=\"")).unwrap() + attr.len() + 3;
    s[at..].split('"').next().unwrap().parse().unwrap()
}

#[test]
fn every_entry_draws_with_its_text_where_the_board_puts_it() {
    for d in shapes::PACKS.iter().find(|p| p.id == "bp").unwrap().shapes {
        let text = if d.starting_text.is_empty() { "Label" } else { d.starting_text };
        let svg = render(&[placed(d, text)]).unwrap();
        assert!(svg.contains("<path d="), "{}", d.id);
        for line in text.split('\n').filter(|l| *l != "---") {
            assert!(svg.contains(&format!(">{line}<")), "{}: {line}: {svg}", d.id);
        }
        if d.label_turned {
            assert!(svg.contains("translate(100 ") && svg.contains("rotate(-90)"), "{}: {svg}", d.id);
        }
        if d.label == Label::Below {
            let text = &svg[svg.find("<text").unwrap()..];
            let y = if text.contains("<tspan") { number(&text[text.find("<tspan").unwrap()..], "y") } else { number(text, "y") };
            assert!(y > 100.0 + d.height, "{}: {svg}", d.id);
        }
        if !d.heavy.is_empty() {
            let widths: Vec<f32> = svg.match_indices(" stroke-width=").map(|(i, _)| number(&svg[i..], "stroke-width")).collect();
            let most = widths.iter().copied().fold(0.0, f32::max);
            assert!(most >= 3.9, "{}: {widths:?}", d.id);
        }
    }
}

#[test]
fn a_grids_columns_and_an_inputs_lines_are_cut_to_their_areas() {
    let svg = render(&[placed(shapes::get("bp.table").unwrap(), "Name\nQty\n£")]).unwrap();
    for x in ["110", "186", "262"] {
        assert!(svg.contains(&format!(r#"<svg x="{x}" y="100" width="56" height="32""#)), "{svg}");
    }
    let svg = render(&[placed(shapes::get("bp.input").unwrap(), "Email\nyou@example.com\nkept")]).unwrap();
    assert!(svg.contains(r#"<svg x="100" y="100" width="216" height="28""#), "{svg}");
    assert!(svg.contains(r#"<svg x="119" y="128" width="189" height="44""#), "{svg}");
    assert!(!svg.contains("kept"), "{svg}");
}

#[test]
fn a_turned_grids_columns_are_turned_once() {
    let mut e = placed(shapes::get("bp.table").unwrap(), "Name\nQty");
    e.transform.rotation = 0.5;
    let svg = render(&[e]).unwrap();
    // Down the middle of the unturned box: the shape's group does the turning.
    assert!(svg.contains("M214 100L214 204"), "{svg}");
}
