//! The systems and networks packs against their mock boards (XTT-42, XTT-44).

use super::*;

/// Id, default size, the box round each outline contour as `[x0, y0, x1, y1]`, and the
/// attachment points.
type Row = (&'static str, (f32, f32), &'static [[f32; 4]], &'static [(f32, f32)]);

const fn all_of(w: f32, h: f32) -> [f32; 4] {
    [0.0, 0.0, w, h]
}

const SYSTEMS: &[Row] = &[
    (
        "sys.server",
        (80.0, 84.0),
        &[[0.0, 0.0, 80.0, 24.0], [0.0, 30.0, 80.0, 54.0], [0.0, 60.0, 80.0, 84.0]],
        &[(40.0, 0.0), (80.0, 42.0), (40.0, 84.0), (0.0, 42.0)],
    ),
    ("sys.client", (96.0, 80.0), &[all_of(96.0, 60.0)], &[(48.0, 0.0), (96.0, 40.0), (48.0, 80.0), (0.0, 40.0)]),
    ("sys.browser", (144.0, 92.0), &[all_of(144.0, 92.0)], &[(72.0, 0.0), (144.0, 46.0), (72.0, 92.0), (0.0, 46.0)]),
    ("sys.phone", (50.0, 88.0), &[all_of(50.0, 88.0)], &[(25.0, 0.0), (50.0, 44.0), (25.0, 88.0), (0.0, 44.0)]),
    ("sys.service", (104.0, 104.0), &[all_of(104.0, 104.0)], &[(52.0, 0.0), (104.0, 52.0), (52.0, 104.0), (0.0, 52.0)]),
    ("sys.function", (72.0, 72.0), &[all_of(72.0, 72.0)], &[(36.0, 0.0), (72.0, 36.0), (36.0, 72.0), (0.0, 36.0)]),
    ("sys.container", (136.0, 76.0), &[all_of(136.0, 76.0)], &[(68.0, 0.0), (136.0, 38.0), (68.0, 76.0), (0.0, 38.0)]),
    ("sys.queue", (144.0, 60.0), &[all_of(144.0, 60.0)], &[(72.0, 0.0), (144.0, 30.0), (72.0, 60.0), (0.0, 30.0)]),
    (
        "sys.topic",
        (112.0, 84.0),
        &[[1.0, 29.0, 27.0, 55.0], [87.0, 1.0, 109.0, 23.0], [87.0, 31.0, 109.0, 53.0], [87.0, 61.0, 109.0, 83.0]],
        &[(1.0, 42.0), (109.0, 12.0), (109.0, 42.0), (109.0, 72.0)],
    ),
    ("sys.cache", (88.0, 88.0), &[all_of(88.0, 88.0)], &[(44.0, 0.0), (88.0, 44.0), (44.0, 88.0), (0.0, 44.0)]),
    ("sys.object-store", (92.0, 84.0), &[all_of(92.0, 84.0)], &[(46.0, 0.0), (86.0, 43.0), (46.0, 84.0), (6.0, 43.0)]),
    ("sys.load-balancer", (84.0, 84.0), &[all_of(84.0, 84.0)], &[(42.0, 0.0), (84.0, 42.0), (42.0, 84.0), (0.0, 42.0)]),
    ("sys.gateway", (88.0, 84.0), &[all_of(88.0, 84.0)], &[(44.0, 0.0), (88.0, 42.0), (44.0, 84.0), (0.0, 42.0)]),
    ("sys.cdn", (92.0, 92.0), &[[14.0, 14.0, 78.0, 78.0]], &[(46.0, 14.0), (78.0, 46.0), (46.0, 78.0), (14.0, 46.0)]),
    ("sys.worker", (84.0, 84.0), &[all_of(84.0, 84.0)], &[(42.0, 0.0), (84.0, 42.0), (42.0, 84.0), (0.0, 42.0)]),
    ("sys.scheduler", (80.0, 80.0), &[all_of(80.0, 80.0)], &[(40.0, 0.0), (80.0, 40.0), (40.0, 80.0), (0.0, 40.0)]),
    // Twice the mock's 156 x 104.
    ("sys.region", (312.0, 208.0), &[all_of(312.0, 208.0)], &[(156.0, 0.0), (312.0, 104.0), (156.0, 208.0), (0.0, 104.0)]),
    ("sys.c4-person", (120.0, 108.0), &[all_of(120.0, 108.0)], &[(60.0, 0.0), (120.0, 54.0), (60.0, 108.0), (0.0, 54.0)]),
    ("sys.c4-system", (148.0, 84.0), &[all_of(148.0, 84.0)], &[(74.0, 0.0), (148.0, 42.0), (74.0, 84.0), (0.0, 42.0)]),
    ("sys.c4-container", (148.0, 84.0), &[all_of(148.0, 84.0)], &[(74.0, 0.0), (148.0, 42.0), (74.0, 84.0), (0.0, 42.0)]),
];

const NETWORKS: &[Row] = &[
    ("net.router", (80.0, 80.0), &[all_of(80.0, 80.0)], &[(40.0, 0.0), (80.0, 40.0), (40.0, 80.0), (0.0, 40.0)]),
    ("net.switch", (116.0, 56.0), &[all_of(116.0, 56.0)], &[(58.0, 0.0), (116.0, 28.0), (58.0, 56.0), (0.0, 28.0)]),
    ("net.hub", (116.0, 48.0), &[all_of(116.0, 48.0)], &[(58.0, 0.0), (116.0, 24.0), (58.0, 48.0), (0.0, 24.0)]),
    ("net.firewall", (88.0, 80.0), &[all_of(88.0, 80.0)], &[(44.0, 0.0), (88.0, 40.0), (44.0, 80.0), (0.0, 40.0)]),
    ("net.access-point", (96.0, 76.0), &[[10.0, 52.0, 86.0, 76.0]], &[(48.0, 0.0), (86.0, 64.0), (48.0, 76.0), (10.0, 64.0)]),
    ("net.modem", (108.0, 52.0), &[all_of(108.0, 52.0)], &[(54.0, 0.0), (108.0, 26.0), (54.0, 52.0), (0.0, 26.0)]),
    (
        "net.lan",
        (144.0, 72.0),
        &[
            [6.0, 0.0, 34.0, 20.0],
            [58.0, 0.0, 86.0, 20.0],
            [110.0, 0.0, 138.0, 20.0],
            [32.0, 52.0, 60.0, 72.0],
            [84.0, 52.0, 112.0, 72.0],
        ],
        &[(0.0, 36.0), (144.0, 36.0)],
    ),
    // The cloud's curves stop short of the box on the left, right and top; its points are on them.
    ("net.internet", (144.0, 84.0), &[[7.31, 2.04, 138.9, 84.0]], &[(62.846, 2.041), (138.895, 61.79), (72.0, 84.0), (7.305, 56.03)]),
    (
        "net.workstation",
        (112.0, 76.0),
        &[[0.0, 8.0, 74.0, 58.0], [82.0, 0.0, 112.0, 76.0]],
        &[(37.0, 8.0), (112.0, 38.0), (97.0, 76.0), (0.0, 33.0)],
    ),
    ("net.laptop", (112.0, 67.0), &[[16.0, 0.0, 96.0, 54.0], [2.0, 54.0, 110.0, 67.0]], &[(56.0, 0.0), (96.0, 27.0), (56.0, 67.0), (16.0, 27.0)]),
    (
        "net.printer",
        (92.0, 80.0),
        &[[0.0, 24.0, 92.0, 60.0], [18.0, 0.0, 74.0, 24.0], [18.0, 60.0, 74.0, 80.0]],
        &[(46.0, 0.0), (92.0, 40.0), (46.0, 80.0), (0.0, 40.0)],
    ),
    ("net.rack", (64.0, 104.0), &[all_of(64.0, 104.0)], &[(32.0, 0.0), (64.0, 52.0), (32.0, 104.0), (0.0, 52.0)]),
    ("net.data-store", (144.0, 44.0), &[all_of(144.0, 44.0)], &[(72.0, 0.0), (72.0, 44.0)]),
    ("net.process", (96.0, 96.0), &[all_of(96.0, 96.0)], &[(48.0, 0.0), (96.0, 48.0), (48.0, 96.0), (0.0, 48.0)]),
    // Twice the mock's 156 x 100.
    ("net.trust-boundary", (312.0, 200.0), &[all_of(312.0, 200.0)], &[(156.0, 0.0), (312.0, 100.0), (156.0, 200.0), (0.0, 100.0)]),
    ("net.key", (96.0, 44.0), &[[0.0, 0.0, 92.0, 44.0]], &[(22.0, 0.0), (92.0, 22.0), (22.0, 44.0), (0.0, 22.0)]),
    ("net.lock", (68.0, 84.0), &[[0.0, 34.0, 68.0, 84.0]], &[(34.0, 0.0), (68.0, 42.0), (34.0, 84.0), (0.0, 42.0)]),
    (
        "net.attacker",
        (84.0, 88.0),
        &[[16.0, 0.0, 68.0, 58.0], [0.0, 58.0, 84.0, 88.0]],
        &[(42.0, 0.0), (80.8, 74.0), (42.0, 88.0), (3.2, 74.0)],
    ),
];

#[test]
fn both_packs_match_the_mock_boards() {
    for (pack, rows) in [("sys", SYSTEMS), ("net", NETWORKS)] {
        let found = PACKS.iter().find(|p| p.id == pack).unwrap();
        let mut ids: Vec<&str> = found.shapes.iter().map(|s| s.id).collect();
        let mut want: Vec<&str> = rows.iter().map(|r| r.0).collect();
        // The panel keeps the mock's order, which is the table's.
        assert_eq!(ids, want, "{pack}");
        ids.sort_unstable();
        want.dedup();
        for &(id, size, contours, pins) in rows {
            let d = get(id).unwrap();
            assert_eq!((d.width, d.height), size, "{id}");
            let g = d.geometry(Rect { x: 0.0, y: 0.0, w: d.width, h: d.height }, 0.01).unwrap();
            assert_eq!(g.outline.len(), contours.len(), "{id}");
            for (path, want) in g.outline.iter().zip(contours) {
                let fold = |f: fn(f32, f32) -> f32, start: f32, v: fn(&crate::Point) -> f32| {
                    path.points.iter().map(v).fold(start, f)
                };
                let got = [
                    fold(f32::min, f32::MAX, |p| p.x),
                    fold(f32::min, f32::MAX, |p| p.y),
                    fold(f32::max, f32::MIN, |p| p.x),
                    fold(f32::max, f32::MIN, |p| p.y),
                ];
                assert!(got.iter().zip(want).all(|(a, b)| (a - b).abs() < 0.1), "{id}: {got:?} != {want:?}");
            }
            assert_eq!(d.pins.iter().map(|p| (p.x, p.y)).collect::<Vec<_>>(), pins, "{id}");
        }
    }
}

#[test]
fn both_packs_labels_frames_and_new_element_style() {
    let below = [
        "sys.server", "sys.client", "sys.phone", "sys.function", "sys.topic", "sys.cache", "sys.object-store",
        "sys.load-balancer", "sys.gateway", "sys.cdn", "sys.worker", "sys.scheduler",
    ];
    for d in all().filter(|d| d.id.starts_with("sys.")) {
        assert_eq!(d.label == Label::Below, below.contains(&d.id), "{}", d.id);
    }
    let inside = ["net.internet", "net.data-store", "net.process", "net.trust-boundary"];
    for d in all().filter(|d| d.id.starts_with("net.")) {
        assert_eq!(d.label != Label::Below, inside.contains(&d.id), "{}", d.id);
    }
    for d in all().filter(|d| d.id.starts_with("sys.") || d.id.starts_with("net.")) {
        let frame = ["sys.region", "net.trust-boundary"].contains(&d.id);
        assert_eq!((d.frame, d.dashed), (frame, frame), "{}", d.id);
        assert_eq!(d.no_fill, frame || d.id == "net.data-store", "{}", d.id);
        assert!(!frame || matches!(d.label, Label::TopLeft(_)), "{}", d.id);
        assert!(d.starting_text.is_empty() && d.fixed_x.is_empty() && d.fixed_y.is_empty(), "{}", d.id);
    }
}

#[test]
fn search_finds_both_packs_by_name_and_by_another_word() {
    let words = [
        "host", "desktop", "frontend", "mobile", "microservice", "lambda", "docker", "broker",
        "pubsub", "redis", "bucket", "lb", "ingress", "content delivery", "gear", "cron", "vpc", "actor", "context", "component",
        "layer3", "layer2", "repeater", "dmz", "wifi", "isp", "subnet", "wan", "tower", "notebook", "paper",
        "cabinet", "dfd", "bubble", "perimeter", "secret", "padlock", "threat",
    ];
    let packs = all().filter(|d| d.id.starts_with("sys.") || d.id.starts_with("net."));
    let defs: Vec<_> = packs.collect();
    assert_eq!(defs.len(), words.len());
    for (d, word) in defs.iter().zip(words) {
        assert!(search(d.name).iter().any(|s| s.id == d.id), "{} by name", d.id);
        assert!(search(word).iter().any(|s| s.id == d.id), "{} by {word}", d.id);
    }
}
