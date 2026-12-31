//! Where a shape's title is, for the shapes only edited there: frames and shapes with a title
//! band. It selects the shape when it has no fill, and a double-click on it edits it; a
//! double-click elsewhere inside acts as on empty board.

use crate::geom::{ARROW_LABEL_LINE_HEIGHT as LINE_HEIGHT, label_box, on_title_band, text_width, wrap_words};
use crate::shapes::{self, Band, Label};
use crate::{Element, Point};

/// The title area of `el`: `(top_left, size)`, upright like its label. With a title band it is
/// the band's label box. Otherwise, for a frame, it is the label as drawn, by estimate, or
/// with no text one line's height where the text would start, the label box wide. `None` for
/// any other element, and for one that takes no label. Also `None` for a turned title band,
/// which is not upright: it is hit where [`on_title_band`] says.
pub fn title_area(el: &Element) -> Option<(Point, Point)> {
    let def = shapes::of(el).filter(|d| d.frame || d.band == Band::Title)?;
    if def.label_turned {
        return None;
    }
    if def.band == Band::Title {
        return label_box(el);
    }
    let (o, s) = label_box(el)?;
    let fs = el.font_size.max(0.1);
    let mut size = Point { x: s.x, y: fs * LINE_HEIGHT };
    if !el.text.is_empty() {
        let lines = wrap_words(&el.text, s.x / fs);
        let widest = lines.iter().map(|l| text_width(l)).fold(0.0, f32::max) * fs;
        // A text of spaces only is as wide as an empty one.
        if widest > 0.0 {
            size.x = widest.min(s.x);
        }
        size.y *= lines.len() as f32;
    }
    // As the renderer places it.
    let origin = match def.label {
        Label::TopLeft(_) => o,
        Label::Below => Point { x: o.x + (s.x - size.x) / 2.0, y: o.y },
        _ => Point { x: o.x + (s.x - size.x) / 2.0, y: o.y + (s.y - size.y) / 2.0 },
    };
    Some((origin, size))
}

/// Whether world point `p` is on the title of `el`: `None` unless `el` is a shape edited only
/// there. A title band counts where it is, turned with the shape, and where its title is drawn.
pub fn on_title(el: &Element, p: Point) -> Option<bool> {
    let def = shapes::of(el).filter(|d| d.frame || d.band == Band::Title)?;
    let band = def.band == Band::Title;
    // An empty band is only where the band is.
    let area = title_area(el).filter(|_| !band || !el.text.is_empty());
    let drawn = area.is_some_and(|(o, s)| (o.x..=o.x + s.x).contains(&p.x) && (o.y..=o.y + s.y).contains(&p.y));
    Some(drawn || on_title_band(el, p))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ElementId, ElementKind, Transform};

    fn frame(text: &str) -> Element {
        let mut e = Element::new(ElementId::new(), ElementKind::Shape);
        e.shape = "test.frame".into();
        e.transform = Transform { x: 0.0, y: 0.0, w: 400.0, h: 300.0, rotation: 0.0 };
        e.font_size = 20.0;
        e.text = text.into();
        e
    }

    #[test]
    fn a_frames_title_is_its_drawn_text_or_one_line() {
        let empty = frame("");
        let (o, s) = label_box(&empty).unwrap();
        assert_eq!(title_area(&empty), Some((o, Point { x: s.x, y: 25.0 })));
        let (at, one) = title_area(&frame("Zone")).unwrap();
        assert!(at == o && one.x > 20.0 && one.x < 80.0 && one.y == 25.0, "{one:?}");
        let (_, two) = title_area(&frame("Zone\nprivate subnet")).unwrap();
        assert!(two.x > one.x && two.y == 50.0, "{two:?}");

        let mut other = frame("Zone");
        other.shape = "flow.process".into();
        assert_eq!(title_area(&other), None);
    }
}
