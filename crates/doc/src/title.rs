//! Where a frame's title is: the part of it that selects the frame when it has no fill, and
//! that a double-click edits. The rest of a frame's inside acts as empty board.

use crate::geom::{ARROW_LABEL_LINE_HEIGHT as LINE_HEIGHT, label_box, text_width, wrap_words};
use crate::shapes::{self, Label};
use crate::{Element, Point};

/// The title area of the frame `el`: `(top_left, size)`, upright like its label. It is the
/// label as drawn, by estimate, or with no text one line's height where the text would
/// start, the label box wide. `None` for anything but a frame that takes a label.
///
/// This is the one place that decides it: a title band belongs here.
pub fn title_area(el: &Element) -> Option<(Point, Point)> {
    let def = shapes::of(el).filter(|d| d.frame)?;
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
