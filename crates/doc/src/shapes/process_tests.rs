//! The "Process and wireframe" pack against its tickets (XTT-33, XTT-34).

use super::Side::{self, Bottom, Left, Right, Top};
use super::{Band, Label, Rect, Sections, get, is_frame, search};
use crate::shape_text::{column_dividers, line_boxes};
use crate::{Element, ElementId, ElementKind, Transform};

/// Id, name, default size, one more word to find it by, starting text.
const ENTRIES: [(&str, &str, f32, f32, &str, &str); 20] = [
    ("bp.start", "Start event", 44.0, 44.0, "begin", ""),
    ("bp.intermediate", "Intermediate event", 44.0, 44.0, "milestone", ""),
    ("bp.end", "End event", 44.0, 44.0, "stop", ""),
    ("bp.timer", "Timer event", 44.0, 44.0, "delay", ""),
    ("bp.message", "Message event", 44.0, 44.0, "email", ""),
    ("bp.task", "Task", 136.0, 72.0, "activity", ""),
    ("bp.subprocess", "Subprocess", 136.0, 72.0, "nested", ""),
    ("bp.exclusive", "Exclusive gateway", 60.0, 60.0, "xor", ""),
    ("bp.parallel", "Parallel gateway", 60.0, 60.0, "fork", ""),
    ("bp.inclusive", "Inclusive gateway", 60.0, 60.0, "merge", ""),
    ("bp.pool", "Pool", 480.0, 240.0, "swimlane", ""),
    ("bp.lane", "Lane", 436.0, 120.0, "swimlane", ""),
    ("bp.window", "Window", 152.0, 120.0, "browser", "Window"),
    ("bp.phone-screen", "Phone screen", 60.0, 104.0, "mobile", ""),
    ("bp.button", "Button", 120.0, 44.0, "submit", "Button"),
    ("bp.input", "Text input", 216.0, 72.0, "field", "Email\nyou@example.com"),
    ("bp.checkbox", "Checkbox", 180.0, 44.0, "tick", "Remember me"),
    ("bp.menu", "Menu", 116.0, 112.0, "dropdown", "Rename\nShare\n---\nDelete"),
    ("bp.image", "Image", 120.0, 88.0, "picture", ""),
    ("bp.table", "Data grid", 228.0, 104.0, "table", "Name\nQty\n£"),
];

fn element(id: &str, w: f32, h: f32, text: &str) -> Element {
    let mut e = Element::new(ElementId::new(), ElementKind::Shape);
    e.shape = id.into();
    e.transform = Transform { x: 0.0, y: 0.0, w, h, rotation: 0.0 };
    e.stroke_width = 2.0;
    e.font_size = 20.0;
    e.text = text.into();
    e
}

#[test]
fn the_pack_holds_the_tickets_entries() {
    let pack = super::PACKS.iter().find(|p| p.id == "bp").unwrap();
    assert_eq!(pack.name, "Process and wireframe");
    assert_eq!(pack.shapes.iter().map(|s| s.id).collect::<Vec<_>>(), ENTRIES.map(|e| e.0));
    for (id, name, w, h, word, text) in ENTRIES {
        let d = get(id).unwrap();
        assert_eq!((d.name, d.width, d.height, d.starting_text), (name, w, h, text), "{id}");
        let pins: Vec<(f32, f32, Side)> = d.pins.iter().map(|p| (p.x, p.y, p.side)).collect();
        let sides = vec![(w / 2.0, 0.0, Top), (w, h / 2.0, Right), (w / 2.0, h, Bottom), (0.0, h / 2.0, Left)];
        match id {
            // On its field, under the label.
            "bp.input" => assert_eq!(pins, [(108.0, 28.0, Top), (216.0, 50.0, Right), (108.0, 72.0, Bottom), (0.0, 50.0, Left)]),
            "bp.checkbox" => assert_eq!(pins, [(0.0, 22.0, Left)]),
            _ => assert_eq!(pins, sides, "{id}"),
        }
        assert!(search(name).iter().any(|s| s.id == id), "{id}");
        assert!(search(word).iter().any(|s| s.id == id), "{id}: {word}");
    }
    for word in ["bpmn", "process"] {
        let found = search(word);
        assert!(ENTRIES[..12].iter().all(|e| found.iter().any(|s| s.id == e.0)), "{word}");
    }
}

#[test]
fn settings_match_the_tickets() {
    for (id, ..) in ENTRIES {
        let d = get(id).unwrap();
        let below = d.label == Label::Below;
        let events_and_gateways = [0, 1, 2, 3, 4, 7, 8, 9].map(|i| ENTRIES[i].0);
        assert_eq!(below, events_and_gateways.contains(&id), "{id}");
        let lanes = ["bp.pool", "bp.lane"].contains(&id);
        assert_eq!((d.no_fill, d.label_turned), (lanes, lanes), "{id}");
        assert_eq!(d.band == Band::Title, lanes || id == "bp.window", "{id}");
        assert_eq!(is_frame(&element(id, d.width, d.height, "")), lanes || ["bp.window", "bp.phone-screen"].contains(&id), "{id}");
        assert_eq!(d.sections, (id == "bp.menu").then_some(Sections::LEFT), "{id}");
    }
}

#[test]
fn fixed_parts_keep_their_size_on_very_wide_and_tall_boxes() {
    for (w, h) in [(2000.0, 150.0), (500.0, 1500.0)] {
        let bx = Rect { x: 0.0, y: 0.0, w, h };
        let geometry = |id: &str| get(id).unwrap().geometry(bx, 0.1).unwrap();
        let extent = |points: &[crate::Point]| {
            let xs = points.iter().map(|p| p.x);
            let ys = points.iter().map(|p| p.y);
            (
                xs.clone().fold(f32::MIN, f32::max) - xs.fold(f32::MAX, f32::min),
                ys.clone().fold(f32::MIN, f32::max) - ys.fold(f32::MAX, f32::min),
            )
        };
        // The band, the title bar and the subprocess marker.
        for id in ["bp.pool", "bp.lane"] {
            assert_eq!(geometry(id).lines[0].points[0].x, 44.0, "{id}");
            assert_eq!(get(id).unwrap().title_band(bx).unwrap().w, 44.0, "{id}");
            assert_eq!(get(id).unwrap().title_band(bx).unwrap().h, h, "{id}");
        }
        assert_eq!(geometry("bp.window").lines[0].points[0].y, 32.0);
        assert_eq!(extent(&geometry("bp.subprocess").lines[0].points), (14.0, 14.0));
        // The checkbox's square, the label strip, the header row and the phone's bars.
        assert_eq!(extent(&geometry("bp.checkbox").outline[0].points), (20.0, 20.0));
        assert_eq!(geometry("bp.input").outline[0].points.iter().map(|p| p.y).fold(f32::MAX, f32::min), 28.0);
        assert_eq!(geometry("bp.table").lines[0].points[0].y, 32.0);
        let phone = geometry("bp.phone-screen");
        assert_eq!((phone.lines[1].points[0].y, phone.lines[2].points[0].y), (15.0, h - 16.0));
        for dot in &phone.details {
            let (dw, dh) = extent(&dot.points);
            assert!((dw - 5.0).abs() < 0.2 && (dh - 5.0).abs() < 0.2, "{dw} {dh}");
        }
    }
}

#[test]
fn an_input_draws_its_label_and_placeholder_and_keeps_further_lines() {
    for (text, lines) in [("", 0), ("Email", 1), ("Email\nyou@x", 2), ("Email\nyou@x\nmore", 2)] {
        let e = element("bp.input", 216.0, 72.0, text);
        let boxes = line_boxes(&e);
        assert_eq!(boxes.len(), lines, "{text:?}");
        if let Some(b) = boxes.first() {
            assert_eq!((b.origin.x, b.origin.y, b.size.x, b.size.y), (0.0, 0.0, 216.0, 28.0));
        }
        if let Some(b) = boxes.get(1) {
            assert_eq!((b.origin.x, b.origin.y, b.size.x, b.size.y), (19.0, 28.0, 189.0, 44.0));
        }
    }
    // Text too long stays in its area: it is cut off there.
    let long = "x".repeat(500);
    let e = element("bp.input", 216.0, 72.0, &long);
    assert_eq!(line_boxes(&e)[0].size.x, 216.0);
}

#[test]
fn a_grid_shares_its_header_into_equal_columns() {
    for n in [1usize, 3, 5] {
        for w in [228.0, 900.0] {
            let text = vec!["h"; n].join("\n");
            let e = element("bp.table", w, 104.0, &text);
            let boxes = line_boxes(&e);
            assert_eq!(boxes.len(), n);
            for (i, b) in boxes.iter().enumerate() {
                let col = w / n as f32;
                assert!((b.origin.x - (col * i as f32 + 10.0)).abs() < 1e-3 && (b.size.x - (col - 20.0)).abs() < 1e-3);
                assert_eq!((b.origin.y, b.size.y), (0.0, 32.0));
            }
            let dividers = column_dividers(&e);
            assert_eq!(dividers.len(), n - 1);
            assert!(dividers.iter().all(|(a, b)| a.y == 0.0 && b.y == 104.0));
        }
    }
    assert!(column_dividers(&element("bp.table", 228.0, 104.0, "")).is_empty());
    // Columns too narrow for their padding draw no text.
    assert!(line_boxes(&element("bp.table", 40.0, 104.0, "a\nb\nc")).is_empty());
}

#[test]
fn a_menu_has_a_divider_only_where_it_is_typed() {
    for (text, dividers) in [("Rename\nShare\n---\nDelete", 1), ("Rename\nShare\nDelete", 0)] {
        let e = element("bp.menu", 116.0, 112.0, text);
        let layout = crate::geom::section_layout(&e).unwrap();
        assert_eq!((layout.dividers.len(), layout.sections.len()), (dividers, dividers + 1), "{text:?}");
    }
}
