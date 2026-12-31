---
type: adr
project: "[[xtt]]"
summary: Library shapes are described once, as typed Rust constants in xtt-doc with one file per pack, which the client and the server read to draw, label, hit, connect and list them.
status: accepted
date: 2026-12-30
supersedes:
superseded_by:
---
# Describe library shapes once, as constants in the shared doc crate

## Context
The library will grow to about 150 shapes. Each built-in kind is hand-written in the renderer,
hit testing, arrow attachment, label placement, thumbnails and style panel, which doesn't
scale. A board stores only a shape's id ([[0038-connector-fields-and-snapshot-format-4]]), and
the client and the server must turn it into the same picture.

## Decision
- The catalogue is `crates/doc/src/shapes/`: one file per pack and one line per pack in
  `shapes::PACKS`. Menus and search list packs and shapes in that order.
- An entry (`ShapeDef`) is a typed constant: a default size; an outline of closed,
  non-overlapping contours whose union is the shape; stroke-only extra lines; details filled in
  the stroke colour; an optional partial stroke of the outline; a label area or placement; and
  attachment points that each face a side. Paths are move, line, cubic, elliptical arc and
  close, in the coordinates of the default size, as drawn in the mocks.
- Settings mark where a general rule doesn't fit (label below, label outside the outline, no
  label, own label sizing, attach at points only), so tests over every entry respect them.
- Readers ask an entry for paths, label area or points stretched to a box. Curves are flattened
  to a tolerance the reader chooses. Shapes are never mirrored.
- Ids are permanent. An unknown or empty id has no entry, and draws and behaves as a rectangle.

## Alternatives considered
- SVG path strings or SVG files — need a parser (a new dependency or our own) and fail at run
  time instead of at compile time.
- A data file loaded at run time — the client and server could disagree on a shape, and the
  document crate does no I/O.
- Code per shape in each reader — every shape would be written six times.

## Consequences
- Adding a shape is data only; renderer, hit testing, arrows, thumbnails and menus don't change.
- Both binaries carry every shape. If the full library adds more than 150 kB compressed, packs
  would have to load on demand (with the 24 flowchart
  shapes: 5,225 bytes, about 33,000 for 152).
- The format grows by adding a field to `ShapeDef` with a default, which leaves other packs as
  they are. Nothing about it is on the wire or in stored boards.
