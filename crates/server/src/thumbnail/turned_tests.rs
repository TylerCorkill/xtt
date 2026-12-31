//! A turned title in a thumbnail.

use super::render;
use xtt_doc::{Element, ElementId, ElementKind, Transform};

fn pool(rotation: f32, text: &str) -> Element {
    let mut e = Element::new(ElementId::new(), ElementKind::Shape);
    e.shape = "test.turned".into();
    e.transform = Transform { x: 0.0, y: 0.0, w: 400.0, h: 200.0, rotation };
    e.stroke_width = 2.0;
    e.font_size = 20.0;
    e.text = text.into();
    e
}

#[test]
fn a_turned_title_reads_up_its_band_and_is_cut_to_it() {
    let svg = render(&[pool(0.0, "Sales")]).unwrap();
    // From the band's bottom, less the padding, a quarter turn back.
    assert!(svg.contains(r#"<g transform="translate(0 191) rotate(-90)"><svg width="182" height="44" overflow="hidden">"#), "{svg}");
    assert!(svg.contains(r#"<text x="91" "#) && svg.contains(r#"text-anchor="middle""#), "{svg}");
    assert!(svg.contains(">Sales</text></svg></g>"), "{svg}");

    let long = "a title much longer than its band\nand on a second line";
    let svg = render(&[pool(std::f32::consts::PI, long)]).unwrap();
    assert!(svg.contains("rotate(90)"), "{svg}");
    // It starts at the band's beginning, line breaks drawn as spaces.
    assert!(svg.contains(r#"<text x="0" "#) && !svg.contains("text-anchor"), "{svg}");
    assert!(svg.contains(">a title much longer than its band and on a second line<"), "{svg}");

    assert!(!render(&[pool(0.0, "")]).unwrap().contains("<text"));
}
