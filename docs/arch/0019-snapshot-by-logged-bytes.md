---
type: adr
project: "[[xtt]]"
summary: "A board snapshots when the bytes logged since its last snapshot reach half that snapshot's size or a batch count, at most every 30 seconds, serialized off the actor with a separate snapshot writer and background WAL checkpoints."
status: accepted
date: 2026-12-01
supersedes:
superseded_by:
---
# Snapshot by logged bytes, at most every 30 seconds

## Context
Snapshotting every N ops ([[0006-sqlite-op-log-plus-snapshots]]) either snapshotted large boards too often or let small boards' logs grow. Snapshot serialization and SQLite checkpoints also ran where they could stall the actor. Part of Perf Phase 4 (`0d943d8`).

## Decision
([config.rs](../../crates/server/src/config.rs))
- Snapshot when the op log since the last snapshot reaches **half the last snapshot's size**, or after `XTT_SNAPSHOT_EVERY` batches (20,000), and **no more often than `XTT_SNAPSHOT_SECS`** (30 s). Boards also snapshot when evicted.
- Snapshots serialize in `spawn_blocking`, written by a **separate snapshot writer**.
- WAL checkpoints run in the background (`wal_autocheckpoint=0`), and the op write queue is bounded and byte-budgeted.
- Owned boards draw a thumbnail with each snapshot ([[0033-server-drawn-svg-thumbnails]]).

## Alternatives considered
- **Snapshot every N ops** was the original policy; replaced by the byte-based trigger.

## Consequences
- Cold-load replay stays proportional to the snapshot size.
- A crash replays at most ~30 s plus the log since the snapshot.
- More moving parts in the store (two writers, manual checkpoints).
