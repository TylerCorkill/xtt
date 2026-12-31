//! Tools, input handling, selection, transforms, undo/redo. OWNER: Eng 4.
//! Tool names match `data-tool` attributes in frontend/src/pages/index.astro (designer contract).
//!
//! Everything in this module is pure Rust (no web-sys) so it is unit-tested natively.
//! The app feeds [`InputEvent`]s and [`Command`]s into [`Tools`] together with a
//! [`Ctx`] (store + camera). Tools write the document through [`edit::Editor`]
//! (stamped ops, applied optimistically, recorded for undo) and expose:
//!   * `take_ops()`      → ops for `net.send_ops` (coalesced)
//!   * `fill_overlay()`  → selection boxes, marquee, hover, erase preview…
//!   * `cursor()`        → CSS cursor for the canvas
//!   * `take_requests()` → one-shot UI requests (open text editor, clipboard, export, toast)

pub mod arrows;
mod bends;
pub mod budget;
pub mod keys;
pub mod clipboard;
pub mod commands;
pub mod draw;
pub mod edit;
pub mod ends;
pub mod geom;
mod outline;
pub mod pins;
pub mod router;
pub mod library;
pub(crate) mod lifelines;
pub mod segments;
pub mod select;
#[cfg(test)]
mod tests;

use crate::camera::Camera;
use crate::render::{AttachHint, Overlay, SelectionBox};
use crate::store::Store;
use edit::Editor;
use geom::*;
use crate::render::text::TextLayout;
use xtt_doc::geom::{LabelAlign, arrow_label, height_for_label, keeps_blank_lines, label_box};
use xtt_doc::shapes::{self, Band, Label};
use xtt_doc::{Arrowhead, Arrowheads, ClientId, Color, Element, ElementId, ElementKind, Field, Point, Routing, StrokeStyle, Transform};
use xtt_protocol::Rect;

pub use commands::{Command, command_for_key};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Tool {
    #[default]
    Select,
    Hand,
    Rectangle,
    RoundedRectangle,
    Ellipse,
    Diamond,
    Line,
    Arrow,
    /// Arrow with a head at both ends.
    DoubleArrow,
    Pen,
    Text,
    Sticky,
    Eraser,
}

/// Tools that share one toolbar button (`data-tool-group`), a hover menu and a cycling key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolGroup {
    /// R / 2: [`Tool::RECTS`].
    Rect,
    /// A / 6: [`Tool::ARROWS`].
    Arrow,
}

impl ToolGroup {
    pub const ALL: [ToolGroup; 2] = [ToolGroup::Rect, ToolGroup::Arrow];
    /// The group's variants, in cycle order; the first is the default.
    pub fn tools(self) -> &'static [Tool] {
        match self {
            ToolGroup::Rect => &Tool::RECTS,
            ToolGroup::Arrow => &Tool::ARROWS,
        }
    }
    /// `data-tool-group` value of the shared toolbar button (its menu is `#<name>-menu`).
    pub fn name(self) -> &'static str {
        match self {
            ToolGroup::Rect => "rect",
            ToolGroup::Arrow => "arrow",
        }
    }
}

impl Tool {
    pub const ALL: [Tool; 13] = [
        Tool::Select, Tool::Hand, Tool::Rectangle, Tool::RoundedRectangle, Tool::Ellipse, Tool::Diamond,
        Tool::Line, Tool::Arrow, Tool::DoubleArrow, Tool::Pen, Tool::Text, Tool::Sticky, Tool::Eraser,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Tool::Select => "select",
            Tool::Hand => "hand",
            Tool::Rectangle => "rectangle",
            Tool::RoundedRectangle => "rounded-rectangle",
            Tool::Ellipse => "ellipse",
            Tool::Diamond => "diamond",
            Tool::Line => "line",
            Tool::Arrow => "arrow",
            Tool::DoubleArrow => "double-arrow",
            Tool::Pen => "pen",
            Tool::Text => "text",
            Tool::Sticky => "sticky",
            Tool::Eraser => "eraser",
        }
    }
    /// The rectangle variants that share one toolbar button and the R / 2 key, in cycle order.
    pub const RECTS: [Tool; 2] = [Tool::Rectangle, Tool::RoundedRectangle];
    /// The arrow variants that share one toolbar button and the A / 6 key, in cycle order.
    pub const ARROWS: [Tool; 2] = [Tool::Arrow, Tool::DoubleArrow];
    pub fn group(self) -> Option<ToolGroup> {
        ToolGroup::ALL.into_iter().find(|g| g.tools().contains(&self))
    }
    pub fn is_rect(self) -> bool {
        self.group() == Some(ToolGroup::Rect)
    }
    pub fn is_arrow(self) -> bool {
        self.group() == Some(ToolGroup::Arrow)
    }
    /// The variant after `self` in its group (wrapping); `self` for ungrouped tools.
    pub fn next_in_group(self) -> Tool {
        let Some(g) = self.group() else { return self };
        let ts = g.tools();
        let i = ts.iter().position(|t| *t == self).unwrap_or(0);
        ts[(i + 1) % ts.len()]
    }
    /// Heads of the arrows an arrow tool draws.
    pub fn arrowheads(self) -> Option<xtt_doc::Arrowheads> {
        match self {
            Tool::Arrow => Some(xtt_doc::Arrowheads::END),
            Tool::DoubleArrow => Some(xtt_doc::Arrowheads::BOTH),
            _ => None,
        }
    }
    pub fn from_name(s: &str) -> Option<Tool> {
        Tool::ALL.into_iter().find(|t| t.name() == s)
    }
    fn shape_kind(self) -> Option<ElementKind> {
        match self {
            Tool::Rectangle => Some(ElementKind::Rectangle),
            Tool::RoundedRectangle => Some(ElementKind::RoundedRectangle),
            Tool::Ellipse => Some(ElementKind::Ellipse),
            Tool::Diamond => Some(ElementKind::Diamond),
            Tool::Sticky => Some(ElementKind::Sticky),
            _ => None,
        }
    }
}

// ───────────────────────────── input ─────────────────────────────

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Modifiers {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub meta: bool,
}

impl Modifiers {
    /// Ctrl on Windows/Linux, Cmd on macOS.
    pub fn cmd(&self) -> bool {
        self.ctrl || self.meta
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PointerInfo {
    /// CSS px relative to the canvas top-left.
    pub screen: Point,
    /// World position; recomputed from `screen` with the current camera by `Tools::handle`.
    pub world: Point,
    /// DOM `button`: 0 primary, 1 middle, 2 secondary (-1 for moves).
    pub button: i16,
    /// DOM `buttons` bitmask.
    pub buttons: u16,
    pub mods: Modifiers,
    pub pressure: f32,
    pub time_ms: f64,
    pub pointer_id: i32,
    pub is_touch: bool,
}

impl Default for PointerInfo {
    fn default() -> Self {
        Self {
            screen: Point::default(),
            world: Point::default(),
            button: 0,
            buttons: 0,
            mods: Modifiers::default(),
            pressure: 0.5,
            time_ms: 0.0,
            pointer_id: 1,
            is_touch: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum InputEvent {
    PointerDown(PointerInfo),
    PointerMove(PointerInfo),
    PointerUp(PointerInfo),
    /// pointercancel / lost capture.
    PointerCancel(PointerInfo),
    /// Pointer left the canvas (presence cursor hidden).
    PointerLeave,
    /// Deltas in CSS px (app converts line/page delta modes). `mods.ctrl` is set by
    /// browsers for trackpad pinch.
    Wheel { screen: Point, dx: f32, dy: f32, mods: Modifiers },
    KeyDown { key: String, code: String, mods: Modifiers, repeat: bool },
    KeyUp { key: String, code: String, mods: Modifiers },
    /// Window lost focus: release held keys / abort drags.
    Blur,
}

/// Merge two consecutive queued input events into one, when replaying only the result is
/// equivalent to replaying both:
/// * a pointer move superseded by a move of the same pointer with the same buttons (only
///   when `moves_coalesce`: see [`Tools::can_coalesce_moves`]);
/// * two pans by wheel with the same modifiers (deltas add up);
/// * two zooms by wheel at the same point whose summed delta stays inside the per-event
///   clamp (zoom factors multiply, so the exponents add up).
pub fn merge_input(a: &InputEvent, b: &InputEvent, moves_coalesce: bool) -> Option<InputEvent> {
    match (a, b) {
        (InputEvent::PointerMove(p), InputEvent::PointerMove(q))
            if moves_coalesce && p.pointer_id == q.pointer_id && p.buttons == q.buttons =>
        {
            Some(b.clone())
        }
        (
            InputEvent::Wheel { screen: s1, dx: dx1, dy: dy1, mods: m1 },
            InputEvent::Wheel { screen: s2, dx: dx2, dy: dy2, mods: m2 },
        ) if m1 == m2 => {
            let (dx, dy) = (dx1 + dx2, dy1 + dy2);
            let ok = if m1.cmd() {
                s1 == s2 && dy.abs() <= WHEEL_ZOOM_CLAMP && dy1.abs() <= WHEEL_ZOOM_CLAMP && dy2.abs() <= WHEEL_ZOOM_CLAMP
            } else if m1.shift {
                // shift + vertical wheel pans horizontally: only merge like with like.
                (*dx1 == 0.0) == (*dx2 == 0.0)
            } else {
                true
            };
            ok.then_some(InputEvent::Wheel { screen: *s2, dx, dy, mods: *m2 })
        }
        _ => None,
    }
}

/// Largest wheel delta (CSS px) applied per zoom event.
const WHEEL_ZOOM_CLAMP: f32 = 50.0;

// ───────────────────────────── outputs ─────────────────────────────

/// See [`Tools::ui_key`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UiKey {
    version: u64,
    tool: Tool,
    rect_variant: Tool,
    arrow_variant: Tool,
    tool_lock: bool,
    show_grid: bool,
    style: Style,
    space_held: bool,
    panning: bool,
    state: std::mem::Discriminant<State>,
    pointer: Option<Point>,
    selection: usize,
    can_undo: bool,
    can_redo: bool,
}

/// A [`TextEdit::align`] centred both ways.
pub const CENTRED: (LabelAlign, LabelAlign) = (LabelAlign::Middle, LabelAlign::Middle);

/// Text editing session; the UI positions `#text-editor` from this + the camera.
#[derive(Clone, Debug, PartialEq)]
pub struct TextEdit {
    pub id: ElementId,
    pub kind: ElementKind,
    /// True when the element does not exist yet (created on commit if non-empty).
    pub is_new: bool,
    /// World top-left of the text box (unrotated).
    pub origin: Point,
    /// Fixed world box size for stickies; for text, the current measured size.
    pub size: Point,
    pub rotation: f32,
    pub font_size: f32,
    pub color: Color,
    pub text: String,
    /// How a label sits in its box, `(across, down)`: the sides of the box the text is aligned
    /// to, which stay put as it grows. A shape's label is centred both ways (a library shape's
    /// can start at the top left, or at the top), an arrow's is aligned towards its line.
    /// Text and stickies ignore it.
    pub align: (LabelAlign, LabelAlign),
    /// The label of a shape with sections: raw text from the top left of its box, never
    /// wrapped.
    pub sections: bool,
    /// A fixed band's label: one line, which the editor doesn't wrap.
    pub one_line: bool,
    /// Text that fills cells, a line each: centred, never wrapped, at least as wide as the
    /// box.
    pub cells: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum UiRequest {
    /// Show the DOM text editor for this session (also read `Tools::editing`).
    BeginTextEdit(TextEdit),
    /// Hide the DOM text editor.
    EndTextEdit,
    /// Write this string to the system clipboard.
    WriteClipboard(String),
    /// Read the system clipboard and call `Tools::paste`.
    ReadClipboard,
    ExportPng,
    Toast(String),
    /// Say this to screen readers (`#sr-status`).
    Announce(String),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Style {
    pub stroke_color: Color,
    pub fill_color: Color,
    pub stroke_width: f32,
    pub stroke_style: StrokeStyle,
    pub opacity: f32,
    pub font_size: f32,
    /// Shown for selected arrows only: new arrows take their heads from the arrow tool
    /// ([`Tool::arrowheads`]), not from here.
    pub arrowheads: Arrowheads,
    /// Shown for selected arrows only: new arrows are always elbow.
    pub routing: Routing,
}

impl Default for Style {
    fn default() -> Self {
        Self {
            stroke_color: Color::BLACK,
            fill_color: DEFAULT_FILL,
            stroke_width: 2.0,
            stroke_style: StrokeStyle::Solid,
            opacity: 1.0,
            font_size: 20.0,
            arrowheads: Arrowheads::default(),
            routing: Routing::default(),
        }
    }
}

impl Style {
    pub fn from_element(e: &Element) -> Self {
        Self {
            stroke_color: e.stroke_color,
            fill_color: e.fill_color,
            stroke_width: e.stroke_width,
            stroke_style: e.stroke_style,
            opacity: e.opacity,
            font_size: e.font_size,
            arrowheads: e.arrowheads,
            routing: e.routing,
        }
    }
    /// Initial style fields for a new element of `kind`. The default fill is for box shapes
    /// only: lines, arrows, freehand and text start without one.
    pub fn fields(&self, kind: ElementKind) -> Vec<Field> {
        use ElementKind::{Diamond, Ellipse, Rectangle, Shape, Sticky};
        let boxy = matches!(kind, Rectangle | Ellipse | Diamond | Sticky | Shape);
        let fill = if self.fill_color == DEFAULT_FILL && !boxy { Color::TRANSPARENT } else { self.fill_color };
        vec![
            Field::StrokeColor(self.stroke_color),
            Field::FillColor(fill),
            Field::StrokeWidth(self.stroke_width),
            Field::StrokeStyle(self.stroke_style),
            Field::Opacity(self.opacity),
            Field::FontSize(self.font_size),
        ]
    }
    pub fn apply(&mut self, f: &Field) {
        match f {
            Field::StrokeColor(c) => self.stroke_color = *c,
            Field::FillColor(c) => self.fill_color = *c,
            Field::StrokeWidth(w) => self.stroke_width = *w,
            Field::StrokeStyle(s) => self.stroke_style = *s,
            Field::Opacity(o) => self.opacity = *o,
            Field::FontSize(s) => self.font_size = *s,
            Field::Arrowheads(a) => self.arrowheads = *a,
            _ => {}
        }
    }
}

pub const STICKY_SIZE: f32 = 200.0;
/// Default sticky color (yellow-300, the first sticky swatch).
pub const STICKY_FILL: Color = crate::render::tokens::STICKY_PALETTE[0].1;
/// Fill of new rectangles, ellipses and diamonds (translucent grey, design system `--fill-default`).
pub const DEFAULT_FILL: Color = crate::render::style::DEFAULT_FILL;
/// Default size for click-without-drag shapes (DESIGN.md §3).
pub const DEFAULT_SHAPE_SIZE: f32 = 100.0;
/// Screen-px constants shared with the renderer's overlay pass (see eng4 notes).
pub const HANDLE_SIZE_PX: f32 = crate::render::style::HANDLE_PX;
pub const HANDLE_HIT_PX: f32 = 7.0;
/// Segments shorter than this on screen get no handle.
pub const SEGMENT_HANDLE_MIN_PX: f32 = crate::render::style::SEGMENT_HANDLE_MIN_PX;
pub const ROTATE_HANDLE_OFFSET_PX: f32 = crate::render::style::ROTATE_HANDLE_OFFSET_PX;
/// Arrow endpoints within this many screen px of a shape bind to it.
pub const BIND_DISTANCE_PX: f32 = 8.0;
pub const DRAG_THRESHOLD_PX: f32 = 3.0;
pub const DOUBLE_CLICK_MS: f64 = 400.0;
pub const HIT_TOLERANCE_PX: f32 = 6.0;
/// Width multiplier applied to DOM-measured text on commit (see `commit_text`).
pub const TEXT_WIDTH_SLACK: f32 = 1.15;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Handle {
    N,
    S,
    E,
    W,
    NE,
    NW,
    SE,
    SW,
    Rotate,
    /// An arrow's first and last point.
    Start,
    End,
}

impl Handle {
    pub const RESIZE: [Handle; 8] =
        [Handle::NW, Handle::NE, Handle::SE, Handle::SW, Handle::N, Handle::E, Handle::S, Handle::W];
    /// Direction in the frame's local space: -1, 0 or 1 per axis.
    pub fn dir(self) -> (f32, f32) {
        match self {
            Handle::N => (0.0, -1.0),
            Handle::S => (0.0, 1.0),
            Handle::E => (1.0, 0.0),
            Handle::W => (-1.0, 0.0),
            Handle::NE => (1.0, -1.0),
            Handle::NW => (-1.0, -1.0),
            Handle::SE => (1.0, 1.0),
            Handle::SW => (-1.0, 1.0),
            Handle::Rotate | Handle::Start | Handle::End => (0.0, 0.0),
        }
    }
    pub fn is_corner(self) -> bool {
        matches!(self, Handle::NE | Handle::NW | Handle::SE | Handle::SW)
    }
    fn cursor(self, rotation: f32) -> &'static str {
        match self {
            Handle::Rotate => return "grab",
            Handle::Start | Handle::End => return "move",
            _ => {}
        }
        let (dx, dy) = self.dir();
        let a = dy.atan2(dx) + rotation;
        // Octant → cursor (resize cursors are symmetric every 180°).
        let oct = ((a / std::f32::consts::FRAC_PI_4).round() as i32).rem_euclid(4);
        match oct {
            0 => "ew-resize",
            1 => "nwse-resize",
            2 => "ns-resize",
            _ => "nesw-resize",
        }
    }
}

/// Oriented selection frame: center, size, rotation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub c: Point,
    pub w: f32,
    pub h: f32,
    pub rot: f32,
}

impl Frame {
    /// Where a box handle is. An arrow's ends aren't on the frame.
    pub fn handle_pos(&self, h: Handle, zoom: f32) -> Point {
        let local = if h == Handle::Rotate {
            pt(0.0, -self.h / 2.0 - ROTATE_HANDLE_OFFSET_PX / zoom)
        } else {
            let (dx, dy) = h.dir();
            pt(dx * self.w / 2.0, dy * self.h / 2.0)
        };
        add(self.c, rotate(local, self.rot))
    }
    pub fn rect(&self) -> Rect {
        Rect { x: self.c.x - self.w / 2.0, y: self.c.y - self.h / 2.0, w: self.w, h: self.h }
    }
    pub fn contains(&self, p: Point) -> bool {
        let q = rotate_about(p, self.c, -self.rot);
        rect_contains_point(self.rect(), q, 0.0)
    }
}

// ───────────────────────────── state machine ─────────────────────────────

#[derive(Clone, Debug)]
pub(crate) enum State {
    Idle,
    /// Primary button down in Select, not yet past the drag threshold.
    Pressing { start: Point, start_screen: Point, hit: Option<ElementId>, select_on_up: Option<ElementId> },
    Moving { start: Point, origins: Vec<(ElementId, Transform)> },
    Marquee { start: Point, base: Vec<ElementId>, touching: bool },
    Resizing { handle: Handle, frame: Frame, origins: Vec<Element>, keep_aspect: bool },
    Rotating { frame: Frame, start_angle: f32, origins: Vec<Element> },
    /// Shape tool down; element is created once the drag threshold is passed.
    DrawShape { kind: ElementKind, start: Point, start_screen: Point, id: Option<ElementId> },
    /// Line/arrow/pen drag. For the pen, `abs` is the whole stroke in world space and lives
    /// only here (drawn through `Overlay::preview`); the store element gets a throttled,
    /// simplified copy for peers (`live`) and the final points on pointer-up. For arrows,
    /// `from` is the shapes under the drag's start, topmost first, each with whether the
    /// pointer has since left it: a shape never left takes neither end.
    DrawPath {
        kind: ElementKind,
        id: ElementId,
        abs: Vec<Point>,
        from: Vec<(ElementId, bool)>,
        live: draw::LiveSync,
        /// Where the pointer went down, and the attachment point the start snapped to there.
        press: Point,
        pin: Option<Point>,
    },
    Erasing { last: Point, hits: Vec<ElementId> },
    /// Down on a segment of the selected arrow: a click, or a drag of that segment.
    Segment(Box<segments::SegmentDrag>),
    /// Down on an end of the selected arrow: a click, or a drag of that end.
    DragEnd(Box<ends::EndDrag>),
    Pinch,
}

#[derive(Clone, Copy, Debug)]
struct Pan {
    last: Point,
}

/// Borrowed app state handed to the tools for one event.
pub struct Ctx<'a> {
    pub store: &'a mut Store,
    pub camera: &'a mut Camera,
}

pub struct Tools {
    pub tool: Tool,
    /// Last rectangle variant used: what the shared toolbar button shows and R / 2 picks.
    pub rect_variant: Tool,
    /// Last arrow variant used: what the shared toolbar button shows and A / 6 picks.
    pub arrow_variant: Tool,
    /// Keep the drawing tool active after creating an element.
    pub tool_lock: bool,
    pub style: Style,
    pub selection: Vec<ElementId>,
    pub editor: Editor,
    /// Routing budget per frame, and the routes a release has yet to do.
    pub routes: budget::Routes,
    pub editing: Option<TextEdit>,
    /// The arrow segment or end chosen with Tab.
    chosen: Option<keys::Chosen>,
    /// The shapes on offer to the chosen end, after Enter.
    pick: Option<keys::Pick>,
    /// Where the shapes panel places (world), saved as it opens.
    insert_at: Option<Point>,
    /// The board's font, to measure the lines of shapes with sections (made when first used).
    fonts: Option<Box<TextLayout>>,
    pub show_grid: bool,
    pub(crate) state: State,
    pan: Option<Pan>,
    space_held: bool,
    hover: Option<ElementId>,
    /// The shape an arrow end would attach to just now.
    hint: Option<AttachHint>,
    last_click: Option<(f64, Point)>,
    pub(crate) last_pointer: Option<PointerInfo>,
    touches: Vec<(i32, Point)>,
    pinch_last: Option<(Point, f32)>,
    requests: Vec<UiRequest>,
    /// Internal clipboard used when the system clipboard is unavailable.
    pub clipboard_fallback: Option<String>,
    /// Bumped on any change that affects the overlay or UI (selection, hover, tool…).
    pub version: u64,
    /// Snap-to-grid size for moves/drawing when the grid is shown (world units).
    pub grid_size: f32,
}

impl Tools {
    pub fn new(client: ClientId) -> Self {
        Self {
            tool: Tool::Select,
            rect_variant: Tool::Rectangle,
            arrow_variant: Tool::Arrow,
            insert_at: None,
            fonts: None,
            tool_lock: false,
            style: Style::default(),
            selection: Vec::new(),
            editor: Editor::new(client),
            routes: budget::Routes::default(),
            editing: None,
            chosen: None,
            pick: None,
            show_grid: false,
            state: State::Idle,
            pan: None,
            space_held: false,
            hover: None,
            hint: None,
            last_click: None,
            last_pointer: None,
            touches: Vec::new(),
            pinch_last: None,
            requests: Vec::new(),
            clipboard_fallback: None,
            version: 1,
            grid_size: 20.0,
        }
    }

    /// Called when the server assigns our client id (stamps must use it).
    pub fn set_client(&mut self, client: ClientId) {
        self.editor.client = client;
    }

    pub fn touch(&mut self) {
        self.version += 1;
    }

    pub(crate) fn announce(&mut self, msg: impl Into<String>) {
        self.request(UiRequest::Announce(msg.into()));
    }

    pub(crate) fn is_idle(&self) -> bool {
        matches!(self.state, State::Idle)
    }

    /// Whether Reset path applies to the selection.
    pub fn can_reset_path(&self, store: &Store) -> bool {
        arrows::resettable(self, store).next().is_some()
    }

    pub fn take_ops(&mut self) -> Vec<xtt_doc::Op> {
        self.editor.take_ops()
    }

    pub fn take_requests(&mut self) -> Vec<UiRequest> {
        std::mem::take(&mut self.requests)
    }

    pub(crate) fn request(&mut self, r: UiRequest) {
        self.requests.push(r);
    }

    /// True while a pointer gesture is in progress (app flushes ops on a throttle then).
    /// Whether intermediate pointer moves can be dropped (only the latest position matters).
    /// False for gestures that consume every sample: freehand strokes and the eraser trail.
    pub fn can_coalesce_moves(&self) -> bool {
        !matches!(self.state, State::DrawPath { .. } | State::Erasing { .. } | State::Pinch)
    }

    pub fn is_dragging(&self) -> bool {
        !matches!(self.state, State::Idle) || self.pan.is_some() || self.routes.pending()
    }

    pub fn cursor_world(&self) -> Option<Point> {
        self.last_pointer.map(|p| p.world)
    }

    pub fn set_tool(&mut self, tool: Tool, ctx: &mut Ctx) {
        if self.editing.is_some() {
            // UI should have committed already; drop the session defensively.
            self.cancel_text_edit();
        }
        self.cancel(ctx);
        self.tool = tool;
        self.drop_chosen();
        match tool.group() {
            Some(ToolGroup::Rect) => self.rect_variant = tool,
            Some(ToolGroup::Arrow) => self.arrow_variant = tool,
            None => {}
        }
        if tool != Tool::Select && tool != Tool::Hand {
            self.selection.clear();
        }
        self.hover = None;
        self.hint = None;
        self.touch();
    }

    pub fn select(&mut self, ids: Vec<ElementId>) {
        if ids != self.selection {
            self.selection = ids;
            self.drop_chosen();
            self.touch();
        }
    }

    /// Drop selected ids that no longer exist (remote deletes). Call when store.version changes.
    pub fn prune(&mut self, store: &Store) {
        self.follow_edit(store);
        self.sync_chosen(store);
        let before = self.selection.len();
        self.selection.retain(|id| store.doc.get_live(*id).is_some());
        if self.selection.len() != before {
            self.touch();
        }
        if let Some(h) = self.hover
            && store.doc.get_live(h).is_none()
        {
            self.hover = None;
            self.touch();
        }
    }

    pub fn selected_elements<'s>(&self, store: &'s Store) -> Vec<&'s Element> {
        self.selection.iter().filter_map(|id| store.doc.get_live(*id)).collect()
    }

    /// Style shown in the style panel: first selected element's, else the current style.
    pub fn effective_style(&self, store: &Store) -> Style {
        self.selected_elements(store).first().map(|e| Style::from_element(e)).unwrap_or(self.style)
    }

    /// Change a style field: updates the current style and the selection (one undo step).
    pub fn set_style(&mut self, ctx: &mut Ctx, field: Field) {
        self.flush_routes(ctx);
        // Changes paths, and isn't remembered for new arrows (they are always elbow).
        if let Field::Routing(r) = field {
            arrows::set_routing(self, ctx, r);
            self.sync_chosen(ctx.store);
            self.touch();
            return;
        }
        self.style.apply(&field);
        let arrows_only = matches!(field, Field::Arrowheads(_));
        let ids: Vec<ElementId> = self
            .selected_elements(ctx.store)
            .iter()
            .filter(|e| !e.locked && (!arrows_only || e.kind == ElementKind::Arrow))
            .map(|e| e.id)
            .collect();
        if !ids.is_empty() {
            self.editor.begin();
            let mut grown = Vec::new();
            for id in ids {
                let resized = matches!((&field, ctx.store.doc.get(id)), (Field::FontSize(new), Some(e)) if *new != e.font_size);
                if let (Field::FontSize(new), Some(e)) = (&field, ctx.store.doc.get(id))
                    && e.kind == ElementKind::Text
                    && e.font_size > 0.0
                {
                    let s = new / e.font_size;
                    let mut t = e.transform;
                    t.w *= s;
                    t.h *= s;
                    self.editor.set(ctx.store, id, Field::Transform(t));
                }
                let head = ctx.store.doc.get(id).map(shapes::head_height);
                self.editor.set(ctx.store, id, field.clone());
                if resized
                    && (self.grow_to_sections(ctx, id) || head.is_some_and(|old| self.fit_head(ctx, id, old)))
                {
                    grown.push(id);
                }
            }
            if grown.is_empty() {
                self.reroute_moved(ctx);
            } else {
                self.release(ctx, &grown);
            }
            self.editor.commit();
        }
        self.sync_chosen(ctx.store);
        self.touch();
    }

    /// Set the head at one end (`start`: the first point) of the selected unlocked arrows,
    /// leaving each arrow's other end as it is (one undo step).
    pub fn set_head(&mut self, ctx: &mut Ctx, start: bool, head: Arrowhead) {
        self.flush_routes(ctx);
        let changed: Vec<(ElementId, Arrowheads)> = self
            .selected_elements(ctx.store)
            .iter()
            .filter(|e| !e.locked && e.kind == ElementKind::Arrow)
            .filter_map(|e| {
                let mut heads = e.arrowheads;
                *(if start { &mut heads.start } else { &mut heads.end }) = head;
                (heads != e.arrowheads).then_some((e.id, heads))
            })
            .collect();
        if !changed.is_empty() {
            self.editor.begin();
            for (id, heads) in changed {
                self.editor.set(ctx.store, id, Field::Arrowheads(heads));
            }
            self.editor.commit();
        }
        self.sync_chosen(ctx.store);
        self.touch();
    }

    /// Inline cursor override for the canvas. None = use the CSS cursor for
    /// `body[data-tool]` (designer's stylesheet, e.g. the eraser's SVG cursor).
    pub fn cursor(&self, store: &Store, camera: &Camera) -> Option<&'static str> {
        if self.pan.is_some() {
            return Some("grabbing");
        }
        if self.space_held {
            return Some("grab");
        }
        match &self.state {
            State::Moving { .. } => return Some("move"),
            State::Resizing { handle, frame, .. } => return Some(handle.cursor(frame.rot)),
            State::Segment(d) => return Some(d.cursor()),
            State::DragEnd(_) => return Some("move"),
            State::Rotating { .. } => return Some("grabbing"),
            State::Idle => {}
            _ => return None,
        }
        if self.tool == Tool::Select
            && let Some(p) = self.last_pointer
        {
            let segment = self.segment_at(store, camera, p.world, p.is_touch);
            let handle = self.handle_at(store, camera, p.world, p.is_touch);
            // An end wins over a segment handle in the same place.
            let end = handle.is_some_and(|(h, _)| matches!(h, Handle::Start | Handle::End));
            if let Some(s) = segment.filter(|s| s.dot && !end) {
                return Some(s.cursor());
            }
            if let Some((h, f)) = handle {
                return Some(h.cursor(f.rot));
            }
            if let Some(s) = segment {
                return Some(s.cursor());
            }
            if self.hover.is_some() {
                return Some("move");
            }
        }
        None
    }

    /// Cheap fingerprint of the tool state the UI reflects (toolbar, style panel, cursor).
    /// Together with the store version and the camera it changes whenever `sync_ui` could
    /// show something different, so the app can skip `sync_ui` when it doesn't.
    pub fn ui_key(&self) -> UiKey {
        UiKey {
            version: self.version,
            tool: self.tool,
            rect_variant: self.rect_variant,
            arrow_variant: self.arrow_variant,
            tool_lock: self.tool_lock,
            show_grid: self.show_grid,
            style: self.style,
            space_held: self.space_held,
            panning: self.pan.is_some(),
            state: std::mem::discriminant(&self.state),
            pointer: self.last_pointer.map(|p| p.world),
            selection: self.selection.len(),
            can_undo: self.can_undo(),
            can_redo: self.editor.can_redo(),
        }
    }

    /// True while panning (space-drag / hand / middle) — `body[data-panning]`.
    pub fn is_panning(&self) -> bool {
        self.pan.is_some()
    }

    // ───────────────────────── event dispatch ─────────────────────────

    /// Handle one input event. Returns true if the event was consumed (app should
    /// `preventDefault`).
    pub fn handle(&mut self, ev: InputEvent, ctx: &mut Ctx) -> bool {
        let consumed = match ev {
            InputEvent::PointerDown(mut p) => {
                p.world = ctx.camera.screen_to_world(p.screen);
                self.pointer_down(p, ctx);
                true
            }
            InputEvent::PointerMove(mut p) => {
                p.world = ctx.camera.screen_to_world(p.screen);
                self.pointer_move(p, ctx);
                true
            }
            InputEvent::PointerUp(mut p) => {
                p.world = ctx.camera.screen_to_world(p.screen);
                self.pointer_up(p, ctx);
                true
            }
            InputEvent::PointerCancel(p) => {
                self.touches.retain(|(id, _)| *id != p.pointer_id);
                self.pan = None;
                self.pinch_last = None;
                self.finish(ctx);
                true
            }
            InputEvent::PointerLeave => {
                if matches!(self.state, State::Idle) && self.pan.is_none() {
                    self.last_pointer = None;
                    if self.hover.take().is_some() {
                        self.touch();
                    }
                }
                false
            }
            InputEvent::Wheel { screen, dx, dy, mods } => {
                self.wheel(screen, dx, dy, mods, ctx);
                true
            }
            InputEvent::KeyDown { key, code, mods, repeat } => self.key_down(&key, &code, mods, repeat, ctx),
            InputEvent::KeyUp { key, code, mods } => self.key_up(&key, &code, mods, ctx),
            InputEvent::Blur => {
                self.space_held = false;
                self.pan = None;
                self.touches.clear();
                self.finish(ctx);
                self.flush_routes(ctx);
                self.touch();
                false
            }
        };
        self.after_event(ctx);
        consumed
    }

    /// Re-route arrows bound to what the open transaction just changed, so they are part of
    /// its undo step. For writes followed by `commit`, which `after_event` would miss.
    pub(crate) fn reroute_moved(&mut self, ctx: &mut Ctx) {
        let moved = self.editor.take_moved();
        arrows::update_bound_arrows(self, ctx, &moved, &[]);
    }

    /// Finish a change that placed or reshaped `changed`, inside its undo step: route the
    /// arrows attached to them with the release limit, and those they now cross around them.
    /// Call with the gesture over and the selection set, before `commit`.
    pub(crate) fn release(&mut self, ctx: &mut Ctx, changed: &[ElementId]) {
        if !self.editor.tx_changed() {
            return;
        }
        let mut moved = self.editor.take_moved();
        moved.extend_from_slice(changed);
        arrows::update_bound_arrows(self, ctx, &moved, &[]);
        arrows::route_around_dropped(self, ctx, changed);
    }

    /// How many obstacles a route may go around just now.
    pub(crate) fn obstacle_limit(&self) -> usize {
        match self.state {
            State::Moving { .. }
            | State::Resizing { .. }
            | State::Rotating { .. }
            | State::DrawShape { .. }
            | State::DrawPath { .. }
            | State::DragEnd(_) => arrows::DRAG_OBSTACLE_LIMIT,
            _ => arrows::RELEASE_OBSTACLE_LIMIT,
        }
    }

    fn after_event(&mut self, ctx: &mut Ctx) {
        if !self.in_reshaping_gesture() {
            self.routes.end_gesture();
        }
        let moved = self.editor.take_moved();
        let restored = self.editor.take_restored();
        if !moved.is_empty() {
            arrows::update_bound_arrows(self, ctx, &moved, &restored);
            self.editor.take_moved();
        }
        self.sync_chosen(ctx.store);
        self.refresh_hint(ctx.store, ctx.camera);
    }

    /// The shape an arrow end at `p` would attach to, if `allow` lets it, and the attachment
    /// point it would snap to.
    pub(crate) fn attach_at(
        &self,
        store: &Store,
        p: Point,
        zoom: f32,
        touch: bool,
        allow: impl Fn(ElementId) -> bool,
    ) -> Option<AttachHint> {
        let id = arrows::bind_target(store, p, BIND_DISTANCE_PX / zoom, None).filter(|id| allow(*id))?;
        let snap = store.doc.get_live(id).and_then(|s| pins::dot_near(s, &s.transform, p, zoom, touch));
        Some(AttachHint { id, dots: true, snap })
    }

    pub(crate) fn set_hint(&mut self, hint: Option<AttachHint>) {
        if self.hint != hint {
            self.hint = hint;
            self.touch();
        }
    }

    /// Work out again what the pointer hovers over with an arrow tool: after an event, and
    /// after the board has changed under a still pointer. A drag that draws or moves an end
    /// sets its own.
    pub fn refresh_hint(&mut self, store: &Store, camera: &Camera) {
        let hint = match self.state {
            State::DrawPath { kind: ElementKind::Arrow, .. } | State::DragEnd(_) => return,
            State::Idle if self.tool.is_arrow() && self.pan.is_none() && !self.space_held && self.editing.is_none() => {
                self.last_pointer.filter(|p| !p.is_touch).and_then(|p| {
                    self.attach_at(store, camera.screen_to_world(p.screen), camera.zoom, false, |_| true)
                })
            }
            _ => None,
        };
        self.set_hint(hint);
    }

    pub fn exec(&mut self, cmd: Command, ctx: &mut Ctx) {
        commands::exec(self, cmd, ctx);
        self.after_event(ctx);
    }

    fn pointer_down(&mut self, p: PointerInfo, ctx: &mut Ctx) {
        self.last_pointer = Some(p);
        if p.is_touch {
            self.touches.retain(|(id, _)| *id != p.pointer_id);
            self.touches.push((p.pointer_id, p.screen));
            if self.touches.len() >= 2 {
                // Second finger: abort whatever the first finger started and pinch.
                self.cancel(ctx);
                self.state = State::Pinch;
                self.pinch_last = Some(self.pinch_metrics());
                return;
            }
        }
        if self.editing.is_some() {
            // Clicking the canvas while editing: the textarea blur commits first.
            return;
        }
        // Only Tab chooses: a press lets go.
        self.drop_chosen();
        let pan_gesture = p.button == 1 || (p.button == 0 && (self.space_held || self.tool == Tool::Hand));
        if pan_gesture {
            self.pan = Some(Pan { last: p.screen });
            self.touch();
            return;
        }
        if p.button != 0 || !matches!(self.state, State::Idle) {
            return;
        }
        // Whatever starts now may edit the board (the hand tool has panned, above).
        self.flush_routes(ctx);
        match self.tool {
            Tool::Select => self.select_down(p, ctx),
            Tool::Hand => {}
            Tool::Rectangle | Tool::RoundedRectangle | Tool::Ellipse | Tool::Diamond | Tool::Sticky => {
                let kind = self.tool.shape_kind().expect("shape tool");
                self.state = State::DrawShape { kind, start: self.snap(p.world), start_screen: p.screen, id: None };
            }
            Tool::Line | Tool::Arrow | Tool::DoubleArrow | Tool::Pen => self.path_down(p, ctx),
            Tool::Text => self.text_tool_down(p, ctx),
            Tool::Eraser => {
                let hits = self.erase_hits(ctx.store, ctx.camera, p.world, p.world, &[]);
                self.state = State::Erasing { last: p.world, hits };
                self.touch();
            }
        }
    }

    fn pointer_move(&mut self, p: PointerInfo, ctx: &mut Ctx) {
        let prev = self.last_pointer.replace(p);
        if p.is_touch && let Some(t) = self.touches.iter_mut().find(|(id, _)| *id == p.pointer_id) {
            t.1 = p.screen;
        }
        if matches!(self.state, State::Pinch) {
            let (mid, d) = self.pinch_metrics();
            if let Some((lmid, ld)) = self.pinch_last
                && ld > 0.0
            {
                ctx.camera.pan(mid.x - lmid.x, mid.y - lmid.y);
                ctx.camera.zoom_at(mid, d / ld);
            }
            self.pinch_last = Some((mid, d));
            return;
        }
        if let Some(pan) = &mut self.pan {
            ctx.camera.pan(p.screen.x - pan.last.x, p.screen.y - pan.last.y);
            pan.last = p.screen;
            return;
        }
        match self.state {
            State::Idle => {
                if self.tool == Tool::Select || self.tool == Tool::Eraser {
                    let tol = HIT_TOLERANCE_PX / ctx.camera.zoom;
                    let h = self.hit(ctx.store, p.world, tol);
                    if h != self.hover {
                        self.hover = h;
                        self.touch();
                    }
                } else if prev.is_none() {
                    self.touch();
                }
            }
            State::Pressing { .. } | State::Moving { .. } | State::Marquee { .. } | State::Resizing { .. } | State::Rotating { .. } | State::Segment(_) | State::DragEnd(_) => {
                self.select_drag(p, ctx)
            }
            State::DrawShape { .. } | State::DrawPath { .. } => self.draw_drag(p, ctx),
            State::Erasing { .. } => self.erase_drag(p, ctx),
            State::Pinch => {}
        }
    }

    fn pointer_up(&mut self, p: PointerInfo, ctx: &mut Ctx) {
        self.last_pointer = Some(p);
        if p.is_touch {
            self.touches.retain(|(id, _)| *id != p.pointer_id);
            if matches!(self.state, State::Pinch) {
                if self.touches.is_empty() {
                    self.state = State::Idle;
                    self.pinch_last = None;
                } else {
                    self.pinch_last = Some(self.pinch_metrics());
                }
                return;
            }
        }
        if self.pan.is_some() {
            self.pan = None;
            self.touch();
            return;
        }
        match self.state {
            State::Pressing { .. } | State::Moving { .. } | State::Marquee { .. } | State::Resizing { .. } | State::Rotating { .. } | State::Segment(_) | State::DragEnd(_) => {
                self.select_up(p, ctx)
            }
            State::DrawShape { .. } | State::DrawPath { .. } => self.draw_up(p, ctx),
            State::Erasing { .. } => self.erase_up(ctx),
            _ => {}
        }
    }

    fn pinch_metrics(&self) -> (Point, f32) {
        if self.touches.len() < 2 {
            return (self.touches.first().map(|t| t.1).unwrap_or_default(), 0.0);
        }
        let a = self.touches[0].1;
        let b = self.touches[1].1;
        (pt((a.x + b.x) / 2.0, (a.y + b.y) / 2.0), dist(a, b))
    }

    fn wheel(&mut self, screen: Point, dx: f32, dy: f32, mods: Modifiers, ctx: &mut Ctx) {
        if mods.cmd() {
            // Pinch (ctrlKey synthesized by the browser) or ctrl/cmd+wheel: zoom at cursor.
            let d = dy.clamp(-WHEEL_ZOOM_CLAMP, WHEEL_ZOOM_CLAMP);
            ctx.camera.zoom_at(screen, (-d * 0.01).exp());
        } else if mods.shift && dx == 0.0 {
            ctx.camera.pan(-dy, 0.0);
        } else {
            ctx.camera.pan(-dx, -dy);
        }
        // Keep the drag in sync with the moved camera.
        if let Some(mut p) = self.last_pointer
            && !matches!(self.state, State::Idle)
        {
            p.world = ctx.camera.screen_to_world(p.screen);
            self.pointer_move(p, ctx);
        }
    }

    fn key_down(&mut self, key: &str, code: &str, mods: Modifiers, repeat: bool, ctx: &mut Ctx) -> bool {
        if self.editing.is_some() {
            return false; // textarea owns the keyboard
        }
        if code == "Space" || key == " " {
            if !self.space_held {
                self.space_held = true;
                self.touch();
            }
            return true;
        }
        if self.pick_key(key, mods, repeat, ctx) {
            return true;
        }
        if key == "Escape" {
            if !matches!(self.state, State::Idle) {
                self.cancel(ctx);
            } else if self.chosen.is_some() {
                self.drop_chosen();
                self.announce("Arrow selected");
            } else if !self.selection.is_empty() {
                self.select(Vec::new());
            } else if self.tool != Tool::Select {
                self.set_tool(Tool::Select, ctx);
            }
            return true;
        }
        if matches!(key, "Shift" | "Alt" | "Control" | "Meta") {
            self.refresh_modifiers(mods, ctx);
            return false;
        }
        if !matches!(self.state, State::Idle) {
            return false;
        }
        if key == "Tab" {
            return !mods.cmd() && !mods.alt && self.tab(mods.shift, ctx);
        }
        if self.path_key(key, mods, repeat, ctx) {
            return true;
        }
        if let Some(cmd) = command_for_key(key, code, mods) {
            if repeat && !cmd.repeatable() {
                return true;
            }
            self.exec(cmd, ctx);
            return true;
        }
        false
    }

    fn key_up(&mut self, key: &str, code: &str, mods: Modifiers, ctx: &mut Ctx) -> bool {
        if code == "Space" || key == " " {
            self.space_held = false;
            self.touch();
            return self.editing.is_none();
        }
        if matches!(key, "Shift" | "Alt" | "Control" | "Meta") {
            self.refresh_modifiers(mods, ctx);
        }
        false
    }

    /// Re-run the active drag with new modifier state (shift/alt pressed mid-drag).
    fn refresh_modifiers(&mut self, mods: Modifiers, ctx: &mut Ctx) {
        if let Some(mut p) = self.last_pointer
            && !matches!(self.state, State::Idle | State::Pinch)
        {
            p.mods = mods;
            p.world = ctx.camera.screen_to_world(p.screen);
            self.pointer_move(p, ctx);
        }
    }

    /// Abort the current gesture, reverting uncommitted geometry.
    pub fn cancel(&mut self, ctx: &mut Ctx) {
        let state = std::mem::replace(&mut self.state, State::Idle);
        match state {
            State::Moving { .. } | State::Resizing { .. } | State::Rotating { .. } => {
                self.editor.rollback(ctx.store);
                // Here, not left to the next event: `set_tool` cancels without one.
                self.after_event(ctx);
            }
            State::Segment(d) if d.dragging() => {
                self.editor.rollback(ctx.store);
                self.after_event(ctx);
            }
            State::DragEnd(d) if d.dragging() => {
                self.editor.rollback(ctx.store);
                self.after_event(ctx);
            }
            State::DrawShape { id: Some(id), .. } | State::DrawPath { id, .. } => {
                self.editor.set(ctx.store, id, Field::Deleted(true));
                self.editor.discard();
            }
            State::Marquee { base, .. } => {
                self.selection = base;
            }
            // A release still routing owns the open transaction.
            _ if self.routes.pending() => {}
            _ => self.editor.discard(),
        }
        self.touch();
    }

    /// End the current gesture keeping its result (blur / pointercancel).
    fn finish(&mut self, ctx: &mut Ctx) {
        match self.state {
            State::Idle | State::Pinch => {
                self.state = State::Idle;
            }
            _ => {
                if let Some(p) = self.last_pointer {
                    self.pointer_up(p, ctx);
                }
                self.state = State::Idle;
                if !self.routes.pending() {
                    self.editor.commit();
                }
            }
        }
    }

    /// After creating an element: back to Select unless the tool is locked (pen/eraser stay).
    pub(crate) fn after_create(&mut self, id: ElementId) {
        if !self.tool_lock && !matches!(self.tool, Tool::Pen | Tool::Eraser) {
            self.tool = Tool::Select;
            self.selection = vec![id];
        }
        self.touch();
    }

    pub(crate) fn snap(&self, p: Point) -> Point {
        // Grid snapping intentionally off by default; grid is visual only for now.
        p
    }

    /// Topmost element under `p` (store's precise per-kind hit test: unfilled shapes hit
    /// on their outline, filled ones anywhere inside).
    pub fn hit(&self, store: &Store, p: Point, tol: f32) -> Option<ElementId> {
        store.hit_test(p, tol)
    }

    /// Selection frame (oriented for a single element, axis-aligned for groups).
    pub fn selection_frame(&self, store: &Store) -> Option<Frame> {
        let els = self.selected_elements(store);
        match els.as_slice() {
            [] => None,
            [e] => {
                let t = &e.transform;
                Some(Frame { c: center(t), w: t.w, h: t.h, rot: t.rotation })
            }
            many => {
                let r = bounds_of(many.iter().copied())?;
                Some(Frame { c: pt(r.x + r.w / 2.0, r.y + r.h / 2.0), w: r.w, h: r.h, rot: 0.0 })
            }
        }
    }

    pub(crate) fn handles_enabled(&self, store: &Store) -> bool {
        let els = self.selected_elements(store);
        !els.is_empty() && els.iter().all(|e| !e.locked)
    }

    /// Handle under the world point `p`, if any. A single arrow has its two ends and no
    /// others.
    pub fn handle_at(&self, store: &Store, camera: &Camera, p: Point, touch: bool) -> Option<(Handle, Frame)> {
        if !self.handles_enabled(store) {
            return None;
        }
        let f = self.selection_frame(store)?;
        if self.end_arrow(store).is_some() {
            return self.end_at(store, camera, p, touch).map(|h| (h, f));
        }
        let tol = HANDLE_HIT_PX / camera.zoom;
        let small = f.w.max(f.h) * camera.zoom < 4.0 * HANDLE_SIZE_PX;
        let single_line = {
            let els = self.selected_elements(store);
            els.len() == 1 && els[0].kind == ElementKind::Line
        };
        let mut handles: Vec<Handle> = Vec::new();
        handles.extend(Handle::RESIZE.iter().copied().filter(|h| h.is_corner()));
        if !small {
            handles.extend(Handle::RESIZE.iter().copied().filter(|h| !h.is_corner()));
        }
        // Nor do shapes with sections turn: their text can't.
        let upright = matches!(self.selected_elements(store).as_slice(), [e] if shapes::has_sections(e));
        if !single_line && !upright {
            handles.push(Handle::Rotate);
        }
        handles.into_iter().find(|h| dist(f.handle_pos(*h, camera.zoom), p) <= tol).map(|h| (h, f))
    }

    // ───────────────────────── overlay ─────────────────────────

    /// Fill the local parts of the overlay (selection, marquee, hover, editing, grid).
    /// Remote cursors/selections are filled by the app from presence.
    pub fn fill_overlay(&self, store: &Store, overlay: &mut Overlay) {
        overlay.selection.clear();
        overlay.marquee = None;
        let prev_preview = overlay.preview.take();
        if let State::DrawPath { kind: ElementKind::Freehand, id, abs, .. } = &self.state
            && let Some(src) = store.doc.get(*id)
        {
            // The live stroke, in world space (identity transform) so the renderer can
            // extend its cached tessellation instead of redoing the whole stroke.
            let mut pv = prev_preview.filter(|p| p.id == *id).unwrap_or_else(|| Element::new(*id, ElementKind::Freehand));
            pv.transform = Transform::default();
            pv.stroke_color = src.stroke_color;
            pv.fill_color = src.fill_color;
            pv.stroke_width = src.stroke_width;
            pv.stroke_style = src.stroke_style;
            pv.opacity = src.opacity;
            pv.z.clone_from(&src.z);
            pv.points.clear();
            pv.points.extend_from_slice(abs);
            overlay.preview = Some(pv);
        }
        overlay.hover = None;
        overlay.attach = self.hint;
        overlay.segments.clear();
        overlay.chosen_segment = None;
        overlay.show_grid = self.show_grid;
        overlay.editing_text = self.editing.as_ref().filter(|e| !e.is_new).map(|e| e.id);
        overlay.erasing.clear();
        overlay.erasing.extend_from_slice(self.erase_preview());
        let els = self.selected_elements(store);
        let handles = self.handles_enabled(store) && !matches!(self.state, State::Moving { .. });
        // One unlocked arrow has handles on its ends and no box.
        let end_arrow = self.end_arrow(store);
        overlay.ends = end_arrow.filter(|_| handles).and_then(arrows::path_ends);
        if els.len() == 1 && end_arrow.is_none() {
            let t = &els[0].transform;
            overlay.selection.push(SelectionBox {
                id: Some(els[0].id),
                rect: Rect { x: t.x, y: t.y, w: t.w, h: t.h },
                rotation: t.rotation,
                show_handles: handles,
                rotate_handle: !shapes::has_sections(els[0]),
            });
        } else if els.len() > 1 {
            for e in &els {
                let t = &e.transform;
                overlay.selection.push(SelectionBox {
                    id: Some(e.id),
                    rect: Rect { x: t.x, y: t.y, w: t.w, h: t.h },
                    rotation: t.rotation,
                    show_handles: false,
                    rotate_handle: false,
                });
            }
            if let Some(f) = self.selection_frame(store) {
                overlay.selection.push(SelectionBox { id: None, rect: f.rect(), rotation: 0.0, show_handles: handles, rotate_handle: true });
            }
        }
        overlay.focused_end = match self.chosen() {
            Some(keys::PathItem::End(end)) => overlay.ends.map(|_| end),
            _ => None,
        };
        let picked = self.pick_preview(store);
        if handles && picked.is_none() && let Some(arrow) = self.segment_arrow(store) {
            let world = |p: &Point| arrow.local_to_world(*p);
            let square = |w: &[Point]| {
                let (a, b) = (world(&w[0]), world(&w[1]));
                segments::orientation(a, b).map(|_| [a, b])
            };
            overlay.segments.extend(arrow.points.windows(2).filter_map(square));
            overlay.chosen_segment = self.chosen_segment(store).map(|s| s.ends);
        }
        if let (State::Marquee { start, .. }, Some(p)) = (&self.state, self.last_pointer) {
            overlay.marquee = Some(rect_from_points(*start, p.world));
        }
        if matches!(self.state, State::Idle) && self.hover.is_some_and(|h| !self.selection.contains(&h)) {
            overlay.hover = self.hover;
        }
        if let State::Erasing { .. } = self.state {
            overlay.hover = None;
        }
        // Pick mode shows the arrow as it would be, to this user only.
        if let Some((arrow, shape)) = picked {
            overlay.attach = Some(AttachHint { id: shape, dots: false, snap: None });
            overlay.ends = arrows::path_ends(&arrow);
            overlay.preview = Some(arrow);
        }
    }

    /// Ids the eraser would delete right now (for a dedicated renderer preview).
    pub fn erase_preview(&self) -> &[ElementId] {
        match &self.state {
            State::Erasing { hits, .. } => hits,
            _ => &[],
        }
    }

    // ───────────────────────── text editing ─────────────────────────

    pub(crate) fn begin_text_edit(&mut self, edit: TextEdit) {
        self.selection = if edit.is_new { Vec::new() } else { vec![edit.id] };
        self.editing = Some(edit.clone());
        self.request(UiRequest::BeginTextEdit(edit));
        self.touch();
    }

    /// Whether [`Tools::edit_element`] would open an editor for `id`.
    pub fn is_editable_text(store: &Store, id: ElementId) -> bool {
        store.doc.get_live(id).is_some_and(|e| {
            !e.locked && (matches!(e.kind, ElementKind::Text | ElementKind::Sticky | ElementKind::Arrow) || label_box(e).is_some())
        })
    }

    /// The editing session for `e`'s text as it stands.
    fn text_edit_of(e: &Element) -> TextEdit {
        let t = e.transform;
        let mut edit = TextEdit {
            id: e.id,
            kind: e.kind,
            is_new: false,
            origin: pt(t.x, t.y),
            size: pt(t.w, t.h),
            rotation: t.rotation,
            font_size: e.font_size,
            color: e.stroke_color,
            text: e.text.clone(),
            align: CENTRED,
            // Lines with areas of their own are typed like sections: raw, one under another.
            sections: shapes::has_sections(e) || shapes::of(e).is_some_and(|d| d.line_areas.is_some()),
            one_line: false,
            cells: shapes::of(e).is_some_and(|d| d.cells.is_some()),
        };
        // The renderer draws labels upright, so the editor isn't rotated either.
        if let Some(l) = arrow_label(e) {
            (edit.origin, edit.size, edit.rotation) = (l.origin, l.size, 0.0);
            edit.align = (l.align_x, l.align_y);
        } else if let Some((origin, size)) = label_box(e) {
            (edit.origin, edit.size, edit.rotation) = (origin, size, 0.0);
            let def = shapes::of(e);
            edit.one_line = def.is_some_and(|d| d.band != Band::None);
            edit.align = match def.map(|d| (d.label, d.label_left)) {
                _ if edit.sections => (LabelAlign::Start, LabelAlign::Start),
                _ if edit.cells => CENTRED,
                Some((Label::TopLeft(_), _)) => (LabelAlign::Start, LabelAlign::Start),
                Some((Label::Below, _)) => (LabelAlign::Middle, LabelAlign::Start),
                _ if def.is_some_and(|d| d.label_top) => (LabelAlign::Middle, LabelAlign::Start),
                Some((_, true)) => (LabelAlign::Start, LabelAlign::Middle),
                _ => CENTRED,
            };
        }
        edit
    }

    /// Start editing an existing text/sticky element, or a shape's or arrow's label.
    pub fn edit_element(&mut self, store: &Store, id: ElementId) {
        if !Self::is_editable_text(store, id) {
            return;
        }
        let Some(e) = store.doc.get_live(id) else { return };
        self.begin_text_edit(Self::text_edit_of(e));
    }

    /// The board changed under the editor: keep it on its element. An arrow that was
    /// deleted or locked closes it, discarding what was typed.
    fn follow_edit(&mut self, store: &Store) {
        let Some(edit) = self.editing.as_ref().filter(|e| !e.is_new) else { return };
        let e = store.doc.get_live(edit.id);
        if edit.kind == ElementKind::Arrow && e.is_none_or(|e| e.locked) {
            self.cancel_text_edit();
            return;
        }
        let Some(e) = e else { return };
        // `text` stays what the editor opened with.
        let now = TextEdit { text: edit.text.clone(), ..Self::text_edit_of(e) };
        if *edit != now {
            self.editing = Some(now);
            self.touch();
        }
    }

    /// Commit the DOM editor's text. `measured` = text box size in *world* units
    /// (textarea scroll size / zoom). Empty text deletes a Text element.
    pub fn commit_text(&mut self, ctx: &mut Ctx, text: &str, measured: Option<Point>) {
        self.flush_routes(ctx);
        let Some(edit) = self.editing.take() else { return };
        self.request(UiRequest::EndTextEdit);
        if edit.cells {
            self.commit_cells(ctx, &edit, text);
            return;
        }
        let typed = text;
        let text = text.trim_end_matches('\n');
        let blank = text.trim().is_empty();
        // DOM font metrics differ from the renderer's; pad the width so the renderer's
        // wrap width (= transform.w) never wraps a line the textarea showed unwrapped.
        let measured = measured.map(|m| pt(m.x * TEXT_WIDTH_SLACK + edit.font_size * 0.5, m.y));
        match (edit.kind, edit.is_new) {
            (ElementKind::Text, true) => {
                if !blank {
                    let size = measured.unwrap_or(pt(text.len() as f32 * edit.font_size * 0.6, edit.font_size * 1.25));
                    let z = xtt_doc::zindex::between(ctx.store.doc.top_z(), None);
                    let mut fields = self.style.fields(ElementKind::Text);
                    fields.push(Field::FontSize(edit.font_size));
                    fields.push(Field::Transform(Transform { x: edit.origin.x, y: edit.origin.y, w: size.x, h: size.y, rotation: 0.0 }));
                    fields.push(Field::Text(text.to_string()));
                    fields.push(Field::Z(z));
                    self.editor.create(ctx.store, edit.id, ElementKind::Text, fields);
                    self.selection = vec![edit.id];
                }
            }
            (ElementKind::Text, false) => {
                self.editor.begin();
                if blank {
                    self.editor.set(ctx.store, edit.id, Field::Deleted(true));
                    self.selection.clear();
                } else {
                    self.editor.set(ctx.store, edit.id, Field::Text(text.to_string()));
                    if let (Some(m), Some(e)) = (measured, ctx.store.doc.get(edit.id)) {
                        let mut t = e.transform;
                        t.w = m.x;
                        t.h = m.y;
                        self.editor.set(ctx.store, edit.id, Field::Transform(t));
                    }
                }
                self.reroute_moved(ctx);
                self.editor.commit();
            }
            (ElementKind::Arrow, _) => {
                // Only the text: a label never moves or resizes its arrow. Nothing is written
                // when nothing changed.
                let open = ctx.store.doc.get_live(edit.id).is_some_and(|e| !e.locked);
                if open && text != edit.text.trim_end_matches('\n') {
                    self.editor.begin();
                    self.editor.set(ctx.store, edit.id, Field::Text(if blank { "" } else { text }.to_string()));
                    self.editor.commit();
                }
            }
            (ElementKind::Shape, _) if ctx.store.doc.get(edit.id).is_some_and(shapes::has_sections) => {
                // Lines don't wrap, so nothing the DOM measured counts: the box grows by the
                // board's own font. Unchanged text never grows a box made smaller than it.
                // Blank lines at the end of a table are its empty rows.
                let keep = ctx.store.doc.get(edit.id).is_some_and(keeps_blank_lines);
                let (text, was) = if keep {
                    (typed, edit.text.as_str())
                } else {
                    (text, edit.text.trim_end_matches('\n'))
                };
                let text = if blank { "" } else { text };
                if text != was {
                    self.editor.begin();
                    self.editor.set(ctx.store, edit.id, Field::Text(text.to_string()));
                    if self.grow_to_sections(ctx, edit.id) {
                        self.release(ctx, &[edit.id]);
                    }
                    self.editor.commit();
                }
            }
            (k, _) if k.has_label() => {
                // Shape label: an empty one is removed. Grow the shape (about its centre, so
                // the label stays put) when the label is taller than its box.
                self.editor.begin();
                let text = if blank { "" } else { text };
                let head = ctx.store.doc.get(edit.id).map(shapes::head_height);
                self.editor.set(ctx.store, edit.id, Field::Text(text.to_string()));
                // Closing a library shape's editor on unchanged text leaves its size: a
                // starting text may fill its area to the last unit.
                let changed = text != edit.text.trim_end_matches('\n');
                // A lifeline's head follows its lines, and its width its longest.
                if head.is_some_and(|old| self.fit_head(ctx, edit.id, old)) {
                    self.release(ctx, &[edit.id]);
                }
                if let (Some(m), Some(e)) = (measured, ctx.store.doc.get(edit.id))
                    && !blank
                    && (changed || shapes::of(e).is_none())
                    && m.y > edit.size.y + 0.5
                    // A label below a library shape never resizes it.
                    && height_for_label(e, m.y) > e.transform.h.abs()
                {
                    let mut t = e.transform;
                    let cy = t.y + t.h / 2.0;
                    t.h = height_for_label(e, m.y).copysign(t.h);
                    t.y = cy - t.h / 2.0;
                    self.editor.set(ctx.store, edit.id, Field::Transform(t));
                    self.release(ctx, &[edit.id]);
                }
                self.editor.commit();
            }
            _ => {
                // Sticky: keep the note even when empty; grow to fit text.
                self.editor.begin();
                self.editor.set(ctx.store, edit.id, Field::Text(text.to_string()));
                if let (Some(m), Some(e)) = (measured, ctx.store.doc.get(edit.id))
                    && m.y > e.transform.h
                {
                    let mut t = e.transform;
                    t.h = m.y;
                    self.editor.set(ctx.store, edit.id, Field::Transform(t));
                    self.release(ctx, &[edit.id]);
                }
                self.editor.commit();
            }
        }
        self.after_event(ctx);
        self.touch();
    }

    /// [`Tools::commit_text`] for a shape with cells: every line counts, blank ones at the end
    /// too, and the shape keeps its size. Only a change is written.
    fn commit_cells(&mut self, ctx: &mut Ctx, edit: &TextEdit, text: &str) {
        if ctx.store.doc.get_live(edit.id).is_some_and(|e| !e.locked) && text != edit.text {
            self.editor.begin();
            self.editor.set(ctx.store, edit.id, Field::Text(text.to_string()));
            self.editor.commit();
        }
        self.after_event(ctx);
        self.touch();
    }

    /// Abort the editing session without writing (Escape on a brand-new empty text).
    pub fn cancel_text_edit(&mut self) {
        if self.editing.take().is_some() {
            self.request(UiRequest::EndTextEdit);
            self.touch();
        }
    }
}
