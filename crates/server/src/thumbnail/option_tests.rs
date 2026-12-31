//! Catalogue options in a thumbnail: left-aligned labels, one-line bands and heavy lines.

use super::render;
use xtt_doc::{Element, ElementId, ElementKind, Transform};

fn shape(id: &str, w: f32, h: f32, text: &str) -> Element {
    let mut e = Element::new(ElementId::new(), ElementKind::Shape);
    e.shape = id.into();
    e.transform = Transform { x: 0.0, y: 0.0, w, h, rotation: 0.0 };
    e.stroke_width = 2.0;
    e.text = text.into();
    e
}

#[test]
fn a_left_aligned_label_is_on_the_left() {
    let e = shape("test.checkbox", 360.0, 44.0, "Remember me");
    let svg = render(std::slice::from_ref(&e)).unwrap();
    let (o, _) = xtt_doc::geom::label_box(&e).unwrap();
    assert!(!svg.contains("text-anchor"), "{svg}");
    assert!(svg.contains(&format!(r#"<tspan x="{}""#, o.x)), "{svg}");
}

#[test]
fn a_fixed_band_holds_one_line_cut_at_its_end() {
    let long = "a title much longer than its band\nand on a second line";
    let svg = render(&[shape("test.title", 320.0, 200.0, long)]).unwrap();
    assert_eq!(svg.matches("<tspan").count(), 1, "{svg}");
    assert!(svg.contains(">a title much longer than its band and on a second line<"), "{svg}");
    // A viewport as wide as the band cuts it, and it starts at the band's beginning.
    assert!(svg.contains(r#"<svg x="9" "#) && svg.contains(r#"width="278""#), "{svg}");
    assert!(svg.contains(r#"overflow="hidden"><text"#) && !svg.contains("text-anchor"), "{svg}");
}

#[test]
fn a_heavy_line_is_twice_the_stroke_width() {
    for width in [4.0, 6.0] {
        let mut e = shape("test.heavy", 320.0, 200.0, "");
        e.stroke_width = width;
        let svg = render(&[e]).unwrap();
        assert!(svg.contains(&format!(r#"stroke-width="{}""#, width * 2.0)), "{svg}");
        assert!(!svg.contains(&format!(r#"stroke-width="{width}""#)), "{svg}");
    }
}
