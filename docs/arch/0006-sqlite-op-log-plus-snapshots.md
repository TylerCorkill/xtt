---
type: adr
project: "[[xtt]]"
summary: "Boards persist to SQLite as an append-only op log plus periodic snapshots; joiners get a delta from the in-memory log when it covers their last_seq and a snapshot otherwise."
status: accepted
date: 2026-11-28
supersedes:
superseded_by:
---
# SQLite op log plus periodic snapshots

## Context
Board state has to survive restarts, and reconnecting clients should catch up cheaply. The checkpoint commit (`6deef75`) added persistence and delta resync with the board actor ([[0005-one-single-writer-actor-per-board]]).

## Decision
([ARCHITECTURE.md § Server](../ARCHITECTURE.md#server), [store.rs](../../crates/server/src/store.rs))
- SQLite (`XTT_DB`, default `./xtt.db`) holds `ops(board_id, seq, bytes)`, appended per batch, and `snapshots` of the full `Document` (tombstones and placeholders included).
- On load, the actor reads the latest snapshot and replays the ops after it.
- The actor keeps recent batches in memory (`XTT_RETAIN_OPS`, 1000 batches) for deltas. `Hello{last_seq}` within that window gets `Sync::Delta`; otherwise, or when `last_seq` is ahead of the server (DB reset), it gets `Sync::Snapshot`.
- Older ops are truncated beyond the retention window after a snapshot.
- When snapshots are taken was later reworked in [[0019-snapshot-by-logged-bytes]], and their encoding versioned in [[0023-versioned-snapshot-format-with-legacy-decoders]].

## Alternatives considered
No alternatives are recorded. The unbuilt scaling path in ARCHITECTURE.md names Postgres as the replacement if boards are ever sharded.

## Consequences
- One file, no separate database service; deploys need a persistent volume ([[0014-one-fly-machine-with-sqlite-volume]]).
- Cold load costs one snapshot decode plus a short replay (measured ~6 ms for 5k elements after restart).
- Accounts, ACLs, invites and thumbnails later moved into the same database (`Store::pool()`).
- SQLite tuning became part of the server (WAL checkpoints in the background, separate snapshot writer; see [[0019-snapshot-by-logged-bytes]]).
