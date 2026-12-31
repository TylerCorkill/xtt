---
type: adr
project: "[[xtt]]"
summary: Arrows are routed by our own Rust elbow router in the client making the change, the finished points are saved, and new arrows are elbow by default.
status: accepted
date: 2026-12-30
supersedes:
superseded_by:
---
# Route elbow arrows with our own router and save the points

## Context
Arrows were straight lines between their ends. Connectors like draw.io's need paths of
horizontal and vertical segments that stay attached when shapes move. The path has to be the
same for everyone on a board, and the router runs again on every pointer move while dragging,
so it has to be fast in an unoptimised wasm build too.

## Decision
- Our own router in pure Rust, [router.rs](../../crates/client/src/tools/router.rs): a search
  over the grid of the boxes' edges and ports, costing length plus 60 per bend, with fixed
  tie-breaks so the same shapes always give the same path (commits `947f6bd`, `5ae7e00`).
- Only the client making a change routes. The finished points are saved and sent like any
  other geometry, so peers, the server and thumbnails never run the router (`ecf3238`).
- New arrows are elbow arrows, with Straight one click away in the style panel. Arrows saved
  before stay straight. Elbow by default was the feature plan's recommendation; grooming
  accepted it as a working assumption.

See [ARCHITECTURE.md § Client](../ARCHITECTURE.md#client).

## Alternatives considered
- libavoid, which draw.io uses — a C++ library that would add a second toolchain to the wasm
  build.
- New arrows stay straight and elbow is opt-in — the plan recommended elbow by default.
- Considering every nearby shape as an obstacle — too slow on big boards in the plan's
  prototype (299 ms at the 95th percentile). Shapes the path actually hits were fast enough.

## Consequences
- Drawing other people's arrows costs nothing extra, and an older path stays as it was saved
  until someone changes the arrow or a shape it is attached to.
- A change to the router doesn't change saved boards.
- Two people moving shapes at once can each route the same arrow; the latest write wins
  ([[0003-lww-registers-per-field]]).
