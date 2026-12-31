//! Hardware shapes: logic gates and processor parts. Sizes, paths and points are the mock's
//! "Hardware" board. A pin is at the outer end of a short lead, which is an extra line, so it
//! is on the edge of the box but not on the outline. Arrows attach to all of these only at
//! their pins, except the bus.

use super::Seg::{self, Arc, Close, Cubic, Line, Move};
use super::{BAR, Band, CellRule, Cells, Label, Letter, Pack, Pin, Rect, ShapeDef, Side};

pub const PACK: Pack = Pack { id: "hw", name: "Hardware", shapes: SHAPES };

const fn pin(x: f32, y: f32, side: Side) -> Pin {
    Pin { x, y, side }
}

const fn left(x: f32, y: f32) -> Pin {
    pin(x, y, Side::Left)
}

const fn right(x: f32, y: f32) -> Pin {
    pin(x, y, Side::Right)
}

const fn centred(x: f32, y: f32, w: f32, h: f32) -> Label {
    Label::Centred(Rect { x, y, w, h })
}

const fn letter(glyph: char, x: f32, y: f32, size: f32) -> Letter {
    Letter { glyph, x, y, size }
}

/// A gate: 96 x 64, no label, arrows at its pins only. The inputs and output are given by
/// the leads in `lines`.
const GATE: ShapeDef = ShapeDef { width: 96.0, height: 64.0, pins_only: true, ..ShapeDef::DEFAULT };

const TWO_IN: &[Pin] = &[left(0.0, 18.0), left(0.0, 46.0), right(96.0, 32.0)];
const ONE_IN: &[Pin] = &[left(0.0, 32.0), right(96.0, 32.0)];

const AND_BODY: &[Seg] =
    &[Move(18.0, 4.0), Line(44.0, 4.0), Arc(28.0, 28.0, false, true, 44.0, 60.0), Line(18.0, 60.0), Close];

const NAND: &[Seg] = &[
    Move(18.0, 4.0),
    Line(44.0, 4.0),
    Arc(28.0, 28.0, false, true, 44.0, 60.0),
    Line(18.0, 60.0),
    Close,
    Move(72.5, 32.0),
    Arc(5.0, 5.0, true, true, 82.5, 32.0),
    Arc(5.0, 5.0, true, true, 72.5, 32.0),
    Close,
];

const OR_BODY: &[Seg] = &[
    Move(14.0, 4.0),
    Line(32.0, 4.0),
    Cubic(54.0, 4.0, 68.0, 16.0, 76.0, 32.0),
    Cubic(68.0, 48.0, 54.0, 60.0, 32.0, 60.0),
    Line(14.0, 60.0),
    Cubic(24.0, 42.0, 24.0, 22.0, 14.0, 4.0),
    Close,
];

const NOR: &[Seg] = &[
    Move(14.0, 4.0),
    Line(32.0, 4.0),
    Cubic(54.0, 4.0, 68.0, 16.0, 76.0, 32.0),
    Cubic(68.0, 48.0, 54.0, 60.0, 32.0, 60.0),
    Line(14.0, 60.0),
    Cubic(24.0, 42.0, 24.0, 22.0, 14.0, 4.0),
    Close,
    Move(76.5, 32.0),
    Arc(5.0, 5.0, true, true, 86.5, 32.0),
    Arc(5.0, 5.0, true, true, 76.5, 32.0),
    Close,
];

const TRIANGLE: &[Seg] = &[Move(20.0, 6.0), Line(64.0, 32.0), Line(20.0, 58.0), Close];

const NOT: &[Seg] = &[
    Move(20.0, 6.0),
    Line(64.0, 32.0),
    Line(20.0, 58.0),
    Close,
    Move(64.5, 32.0),
    Arc(5.0, 5.0, true, true, 74.5, 32.0),
    Arc(5.0, 5.0, true, true, 64.5, 32.0),
    Close,
];

/// The body of a box part, from `x` to `x + w` and the full height, with 2-unit corners.
macro_rules! body {
    ($x:literal, $w:literal, $h:literal) => {
        &[
            Move($x + 2.0, 0.0),
            Line($x + $w - 2.0, 0.0),
            Arc(2.0, 2.0, false, true, $x + $w, 2.0),
            Line($x + $w, $h - 2.0),
            Arc(2.0, 2.0, false, true, $x + $w - 2.0, $h),
            Line($x + 2.0, $h),
            Arc(2.0, 2.0, false, true, $x, $h - 2.0),
            Line($x, 2.0),
            Arc(2.0, 2.0, false, true, $x + 2.0, 0.0),
            Close,
        ]
    };
}

const SHAPES: &[ShapeDef] = &[
    ShapeDef {
        id: "hw.and",
        name: "AND",
        words: "gate logic conjunction",
        outline: AND_BODY,
        lines: &[
            Move(0.0, 18.0),
            Line(18.0, 18.0),
            Move(0.0, 46.0),
            Line(18.0, 46.0),
            Move(72.0, 32.0),
            Line(96.0, 32.0),
        ],
        pins: TWO_IN,
        ..GATE
    },
    ShapeDef {
        id: "hw.or",
        name: "OR",
        words: "gate logic disjunction",
        outline: OR_BODY,
        lines: &[
            Move(0.0, 18.0),
            Line(20.0, 18.0),
            Move(0.0, 46.0),
            Line(20.0, 46.0),
            Move(76.0, 32.0),
            Line(96.0, 32.0),
        ],
        pins: TWO_IN,
        ..GATE
    },
    ShapeDef {
        id: "hw.not",
        name: "NOT",
        words: "gate logic inverter negation",
        outline: NOT,
        lines: &[Move(0.0, 32.0), Line(20.0, 32.0), Move(74.5, 32.0), Line(96.0, 32.0)],
        pins: ONE_IN,
        ..GATE
    },
    ShapeDef {
        id: "hw.nand",
        name: "NAND",
        words: "gate logic not and",
        outline: NAND,
        lines: &[
            Move(0.0, 18.0),
            Line(18.0, 18.0),
            Move(0.0, 46.0),
            Line(18.0, 46.0),
            Move(82.5, 32.0),
            Line(96.0, 32.0),
        ],
        pins: TWO_IN,
        ..GATE
    },
    ShapeDef {
        id: "hw.nor",
        name: "NOR",
        words: "gate logic not or",
        outline: NOR,
        lines: &[
            Move(0.0, 18.0),
            Line(20.0, 18.0),
            Move(0.0, 46.0),
            Line(20.0, 46.0),
            Move(86.5, 32.0),
            Line(96.0, 32.0),
        ],
        pins: TWO_IN,
        ..GATE
    },
    ShapeDef {
        id: "hw.xor",
        name: "XOR",
        words: "gate logic exclusive or",
        outline: OR_BODY,
        lines: &[
            Move(6.0, 4.0),
            Cubic(16.0, 22.0, 16.0, 42.0, 6.0, 60.0),
            Move(0.0, 18.0),
            Line(12.0, 18.0),
            Move(0.0, 46.0),
            Line(12.0, 46.0),
            Move(76.0, 32.0),
            Line(96.0, 32.0),
        ],
        pins: TWO_IN,
        ..GATE
    },
    ShapeDef {
        id: "hw.xnor",
        name: "XNOR",
        words: "gate logic exclusive nor equivalence",
        outline: NOR,
        lines: &[
            Move(6.0, 4.0),
            Cubic(16.0, 22.0, 16.0, 42.0, 6.0, 60.0),
            Move(0.0, 18.0),
            Line(12.0, 18.0),
            Move(0.0, 46.0),
            Line(12.0, 46.0),
            Move(86.5, 32.0),
            Line(96.0, 32.0),
        ],
        pins: TWO_IN,
        ..GATE
    },
    ShapeDef {
        id: "hw.buffer",
        name: "Buffer",
        words: "gate logic driver",
        outline: TRIANGLE,
        lines: &[Move(0.0, 32.0), Line(20.0, 32.0), Move(64.0, 32.0), Line(96.0, 32.0)],
        pins: ONE_IN,
        ..GATE
    },
    ShapeDef {
        id: "hw.multiplexer",
        name: "Multiplexer",
        words: "mux selector",
        width: 88.0,
        height: 104.0,
        outline: &[Move(18.0, 0.0), Line(66.0, 20.0), Line(66.0, 72.0), Line(18.0, 92.0), Close],
        lines: &[
            Move(0.0, 26.0),
            Line(18.0, 26.0),
            Move(0.0, 66.0),
            Line(18.0, 66.0),
            Move(66.0, 46.0),
            Line(88.0, 46.0),
            Move(42.0, 82.0),
            Line(42.0, 104.0),
        ],
        pins: &[left(0.0, 26.0), left(0.0, 66.0), right(88.0, 46.0), pin(42.0, 104.0, Side::Bottom)],
        pins_only: true,
        letters: &[letter('0', 27.0, 30.0, 12.0), letter('1', 27.0, 70.0, 12.0), letter('M', 50.0, 50.0, 13.0)],
        ..ShapeDef::DEFAULT
    },
    ShapeDef {
        id: "hw.demultiplexer",
        name: "Demultiplexer",
        words: "demux",
        width: 88.0,
        height: 104.0,
        outline: &[Move(22.0, 20.0), Line(70.0, 0.0), Line(70.0, 92.0), Line(22.0, 72.0), Close],
        lines: &[
            Move(0.0, 46.0),
            Line(22.0, 46.0),
            Move(70.0, 26.0),
            Line(88.0, 26.0),
            Move(70.0, 66.0),
            Line(88.0, 66.0),
            Move(46.0, 82.0),
            Line(46.0, 104.0),
        ],
        pins: &[left(0.0, 46.0), right(88.0, 26.0), right(88.0, 66.0), pin(46.0, 104.0, Side::Bottom)],
        pins_only: true,
        letters: &[letter('0', 61.0, 30.0, 12.0), letter('1', 61.0, 70.0, 12.0), letter('D', 38.0, 50.0, 13.0)],
        ..ShapeDef::DEFAULT
    },
    ShapeDef {
        id: "hw.decoder",
        name: "Decoder",
        words: "decode",
        width: 104.0,
        height: 100.0,
        outline: body!(18.0, 68.0, 100.0),
        lines: &[
            Move(0.0, 32.0),
            Line(18.0, 32.0),
            Move(0.0, 68.0),
            Line(18.0, 68.0),
            Move(86.0, 14.0),
            Line(104.0, 14.0),
            Move(86.0, 38.0),
            Line(104.0, 38.0),
            Move(86.0, 62.0),
            Line(104.0, 62.0),
            Move(86.0, 86.0),
            Line(104.0, 86.0),
        ],
        label: centred(18.0, 0.0, 68.0, 100.0),
        starting_text: "2:4",
        starting_size: 14.0,
        pins: &[
            left(0.0, 32.0),
            left(0.0, 68.0),
            right(104.0, 14.0),
            right(104.0, 38.0),
            right(104.0, 62.0),
            right(104.0, 86.0),
        ],
        pins_only: true,
        ..ShapeDef::DEFAULT
    },
    ShapeDef {
        id: "hw.flip-flop",
        name: "Flip-flop",
        words: "dff latch d flip-flop",
        width: 112.0,
        height: 88.0,
        outline: body!(18.0, 76.0, 88.0),
        lines: &[
            Move(0.0, 24.0),
            Line(18.0, 24.0),
            Move(0.0, 64.0),
            Line(18.0, 64.0),
            Move(94.0, 24.0),
            Line(112.0, 24.0),
            Move(94.0, 64.0),
            Line(112.0, 64.0),
            // The clock input's wedge.
            Move(18.0, 56.0),
            Line(30.0, 64.0),
            Line(18.0, 72.0),
        ],
        pins: &[left(0.0, 24.0), left(0.0, 64.0), right(112.0, 24.0), right(112.0, 64.0)],
        pins_only: true,
        letters: &[
            letter('D', 30.0, 28.5, 13.0),
            letter('Q', 82.0, 28.5, 13.0),
            letter('Q', 82.0, 68.5, 13.0),
            letter(BAR, 82.0, 68.5, 13.0),
        ],
        ..ShapeDef::DEFAULT
    },
    ShapeDef {
        id: "hw.register",
        name: "Register",
        words: "bits",
        width: 152.0,
        height: 44.0,
        outline: &[
            Move(2.0, 0.0),
            Line(150.0, 0.0),
            Arc(2.0, 2.0, false, true, 152.0, 2.0),
            Line(152.0, 42.0),
            Arc(2.0, 2.0, false, true, 150.0, 44.0),
            Line(2.0, 44.0),
            Arc(2.0, 2.0, false, true, 0.0, 42.0),
            Line(0.0, 2.0),
            Arc(2.0, 2.0, false, true, 2.0, 0.0),
            Close,
        ],
        // The strip under the cells, with the clock's wedge.
        lines: &[Move(0.0, 32.0), Line(152.0, 32.0), Move(70.0, 44.0), Line(76.0, 34.0), Line(82.0, 44.0)],
        label: centred(0.0, 0.0, 152.0, 32.0),
        cells: Some(Cells {
            area: Rect { x: 0.0, y: 0.0, w: 152.0, h: 32.0 },
            rule: CellRule::Across { boxes: false, index: None },
        }),
        starting_text: "0\n1\n1\n0\n1\n0\n0\n1",
        starting_size: 12.0,
        pins: &[pin(76.0, 0.0, Side::Top), right(152.0, 22.0), pin(76.0, 44.0, Side::Bottom), left(0.0, 22.0)],
        ..ShapeDef::DEFAULT
    },
    ShapeDef {
        id: "hw.adder",
        name: "Adder",
        words: "sum full adder",
        width: 104.0,
        height: 88.0,
        outline: body!(18.0, 68.0, 88.0),
        lines: &[
            Move(0.0, 24.0),
            Line(18.0, 24.0),
            Move(0.0, 64.0),
            Line(18.0, 64.0),
            Move(86.0, 44.0),
            Line(104.0, 44.0),
        ],
        pins: &[left(0.0, 24.0), left(0.0, 64.0), right(104.0, 44.0)],
        pins_only: true,
        letters: &[letter('A', 29.0, 28.5, 12.0), letter('B', 29.0, 68.5, 12.0), letter('Σ', 58.0, 52.0, 22.0)],
        ..ShapeDef::DEFAULT
    },
    ShapeDef {
        id: "hw.alu",
        name: "ALU",
        words: "arithmetic logic unit",
        width: 80.0,
        height: 108.0,
        outline: &[
            Move(0.0, 0.0),
            Line(80.0, 28.0),
            Line(80.0, 80.0),
            Line(0.0, 108.0),
            Line(0.0, 66.0),
            Line(16.0, 54.0),
            Line(0.0, 42.0),
            Close,
        ],
        // Right of the notch.
        label: centred(16.0, 28.0, 64.0, 52.0),
        starting_text: "ALU",
        starting_size: 14.0,
        pins: &[left(0.0, 21.0), left(0.0, 87.0), right(80.0, 54.0), pin(40.0, 14.0, Side::Top)],
        pins_only: true,
        ..ShapeDef::DEFAULT
    },
    ShapeDef {
        id: "hw.memory",
        name: "Memory",
        words: "ram rom address",
        width: 112.0,
        height: 100.0,
        outline: body!(0.0, 112.0, 100.0),
        lines: &[Move(34.0, 0.0), Line(34.0, 100.0)],
        label: centred(0.0, 0.0, 112.0, 100.0),
        cells: Some(Cells { area: Rect { x: 0.0, y: 0.0, w: 112.0, h: 100.0 }, rule: CellRule::Memory { split: 34.0 } }),
        starting_text: "00 7F 45 4C\n04 02 01 01\n08\n0C\n10",
        starting_size: 11.0,
        pins: &[pin(56.0, 0.0, Side::Top), right(112.0, 50.0), pin(56.0, 100.0, Side::Bottom), left(0.0, 50.0)],
        ..ShapeDef::DEFAULT
    },
    ShapeDef {
        id: "hw.bus",
        name: "Bus",
        words: "data bus",
        width: 152.0,
        height: 40.0,
        outline: &[
            Move(0.0, 20.0),
            Line(20.0, 0.0),
            Line(20.0, 10.0),
            Line(132.0, 10.0),
            Line(132.0, 0.0),
            Line(152.0, 20.0),
            Line(132.0, 40.0),
            Line(132.0, 30.0),
            Line(20.0, 30.0),
            Line(20.0, 40.0),
            Close,
        ],
        // The shaft: too tight to wrap or to grow to fit, so one line.
        label: centred(20.0, 10.0, 112.0, 20.0),
        band: Band::Tight,
        starting_text: "32",
        starting_size: 14.0,
        pins: &[pin(76.0, 10.0, Side::Top), right(152.0, 20.0), pin(76.0, 30.0, Side::Bottom), left(0.0, 20.0)],
        ..ShapeDef::DEFAULT
    },
    ShapeDef {
        id: "hw.clock",
        name: "Clock",
        words: "clk oscillator",
        width: 72.0,
        height: 96.0,
        outline: &[
            Move(4.0, 0.0),
            Line(68.0, 0.0),
            Arc(4.0, 4.0, false, true, 72.0, 4.0),
            Line(72.0, 68.0),
            Arc(4.0, 4.0, false, true, 68.0, 72.0),
            Line(4.0, 72.0),
            Arc(4.0, 4.0, false, true, 0.0, 68.0),
            Line(0.0, 4.0),
            Arc(4.0, 4.0, false, true, 4.0, 0.0),
            Close,
        ],
        lines: &[
            Move(12.0, 48.0),
            Line(24.0, 48.0),
            Line(24.0, 24.0),
            Line(40.0, 24.0),
            Line(40.0, 48.0),
            Line(52.0, 48.0),
            Line(52.0, 24.0),
            Line(60.0, 24.0),
        ],
        // Under the square.
        label: centred(0.0, 72.0, 72.0, 24.0),
        label_outside_outline: true,
        starting_text: "clk",
        starting_size: 14.0,
        band: Band::Tight,
        pins: &[right(72.0, 36.0)],
        pins_only: true,
        ..ShapeDef::DEFAULT
    },
    ShapeDef {
        id: "hw.ground",
        name: "Ground",
        words: "gnd earth",
        width: 48.0,
        height: 48.0,
        lines: &[
            Move(24.0, 0.0),
            Line(24.0, 24.0),
            Move(2.0, 24.0),
            Line(46.0, 24.0),
            Move(10.0, 34.0),
            Line(38.0, 34.0),
            Move(18.0, 44.0),
            Line(30.0, 44.0),
        ],
        pins: &[pin(24.0, 0.0, Side::Top)],
        pins_only: true,
        ..ShapeDef::DEFAULT
    },
    ShapeDef {
        id: "hw.power",
        name: "Power",
        words: "vcc vdd supply",
        width: 48.0,
        height: 48.0,
        lines: &[Move(24.0, 48.0), Line(24.0, 20.0), Move(4.0, 20.0), Line(44.0, 20.0)],
        // Above the bar.
        label: centred(0.0, 0.0, 48.0, 20.0),
        label_outside_outline: true,
        starting_text: "VCC",
        starting_size: 12.0,
        band: Band::Tight,
        pins: &[pin(24.0, 48.0, Side::Bottom)],
        pins_only: true,
        ..ShapeDef::DEFAULT
    },
];

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// The mock's `d` attribute as the catalogue writes a path. Knows the commands the
    /// "Hardware" board uses; arcs have no axis rotation.
    pub(in super::super) fn svg(d: &str) -> Vec<Seg> {
        let mut spaced = String::new();
        for c in d.chars() {
            if c.is_ascii_alphabetic() {
                spaced.extend([' ', c, ' ']);
            } else {
                spaced.push(c);
            }
        }
        let mut words = spaced.split_whitespace().peekable();
        let (mut out, mut at, mut start, mut command) = (Vec::new(), (0.0, 0.0), (0.0, 0.0), ' ');
        while let Some(word) = words.peek().copied() {
            if word.starts_with(|c: char| c.is_ascii_alphabetic()) {
                command = word.chars().next().unwrap();
                words.next();
                if command == 'Z' {
                    out.push(Close);
                    at = start;
                    continue;
                }
            }
            let mut n = || -> f32 { words.next().unwrap().parse().unwrap() };
            let rel = if command.is_ascii_lowercase() { at } else { (0.0, 0.0) };
            match command.to_ascii_uppercase() {
                'M' => {
                    at = (rel.0 + n(), rel.1 + n());
                    start = at;
                    out.push(Move(at.0, at.1));
                    // Further pairs are lines.
                    command = if command == 'm' { 'l' } else { 'L' };
                }
                'L' => {
                    at = (rel.0 + n(), rel.1 + n());
                    out.push(Line(at.0, at.1));
                }
                'H' => {
                    at.0 = rel.0 + n();
                    out.push(Line(at.0, at.1));
                }
                'V' => {
                    at.1 = rel.1 + n();
                    out.push(Line(at.0, at.1));
                }
                'C' => {
                    let v: [f32; 6] = std::array::from_fn(|_| n());
                    at = (rel.0 + v[4], rel.1 + v[5]);
                    out.push(Cubic(rel.0 + v[0], rel.1 + v[1], rel.0 + v[2], rel.1 + v[3], at.0, at.1));
                }
                'A' => {
                    let (rx, ry, _, large, sweep) = (n(), n(), n(), n(), n());
                    at = (rel.0 + n(), rel.1 + n());
                    out.push(Arc(rx, ry, large != 0.0, sweep != 0.0, at.0, at.1));
                }
                other => panic!("{other} in {d}"),
            }
        }
        out
    }

    type Points = &'static [(f32, f32, Side)];
    use Side::{Bottom as B, Left as L, Right as R, Top as T};

    #[track_caller]
    fn check(id: &str, name: &str, size: (f32, f32), outline: &str, lines: &str, points: Points) {
        let s = SHAPES.iter().find(|s| s.id == id).unwrap_or_else(|| panic!("{id}"));
        assert_eq!((s.name, (s.width, s.height)), (name, size), "{id}");
        assert_eq!(s.outline, svg(outline), "{id} outline");
        assert_eq!(s.lines, svg(lines), "{id} lines");
        let got: Vec<_> = s.pins.iter().map(|p| (p.x, p.y, p.side)).collect();
        assert_eq!(got, points, "{id}");
        assert_eq!(s.pins_only, !["hw.bus", "hw.register", "hw.memory"].contains(&id), "{id}");
        assert!(s.edges.is_none() && s.details.is_empty() && !s.no_fill && !s.dashed, "{id}");
    }

    const TWO: Points = &[(0.0, 18.0, L), (0.0, 46.0, L), (96.0, 32.0, R)];
    const ONE: Points = &[(0.0, 32.0, L), (96.0, 32.0, R)];
    const AND: &str = "M18 4H44A28 28 0 0 1 44 60H18Z";
    const OR: &str = "M14 4H32C54 4 68 16 76 32C68 48 54 60 32 60H14C24 42 24 22 14 4Z";

    #[test]
    fn gates_match_the_mock_and_the_table() {
        let size = (96.0, 64.0);
        check("hw.and", "AND", size, AND, "M0 18L18 18M0 46L18 46M72 32L96 32", TWO);
        check("hw.or", "OR", size, OR, "M0 18L20 18M0 46L20 46M76 32L96 32", TWO);
        check(
            "hw.not",
            "NOT",
            size,
            "M20 6L64 32L20 58ZM64.5 32a5 5 0 1 1 10 0a5 5 0 1 1 -10 0Z",
            "M0 32L20 32M74.5 32L96 32",
            ONE,
        );
        check(
            "hw.nand",
            "NAND",
            size,
            &format!("{AND}M72.5 32a5 5 0 1 1 10 0a5 5 0 1 1 -10 0Z"),
            "M0 18L18 18M0 46L18 46M82.5 32L96 32",
            TWO,
        );
        let nor = format!("{OR}M76.5 32a5 5 0 1 1 10 0a5 5 0 1 1 -10 0Z");
        check("hw.nor", "NOR", size, &nor, "M0 18L20 18M0 46L20 46M86.5 32L96 32", TWO);
        check("hw.xor", "XOR", size, OR, "M6 4C16 22 16 42 6 60M0 18L12 18M0 46L12 46M76 32L96 32", TWO);
        check("hw.xnor", "XNOR", size, &nor, "M6 4C16 22 16 42 6 60M0 18L12 18M0 46L12 46M86.5 32L96 32", TWO);
        check("hw.buffer", "Buffer", size, "M20 6L64 32L20 58Z", "M0 32L20 32M64 32L96 32", ONE);
        for s in &SHAPES[..8] {
            assert_eq!(s.label, Label::None, "{}", s.id);
        }
    }

    #[test]
    fn processor_parts_match_the_mock_and_the_table() {
        check(
            "hw.multiplexer",
            "Multiplexer",
            (88.0, 104.0),
            "M18 0L66 20L66 72L18 92Z",
            "M0 26L18 26M0 66L18 66M66 46L88 46M42 82L42 104",
            &[(0.0, 26.0, L), (0.0, 66.0, L), (88.0, 46.0, R), (42.0, 104.0, B)],
        );
        check(
            "hw.demultiplexer",
            "Demultiplexer",
            (88.0, 104.0),
            "M22 20L70 0L70 92L22 72Z",
            "M0 46L22 46M70 26L88 26M70 66L88 66M46 82L46 104",
            &[(0.0, 46.0, L), (88.0, 26.0, R), (88.0, 66.0, R), (46.0, 104.0, B)],
        );
        check(
            "hw.decoder",
            "Decoder",
            (104.0, 100.0),
            "M20 0h64a2 2 0 0 1 2 2v96a2 2 0 0 1 -2 2h-64a2 2 0 0 1 -2 -2v-96a2 2 0 0 1 2 -2Z",
            "M0 32L18 32M0 68L18 68M86 14L104 14M86 38L104 38M86 62L104 62M86 86L104 86",
            &[(0.0, 32.0, L), (0.0, 68.0, L), (104.0, 14.0, R), (104.0, 38.0, R), (104.0, 62.0, R), (104.0, 86.0, R)],
        );
        check(
            "hw.flip-flop",
            "Flip-flop",
            (112.0, 88.0),
            "M20 0h72a2 2 0 0 1 2 2v84a2 2 0 0 1 -2 2h-72a2 2 0 0 1 -2 -2v-84a2 2 0 0 1 2 -2Z",
            "M0 24L18 24M0 64L18 64M94 24L112 24M94 64L112 64M18 56L30 64L18 72",
            &[(0.0, 24.0, L), (0.0, 64.0, L), (112.0, 24.0, R), (112.0, 64.0, R)],
        );
        check(
            "hw.adder",
            "Adder",
            (104.0, 88.0),
            "M20 0h64a2 2 0 0 1 2 2v84a2 2 0 0 1 -2 2h-64a2 2 0 0 1 -2 -2v-84a2 2 0 0 1 2 -2Z",
            "M0 24L18 24M0 64L18 64M86 44L104 44",
            &[(0.0, 24.0, L), (0.0, 64.0, L), (104.0, 44.0, R)],
        );
        check(
            "hw.alu",
            "ALU",
            (80.0, 108.0),
            "M0 0L80 28L80 80L0 108L0 66L16 54L0 42Z",
            "",
            &[(0.0, 21.0, L), (0.0, 87.0, L), (80.0, 54.0, R), (40.0, 14.0, T)],
        );
        check(
            "hw.bus",
            "Bus",
            (152.0, 40.0),
            "M0 20L20 0L20 10L132 10L132 0L152 20L132 40L132 30L20 30L20 40Z",
            "",
            &[(76.0, 10.0, T), (152.0, 20.0, R), (76.0, 30.0, B), (0.0, 20.0, L)],
        );
        check(
            "hw.clock",
            "Clock",
            (72.0, 96.0),
            "M4 0h64a4 4 0 0 1 4 4v64a4 4 0 0 1 -4 4h-64a4 4 0 0 1 -4 -4v-64a4 4 0 0 1 4 -4Z",
            "M12 48h12V24h16v24h12V24h8",
            &[(72.0, 36.0, R)],
        );
        check(
            "hw.ground",
            "Ground",
            (48.0, 48.0),
            "",
            "M24 0L24 24M2 24L46 24M10 34L38 34M18 44L30 44",
            &[(24.0, 0.0, T)],
        );
        check("hw.power", "Power", (48.0, 48.0), "", "M24 48L24 20M4 20L44 20", &[(24.0, 48.0, B)]);
    }

    #[test]
    fn register_and_memory_match_the_mock_and_the_table() {
        check(
            "hw.register",
            "Register",
            (152.0, 44.0),
            "M2 0h148a2 2 0 0 1 2 2v40a2 2 0 0 1 -2 2h-148a2 2 0 0 1 -2 -2v-40a2 2 0 0 1 2 -2Z",
            // The cells' dividers come from the text.
            "M0 32L152 32M70 44L76 34L82 44",
            &[(76.0, 0.0, T), (152.0, 22.0, R), (76.0, 44.0, B), (0.0, 22.0, L)],
        );
        check(
            "hw.memory",
            "Memory",
            (112.0, 100.0),
            "M2 0h108a2 2 0 0 1 2 2v96a2 2 0 0 1 -2 2h-108a2 2 0 0 1 -2 -2v-96a2 2 0 0 1 2 -2Z",
            "M34 0L34 100",
            &[(56.0, 0.0, T), (112.0, 50.0, R), (56.0, 100.0, B), (0.0, 50.0, L)],
        );
    }

    #[test]
    fn fixed_letters_and_starting_text_are_the_mocks() {
        let find = |id: &str| SHAPES.iter().find(|s| s.id == format!("hw.{id}")).unwrap();
        let letters = |id: &str| -> Vec<(char, f32, f32, f32)> {
            find(id).letters.iter().map(|l| (l.glyph, l.x, l.y, l.size)).collect()
        };
        assert_eq!(letters("multiplexer"), [('0', 27.0, 30.0, 12.0), ('1', 27.0, 70.0, 12.0), ('M', 50.0, 50.0, 13.0)]);
        assert_eq!(letters("demultiplexer"), [('0', 61.0, 30.0, 12.0), ('1', 61.0, 70.0, 12.0), ('D', 38.0, 50.0, 13.0)]);
        assert_eq!(
            letters("flip-flop"),
            [('D', 30.0, 28.5, 13.0), ('Q', 82.0, 28.5, 13.0), ('Q', 82.0, 68.5, 13.0), (BAR, 82.0, 68.5, 13.0)]
        );
        assert_eq!(letters("adder"), [('A', 29.0, 28.5, 12.0), ('B', 29.0, 68.5, 12.0), ('Σ', 58.0, 52.0, 22.0)]);
        for (id, text, size) in
            [("decoder", "2:4", 14.0), ("alu", "ALU", 14.0), ("bus", "32", 14.0), ("clock", "clk", 14.0), ("power", "VCC", 12.0)]
        {
            assert_eq!((find(id).starting_text, find(id).starting_size), (text, size), "{id}");
        }
    }

    #[test]
    fn the_pack_is_in_the_mocks_order() {
        let ids = [
            "and", "or", "not", "nand", "nor", "xor", "xnor", "buffer", "multiplexer", "demultiplexer", "decoder",
            "flip-flop", "register", "adder", "alu", "memory", "bus", "clock", "ground", "power",
        ];
        assert_eq!(SHAPES.iter().map(|s| s.id).collect::<Vec<_>>(), ids.map(|id| format!("hw.{id}")));
        // Those with no label, and where the others put theirs.
        let labels = [
            ("decoder", (18.0, 0.0, 68.0, 100.0)),
            ("alu", (16.0, 28.0, 64.0, 52.0)),
            ("register", (0.0, 0.0, 152.0, 32.0)),
            ("memory", (0.0, 0.0, 112.0, 100.0)),
        ];
        let tight = [("bus", (20.0, 10.0, 112.0, 20.0)), ("clock", (0.0, 72.0, 72.0, 24.0)), ("power", (0.0, 0.0, 48.0, 20.0))];
        for s in SHAPES {
            let id = s.id.strip_prefix("hw.").unwrap();
            let want = labels.iter().chain(&tight).find(|l| l.0 == id);
            let want = want.map_or(Label::None, |&(_, (x, y, w, h))| centred(x, y, w, h));
            assert_eq!(s.label, want, "{id}");
            assert_eq!(s.band == Band::Tight, tight.iter().any(|l| l.0 == id), "{id}");
        }
    }
}
