//! BPMN process shapes, and the "Process and wireframe" pack, which lists the wireframe shapes
//! of `wireframe.rs` after them. Sizes, paths and points are the mock's "Process and
//! wireframe" board, but the pool's and lane's title band is 44 wide so that 20 px text fits.

use super::Seg::{self, Arc, Close, Line, Move};
use super::wireframe::{BUTTON, CHECKBOX, IMAGE, INPUT, MENU, PHONE, TABLE, WINDOW};
use super::draw::middles;
use super::{Band, Label, Pack, Rect, ShapeDef};

pub const PACK: Pack = Pack { id: "bp", name: "Process and wireframe", shapes: SHAPES };

const fn centred(x: f32, y: f32, w: f32, h: f32) -> Label {
    Label::Centred(Rect { x, y, w, h })
}

/// An event's circle, 44 across.
const CIRCLE: &[Seg] =
    &[Move(0.0, 22.0), Arc(22.0, 22.0, false, true, 44.0, 22.0), Arc(22.0, 22.0, false, true, 0.0, 22.0), Close];

/// The second ring of an intermediate event.
const RING: &[Seg] =
    &[Move(5.5, 22.0), Arc(16.5, 16.5, false, true, 38.5, 22.0), Arc(16.5, 16.5, false, true, 5.5, 22.0), Close];

const TIMER: &[Seg] = &[
    Move(5.5, 22.0),
    Arc(16.5, 16.5, false, true, 38.5, 22.0),
    Arc(16.5, 16.5, false, true, 5.5, 22.0),
    Close,
    Move(22.0, 12.0),
    Line(22.0, 22.0),
    Line(28.0, 26.0),
];

const MESSAGE: &[Seg] = &[
    Move(5.5, 22.0),
    Arc(16.5, 16.5, false, true, 38.5, 22.0),
    Arc(16.5, 16.5, false, true, 5.5, 22.0),
    Close,
    Move(13.0, 16.0),
    Line(31.0, 16.0),
    Line(31.0, 28.0),
    Line(13.0, 28.0),
    Close,
    Move(13.0, 16.0),
    Line(22.0, 23.0),
    Line(31.0, 16.0),
];

/// A gateway's diamond, 60 across.
const DIAMOND: &[Seg] = &[Move(30.0, 0.0), Line(60.0, 30.0), Line(30.0, 60.0), Line(0.0, 30.0), Close];

/// A task: a 136 x 72 box with 10-unit corners.
const TASK_BOX: &[Seg] = &[
    Move(10.0, 0.0),
    Line(126.0, 0.0),
    Arc(10.0, 10.0, false, true, 136.0, 10.0),
    Line(136.0, 62.0),
    Arc(10.0, 10.0, false, true, 126.0, 72.0),
    Line(10.0, 72.0),
    Arc(10.0, 10.0, false, true, 0.0, 62.0),
    Line(0.0, 10.0),
    Arc(10.0, 10.0, false, true, 10.0, 0.0),
    Close,
];

/// The plus in a square at the bottom of a subprocess.
const MARKER: &[Seg] = &[
    Move(61.0, 56.0),
    Line(75.0, 56.0),
    Line(75.0, 70.0),
    Line(61.0, 70.0),
    Close,
    Move(68.0, 59.0),
    Line(68.0, 67.0),
    Move(64.0, 63.0),
    Line(72.0, 63.0),
];

const POOL_BOX: &[Seg] = &[
    Move(2.0, 0.0),
    Line(478.0, 0.0),
    Arc(2.0, 2.0, false, true, 480.0, 2.0),
    Line(480.0, 238.0),
    Arc(2.0, 2.0, false, true, 478.0, 240.0),
    Line(2.0, 240.0),
    Arc(2.0, 2.0, false, true, 0.0, 238.0),
    Line(0.0, 2.0),
    Arc(2.0, 2.0, false, true, 2.0, 0.0),
    Close,
];

/// An event: 44 x 44, labelled below.
const EVENT: ShapeDef = ShapeDef {
    width: 44.0,
    height: 44.0,
    outline: CIRCLE,
    label: Label::Below,
    pins: &middles(44.0, 44.0),
    ..ShapeDef::DEFAULT
};

/// A gateway: 60 x 60, labelled below, with a heavy marker.
const GATEWAY: ShapeDef = ShapeDef {
    width: 60.0,
    height: 60.0,
    outline: DIAMOND,
    label: Label::Below,
    pins: &middles(60.0, 60.0),
    ..ShapeDef::DEFAULT
};

/// A pool or lane: a frame with its title turned in a band down the left.
const SWIMLANE: ShapeDef = ShapeDef {
    band: Band::Title,
    label_turned: true,
    fixed_x: &[(0.0, 44.0)],
    no_fill: true,
    frame: true,
    ..ShapeDef::DEFAULT
};

const BPMN: [ShapeDef; 12] = [
    ShapeDef { id: "bp.start", name: "Start event", words: "bpmn process begin trigger circle", ..EVENT },
    ShapeDef {
        id: "bp.intermediate",
        name: "Intermediate event",
        words: "bpmn process middle milestone circle",
        lines: RING,
        ..EVENT
    },
    // The ring is the whole outline, drawn heavy.
    ShapeDef {
        id: "bp.end",
        name: "End event",
        words: "bpmn process stop finish terminate circle",
        edges: Some(&[]),
        heavy: CIRCLE,
        ..EVENT
    },
    ShapeDef { id: "bp.timer", name: "Timer event", words: "bpmn process wait delay clock", lines: TIMER, ..EVENT },
    ShapeDef {
        id: "bp.message",
        name: "Message event",
        words: "bpmn process email mail envelope receive send",
        lines: MESSAGE,
        ..EVENT
    },
    ShapeDef {
        id: "bp.task",
        name: "Task",
        words: "bpmn process activity step action",
        width: 136.0,
        height: 72.0,
        outline: TASK_BOX,
        label: centred(0.0, 0.0, 136.0, 72.0),
        pins: &middles(136.0, 72.0),
        ..ShapeDef::DEFAULT
    },
    ShapeDef {
        id: "bp.subprocess",
        name: "Subprocess",
        words: "bpmn process activity collapsed nested call",
        width: 136.0,
        height: 72.0,
        outline: TASK_BOX,
        lines: MARKER,
        label: centred(0.0, 0.0, 136.0, 56.0),
        fixed_x: &[(61.0, 75.0)],
        fixed_y: &[(54.0, 72.0)],
        pins: &middles(136.0, 72.0),
        ..ShapeDef::DEFAULT
    },
    ShapeDef {
        id: "bp.exclusive",
        name: "Exclusive gateway",
        words: "bpmn process decision xor branch choice",
        heavy: &[Move(22.0, 21.0), Line(38.0, 39.0), Move(38.0, 21.0), Line(22.0, 39.0)],
        ..GATEWAY
    },
    ShapeDef {
        id: "bp.parallel",
        name: "Parallel gateway",
        words: "bpmn process and fork join concurrent",
        heavy: &[Move(30.0, 17.0), Line(30.0, 43.0), Move(17.0, 30.0), Line(43.0, 30.0)],
        ..GATEWAY
    },
    ShapeDef {
        id: "bp.inclusive",
        name: "Inclusive gateway",
        words: "bpmn process or branch merge",
        heavy: &[
            Move(19.0, 30.0),
            Arc(11.0, 11.0, false, true, 41.0, 30.0),
            Arc(11.0, 11.0, false, true, 19.0, 30.0),
            Close,
        ],
        ..GATEWAY
    },
    ShapeDef {
        id: "bp.pool",
        name: "Pool",
        words: "bpmn process swimlane participant organisation",
        width: 480.0,
        height: 240.0,
        outline: POOL_BOX,
        lines: &[Move(44.0, 0.0), Line(44.0, 240.0)],
        label: centred(0.0, 0.0, 44.0, 240.0),
        pins: &middles(480.0, 240.0),
        ..SWIMLANE
    },
    ShapeDef {
        id: "bp.lane",
        name: "Lane",
        words: "bpmn process swimlane role",
        width: 436.0,
        height: 120.0,
        outline: &[Move(0.0, 0.0), Line(436.0, 0.0), Line(436.0, 120.0), Line(0.0, 120.0), Close],
        lines: &[Move(44.0, 0.0), Line(44.0, 120.0)],
        label: centred(0.0, 0.0, 44.0, 120.0),
        pins: &middles(436.0, 120.0),
        ..SWIMLANE
    },
];

const WIREFRAME: [ShapeDef; 8] = [WINDOW, PHONE, BUTTON, INPUT, CHECKBOX, MENU, IMAGE, TABLE];

const SHAPES: &[ShapeDef] = &{
    let mut all = [ShapeDef::DEFAULT; BPMN.len() + WIREFRAME.len()];
    let mut i = 0;
    while i < all.len() {
        all[i] = if i < BPMN.len() { BPMN[i] } else { WIREFRAME[i - BPMN.len()] };
        i += 1;
    }
    all
};
