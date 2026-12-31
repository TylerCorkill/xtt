use super::testing::SHAPES as TEST_SHAPES;
use super::*;
use crate::geom::{dist_to_segment, point_in_polygon};
use crate::{ElementId, Point, validate};

/// The released shapes and the test-only ones.
fn every() -> impl Iterator<Item = &'static ShapeDef> {
    all().chain(TEST_SHAPES)
}

fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect { x, y, w, h }
}

fn p(x: f32, y: f32) -> Point {
    Point { x, y }
}

fn distance_to(path: &Path, q: Point) -> f32 {
    let n = path.points.len();
    let segments = if path.closed { n } else { n - 1 };
    (0..segments).map(|i| dist_to_segment(q, path.points[i], path.points[(i + 1) % n])).fold(f32::INFINITY, f32::min)
}

#[test]
fn entries_are_well_formed() {
    let mut ids = std::collections::HashSet::new();
    for s in every() {
        assert!(!s.id.is_empty() && ids.insert(s.id), "{}", s.id);
        assert_eq!(validate::shape_id(s.id), Ok(()), "{}", s.id);
        assert!(!s.name.is_empty(), "{}", s.id);
        assert!(s.width > 0.0 && s.height > 0.0 && s.width.is_finite() && s.height.is_finite(), "{}", s.id);
        assert!(!s.outline.is_empty() || !s.lines.is_empty() || !s.heavy.is_empty(), "{}", s.id);
        for segs in [s.outline, s.edges.unwrap_or(&[]), s.lines, s.heavy, s.details] {
            assert!(segs.first().is_none_or(|f| matches!(f, Seg::Move(..))), "{}", s.id);
            for seg in segs {
                let finite = match *seg {
                    Seg::Move(x, y) | Seg::Line(x, y) => [x, y].iter().all(|v| v.is_finite()),
                    Seg::Cubic(a, b, c, d, e, f) => [a, b, c, d, e, f].iter().all(|v| v.is_finite()),
                    Seg::Arc(rx, ry, _, _, x, y) => [rx, ry, x, y].iter().all(|v| v.is_finite()),
                    Seg::Close => true,
                };
                assert!(finite, "{}", s.id);
            }
        }
        assert!(s.pins.iter().all(|p| p.x.is_finite() && p.y.is_finite()), "{}", s.id);
        for (spans, size) in [(s.fixed_x, s.width), (s.fixed_y, s.height)] {
            assert!(spans.iter().all(|&(a, b)| 0.0 <= a && a < b && b <= size), "{}", s.id);
            assert!(spans.windows(2).all(|w| w[0].1 <= w[1].0), "{}", s.id);
        }
        // A band has an area that keeps its size across the line.
        if matches!(s.band, Band::Fixed | Band::Title) {
            let (Label::Centred(a) | Label::TopLeft(a)) = s.label else { panic!("{}", s.id) };
            let kept = |spans: &[(f32, f32)], from: f32, to: f32| spans.iter().any(|&(x, y)| x <= from && to <= y);
            assert!(kept(s.fixed_y, a.y, a.y + a.h) || kept(s.fixed_x, a.x, a.x + a.w), "{}", s.id);
        }
        if let Label::Centred(a) | Label::TopLeft(a) = s.label {
            assert!([a.x, a.y, a.w, a.h].iter().all(|v| v.is_finite()) && a.w > 0.0 && a.h > 0.0, "{}", s.id);
        }
    }
    for pack in PACKS {
        assert!(pack.shapes.iter().all(|s| s.id.strip_prefix(pack.id).is_some_and(|r| r.starts_with('.'))));
    }
}

#[test]
fn everything_stays_in_place_at_any_size() {
    for s in every() {
        for (w, h) in [(s.width, s.height), (4000.0, 20.0), (20.0, 4000.0), (1.0, 1.0)] {
            let bx = rect(30.0, -50.0, w, h);
            let tol = 0.1f32.min(w.min(h) / 100.0);
            let eps = tol + 0.01;
            let g = s.geometry(bx, tol).unwrap();
            let inside =
                |q: Point| q.x >= bx.x - eps && q.x <= bx.x + w + eps && q.y >= bx.y - eps && q.y <= bx.y + h + eps;
            for path in g.outline.iter().chain(&g.details) {
                assert!(path.closed && path.points.len() >= 3, "{} {w}x{h}", s.id);
            }
            let paths = g.outline.iter().chain(&g.lines).chain(&g.heavy).chain(&g.details);
            let paths = paths.chain(g.edges.iter().flatten());
            for q in paths.flat_map(|p| &p.points) {
                assert!(q.x.is_finite() && q.y.is_finite() && inside(*q), "{} {w}x{h} {q:?}", s.id);
            }
            match (s.label, s.label_area(bx)) {
                (Label::None, a) => assert!(a.is_none(), "{}", s.id),
                (Label::Below, Some(a)) => {
                    assert_eq!((a.w, a.y, a.x + a.w / 2.0), (LABEL_BELOW_WIDTH, bx.y + h, bx.x + w / 2.0));
                }
                (_, Some(a)) => assert!(inside(p(a.x, a.y)) && inside(p(a.x + a.w, a.y + a.h)), "{} {a:?}", s.id),
                (_, None) => panic!("{} has no label area", s.id),
            }
            for a in s.attachments(bx) {
                let near =
                    g.outline.iter().chain(&g.lines).chain(&g.heavy).map(|p| distance_to(p, a.point)).fold(f32::INFINITY, f32::min);
                assert!(near <= eps, "{} {w}x{h} {a:?} is {near} off", s.id);
            }
        }
    }
}

#[test]
fn label_areas_less_the_inset_are_inside_the_outline() {
    for s in every().filter(|s| !s.label_outside_outline && !s.outline.is_empty()) {
        let (Label::Centred(a) | Label::TopLeft(a)) = s.label else { continue };
        let g = s.geometry(rect(0.0, 0.0, s.width, s.height), 0.05).unwrap();
        // 8 padding and half a 2-unit stroke.
        let (x0, y0, x1, y1) = (a.x + 9.0, a.y + 9.0, a.x + a.w - 9.0, a.y + a.h - 9.0);
        for i in 0..=20 {
            let t = i as f32 / 20.0;
            let (x, y) = (x0 + (x1 - x0) * t, y0 + (y1 - y0) * t);
            for q in [p(x, y0), p(x, y1), p(x0, y), p(x1, y)] {
                assert!(g.outline.iter().any(|c| point_in_polygon(q, &c.points)), "{} {q:?}", s.id);
            }
        }
    }
}

#[test]
fn flowchart_matches_the_ticket() {
    let expected = [
        ("flow.process", "Process", (144.0, 80.0), (0.0, 0.0, 144.0, 80.0)),
        ("flow.decision", "Decision", (144.0, 96.0), (28.8, 28.8, 86.4, 38.4)),
        ("flow.terminator", "Terminator", (144.0, 56.0), (14.0, 0.0, 116.0, 56.0)),
        ("flow.data", "Data", (144.0, 76.0), (24.0, 0.0, 96.0, 76.0)),
        ("flow.document", "Document", (144.0, 84.0), (0.0, 0.0, 144.0, 68.0)),
        ("flow.multi-document", "Multi-document", (144.0, 92.0), (0.0, 16.0, 122.0, 56.0)),
        ("flow.database", "Database", (104.0, 100.0), (6.0, 30.0, 92.0, 58.0)),
        ("flow.predefined", "Predefined process", (144.0, 80.0), (14.0, 0.0, 116.0, 80.0)),
        ("flow.manual-input", "Manual input", (144.0, 80.0), (0.0, 20.0, 144.0, 60.0)),
        ("flow.manual-operation", "Manual operation", (144.0, 76.0), (26.0, 0.0, 92.0, 76.0)),
        ("flow.preparation", "Preparation", (144.0, 76.0), (24.0, 0.0, 96.0, 76.0)),
        ("flow.delay", "Delay", (144.0, 76.0), (0.0, 0.0, 134.0, 76.0)),
    ];
    let first = &flowchart_pack().shapes[..expected.len()];
    assert_eq!(first.iter().map(|s| s.id).collect::<Vec<_>>(), expected.map(|e| e.0));
    for (id, name, size, (x, y, w, h)) in expected {
        let s = get(id).unwrap();
        assert_eq!((s.name, (s.width, s.height)), (name, size));
        assert_eq!(s.label, Label::Centred(rect(x, y, w, h)), "{id}");
        let sides: Vec<Side> = s.pins.iter().map(|p| p.side).collect();
        assert_eq!(sides, [Side::Top, Side::Right, Side::Bottom, Side::Left], "{id}");
        assert!(s.edges.is_none() && s.details.is_empty() && !s.no_fill && !s.dashed, "{id}");
        assert!(!s.label_outside_outline && !s.pins_only && !s.own_label_sizing, "{id}");
    }
    let multi = get("flow.multi-document").unwrap();
    assert_eq!((multi.pins[2].x, multi.pins[2].y), (61.0, 80.0));
    assert_eq!(multi.geometry(rect(0.0, 0.0, 144.0, 92.0), 0.1).unwrap().outline.len(), 3);
}

fn flowchart_pack() -> &'static Pack {
    PACKS.iter().find(|p| p.id == "flow").unwrap()
}

#[test]
fn the_flowchart_pack_is_the_mocks_24() {
    let ids = [
        "process", "decision", "terminator", "data", "document", "multi-document", "database", "predefined",
        "manual-input", "manual-operation", "preparation", "delay", "display", "stored-data",
        "internal-storage", "connector", "off-page", "merge", "sort", "collate", "summing-junction", "or",
        "card", "note",
    ];
    let found: Vec<&str> = flowchart_pack().shapes.iter().map(|s| s.id).collect();
    assert_eq!(found, ids.map(|id| format!("flow.{id}")));
    assert!(flowchart_pack().shapes.iter().all(|s| s.label != Label::None));
}

#[test]
fn every_entry_has_a_name_and_search_words() {
    for s in all() {
        let words: Vec<&str> = s.words.split_whitespace().collect();
        assert!(!s.name.is_empty() && !words.is_empty(), "{}", s.id);
        assert_eq!(s.words, words.join(" ").to_lowercase(), "{}", s.id);
    }
}

#[test]
fn the_second_twelve_label_areas_are_inside_the_outline_and_clear_of_lines() {
    // Inner lines may cross the label on these.
    let crossed = ["flow.merge", "flow.sort", "flow.collate", "flow.summing-junction", "flow.or"];
    for s in &flowchart_pack().shapes[12..] {
        let Label::Centred(a) = s.label else { panic!("{}", s.id) };
        let g = s.geometry(rect(0.0, 0.0, s.width, s.height), 0.01).unwrap();
        for i in 0..=100 {
            let t = i as f32 / 100.0;
            let (x, y) = (a.x + a.w * t, a.y + a.h * t);
            for q in [p(x, a.y), p(x, a.y + a.h), p(a.x, y), p(a.x + a.w, y)] {
                let inside = g.outline.iter().any(|c| point_in_polygon(q, &c.points) || distance_to(c, q) <= 0.02);
                assert!(inside, "{} {q:?}", s.id);
            }
        }
        if crossed.contains(&s.id) {
            continue;
        }
        for w in g.lines.iter().flat_map(|l| l.points.windows(2)) {
            for i in 0..=100 {
                let t = i as f32 / 100.0;
                let q = p(w[0].x + (w[1].x - w[0].x) * t, w[0].y + (w[1].y - w[0].y) * t);
                let within = q.x > a.x + 0.01 && q.x < a.x + a.w - 0.01 && q.y > a.y + 0.01 && q.y < a.y + a.h - 0.01;
                assert!(!within, "{} {q:?}", s.id);
            }
        }
    }
}

#[test]
fn test_entries_cover_each_part_of_the_format() {
    let has = |f: fn(&ShapeDef) -> bool| TEST_SHAPES.iter().any(f);
    assert!(has(|s| !s.details.is_empty()));
    assert!(has(|s| s.edges.is_some()));
    assert!(has(|s| s.no_fill));
    assert!(has(|s| s.dashed));
    assert!(has(|s| matches!(s.label, Label::TopLeft(_))));
    assert!(has(|s| s.label == Label::Below));
    assert!(has(|s| s.label == Label::None));
    assert!(has(|s| s.outline.is_empty()));
    assert!(has(|s| s.label_outside_outline));
    assert!(has(|s| s.pins_only));
    assert!(has(|s| s.own_label_sizing));
    // These are for packs to use, so released shapes may.
    let test = |f: fn(&ShapeDef) -> bool| TEST_SHAPES.iter().any(f);
    assert!(test(|s| s.label_left));
    assert!(test(|s| s.band == Band::Title));
    assert!(test(|s| !s.heavy.is_empty()));
    assert!(test(|s| !s.fixed_x.is_empty() && !s.fixed_y.is_empty()));

    let bx = rect(0.0, 0.0, 80.0, 40.0);
    let open = get("test.open-sides").unwrap().geometry(bx, 0.1).unwrap();
    assert_eq!((open.stroked().len(), open.stroked()[0].closed, open.outline.len()), (2, false, 1));
    // Two points on the extra line, off the outline.
    let below = get("test.below").unwrap().geometry(rect(0.0, 0.0, 80.0, 60.0), 0.1).unwrap();
    for q in [p(0.0, 50.0), p(80.0, 50.0)] {
        assert!(distance_to(&below.outline[0], q) > 1.0 && distance_to(&below.lines[0], q) < 1e-3);
    }
}

#[test]
fn lookup_is_exact() {
    for id in ["", "test.unknown", "FLOW.PROCESS", "flow", "flow.process "] {
        assert!(get(id).is_none(), "{id:?}");
    }
    let mut el = Element::new(ElementId::new(), ElementKind::Shape);
    assert!(of(&el).is_none());
    el.shape = "flow.database".into();
    assert_eq!(of(&el).unwrap().name, "Database");
    el.kind = ElementKind::Rectangle;
    assert!(of(&el).is_none());
}

#[test]
fn boxes_are_normalised_and_never_mirrored() {
    let s = get("flow.manual-input").unwrap();
    let plain = rect(10.0, 20.0, 288.0, 40.0);
    let flipped = rect(298.0, 60.0, -288.0, -40.0);
    assert_eq!(s.geometry(plain, 0.1), s.geometry(flipped, 0.1));
    assert_eq!(s.label_area(plain), s.label_area(flipped));
    assert_eq!(s.attachments(plain), s.attachments(flipped));
    // Stretched in both directions.
    assert_eq!(s.label_area(plain), Some(rect(10.0, 30.0, 288.0, 30.0)));
    assert_eq!(s.attachments(plain)[0].point, p(154.0, 26.0));
}

#[test]
fn degenerate_input_neither_panics_nor_loops() {
    for s in every() {
        let g = s.geometry(rect(5.0, 6.0, 0.0, 0.0), 0.1).unwrap();
        let paths = g.outline.iter().chain(&g.lines).chain(&g.details);
        assert!(paths.flat_map(|p| &p.points).all(|&q| q == p(5.0, 6.0)), "{}", s.id);
        assert!(s.attachments(rect(5.0, 6.0, 0.0, 0.0)).iter().all(|a| a.point == p(5.0, 6.0)));

        for bad in [
            rect(f32::NAN, 0.0, 1.0, 1.0),
            rect(0.0, f32::INFINITY, 1.0, 1.0),
            rect(0.0, 0.0, f32::NEG_INFINITY, 1.0),
            rect(f32::MAX, 0.0, f32::MAX, 1.0),
        ] {
            assert!(s.geometry(bad, 0.1).is_none() && s.label_area(bad).is_none(), "{bad:?}");
            assert!(s.attachments(bad).is_empty());
        }

        // A huge box, where every curve hits the cap.
        let huge = rect(0.0, 0.0, 1.0e7, 1.0e7);
        let floor = s.geometry(huge, MIN_TOLERANCE).unwrap();
        for tol in [0.0, -1.0, f32::NAN, f32::NEG_INFINITY] {
            assert_eq!(s.geometry(huge, tol).unwrap(), floor, "{tol}");
        }
        assert!(floor.outline.iter().all(|p| p.points.len() <= 2000), "{}", s.id);
        assert!(s.geometry(huge, f32::INFINITY).is_some());
    }
}

#[test]
fn curves_are_flat_to_the_tolerance() {
    // The database's top is half an ellipse, 104 x 28 at the default size.
    let s = get("flow.database").unwrap();
    for (scale, tol) in [(1.0f32, 0.5), (1.0, 0.05), (10.0, 0.1)] {
        let g = s.geometry(rect(0.0, 0.0, 104.0 * scale, 100.0 * scale), tol).unwrap();
        let (rx, ry, cy) = (52.0 * scale, 14.0 * scale, 14.0 * scale);
        let top: Vec<Point> = g.outline[0].points.iter().copied().filter(|q| q.y <= cy).collect();
        assert!(top.len() > 4);
        for w in top.windows(2).filter(|w| w[0].y < cy || w[1].y < cy) {
            let m = p((w[0].x + w[1].x) / 2.0, (w[0].y + w[1].y) / 2.0);
            assert!(crate::geom::dist_to_ellipse(p(m.x - rx, m.y - cy), rx, ry) <= tol + 1e-2, "{m:?}");
        }
        // The half ellipse bulges up to the box's top, not down.
        assert!(top.iter().any(|q| q.y < tol + 1e-2));
    }
}

#[test]
fn exactly_the_container_shapes_are_frames() {
    // A pack that adds one of these marks it; no other shipped entry is a frame.
    const FRAMES: [&str; 10] = [
        "sys.region",
        "net.trust-boundary",
        "uml.package",
        "uml.system-boundary",
        "uml.fragment",
        "uml.composite-state",
        "bp.pool",
        "bp.lane",
        "bp.window",
        "bp.phone-screen",
    ];
    for s in all() {
        assert_eq!(s.frame, FRAMES.contains(&s.id), "{}", s.id);
    }
    assert!(get("test.frame").unwrap().frame);
}

/// The width and height of the box round a path.
fn size(path: &Path) -> (f32, f32) {
    let span = |f: fn(&Point) -> f32| {
        let v: Vec<f32> = path.points.iter().map(f).collect();
        v.iter().copied().fold(f32::MIN, f32::max) - v.iter().copied().fold(f32::MAX, f32::min)
    };
    (span(|p| p.x), span(|p| p.y))
}

#[test]
fn fixed_parts_keep_their_size_or_shrink_to_fit() {
    let s = get("test.title").unwrap();
    // Very wide and very tall: the band, both markers and their places.
    for (w, h) in [(160.0, 100.0), (4000.0, 100.0), (160.0, 4000.0), (2000.0, 3000.0)] {
        let bx = rect(10.0, 20.0, w, h);
        let g = s.geometry(bx, 0.1).unwrap();
        let [band, top, bottom] = [&g.lines[0], &g.lines[1], &g.lines[2]];
        assert_eq!((band.points[0], band.points[1]), (p(10.0, 52.0), p(10.0 + w, 52.0)), "{w}x{h}");
        assert_eq!((size(top), size(bottom)), ((16.0, 16.0), (16.0, 16.0)), "{w}x{h}");
        // Set in from the right and top, and from the bottom, centred.
        assert_eq!(top.points[1], p(10.0 + w - 4.0, 28.0), "{w}x{h}");
        assert_eq!(bottom.points[0].x + 8.0, 10.0 + w / 2.0, "{w}x{h}");
        assert_eq!(bottom.points[2].y, 20.0 + h - 4.0, "{w}x{h}");
        assert_eq!(s.title_band(bx), Some(rect(10.0, 20.0, w - 24.0, 32.0)), "{w}x{h}");
    }
    // Very small: shrunk together, inside the box.
    let g = s.geometry(rect(0.0, 0.0, 20.0, 26.0), 0.01).unwrap();
    assert_eq!(g.lines[0].points[0].y, 16.0, "the band is half the fixed 52");
    // The fixed 64 across is shrunk into 20, the fixed 52 down into 26.
    assert_eq!(size(&g.lines[1]), (5.0, 8.0));
    assert!(g.lines.iter().flat_map(|l| &l.points).all(|q| (0.0..=20.0).contains(&q.x) && (0.0..=26.0).contains(&q.y)));

    // A marker fixed at the left, centred from top to bottom.
    let s = get("test.checkbox").unwrap();
    for (w, h) in [(180.0, 44.0), (3000.0, 44.0), (180.0, 2000.0), (10.0, 8.0)] {
        let square = &s.geometry(rect(0.0, 0.0, w, h), 0.1).unwrap().outline[0];
        let expected = if w < 28.0 { (w * 20.0 / 28.0, h) } else { (20.0, 20.0) };
        let got = size(square);
        assert!((got.0 - expected.0).abs() < 1e-3 && (got.1 - expected.1).abs() < 1e-3, "{w}x{h} {got:?}");
        if h > 20.0 {
            assert_eq!(square.points[0].y + 10.0, h / 2.0);
        }
    }
    // The label area takes what's left, and pins follow their parts.
    assert_eq!(s.label_area(rect(0.0, 0.0, 400.0, 100.0)), Some(rect(28.0, 0.0, 372.0, 100.0)));
    assert_eq!(s.attachments(rect(0.0, 0.0, 400.0, 100.0))[0].point, p(0.0, 50.0));
}

#[test]
fn height_for_an_area_is_the_inverse_of_the_area() {
    for s in every() {
        for want in [1.0, 30.0, 500.0] {
            let Some(h) = s.height_for_area(want) else { continue };
            let area = s.label_area(rect(0.0, 0.0, s.width, h)).unwrap();
            assert!((area.h - want).abs() < 1e-2, "{} {want} {h} {}", s.id, area.h);
        }
    }
    // A band across the top keeps its height, whatever the box.
    assert_eq!(get("test.title").unwrap().height_for_area(500.0), None);
}
