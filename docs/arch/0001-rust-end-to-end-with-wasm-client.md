---
type: adr
project: "[[xtt]]"
summary: "Server, shared document model and browser client are all Rust; the client compiles to wasm32 and shares the xtt-doc and xtt-protocol crates with the server."
status: accepted
date: 2026-11-28
supersedes:
superseded_by:
---
# Rust end to end with a wasm32 client

## Context
xtt is a real-time collaborative whiteboard. The server and every client must agree exactly on the document model (merge rules, validation, z-order) and on the wire format, or replicas diverge. The scaffold commit (`10a6805`) set the crate layout before any feature work.

## Decision
Write everything in Rust ([ARCHITECTURE.md § Crates](../ARCHITECTURE.md#crates)):
- `xtt-doc` (element model, LWW merge, z-index) and `xtt-protocol` (`ClientMsg`/`ServerMsg`, codec) compile for **both** native and `wasm32-unknown-unknown`.
- `xtt-server` is native (tokio/axum).
- `xtt-client` is wasm32 only, built with wasm-pack and loaded by the board page.

The merge and validation code that runs on the server is the same code that runs in the browser.

## Alternatives considered
No alternatives are recorded in the commits or docs.

## Consequences
- One implementation of `Document::apply`, `Op::validate` and the codec; property tests in `xtt-doc` cover both sides at once.
- Pure client logic (`tools/`, `render/frame.rs`, `net/engine.rs`) is unit-tested natively with `cargo test`.
- wasm-only modules (`app.rs`, `ui/dom.rs`, `render/web.rs`) aren't checked by native `cargo test`/clippy, so `make lint` also runs clippy for wasm32.
- The client bundle is a multi-MB wasm file, which drove [[0016-size-optimized-wasm-release-profile]] and [[0026-precompressed-content-hashed-static-assets]].
- The browser UI still needs HTML/CSS/TS for chrome ([[0010-dom-shell-bound-by-contract]]).
