//! Theory, data and ML shapes: automata, data structures and neural networks. Sizes, paths
//! and points are the mock's "Theory, data and ML" board, but for the layer, whose label is
//! under it rather than sideways, and the shapes with cells, whose cells come from their text.
//! The mock insets the state and operator circles by a unit for its stroke; here they touch
//! the box, as the flowchart's do, so that their attachment points are on them.

use super::Seg::{self, Arc, Close, Line, Move};
use super::{Band, CellRule, Cells, Label, Letter, Pack, Pin, Rect, ShapeDef, Side};

pub const PACK: Pack = Pack { id: "th", name: "Theory, data and ML", shapes: SHAPES };

const fn pin(x: f32, y: f32, side: Side) -> Pin {
    Pin { x, y, side }
}

const fn top(x: f32, y: f32) -> Pin {
    pin(x, y, Side::Top)
}

const fn right(x: f32, y: f32) -> Pin {
    pin(x, y, Side::Right)
}

const fn bottom(x: f32, y: f32) -> Pin {
    pin(x, y, Side::Bottom)
}

const fn left(x: f32, y: f32) -> Pin {
    pin(x, y, Side::Left)
}

const fn area(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect { x, y, w, h }
}

const fn centred(x: f32, y: f32, w: f32, h: f32) -> Label {
    Label::Centred(area(x, y, w, h))
}

/// A circle, as the mock writes one: two half arcs from its left.
macro_rules! circle {
    ($x:literal, $y:literal, $r:literal) => {
        &[
            Move($x, $y),
            Arc($r, $r, true, true, $x + $r + $r, $y),
            Arc($r, $r, true, true, $x, $y),
            Close,
        ]
    };
}

/// A box with 2-unit corners from `x` to `x + w` and from the top to `h`.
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

/// A whole box with square corners.
macro_rules! square {
    ($w:literal, $h:literal) => {
        &[Move(0.0, 0.0), Line($w, 0.0), Line($w, $h), Line(0.0, $h), Close]
    };
}

/// A dot of radius `r` whose left is at `x`, on the middle line of a 44-high node.
macro_rules! dot {
    ($x:literal, $r:literal) => {
        [Move($x, 22.0), Arc($r, $r, true, true, $x + $r + $r, 22.0), Arc($r, $r, true, true, $x, 22.0), Close]
    };
}

const ONE_DOT: &[Seg] = &dot!(64.0, 4.0);

const TWO_DOTS: &[Seg] = &[
    Move(38.0, 22.0),
    Arc(4.0, 4.0, true, true, 46.0, 22.0),
    Arc(4.0, 4.0, true, true, 38.0, 22.0),
    Close,
    Move(110.0, 22.0),
    Arc(4.0, 4.0, true, true, 118.0, 22.0),
    Arc(4.0, 4.0, true, true, 110.0, 22.0),
    Close,
];

/// The four points of a 68 x 68 state.
const STATE_PINS: &[Pin] = &[top(34.0, 0.0), right(68.0, 34.0), bottom(34.0, 68.0), left(0.0, 34.0)];

/// The four points of a 44 x 44 shape.
const SMALL_PINS: &[Pin] = &[top(22.0, 0.0), right(44.0, 22.0), bottom(22.0, 44.0), left(0.0, 22.0)];

const fn cells(x: f32, y: f32, w: f32, h: f32, rule: CellRule) -> Option<Cells> {
    Some(Cells { area: area(x, y, w, h), rule })
}

const SHAPES: &[ShapeDef] = &[
    ShapeDef {
        id: "th.start-state",
        name: "Start state",
        words: "initial automaton fsm dfa nfa",
        width: 100.0,
        height: 68.0,
        outline: circle!(33.0, 34.0, 33.0),
        lines: &[Move(0.0, 34.0), Line(32.0, 34.0), Move(26.65, 29.49), Line(32.0, 34.0), Line(26.65, 38.51)],
        label: centred(34.0, 2.0, 64.0, 64.0),
        starting_size: 14.0,
        pins: &[top(66.0, 1.0), right(99.0, 34.0), bottom(66.0, 67.0)],
        ..ShapeDef::DEFAULT
    },
    ShapeDef {
        id: "th.state",
        name: "State",
        words: "automaton fsm dfa nfa",
        width: 68.0,
        height: 68.0,
        outline: circle!(0.0, 34.0, 34.0),
        label: centred(2.0, 2.0, 64.0, 64.0),
        starting_size: 14.0,
        pins: STATE_PINS,
        ..ShapeDef::DEFAULT
    },
    ShapeDef {
        id: "th.accepting",
        name: "Accepting state",
        words: "final automaton fsm dfa nfa",
        width: 68.0,
        height: 68.0,
        outline: circle!(0.0, 34.0, 34.0),
        lines: circle!(7.0, 34.0, 27.0),
        // The inner circle.
        label: centred(7.0, 7.0, 54.0, 54.0),
        starting_size: 14.0,
        pins: STATE_PINS,
        ..ShapeDef::DEFAULT
    },
    ShapeDef {
        id: "th.array",
        name: "Array",
        words: "vector list",
        width: 160.0,
        height: 60.0,
        outline: body!(0.0, 160.0, 40.0),
        label: centred(0.0, 0.0, 160.0, 40.0),
        cells: cells(0.0, 0.0, 160.0, 40.0, CellRule::Across { boxes: false, index: Some((56.0, 11.0)) }),
        starting_text: "7\n3\n9\n1\n4",
        starting_size: 14.0,
        pins: &[left(0.0, 20.0), right(160.0, 20.0)],
        ..ShapeDef::DEFAULT
    },
    ShapeDef {
        id: "th.stack",
        name: "Stack",
        words: "lifo call stack",
        width: 84.0,
        height: 104.0,
        outline: square!(84.0, 104.0),
        unseen_outline: true,
        edges: Some(&[]),
        // The walls, and the arrow into the top.
        lines: &[
            Move(0.0, 14.0),
            Line(0.0, 104.0),
            Line(84.0, 104.0),
            Line(84.0, 14.0),
            Move(42.0, 0.0),
            Line(42.0, 24.0),
            Move(46.51, 18.65),
            Line(42.0, 24.0),
            Line(37.49, 18.65),
        ],
        label: centred(8.0, 30.0, 68.0, 66.0),
        cells: cells(8.0, 30.0, 68.0, 66.0, CellRule::Down { boxes: true }),
        starting_text: "read\nparse\nmain",
        starting_size: 12.0,
        pins: &[top(42.0, 0.0), right(84.0, 52.0), bottom(42.0, 104.0), left(0.0, 52.0)],
        ..ShapeDef::DEFAULT
    },
    ShapeDef {
        id: "th.queue",
        name: "Queue (FIFO)",
        words: "fifo buffer",
        width: 160.0,
        height: 48.0,
        outline: square!(160.0, 48.0),
        unseen_outline: true,
        edges: Some(&[]),
        // The rails, and an arrow in and one out.
        lines: &[
            Move(28.0, 0.0),
            Line(132.0, 0.0),
            Move(28.0, 48.0),
            Line(132.0, 48.0),
            Move(0.0, 24.0),
            Line(26.0, 24.0),
            Move(20.65, 19.49),
            Line(26.0, 24.0),
            Line(20.65, 28.51),
            Move(134.0, 24.0),
            Line(160.0, 24.0),
            Move(154.65, 19.49),
            Line(160.0, 24.0),
            Line(154.65, 28.51),
        ],
        label: centred(38.0, 8.0, 84.0, 32.0),
        cells: cells(38.0, 8.0, 84.0, 32.0, CellRule::Across { boxes: true, index: None }),
        starting_text: "c\nb\na",
        starting_size: 13.0,
        pins: &[top(80.0, 0.0), right(160.0, 24.0), bottom(80.0, 48.0), left(0.0, 24.0)],
        ..ShapeDef::DEFAULT
    },
    ShapeDef {
        id: "th.list-node",
        name: "Linked-list node",
        words: "pointer",
        width: 116.0,
        height: 44.0,
        outline: body!(0.0, 84.0, 44.0),
        lines: &[
            Move(52.0, 0.0),
            Line(52.0, 44.0),
            Move(68.0, 22.0),
            Line(116.0, 22.0),
            Move(110.65, 17.49),
            Line(116.0, 22.0),
            Line(110.65, 26.51),
        ],
        details: ONE_DOT,
        round_details: true,
        label: centred(0.0, 0.0, 52.0, 44.0),
        starting_size: 14.0,
        pins: &[left(0.0, 22.0), right(116.0, 22.0)],
        ..ShapeDef::DEFAULT
    },
    ShapeDef {
        id: "th.doubly-node",
        name: "Doubly linked node",
        words: "pointer",
        width: 156.0,
        height: 44.0,
        outline: body!(28.0, 100.0, 44.0),
        lines: &[
            Move(56.0, 0.0),
            Line(56.0, 44.0),
            Move(100.0, 0.0),
            Line(100.0, 44.0),
            Move(114.0, 22.0),
            Line(156.0, 22.0),
            Move(150.65, 17.49),
            Line(156.0, 22.0),
            Line(150.65, 26.51),
            Move(42.0, 22.0),
            Line(0.0, 22.0),
            Move(5.35, 26.51),
            Line(0.0, 22.0),
            Line(5.35, 17.49),
        ],
        details: TWO_DOTS,
        round_details: true,
        label: centred(56.0, 0.0, 44.0, 44.0),
        starting_size: 14.0,
        pins: &[left(0.0, 22.0), right(156.0, 22.0)],
        ..ShapeDef::DEFAULT
    },
    ShapeDef {
        id: "th.null",
        name: "Null pointer",
        words: "nil",
        width: 44.0,
        height: 44.0,
        outline: body!(0.0, 44.0, 44.0),
        lines: &[Move(0.0, 44.0), Line(44.0, 0.0)],
        pins: SMALL_PINS,
        ..ShapeDef::DEFAULT
    },
    ShapeDef {
        id: "th.tree-node",
        name: "Tree node",
        words: "binary tree",
        width: 84.0,
        height: 84.0,
        outline: circle!(16.0, 26.0, 26.0),
        lines: &[Move(26.0, 46.5), Line(4.0, 82.0), Move(58.0, 46.5), Line(80.0, 82.0)],
        label: centred(16.0, 0.0, 52.0, 52.0),
        starting_size: 14.0,
        pins: &[top(42.0, 0.0), bottom(4.0, 82.0), bottom(80.0, 82.0)],
        ..ShapeDef::DEFAULT
    },
    ShapeDef {
        id: "th.subtree",
        name: "Subtree",
        words: "tree triangle",
        width: 100.0,
        height: 92.0,
        outline: &[Move(50.0, 0.0), Line(100.0, 92.0), Line(0.0, 92.0), Close],
        // The lower part.
        label: centred(17.0, 36.0, 66.0, 54.0),
        starting_size: 14.0,
        pins: &[top(50.0, 0.0)],
        ..ShapeDef::DEFAULT
    },
    ShapeDef {
        id: "th.hash-table",
        name: "Hash table",
        words: "map dictionary hash map",
        width: 152.0,
        height: 100.0,
        // The bucket column.
        outline: body!(0.0, 36.0, 100.0),
        label: centred(0.0, 0.0, 36.0, 100.0),
        cells: cells(0.0, 0.0, 152.0, 100.0, CellRule::HashTable { bucket: 36.0, from: 60.0 }),
        starting_text: "ada\n\nbob eve\n",
        starting_size: 11.0,
        pins: &[top(18.0, 0.0), bottom(18.0, 100.0), left(0.0, 50.0)],
        ..ShapeDef::DEFAULT
    },
    ShapeDef {
        id: "th.memory-layout",
        name: "Memory layout",
        words: "address space segments heap",
        width: 112.0,
        height: 108.0,
        outline: body!(0.0, 112.0, 108.0),
        label: centred(0.0, 0.0, 112.0, 108.0),
        cells: cells(0.0, 0.0, 112.0, 108.0, CellRule::Down { boxes: false }),
        starting_text: "Stack\nfree\nHeap\nText",
        starting_size: 12.0,
        pins: &[top(56.0, 0.0), right(112.0, 54.0), bottom(56.0, 108.0), left(0.0, 54.0)],
        ..ShapeDef::DEFAULT
    },
    ShapeDef {
        id: "th.tensor",
        name: "Tensor",
        words: "cube",
        width: 96.0,
        height: 120.0,
        outline: &[
            Move(0.0, 24.0),
            Line(72.0, 24.0),
            Line(72.0, 96.0),
            Line(0.0, 96.0),
            Close,
            Move(0.0, 24.0),
            Line(24.0, 0.0),
            Line(96.0, 0.0),
            Line(72.0, 24.0),
            Close,
            Move(72.0, 24.0),
            Line(96.0, 0.0),
            Line(96.0, 72.0),
            Line(72.0, 96.0),
            Close,
        ],
        lines: &[
            Move(24.0, 24.0),
            Line(24.0, 96.0),
            Move(24.0, 24.0),
            Line(48.0, 0.0),
            Move(48.0, 24.0),
            Line(48.0, 96.0),
            Move(48.0, 24.0),
            Line(72.0, 0.0),
            Move(0.0, 48.0),
            Line(72.0, 48.0),
            Move(72.0, 48.0),
            Line(96.0, 24.0),
            Move(0.0, 72.0),
            Line(72.0, 72.0),
            Move(72.0, 72.0),
            Line(96.0, 48.0),
            Move(12.0, 12.0),
            Line(84.0, 12.0),
            Move(84.0, 12.0),
            Line(84.0, 84.0),
        ],
        // The strip underneath.
        label: centred(0.0, 96.0, 96.0, 24.0),
        label_outside_outline: true,
        band: Band::Tight,
        starting_size: 14.0,
        pins: &[top(48.0, 0.0), right(96.0, 48.0), bottom(48.0, 96.0), left(0.0, 48.0)],
        ..ShapeDef::DEFAULT
    },
    ShapeDef {
        id: "th.layer",
        name: "Layer",
        words: "dense",
        width: 104.0,
        height: 128.0,
        outline: &[
            Move(24.0, 14.0),
            Line(64.0, 14.0),
            Line(64.0, 104.0),
            Line(24.0, 104.0),
            Close,
            Move(24.0, 14.0),
            Line(38.0, 0.0),
            Line(78.0, 0.0),
            Line(64.0, 14.0),
            Close,
            Move(64.0, 14.0),
            Line(78.0, 0.0),
            Line(78.0, 90.0),
            Line(64.0, 104.0),
            Close,
        ],
        label: centred(0.0, 104.0, 104.0, 24.0),
        label_outside_outline: true,
        band: Band::Tight,
        starting_size: 12.0,
        pins: &[top(58.0, 0.0), right(78.0, 45.0), bottom(44.0, 104.0), left(24.0, 59.0)],
        ..ShapeDef::DEFAULT
    },
    ShapeDef {
        id: "th.neuron",
        name: "Neuron",
        words: "perceptron",
        width: 112.0,
        height: 72.0,
        outline: circle!(28.0, 36.0, 30.0),
        lines: &[
            Move(0.0, 8.0),
            Line(33.0, 19.0),
            Move(0.0, 36.0),
            Line(28.0, 36.0),
            Move(0.0, 64.0),
            Line(33.0, 53.0),
            Move(88.0, 36.0),
            Line(112.0, 36.0),
            Move(106.65, 31.49),
            Line(112.0, 36.0),
            Line(106.65, 40.51),
            Move(58.0, 6.0),
            Line(58.0, 66.0),
        ],
        letters: &[Letter { glyph: 'Σ', x: 44.0, y: 42.0, size: 16.0 }, Letter { glyph: 'f', x: 72.0, y: 41.5, size: 16.0 }],
        pins: &[left(0.0, 8.0), left(0.0, 36.0), left(0.0, 64.0), right(112.0, 36.0)],
        pins_only: true,
        ..ShapeDef::DEFAULT
    },
    ShapeDef {
        id: "th.operator",
        name: "Operator",
        words: "op multiply",
        width: 44.0,
        height: 44.0,
        outline: circle!(0.0, 22.0, 22.0),
        label: centred(0.0, 0.0, 44.0, 44.0),
        starting_text: "×",
        starting_size: 22.0,
        pins: SMALL_PINS,
        ..ShapeDef::DEFAULT
    },
    ShapeDef {
        id: "th.matrix",
        name: "Matrix",
        words: "array 2d grid",
        width: 104.0,
        height: 88.0,
        // The brackets: no outline.
        lines: &[
            Move(12.0, 0.0),
            Line(0.0, 0.0),
            Line(0.0, 88.0),
            Line(12.0, 88.0),
            Move(92.0, 0.0),
            Line(104.0, 0.0),
            Line(104.0, 88.0),
            Line(92.0, 88.0),
        ],
        label: centred(10.0, 6.0, 84.0, 78.0),
        cells: cells(10.0, 6.0, 84.0, 78.0, CellRule::Matrix),
        starting_text: "1 0 0\n0 1 0\n0 0 1",
        starting_size: 15.0,
        pins: &[left(0.0, 44.0), right(104.0, 44.0)],
        pins_only: true,
        ..ShapeDef::DEFAULT
    },
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shapes::hardware::tests::svg;
    use Side::{Bottom as B, Left as L, Right as R, Top as T};

    type Points = &'static [(f32, f32, Side)];

    struct Want {
        id: &'static str,
        name: &'static str,
        size: (f32, f32),
        outline: &'static str,
        /// What the mock strokes apart from the outline.
        lines: &'static str,
        dots: &'static str,
        points: Points,
        text_size: f32,
    }

    const fn want(
        id: &'static str,
        name: &'static str,
        size: (f32, f32),
        outline: &'static str,
        lines: &'static str,
        points: Points,
        text_size: f32,
    ) -> Want {
        Want { id, name, size, outline, lines, dots: "", points, text_size }
    }

    const FOUR: Points = &[(34.0, 0.0, T), (68.0, 34.0, R), (34.0, 68.0, B), (0.0, 34.0, L)];
    const SMALL: Points = &[(22.0, 0.0, T), (44.0, 22.0, R), (22.0, 44.0, B), (0.0, 22.0, L)];
    // The mock's circles for these two are inset by a unit.
    const STATE: &str = "M0 34a34 34 0 1 1 68 0a34 34 0 1 1 -68 0Z";

    const WANT: &[Want] = &[
        want(
            "th.start-state",
            "Start state",
            (100.0, 68.0),
            "M33 34a33 33 0 1 1 66 0a33 33 0 1 1 -66 0Z",
            "M0 34L32 34M26.65 29.49L32 34L26.65 38.51",
            &[(66.0, 1.0, T), (99.0, 34.0, R), (66.0, 67.0, B)],
            14.0,
        ),
        want("th.state", "State", (68.0, 68.0), STATE, "", FOUR, 14.0),
        want(
            "th.accepting",
            "Accepting state",
            (68.0, 68.0),
            STATE,
            "M7 34a27 27 0 1 1 54 0a27 27 0 1 1 -54 0Z",
            FOUR,
            14.0,
        ),
        Want {
            dots: "M64 22a4 4 0 1 1 8 0a4 4 0 1 1 -8 0Z",
            ..want(
                "th.list-node",
                "Linked-list node",
                (116.0, 44.0),
                "M2 0h80a2 2 0 0 1 2 2v40a2 2 0 0 1 -2 2h-80a2 2 0 0 1 -2 -2v-40a2 2 0 0 1 2 -2Z",
                "M52 0L52 44M68 22L116 22M110.65 17.49L116 22L110.65 26.51",
                &[(0.0, 22.0, L), (116.0, 22.0, R)],
                14.0,
            )
        },
        Want {
            dots: "M38 22a4 4 0 1 1 8 0a4 4 0 1 1 -8 0ZM110 22a4 4 0 1 1 8 0a4 4 0 1 1 -8 0Z",
            ..want(
                "th.doubly-node",
                "Doubly linked node",
                (156.0, 44.0),
                "M30 0h96a2 2 0 0 1 2 2v40a2 2 0 0 1 -2 2h-96a2 2 0 0 1 -2 -2v-40a2 2 0 0 1 2 -2Z",
                "M56 0L56 44M100 0L100 44M114 22L156 22M150.65 17.49L156 22L150.65 26.51M42 22L0 22M5.35 26.51L0 22L5.35 17.49",
                &[(0.0, 22.0, L), (156.0, 22.0, R)],
                14.0,
            )
        },
        want(
            "th.null",
            "Null pointer",
            (44.0, 44.0),
            "M2 0h40a2 2 0 0 1 2 2v40a2 2 0 0 1 -2 2h-40a2 2 0 0 1 -2 -2v-40a2 2 0 0 1 2 -2Z",
            "M0 44L44 0",
            SMALL,
            0.0,
        ),
        want(
            "th.tree-node",
            "Tree node",
            (84.0, 84.0),
            "M16 26a26 26 0 1 1 52 0a26 26 0 1 1 -52 0Z",
            "M26 46.5L4 82M58 46.5L80 82",
            &[(42.0, 0.0, T), (4.0, 82.0, B), (80.0, 82.0, B)],
            14.0,
        ),
        want("th.subtree", "Subtree", (100.0, 92.0), "M50 0L100 92L0 92Z", "", &[(50.0, 0.0, T)], 14.0),
        want(
            "th.tensor",
            "Tensor",
            (96.0, 120.0),
            "M0 24h72v72h-72ZM0 24L24 0L96 0L72 24ZM72 24L96 0L96 72L72 96Z",
            "M24 24L24 96M24 24L48 0M48 24L48 96M48 24L72 0M0 48L72 48M72 48L96 24M0 72L72 72M72 72L96 48M12 12L84 12M84 12L84 84",
            &[(48.0, 0.0, T), (96.0, 48.0, R), (48.0, 96.0, B), (0.0, 48.0, L)],
            14.0,
        ),
        // The mock's body, 24 to the right.
        want(
            "th.layer",
            "Layer",
            (104.0, 128.0),
            "M24 14h40v90h-40ZM24 14L38 0L78 0L64 14ZM64 14L78 0L78 90L64 104Z",
            "",
            &[(58.0, 0.0, T), (78.0, 45.0, R), (44.0, 104.0, B), (24.0, 59.0, L)],
            12.0,
        ),
        want(
            "th.neuron",
            "Neuron",
            (112.0, 72.0),
            "M28 36a30 30 0 1 1 60 0a30 30 0 1 1 -60 0Z",
            "M0 8L33 19M0 36L28 36M0 64L33 53M88 36L112 36M106.65 31.49L112 36L106.65 40.51M58 6L58 66",
            &[(0.0, 8.0, L), (0.0, 36.0, L), (0.0, 64.0, L), (112.0, 36.0, R)],
            0.0,
        ),
        want("th.operator", "Operator", (44.0, 44.0), "M0 22a22 22 0 1 1 44 0a22 22 0 1 1 -44 0Z", "", SMALL, 22.0),
        want(
            "th.array",
            "Array",
            (160.0, 60.0),
            "M2 0h156a2 2 0 0 1 2 2v36a2 2 0 0 1 -2 2h-156a2 2 0 0 1 -2 -2v-36a2 2 0 0 1 2 -2Z",
            "",
            &[(0.0, 20.0, L), (160.0, 20.0, R)],
            14.0,
        ),
        // The walls and rails are lines; the outline, the whole box, isn't drawn.
        want(
            "th.stack",
            "Stack",
            (84.0, 104.0),
            "M0 0L84 0L84 104L0 104Z",
            "M0 14L0 104L84 104L84 14M42 0L42 24M46.51 18.65L42 24L37.49 18.65",
            &[(42.0, 0.0, T), (84.0, 52.0, R), (42.0, 104.0, B), (0.0, 52.0, L)],
            12.0,
        ),
        want(
            "th.queue",
            "Queue (FIFO)",
            (160.0, 48.0),
            "M0 0L160 0L160 48L0 48Z",
            "M28 0L132 0M28 48L132 48M0 24L26 24M20.65 19.49L26 24L20.65 28.51M134 24L160 24M154.65 19.49L160 24L154.65 28.51",
            &[(80.0, 0.0, T), (160.0, 24.0, R), (80.0, 48.0, B), (0.0, 24.0, L)],
            13.0,
        ),
        // The bucket column; dividers, dots and chains come from the text.
        want(
            "th.hash-table",
            "Hash table",
            (152.0, 100.0),
            "M2 0h32a2 2 0 0 1 2 2v96a2 2 0 0 1 -2 2h-32a2 2 0 0 1 -2 -2v-96a2 2 0 0 1 2 -2Z",
            "",
            &[(18.0, 0.0, T), (18.0, 100.0, B), (0.0, 50.0, L)],
            11.0,
        ),
        want(
            "th.memory-layout",
            "Memory layout",
            (112.0, 108.0),
            "M2 0h108a2 2 0 0 1 2 2v104a2 2 0 0 1 -2 2h-108a2 2 0 0 1 -2 -2v-104a2 2 0 0 1 2 -2Z",
            "",
            &[(56.0, 0.0, T), (112.0, 54.0, R), (56.0, 108.0, B), (0.0, 54.0, L)],
            12.0,
        ),
        want(
            "th.matrix",
            "Matrix",
            (104.0, 88.0),
            "",
            "M12 0H0V88H12M92 0H104V88H92",
            &[(0.0, 44.0, L), (104.0, 44.0, R)],
            15.0,
        ),
    ];

    fn def(id: &str) -> &'static ShapeDef {
        SHAPES.iter().find(|s| s.id == id).unwrap_or_else(|| panic!("{id}"))
    }

    #[test]
    fn every_shape_matches_the_mock_and_the_tables() {
        assert_eq!(SHAPES.len(), WANT.len());
        for w in WANT {
            let s = def(w.id);
            assert_eq!((s.name, (s.width, s.height)), (w.name, w.size), "{}", w.id);
            assert_eq!(s.outline, svg(w.outline), "{} outline", w.id);
            assert_eq!(s.lines, svg(w.lines), "{} lines", w.id);
            assert_eq!(s.details, svg(w.dots), "{} dots", w.id);
            assert_eq!(s.round_details, !w.dots.is_empty(), "{}", w.id);
            let got: Vec<_> = s.pins.iter().map(|p| (p.x, p.y, p.side)).collect();
            assert_eq!(got, w.points, "{}", w.id);
            assert_eq!(s.starting_size, w.text_size, "{}", w.id);
            assert_eq!(s.label == Label::None, w.text_size == 0.0, "{}", w.id);
            assert_eq!(s.pins_only, ["th.neuron", "th.matrix"].contains(&w.id), "{}", w.id);
            assert_eq!(s.band == Band::Tight, ["th.tensor", "th.layer"].contains(&w.id), "{}", w.id);
        }
    }

    #[test]
    fn the_pack_is_in_the_mocks_order_and_only_some_start_with_text() {
        let ids = [
            "start-state", "state", "accepting", "array", "stack", "queue", "list-node", "doubly-node", "null",
            "tree-node", "subtree", "hash-table", "memory-layout", "tensor", "layer", "neuron", "operator", "matrix",
        ];
        assert_eq!(SHAPES.iter().map(|s| s.id).collect::<Vec<_>>(), ids.map(|id| format!("th.{id}")));
        let texts = [
            ("array", "7\n3\n9\n1\n4"),
            ("stack", "read\nparse\nmain"),
            ("queue", "c\nb\na"),
            ("hash-table", "ada\n\nbob eve\n"),
            ("memory-layout", "Stack\nfree\nHeap\nText"),
            ("operator", "×"),
            ("matrix", "1 0 0\n0 1 0\n0 0 1"),
        ];
        for s in SHAPES {
            let id = s.id.strip_prefix("th.").unwrap();
            assert_eq!(s.starting_text, texts.iter().find(|t| t.0 == id).map_or("", |t| t.1), "{id}");
        }
    }

    #[test]
    fn letters_and_dots_keep_their_proportions() {
        let span = |paths: &[crate::shapes::Path]| {
            let xs = paths.iter().flat_map(|p| &p.points);
            let x = xs.clone().fold((f32::MAX, f32::MIN), |r, p| (r.0.min(p.x), r.1.max(p.x)));
            let y = xs.fold((f32::MAX, f32::MIN), |r, p| (r.0.min(p.y), r.1.max(p.y)));
            (x.1 - x.0, y.1 - y.0)
        };
        for (w, h) in [(116.0, 44.0), (1160.0, 44.0), (116.0, 440.0), (232.0, 132.0)] {
            let k = (w / 116.0_f32).min(h / 44.0);
            let g = def("th.list-node").geometry(area(0.0, 0.0, w, h), 0.01).unwrap();
            let dot = span(&g.details);
            assert!((dot.0 - 8.0 * k).abs() < 0.1 && (dot.1 - 8.0 * k).abs() < 0.1, "{w}x{h} {dot:?}");
        }
        let neuron = |w: f32, h: f32| def("th.neuron").geometry(area(0.0, 0.0, w, h), 0.01).unwrap().letters;
        let plain = neuron(112.0, 72.0);
        assert_eq!(plain.len(), 2);
        for (stretched, k) in [(neuron(1120.0, 72.0), 1.0), (neuron(224.0, 720.0), 2.0)] {
            for (a, b) in plain.iter().zip(&stretched) {
                let (a_size, b_size) = (span(&a.paths), span(&b.paths));
                assert!((b_size.0 - k * a_size.0).abs() < 0.1 && (b_size.1 - k * a_size.1).abs() < 0.1);
                assert!((b.width - k * a.width).abs() < 1e-3 && !b.muted);
            }
        }
    }

    #[test]
    fn search_finds_the_shapes_by_their_other_names() {
        for (query, id) in [
            ("accepting", "th.accepting"),
            ("stack", "th.stack"),
            ("lifo", "th.stack"),
            ("nil", "th.null"),
            ("perceptron", "th.neuron"),
            ("multiply", "th.operator"),
            ("array", "th.array"),
            ("dense", "th.layer"),
        ] {
            assert_eq!(crate::shapes::search(query)[0].id, id, "{query}");
        }
        // UML's start and end states answer to these too, and its pack comes first.
        for (query, id) in [("initial", "th.start-state"), ("final", "th.accepting")] {
            assert!(crate::shapes::search(query).iter().any(|s| s.id == id), "{query}");
        }
        // "ram" is also inside "parallelogram".
        assert!(crate::shapes::search("ram").iter().any(|s| s.id == "hw.memory"));
        assert_eq!(crate::shapes::search("bits")[0].id, "hw.register");
    }
}
