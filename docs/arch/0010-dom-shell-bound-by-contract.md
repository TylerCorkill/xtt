---
type: adr
project: "[[xtt]]"
summary: "UI chrome is designer-owned HTML/CSS with a documented DOM contract of ids and data attributes; Rust diffs state into it, and DOM listeners only queue AppEvents for the frame loop."
status: accepted
date: 2026-11-28
supersedes:
superseded_by:
---
# A designer-owned DOM shell bound by a contract

## Context
The canvas is drawn by wgpu ([[0002-wgpu-webgpu-with-webgl2-fallback]]), but toolbars, menus, dialogs, the style panel and text input are better as HTML: accessible, IME-friendly and editable by a designer without touching Rust.

## Decision
- The UI shell is plain HTML/CSS (now `frontend/src/pages/index.astro` and `styles/style.css`), with a **contract of ids, `data-*` attributes and shortcuts** documented in [DESIGN.md](../DESIGN.md).
- `ui/dom.rs` **diffs** client state into the DOM; `ui/format.rs` holds pure, tested helpers.
- **DOM listeners never borrow the app.** They push `AppEvent`s onto a queue that the rAF loop drains.
- Text editing uses a positioned DOM `<textarea>` over the canvas (IME and accessibility for free).
- `sync_ui` runs only when a cheap key changes ([[0017-keep-gpu-content-across-camera-frames]]).

## Alternatives considered
No alternatives are recorded.

## Consequences
- Designer and engineers can work in parallel against the contract.
- Anything the DOM reflects must be in the `sync_ui` key, or it won't update.
- DOM and glyphon text metrics differ, so the editor pads its measured width.
- The pages later moved to Astro without changing the contract ([[0036-astro-static-pages-with-plain-ts]]).
