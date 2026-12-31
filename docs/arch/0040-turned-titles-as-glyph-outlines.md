---
type: adr
project: "[[xtt]]"
summary: A pool's or lane's title is turned by filling the letters' outlines with lyon in the path pipeline, because glyphon can't turn text; thumbnails let SVG turn it.
status: accepted
date: 2026-12-31
supersedes:
superseded_by:
---
# Draw turned titles as glyph outlines in the path pipeline

## Context
A pool's or lane's title reads from bottom to top along a band on its left. All text on the
board is drawn by glyphon 0.12, whose `TextArea` has a position and a scale but no angle. The
title must be sharp at every zoom, in the element's font, size and colour, on the board and in
PNG export, in both WebGPU and WebGL2, and it keeps its quarter turn when the shape is turned.

## Decision
- A catalogue entry says its title is turned (`ShapeDef::label_turned`, with `Band::Title`).
  Nothing is stored on the element, so no wire or snapshot format changes.
- `xtt_doc::shape_text::turned_title` gives the title's frame in board space: where it starts,
  its angle (the shape's rotation less a quarter turn), and the band's length and thickness.
- On the board the line is shaped with the text library and each glyph's unhinted outline
  (`SwashCache::get_outline_commands`) is filled with `lyon` into the path pipeline's mesh,
  clipped to the band. The mesh is cached per element and zoom bucket, under the same
  refinement budget as other paths.
- Thumbnails write a `<text>` in a rotated group, inside an `<svg>` viewport that cuts it.
- The title is edited in the upright DOM text box, centred on the band, and hidden meanwhile.

## Alternatives considered
- Turn text in glyphon — it has no angle; we would fork it or wait for it.
- Render the line upright to a texture and draw that turned — a new pipeline and texture
  management, and a re-render at every zoom step to stay sharp.
- A second text renderer with a turned viewport — one more renderer per turned title and layer,
  and only quarter turns, while shapes turn to any angle.
- SDF glyph atlas — sharp at any angle, but a new atlas and shader for one kind of title.

## Consequences
- No new dependency. It works for any angle, though only a quarter turn from the shape is used.
- Turned letters are anti-aliased by the 4x MSAA of the path pipeline, not by glyph coverage, and
  are not hinted, so very small titles look a little lighter than upright ones. A test with a
  graphics adapter holds their share of partly covered pixels to 1.5 times the upright text's.
- Each turned title costs a few hundred triangles when its mesh is built.
- Emoji and other colour glyphs have no outline in the board's font and are not drawn.
