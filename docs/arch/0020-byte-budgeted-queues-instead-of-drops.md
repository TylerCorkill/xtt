---
type: adr
project: "[[xtt]]"
summary: "Peer outbound queues and the in-memory op log are bounded by bytes (16 MiB per peer, 32 MiB op log), and the WebSocket writer runs separately and flushes up to 64 frames per write so throttled clients are no longer dropped."
status: accepted
date: 2026-12-01
supersedes:
superseded_by:
---
# Byte-budgeted queues and a batched writer instead of early drops

## Context
Bounded per-peer channels ([[0005-one-single-writer-actor-per-board]]) counted frames, so a few large frames or a briefly slow socket got healthy clients dropped and forced into resyncs. Part of Perf Phase 4 (`0d943d8`).

## Decision
([config.rs](../../crates/server/src/config.rs), [ws.rs](../../crates/server/src/ws.rs))
- Per-peer queues are bounded by **bytes** (`peer_queue_bytes`, 16 MiB) as well as frames (4096).
- The in-memory op log for deltas is bounded at **32 MiB** as well as 1000 batches.
- The WebSocket **reader and writer are split**; the writer drains up to **64 frames per flush** under one timeout.
- A peer is still closed with 1013 when its queue really fills, and a write stuck over 10 s closes it.

## Alternatives considered
- **Frame-count-only bounds with drop-on-full** was the earlier behaviour; it dropped throttled clients unnecessarily.

## Consequences
- Throttled but healthy clients keep their connection.
- Memory per board is bounded predictably by bytes.
- A truly stuck client still can't stall the board.
