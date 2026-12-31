//! Where a library shape puts text that isn't one upright block: a title turned along its
//! band. The board, thumbnails and hit testing all read it from here.

use crate::geom::{LABEL_PADDING, rotate};
use crate::shapes::{self, Rect};
use crate::{Element, Point};
use std::f32::consts::FRAC_PI_2;

/// The frame of a turned title, in board space. A point `u` along the title and `v` down from
/// the top of its letters is `origin + u * (cos, sin) + v * (-sin, cos)` of `angle`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TurnedTitle {
    /// Where the title starts: the band's outer side, at its bottom end less the padding.
    pub origin: Point,
    /// A quarter turn back from the shape's rotation, so the title reads from bottom to top.
    pub angle: f32,
    /// How long the title may be: it is cut off here.
    pub length: f32,
    /// The band's thickness.
    pub thickness: f32,
}

impl TurnedTitle {
    pub fn point(&self, u: f32, v: f32) -> Point {
        let (s, c) = self.angle.sin_cos();
        Point { x: self.origin.x + u * c - v * s, y: self.origin.y + u * s + v * c }
    }
}

/// The turned title of `el`: `None` unless its entry is marked
/// [`shapes::ShapeDef::label_turned`], or for a box that isn't finite.
pub fn turned_title(el: &Element) -> Option<TurnedTitle> {
    let def = shapes::of(el).filter(|d| d.label_turned)?;
    let area = def.label_area(Rect::from(&el.transform))?;
    let pad = LABEL_PADDING + el.stroke_width.max(0.0) / 2.0;
    let rotation = el.transform.rotation;
    let origin = rotate(Point { x: area.x, y: area.y + area.h - pad }, el.center(), rotation);
    let length = (area.h - 2.0 * pad).max(1.0);
    [origin.x, origin.y, rotation].iter().all(|v| v.is_finite()).then_some(TurnedTitle {
        origin,
        angle: rotation - FRAC_PI_2,
        length,
        thickness: area.w,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::{label_box, on_title_band};
    use crate::{ElementId, ElementKind, Transform};

    fn turned(h: f32, rotation: f32) -> Element {
        let mut e = Element::new(ElementId::new(), ElementKind::Shape);
        e.shape = "test.turned".into();
        e.transform = Transform { x: 100.0, y: 100.0, w: 200.0, h, rotation };
        e.stroke_width = 2.0;
        e
    }

    fn close(a: Point, x: f32, y: f32) -> bool {
        (a.x - x).abs() < 1e-3 && (a.y - y).abs() < 1e-3
    }

    #[test]
    fn the_title_area_is_44_wide_and_as_long_as_the_shape() {
        for (w, h) in [(200.0, 100.0), (900.0, 400.0)] {
            let mut e = turned(h, 0.0);
            e.transform.w = w;
            let area = shapes::of(&e).unwrap().title_band(Rect::from(&e.transform)).unwrap();
            assert_eq!(area, Rect { x: 100.0, y: 100.0, w: 44.0, h });
            // The editor's box: upright, centred on the band, as long as it less the padding.
            let (o, s) = label_box(&e).unwrap();
            assert_eq!(s, Point { x: h - 18.0, y: 44.0 });
            assert!(close(Point { x: o.x + s.x / 2.0, y: o.y + s.y / 2.0 }, 122.0, 100.0 + h / 2.0));
            let t = turned_title(&e).unwrap();
            assert_eq!((t.length, t.thickness), (h - 18.0, 44.0));
            // Up the band from its bottom, its letters' down towards the shape.
            assert!(close(t.point(0.0, 0.0), 100.0, 100.0 + h - 9.0));
            assert!(close(t.point(t.length, 44.0), 144.0, 109.0));
        }
    }

    #[test]
    fn the_title_turns_with_its_shape() {
        for degrees in [30.0f32, 180.0] {
            let e = turned(100.0, degrees.to_radians());
            let t = turned_title(&e).unwrap();
            for (u, v) in [(0.0, 0.0), (t.length, 0.0), (t.length, 44.0), (0.0, 44.0)] {
                assert!(on_title_band(&e, t.point(u * 0.999 + 0.01, v * 0.999 + 0.01)), "{degrees} {u} {v}");
            }
        }
        assert!(turned_title(&{
            let mut e = turned(100.0, 0.0);
            e.shape = "test.title".into();
            e
        })
        .is_none());
    }
}
