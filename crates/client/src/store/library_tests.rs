//! Hit testing library shapes by their outline.

use super::hit_element;
use xtt_doc::geom::{dist_to_polyline, dist_to_segment, point_in_polygon, rotate};
use xtt_doc::geom::{on_title_band, outside_label_area};
use xtt_doc::shapes::{self, Path, Rect, ShapeDef, testing};
use xtt_doc::{Color, Element, ElementId, ElementKind, Point, Transform};

const TOL: f32 = 3.0;

fn shape(def: &ShapeDef, rotation: f32) -> Element {
    let mut e = Element::new(ElementId::new(), ElementKind::Shape);
    e.shape = def.id.into();
    e.transform = Transform { x: 40.0, y: 30.0, w: def.width, h: def.height, rotation };
    e.stroke_width = 2.0;
    e
}

fn filled(mut e: Element) -> Element {
    e.fill_color = Color([1, 2, 3, 255]);
    e
}

fn p(x: f32, y: f32) -> Point {
    Point { x, y }
}

/// Distance from `q` to the nearest of `paths`, closing segments included.
fn dist(paths: &[Path], q: Point) -> f32 {
    paths
        .iter()
        .map(|path| {
            let closing = if path.closed {
                dist_to_segment(q, *path.points.last().unwrap(), path.points[0])
            } else {
                f32::INFINITY
            };
            dist_to_polyline(q, &path.points).min(closing)
        })
        .fold(f32::INFINITY, f32::min)
}

#[test]
fn every_outline_is_hit_within_reach_and_missed_beyond() {
    let reach = TOL + 1.0;
    for def in shapes::all().chain(testing::SHAPES).filter(|d| !d.outline.is_empty() && !d.unseen_outline) {
        for rotation in [0.0, std::f32::consts::FRAC_PI_6] {
            let e = shape(def, rotation);
            let full = filled(e.clone());
            let g = def.geometry(Rect { x: 0.0, y: 0.0, w: def.width, h: def.height }, 0.05).unwrap();
            let world = |q: Point| {
                rotate(p(q.x + e.transform.x, q.y + e.transform.y), e.center(), rotation)
            };
            for path in &g.outline {
                for i in 0..path.points.len() {
                    let (a, b) = (path.points[i], path.points[(i + 1) % path.points.len()]);
                    let len = (b.x - a.x).hypot(b.y - a.y);
                    if len < 0.5 {
                        continue;
                    }
                    let mid = p((a.x + b.x) / 2.0, (a.y + b.y) / 2.0);
                    let n = p((a.y - b.y) / len, (b.x - a.x) / len);
                    for side in [1.0, -1.0] {
                        // A heavy line reaches half a stroke further.
                        let extra = if def.heavy.is_empty() { 0.0 } else { e.stroke_width / 2.0 };
                        for (d, hit) in [(reach - 0.6, true), (reach + extra + 1.0, false)] {
                            let q = p(mid.x + n.x * d * side, mid.y + n.y * d * side);
                            let inside = g.outline.iter().chain(&g.details).any(|c| point_in_polygon(q, &c.points));
                            // Another outline or extra line may be nearer.
                            let other = dist(&g.outline, q).min(dist(&g.lines, q)).min(dist(&g.details, q))
                                // A gateway's marker is inside, clear of the outline.
                                .min(dist(&g.heavy, q) - e.stroke_width / 2.0);
                            if !hit && other <= reach + 0.3 {
                                continue;
                            }
                            let w = world(q);
                            // Title bands, a frame's title area (upright, so it may stick out of a turned
                            // shape) and label areas outside the outline are hit filled or not.
                            let titled = xtt_doc::title::title_area(&e).is_some_and(|(o, s)| {
                                (o.x..=o.x + s.x).contains(&w.x) && (o.y..=o.y + s.y).contains(&w.y)
                            });
                            let area = outside_label_area(&e)
                                .is_some_and(|(o, s)| (o.x..=o.x + s.x).contains(&w.x) && (o.y..=o.y + s.y).contains(&w.y));
                            if !hit && (area || titled || on_title_band(&e, w)) {
                                continue;
                            }
                            if hit || !inside {
                                assert_eq!(hit_element(&full, w, TOL), hit, "{} filled {q:?}", def.id);
                            } else {
                                assert!(hit_element(&full, w, TOL), "{} filled inside {q:?}", def.id);
                            }
                            // A detail is filled whether or not the shape is.
                            if !titled && !g.details.iter().any(|c| point_in_polygon(q, &c.points)) {
                                assert_eq!(hit_element(&e, w, TOL), hit, "{} unfilled {q:?}", def.id);
                            }
                        }
                    }
                }
            }
        }
    }
}

fn def(id: &str) -> &'static ShapeDef {
    shapes::get(id).unwrap()
}

#[test]
fn extra_lines_and_shared_edges_are_hit_when_unfilled() {
    // The predefined process's inner bar.
    let e = shape(def("flow.predefined"), 0.0);
    assert!(hit_element(&e, p(40.0 + 14.0 + 3.0, 70.0), TOL));
    assert!(!hit_element(&e, p(40.0 + 72.0, 70.0), TOL));
    // The edge the multi-document's front and middle sheets share, from either side.
    let m = shape(def("flow.multi-document"), 0.0);
    for dx in [-2.0, 2.0] {
        assert!(hit_element(&m, p(40.0 + 122.0 + dx, 30.0 + 40.0), TOL));
    }
    // Lines only: the whole box, away from the lines too, filled or not.
    let l = shape(def("test.lines"), 0.0);
    for q in [p(60.0, 40.0), p(48.0, 38.0)] {
        assert!(hit_element(&l, q, TOL) && hit_element(&filled(l.clone()), q, TOL));
    }
    assert!(!hit_element(&l, p(20.0, 38.0), TOL));
}

#[test]
fn empty_corners_do_not_select() {
    for id in ["flow.decision", "flow.terminator"] {
        let e = shape(def(id), 0.0);
        for e in [e.clone(), filled(e)] {
            assert!(!hit_element(&e, p(40.0 + 4.0, 30.0 + 4.0), TOL), "{id}");
        }
    }
}

#[test]
fn a_labelled_shape_is_hit_in_its_label_box() {
    let mut e = shape(def("flow.process"), 0.0);
    let centre = p(40.0 + 72.0, 30.0 + 40.0);
    assert!(!hit_element(&e, centre, TOL));
    e.text = "x".into();
    assert!(hit_element(&e, centre, TOL));
    // A label below the shape selects it too.
    let mut b = shape(def("test.below"), 0.0);
    b.text = "x".into();
    assert!(hit_element(&b, p(40.0 + 40.0, 30.0 + 60.0 + 15.0), TOL));
}

#[test]
fn unknown_and_empty_ids_are_rectangles() {
    for id in ["test.unknown", ""] {
        let mut e = shape(def("flow.decision"), 0.0);
        e.shape = id.into();
        assert!(hit_element(&e, p(41.0, 31.0), TOL), "the corner");
        let (o, s) = xtt_doc::geom::label_box(&e).unwrap();
        assert_eq!((o.x, o.y, s.x, s.y), (49.0, 39.0, 144.0 - 18.0, 96.0 - 18.0));
    }
}
