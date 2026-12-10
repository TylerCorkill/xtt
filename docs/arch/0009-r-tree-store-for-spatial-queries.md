---
type: adr
project: "[[xtt]]"
summary: "The client wraps the Document in a Store with an rstar R-tree of each element's render box, used for culling, hit testing and marquee queries, with results sorted by cached integer paint ranks."
status: accepted
date: 2026-11-28
supersedes:
superseded_by:
---
# R-tree store for culling, hit testing and marquee

## Context
Every frame needs the elements in view, every pointer move needs hit testing, and a marquee over a big board can touch thousands of elements. Scanning the document each time doesn't scale, especially in the unoptimized dev wasm build.

## Decision
([store/](../../crates/client/src/store/))
- `Store` wraps `xtt_doc::Document` with an **`rstar` R-tree**, kept in sync inside `Store::apply` (never call `store.doc.apply` directly, or the index desyncs).
- The tree holds the **renderer's box** (`render::frame::element_aabb`), so culling matches what's drawn; selection queries then filter by the exact `Element::bounds()` (`3331d36`).
- Query results are sorted by **cached integer paint ranks** rather than comparing z strings ([[0007-fractional-index-z-order]]).
- `Store` keeps a per-element version (`element_version`) that render caches key on, and a reverse index from shapes to bound arrows (`arrows_bound_to`, `e4550df`) so re-routing never scans the document.
- `Store` implements `render::SceneSource`.

## Alternatives considered
No alternatives are recorded.

## Consequences
- Culling and hit testing are logarithmic in board size.
- Every write path must go through `Store::apply`.
- The R-tree box and the exact bounds differ (stroke, arrowheads), which code must keep in mind.
