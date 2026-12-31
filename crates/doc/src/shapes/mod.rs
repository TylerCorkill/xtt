//! The shape library catalogue: each library shape is described once, here, and read by the
//! client and the server (ADR 0039).
//!
//! A [`Shape`](crate::ElementKind::Shape) element names its entry in `Element::shape`;
//! [`get`] or [`of`] finds it, and `None` means "draw, hit and label it as a rectangle".
//! An entry is written in the coordinates of its default size, `(0, 0)` to
//! `(width, height)`, and its methods stretch it to any box (see `geometry.rs`).
//!
//! A pack is one file holding a `pub const PACK: Pack` and one line in [`PACKS`].
//! Ids are saved in boards, so a released id is permanent.

mod cells;
mod database;
mod draw;
mod fixed;
mod flowchart;
mod geometry;
mod hardware;
mod letters;
mod lifeline;
mod network;
mod process;
mod search;
mod systems;
mod theory;
mod uml;
mod wireframe;
#[cfg(any(test, feature = "testing"))]
pub mod testing;
#[cfg(test)]
mod software_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_systems_network;
#[cfg(test)]
mod process_tests;

pub use cells::{Cell, CellLayout, CellRule, CellValue, Cells, MAX_CELLS, MAX_CHAIN, MAX_COLUMNS, cell_values};
pub use geometry::{Attachment, Geometry, MIN_TOLERANCE, Path, Rect};
pub use letters::{BAR, Letter, Lettering};
pub use lifeline::{LIFELINE_HEAD, head_height};
pub use search::search;

use crate::geom::LabelAlign;
use crate::{Element, ElementKind};

/// Width of a [`Label::Below`] label, in world units: it wraps here whatever the shape's size.
pub const LABEL_BELOW_WIDTH: f32 = 160.0;

/// Every pack, in the order menus and search list them. When a pack is added, it keeps the
/// mock's order: flowchart, UML, databases, systems and cloud, networks and security,
/// hardware, theory, process and wireframe.
pub const PACKS: &[Pack] = &[
    flowchart::PACK,
    uml::PACK,
    database::PACK,
    systems::PACK,
    network::PACK,
    hardware::PACK,
    theory::PACK,
    process::PACK,
];

/// A group of shapes.
#[derive(Debug)]
pub struct Pack {
    /// The prefix of its shapes' ids, such as `flow`.
    pub id: &'static str,
    pub name: &'static str,
    /// In the order menus list them.
    pub shapes: &'static [ShapeDef],
}

/// One step of a path, in the entry's own coordinates (y down). All positions are absolute.
/// Every subpath starts with `Move`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Seg {
    Move(f32, f32),
    Line(f32, f32),
    /// Cubic Bézier: two control points, then the end.
    Cubic(f32, f32, f32, f32, f32, f32),
    /// Elliptical arc as in SVG's `A` with no axis rotation: `rx, ry, large, sweep, x, y`.
    /// `sweep` is clockwise on screen.
    Arc(f32, f32, bool, bool, f32, f32),
    /// Closes the subpath back to its `Move`.
    Close,
}

/// The side of the shape an attachment point faces: where an elbow arrow leaves it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Top,
    Right,
    Bottom,
    Left,
}

/// A place arrows attach.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pin {
    pub x: f32,
    pub y: f32,
    pub side: Side,
}

/// Where a shape's label goes. Areas are raw, in the entry's coordinates: callers take off
/// padding and stroke.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Label {
    /// Centred both ways in the area.
    Centred(Rect),
    /// Starts at the top left of the area.
    TopLeft(Rect),
    /// Below the shape, outside its box: centred, [`LABEL_BELOW_WIDTH`] wide, growing down
    /// with its text. It never resizes the shape.
    Below,
    /// The shape takes no label.
    None,
}

/// A shape whose text is split into sections by `---` lines, with a divider between them
/// (laid out by [`crate::geom::section_layout`]). Lines never wrap, the box only grows, and
/// the shape stays upright.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sections {
    /// How the first section's lines sit across the box.
    pub first: LabelAlign,
    /// How every later section's do.
    pub rest: LabelAlign,
}

impl Sections {
    /// A centred title over left-aligned sections.
    pub const TITLED: Sections = Sections { first: LabelAlign::Middle, rest: LabelAlign::Start };
    /// Every section left-aligned.
    pub const LEFT: Sections = Sections { first: LabelAlign::Start, rest: LabelAlign::Start };
}

/// A shape whose text is one typed line to an area, each cut off at its area's edge (see
/// [`crate::shape_text::line_boxes`]). Lines never wrap and the shape never grows for them.
/// The areas are in the entry's coordinates and stretch like the label area.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LineAreas {
    /// The `n`th line in the `n`th area. Further lines are kept but not drawn.
    Stacked(&'static [Rect]),
    /// Each line heads a column: `row` is shared into equal parts, one a line, each with
    /// `pad` clear at both sides, and dividers run down the shape between them.
    Columns { row: Rect, pad: f32 },
}

/// What a shape with [`Sections`] draws besides its dividers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SectionLook {
    #[default]
    Plain,
    /// A database table: after the first divider a key column, 3.2 font sizes wide, holds the
    /// `PK`, `FK` or `PK,FK` a row starts with. Blank lines at the end are kept as rows.
    Table,
    /// A UML combined fragment: the first line is the operator, in a tab at the top left, and
    /// every part starts at its top left.
    Fragment,
    /// A composite state: the first section is the title, in a band at least 28 tall with a
    /// divider under it even without `---`.
    Banded,
}

/// What kind of band a shape's label area is (see [`ShapeDef::band`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Band {
    /// Not a band: the label wraps in its area and the shape grows with it.
    #[default]
    None,
    /// The label is one line with no padding above or below, typed line breaks drawn as
    /// spaces, cut off at the area's end. The shape never grows for it. The area keeps its
    /// size across the line (see [`ShapeDef::fixed_y`] and [`ShapeDef::fixed_x`]).
    Fixed,
    /// A [`Band::Fixed`] holding the shape's title, and the only place that edits it: a
    /// double-click elsewhere inside acts as on empty board. It selects the shape when
    /// clicked, filled or not.
    Title,
    /// One line in an area that stretches with the box and takes no padding: a label area too
    /// small to wrap in, such as a bus's shaft. A longer label runs on, centred.
    Tight,
}

/// One catalogue entry. Write it as `ShapeDef { id: …, ..ShapeDef::DEFAULT }`, so a new
/// setting doesn't touch the packs that don't use it.
#[derive(Clone, Copy, Debug)]
pub struct ShapeDef {
    /// Such as `flow.database`. Passes [`crate::validate::shape_id`].
    pub id: &'static str,
    pub name: &'static str,
    /// Other words people search for, lowercase and space-separated.
    pub words: &'static str,
    /// Default size, and the coordinate space of everything below.
    pub width: f32,
    pub height: f32,
    /// Closed contours that don't overlap; the shape is their union. Filled, stroked (unless
    /// `edges` says otherwise), hit and attached to. Empty: the shape is only `lines`, and its
    /// whole box is hit and attached to.
    pub outline: &'static [Seg],
    /// What is stroked of an outline that is filled but not fully stroked. `None`: all of it.
    pub edges: Option<&'static [Seg]>,
    /// Extra lines: stroked, never filled.
    pub lines: &'static [Seg],
    /// Lines stroked at twice the element's stroke width, never filled; any number of pieces.
    /// For a heavy outline, repeat it here and set `edges` to `Some(&[])`.
    pub heavy: &'static [Seg],
    /// Closed contours filled in the stroke colour, such as a hub's dots.
    pub details: &'static [Seg],
    pub label: Label,
    /// The label is left-aligned in its area, still centred from top to bottom.
    pub label_left: bool,
    pub band: Band,
    /// The label is turned 90°, reading from bottom to top, along a [`Band::Title`] that runs
    /// down the shape (see [`crate::shape_text::turned_title`]). Its area's width is the
    /// band's thickness, which is kept (see [`ShapeDef::fixed_x`]).
    pub label_turned: bool,
    /// Spans `(from, to)` of the default width that keep their size while the rest of the box
    /// stretches, sorted and apart. Everything the entry draws or places goes through them,
    /// so a part is fixed to an edge (with any inset in its span), a corner, or the centre.
    /// The spans hold across the whole entry: a centred part stays centred only when as much
    /// is held, and as much is free, on one side of it as on the other. In a box smaller
    /// than the spans they shrink to fit.
    pub fixed_x: &'static [(f32, f32)],
    /// [`ShapeDef::fixed_x`] for the height.
    pub fixed_y: &'static [(f32, f32)],
    pub pins: &'static [Pin],
    /// A new element starts with no fill.
    pub no_fill: bool,
    /// A new element starts dashed.
    pub dashed: bool,
    /// The label area is inside the box but not inside the outline, such as a checkbox's.
    pub label_outside_outline: bool,
    /// Arrows attach only at `pins`, not along the outline.
    pub pins_only: bool,
    /// The label changes the size by the entry's own rule, not the general grow-to-fit.
    pub own_label_sizing: bool,
    /// The text is split into sections; `label` is then the whole box.
    pub sections: Option<Sections>,
    /// The text a new element starts with.
    pub starting_text: &'static str,
    /// Each typed line has its own area, in place of one label (the label area is then where
    /// the text is clicked and edited).
    pub line_areas: Option<LineAreas>,
    /// Underline every line of the label or, with `sections`, the last line of the first
    /// section.
    pub underline: bool,
    /// The font size a new element starts with; 0 for the current style's.
    pub starting_size: f32,
    /// Text that is part of the drawing, drawn as lines.
    pub letters: &'static [Letter],
    /// `details` are dots: they keep their proportions, scaling by the smaller of the two
    /// resize factors.
    pub round_details: bool,
    /// The outline is only what arrows attach to: it is neither filled nor stroked, and the
    /// whole box is hit.
    pub unseen_outline: bool,
    /// The text fills cells, one line each.
    pub cells: Option<Cells>,
    /// A container, such as a cloud region or a trust boundary. Elbow arrows run through it,
    /// their ends attach to it only near its outline, and only its title area edits its
    /// label ([`crate::title::title_area`]).
    pub frame: bool,
    /// The label is centred across its area and starts at its top, growing down.
    pub label_top: bool,
    /// [`ShapeDef::lines`] are dashed whatever the element's line style.
    pub dashed_lines: bool,
    /// Arrows attach anywhere in the box, not only on the outline and lines.
    pub attach_box: bool,
    /// [`ShapeDef::lines`] are decoration, such as a firewall's bricks: arrows don't attach
    /// to them, even where one reaches an attachment point.
    pub lines_decorate: bool,
    /// Elbow arrows run across it: it is never an obstacle.
    pub crossable: bool,
    /// Arrow ends always pin to it, and keep their height on the board when it is resized
    /// vertically (a lifeline's line, an activation bar's sides).
    pub level_pins: bool,
    /// A UML lifeline: a head whose height follows its text ([`of`] gives the entry for it),
    /// whose text never wraps, over a line that arrows leave sideways.
    pub lifeline: bool,
    pub section_look: SectionLook,
}

impl ShapeDef {
    pub const DEFAULT: ShapeDef = ShapeDef {
        id: "",
        name: "",
        words: "",
        width: 0.0,
        height: 0.0,
        outline: &[],
        edges: None,
        lines: &[],
        heavy: &[],
        details: &[],
        label: Label::None,
        label_left: false,
        band: Band::None,
        label_turned: false,
        fixed_x: &[],
        fixed_y: &[],
        pins: &[],
        no_fill: false,
        dashed: false,
        label_outside_outline: false,
        pins_only: false,
        own_label_sizing: false,
        sections: None,
        starting_text: "",
        line_areas: None,
        underline: false,
        starting_size: 0.0,
        letters: &[],
        round_details: false,
        unseen_outline: false,
        cells: None,
        frame: false,
        label_top: false,
        dashed_lines: false,
        attach_box: false,
        lines_decorate: false,
        crossable: false,
        level_pins: false,
        lifeline: false,
        section_look: SectionLook::Plain,
    };
}

/// Every shape in the library, in pack order.
pub fn all() -> impl Iterator<Item = &'static ShapeDef> {
    PACKS.iter().flat_map(|p| p.shapes)
}

/// The entry with exactly this id. With the `testing` feature, the `test.*` entries of
/// [`testing`] are found too (they are never in [`all`]).
pub fn get(id: &str) -> Option<&'static ShapeDef> {
    let found = all().find(|s| s.id == id);
    #[cfg(any(test, feature = "testing"))]
    let found = found.or_else(|| testing::SHAPES.iter().find(|s| s.id == id));
    found
}

/// Whether `el`'s text is split into sections (see [`Sections`]): it then grows only to fit,
/// and can't be rotated.
pub fn has_sections(el: &Element) -> bool {
    of(el).is_some_and(|d| d.sections.is_some())
}

/// Whether `el` is drawn as an entry marked [`ShapeDef::frame`].
pub fn is_frame(el: &Element) -> bool {
    of(el).is_some_and(|d| d.frame)
}

/// The entry `el` is drawn as: `None` unless it is a `Shape` with a known id.
pub fn of(el: &Element) -> Option<&'static ShapeDef> {
    if el.kind != ElementKind::Shape {
        return None;
    }
    let def = get(&el.shape)?;
    Some(if def.lifeline { lifeline::sized(def, el) } else { def })
}
