---
type: adr
project: "[[xtt]]"
summary: "Queued pointer moves superseded by a later move are dropped and wheel events summed, and a pen stroke lives in tool state drawn as an overlay preview, reaching the store and peers as a simplified copy at most every 150 ms and in full on pointer-up."
status: accepted
date: 2026-11-29
supersedes:
superseded_by:
---
# Coalesce input and keep the live pen stroke local

## Context
Slow frames (especially the unoptimized dev wasm build) let pointer events pile up, so the marquee lagged behind the pointer (`87d3330`). Freehand drawing originally grew the stroke in the store with Set ops, which re-tessellated the whole path and re-sent it on every sample. The Phase 2 perf work (`e4550df`) reworked the input path.

## Decision
**Input coalescing** (`tools::merge_input`, run by `drain_events`):
- A pointer move is dropped when the next queued event is a move from the same pointer with the same buttons.
- Gestures that need every sample keep them: freehand and eraser (`Tools::can_coalesce_moves`), and pinch.
- Consecutive wheel pans/zooms are summed.
- Pointer handlers read a cached canvas origin instead of calling `getBoundingClientRect` per event.

**Live strokes** ([draw.rs](../../crates/client/src/tools/draw.rs)):
- The stroke lives in `State::DrawPath` and is drawn through `Overlay::preview` in world space, which hides the store copy with the same id. It's drawn in the per-frame overlay, so drawing doesn't rebuild cached content.
- `PathCache::get_live` keeps the tessellation of the finished part and redoes only the tail.
- The store, and so peers, get a **simplified copy at most every `LIVE_STROKE_SYNC_MS` (150 ms)**, and the final points on pointer-up as one commit.

Per-pointer-move work in tools stays O(n) in the selection size (HashSet membership for marquee, move start and eraser hits).

## Alternatives considered
- **Growing the stroke in the store with Set ops flushed every 40 ms** was the v1 design ([eng4-interaction notes](../notes/eng4-interaction.md)); replaced because each flush re-tessellated and re-sent the whole path.
- `AppendPoints` ops with quantized points were proposed in #8 and not done; the 150 ms simplified sync made them less pressing ([eng2-sync notes](../notes/eng2-sync.md)).

## Consequences
- Peers see a stroke appear in steps of up to 150 ms rather than per sample.
- Upload volume while drawing dropped sharply (soak freehand mode measures it).
- Any new gesture that needs every sample has to opt out of coalescing.
