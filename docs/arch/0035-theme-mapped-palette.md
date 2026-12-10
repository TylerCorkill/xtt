---
type: adr
project: "[[xtt]]"
summary: "Stored element colours stay theme-neutral and the renderer maps strokes, fills and text to light or dark pairs from the design system at draw time, so the wire format and stored data don't change with the theme."
status: accepted
date: 2026-12-01
supersedes:
superseded_by:
---
# Map colours to the theme at draw time; stored colours don't change

## Context
Dark mode needs different stroke and fill colours for legibility, but two people on one board may use different themes, and stored data and the wire format shouldn't change. `cb8f031` and `abba62b` (#42).

## Decision
([render/style.rs](../../crates/client/src/render/style.rs))
- `render::style::PALETTE` holds **(light, dark) pairs** from the OKLCH system ([[0034-oklch-tokens-shared-by-css-and-renderer]]): strokes 600 → 400, fills 200 → 800.
- `Theme::color` maps strokes, fills and text on the dark theme; other colours render as stored. Legacy swatch values map to the dark variant of their hue.
- `Color::BLACK` stays the stored default ink and is drawn with the theme's ink; old sticky colours still count as sticky.
- New rectangles, ellipses and diamonds get a translucent grey `DEFAULT_FILL`; lines, arrows, freehand and text start unfilled.
- PNG export renders in the current theme.
- A unit test keeps `index.astro` swatches in step with `PALETTE`.

## Alternatives considered
No alternatives are recorded.

## Consequences
- Each viewer sees the board in their own theme with no data change.
- A colour picked outside the palette renders the same in both themes.
- Thumbnails need their own theme handling ([[0033-server-drawn-svg-thumbnails]]).
