---
type: adr
project: "[[xtt]]"
summary: "The renderer keeps built content and GPU buffers across camera-only frames, rebuilding only when a content key, the zoom bucket or dpr changes or the view leaves an overscanned cull rect, and DOM sync runs only when a cheap UI key changes."
status: accepted
date: 2026-11-30
supersedes:
superseded_by:
---
# Keep GPU content across camera-only frames

## Context
Panning and zooming are the most common interactions, and they don't change any element. Rebuilding instances, meshes and text every frame wasted most of the frame budget on large boards. Perf Phase 3 (`3331d36`, closes #6) reworked the render path.

## Decision
([gpu.rs](../../crates/client/src/render/gpu.rs), [app.rs](../../crates/client/src/app.rs))
- The app renders only when `(store.version, camera, tools.version, peers_version, dark)` changes or `renderer.needs_redraw()` (text settling after zoom, path meshes still refining).
- `gpu.rs` keeps built content and buffers, and rebuilds only when the **content key** (store version, theme, eraser preview, edited text, preview id), the **zoom bucket** or **dpr** changes, or the view **leaves the overscanned cull rect** (the view grown by 50% on each side). Otherwise only the overlay, globals and text positions update.
- Path meshes are cached by element version, zoom bucket and theme; finer meshes are reused when zooming out, and refinement is budgeted per frame when zooming in.
- Text isn't re-shaped on moves; glyphs rasterize at 2^(k/4) steps while zooming.
- **`sync_ui` and presence rebuilds are gated** on `Tools::ui_key()` plus store version, zoom and net state; DOM writes are cached on the Rust side.

## Alternatives considered
No alternatives are recorded.

## Consequences
- Camera-only frames are cheap regardless of board size.
- Every new piece of state that affects content must join the content key, and anything the DOM reflects must join the UI key, or it won't update.
- Overlay state changes must call `tools.touch()`.
