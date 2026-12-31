//! The UML and database packs against their mock boards (XTT-45, XTT-46, XTT-47).

use super::*;
use crate::geom::{keeps_blank_lines, label_box, section_layout, table_row};
use crate::title::{on_title, title_area};
use crate::{ElementId, Point, Transform};

const UML: [&str; 24] = [
    "class", "interface", "enumeration", "object", "package", "component", "node", "artifact", "actor", "use-case",
    "system-boundary", "lifeline", "activation", "fragment", "state", "composite-state", "start", "end", "fork",
    "choice", "history", "destroy", "provided", "required",
];
const DB: [&str; 8] =
    ["table", "entity", "weak-entity", "relationship", "identifying", "attribute", "key", "multivalued"];

fn element(id: &str, text: &str) -> Element {
    let d = get(id).unwrap();
    let mut e = Element::new(ElementId::new(), ElementKind::Shape);
    e.shape = id.into();
    e.transform = Transform { x: 0.0, y: 0.0, w: d.width, h: d.height, rotation: 0.0 };
    e.font_size = 20.0;
    e.stroke_width = 2.0;
    e.text = text.into();
    e
}

#[test]
fn the_packs_are_the_mocks() {
    for (prefix, ids) in [("uml", &UML[..]), ("db", &DB[..])] {
        let pack = PACKS.iter().find(|p| p.id == prefix).unwrap();
        let found: Vec<&str> = pack.shapes.iter().map(|s| s.id).collect();
        assert_eq!(found, ids.iter().map(|id| format!("{prefix}.{id}")).collect::<Vec<_>>());
    }
}

/// Id, width, height and attachment points.
type Expected = (&'static str, f32, f32, Vec<(f32, f32)>);

/// Sizes and attachment points: the mock's, apart from what grooming decided.
#[test]
fn sizes_and_points_are_as_decided() {
    let sides = |w: f32, h: f32| vec![(w / 2.0, 0.0), (w, h / 2.0), (w / 2.0, h), (0.0, h / 2.0)];
    let expected: Vec<Expected> = vec![
        // Larger than the mock where the starting text needs it.
        ("uml.interface", 148.0, 104.0, sides(148.0, 104.0)),
        ("uml.enumeration", 164.0, 104.0, sides(164.0, 104.0)),
        ("uml.object", 144.0, 76.0, sides(144.0, 76.0)),
        ("uml.package", 144.0, 92.0, vec![(101.0, 18.0), (144.0, 55.0), (72.0, 92.0), (0.0, 55.0)]),
        ("uml.component", 144.0, 76.0, sides(144.0, 76.0)),
        ("uml.node", 144.0, 92.0, vec![(72.0, 0.0), (144.0, 46.0), (72.0, 92.0), (0.0, 46.0)]),
        ("uml.artifact", 144.0, 72.0, sides(144.0, 72.0)),
        // The figure only; the label hangs below.
        ("uml.actor", 48.0, 84.0, vec![(24.0, 1.0), (46.0, 34.0), (2.0, 34.0)]),
        ("uml.use-case", 144.0, 76.0, sides(144.0, 76.0)),
        ("uml.system-boundary", 320.0, 400.0, sides(320.0, 400.0)),
        ("uml.lifeline", 160.0, 320.0, vec![(80.0, 0.0), (160.0, 22.0), (80.0, 182.0), (0.0, 22.0)]),
        ("uml.activation", 16.0, 92.0, sides(16.0, 92.0)),
        ("uml.fragment", 320.0, 240.0, sides(320.0, 240.0)),
        ("uml.state", 136.0, 60.0, sides(136.0, 60.0)),
        ("uml.composite-state", 320.0, 240.0, sides(320.0, 240.0)),
        ("uml.start", 28.0, 28.0, sides(28.0, 28.0)),
        // On the ring, 1 in from the mock's box.
        ("uml.end", 32.0, 32.0, vec![(16.0, 1.0), (31.0, 16.0), (16.0, 31.0), (1.0, 16.0)]),
        ("uml.fork", 128.0, 8.0, vec![(24.0, 0.0), (104.0, 0.0), (24.0, 8.0), (104.0, 8.0)]),
        ("uml.choice", 48.0, 48.0, sides(48.0, 48.0)),
        ("uml.history", 40.0, 40.0, sides(40.0, 40.0)),
        ("uml.destroy", 32.0, 32.0, vec![(16.0, 16.0)]),
        ("uml.provided", 72.0, 24.0, vec![(0.0, 12.0), (71.0, 12.0)]),
        ("uml.required", 64.0, 32.0, vec![(0.0, 16.0), (48.5, 16.0)]),
        ("db.table", 176.0, 128.0, sides(176.0, 128.0)),
        ("db.entity", 136.0, 60.0, sides(136.0, 60.0)),
        ("db.weak-entity", 136.0, 60.0, sides(136.0, 60.0)),
        ("db.relationship", 176.0, 112.0, sides(176.0, 112.0)),
        ("db.identifying", 176.0, 112.0, sides(176.0, 112.0)),
        ("db.attribute", 124.0, 72.0, sides(124.0, 72.0)),
        ("db.key", 124.0, 72.0, sides(124.0, 72.0)),
        ("db.multivalued", 124.0, 72.0, sides(124.0, 72.0)),
    ];
    for (id, w, h, pins) in expected {
        let d = get(id).unwrap();
        assert_eq!((d.width, d.height), (w, h), "{id}");
        assert_eq!(d.pins.iter().map(|p| (p.x, p.y)).collect::<Vec<_>>(), pins, "{id}");
    }
}

#[test]
fn flags_are_as_the_tickets_say() {
    let with = |f: fn(&ShapeDef) -> bool| {
        all().filter(|d| (d.id.starts_with("uml.") || d.id.starts_with("db.")) && f(d)).map(|d| d.id).collect::<Vec<_>>()
    };
    assert_eq!(
        with(|d| d.frame),
        ["uml.package", "uml.system-boundary", "uml.fragment", "uml.composite-state"]
    );
    assert_eq!(with(|d| d.crossable), ["uml.lifeline", "uml.activation", "uml.destroy"]);
    assert_eq!(with(|d| d.no_fill), ["uml.system-boundary", "uml.fragment", "uml.composite-state"]);
    assert_eq!(
        with(|d| d.label != Label::None && d.sections.is_none() && d.label == Label::Below),
        ["uml.actor", "uml.provided", "uml.required"]
    );
    assert_eq!(with(|d| d.underline), ["uml.object", "db.key"]);
}

#[test]
fn a_packages_tab_and_corner_icons_keep_their_size() {
    let bx = Rect { x: 0.0, y: 0.0, w: 400.0, h: 300.0 };
    let package = get("uml.package").unwrap();
    let tab = &package.geometry(bx, 0.1).unwrap().lines[0];
    assert_eq!(tab.points, [Point { x: 0.0, y: 18.0 }, Point { x: 58.0, y: 18.0 }]);
    // Its name starts under the tab, centred on the body.
    let e = {
        let mut e = element("uml.package", "billing");
        e.transform = Transform { x: 0.0, y: 0.0, w: 400.0, h: 300.0, rotation: 0.0 };
        e
    };
    let (o, s) = label_box(&e).unwrap();
    assert_eq!((o.y, o.x + s.x / 2.0), (27.0, 200.0));
    assert_eq!(title_area(&e).unwrap().0.y, 27.0);
    // Resizing provided and required lengthens only the stick.
    for (id, ball) in [("uml.provided", 22.0), ("uml.required", 15.5)] {
        let d = get(id).unwrap();
        let g = d.geometry(Rect { x: 0.0, y: 0.0, w: 300.0, h: d.height }, 0.01).unwrap();
        let curve = g.outline.first().unwrap_or_else(|| &g.lines[1]);
        let xs: Vec<f32> = curve.points.iter().map(|p| p.x).collect();
        let width = xs.iter().copied().fold(f32::MIN, f32::max) - xs.iter().copied().fold(f32::MAX, f32::min);
        assert!((width - ball).abs() < 0.1, "{id}: {width}");
    }
}

#[test]
fn table_rows_put_keys_in_their_column() {
    assert_eq!(table_row("PK id"), ("PK", "id"));
    assert_eq!(table_row("FK other"), ("FK", "other"));
    assert_eq!(table_row("PK,FK id"), ("PK,FK", "id"));
    for name in ["PKid", "pk id", "name", "", "PK"] {
        assert_eq!(table_row(name), ("", name));
    }
    let mut e = element("db.table", "orders\n---\nPK id\nPK,FK customer\n\ntotal\n---\nnote");
    e.transform.h = 200.0;
    let l = section_layout(&e).unwrap();
    assert!(keeps_blank_lines(&e));
    assert_eq!(l.column, Some(64.0));
    assert_eq!(l.sections[1].keys, ["PK", "PK,FK", "", ""]);
    assert_eq!(l.sections[1].lines, ["id", "customer", "", "total"]);
    assert_eq!(l.dividers.len(), 2);
    // The column runs from under the title to the bottom.
    assert_eq!(l.rules().last().unwrap(), &[Point { x: 64.0, y: l.dividers[0] }, Point { x: 64.0, y: 200.0 }]);
    // A title only has no column, and "PK,FK" fits in the key column.
    assert_eq!(section_layout(&element("db.table", "orders")).unwrap().column, None);
    assert!(crate::geom::estimated_width("PK,FK") <= crate::geom::KEY_COLUMN);
}

#[test]
fn a_fragment_has_its_operator_in_a_tab_and_parts_under_dashed_dividers() {
    let text = get("uml.fragment").unwrap().starting_text;
    let e = element("uml.fragment", text);
    let l = section_layout(&e).unwrap();
    let tab = l.tab.unwrap();
    assert_eq!((tab[0].y, tab[3].x, tab[3].y), (0.0, 0.0, 31.0));
    assert_eq!(l.sections[0].lines, ["alt", "[condition]", "", ""]);
    assert_eq!((l.sections[0].top, l.sections[1].top), (6.0, 118.0));
    // Blank lines push the divider down.
    assert_eq!(l.dividers, [112.0]);
    assert_eq!(title_area(&e), Some((Point { x: 0.0, y: 0.0 }, Point { x: tab[0].x, y: 31.0 })));
    // The tab and the parts' text edit the label; the empty space doesn't.
    for (p, on) in [((10.0, 10.0), true), ((20.0, 40.0), true), ((20.0, 125.0), true), ((200.0, 200.0), false)] {
        assert_eq!(on_title(&e, Point { x: p.0, y: p.1 }), Some(on), "{p:?}");
    }
}

#[test]
fn a_composite_states_band_is_as_tall_as_its_title() {
    for (text, band) in [("", 37.0), ("Active", 37.0), ("a\nb", 62.0)] {
        let e = element("uml.composite-state", text);
        let l = section_layout(&e).unwrap();
        assert_eq!(l.dividers, [band], "{text:?}");
    }
    let mut small = element("uml.composite-state", "");
    small.font_size = 10.0;
    assert_eq!(section_layout(&small).unwrap().dividers, [28.0]);
}

#[test]
fn a_taller_lifeline_head_keeps_the_line() {
    let one = element("uml.lifeline", ": Cart");
    assert_eq!(head_height(&one), LIFELINE_HEAD);
    assert_eq!(of(&one).unwrap().height, 320.0);
    let mut three = element("uml.lifeline", "a\nb\nc");
    let head = head_height(&three);
    let d = of(&three).unwrap();
    assert!(head > 44.0 && d.height == 320.0 + head - 44.0);
    // A resize changes the line and not the head; shorter than the head, the line is gone.
    for (h, line) in [(600.0, 600.0 - head), (head / 2.0, 0.0)] {
        three.transform.h = h;
        let g = d.geometry(Rect::from(&three.transform), 0.1).unwrap();
        let [a, b] = [g.lines[0].points[0], g.lines[0].points[1]];
        assert!((b.y - a.y - line).abs() < 1e-3, "{h}: {}", b.y - a.y);
    }
}
