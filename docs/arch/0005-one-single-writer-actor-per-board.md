---
type: adr
project: "[[xtt]]"
summary: "Each board has one tokio actor that is its single writer, validating, applying, sequencing, persisting and fanning out through bounded per-peer channels, with slow peers dropped to resync."
status: accepted
date: 2026-11-28
supersedes:
superseded_by:
---
# One single-writer actor per board

## Context
Many connections write to the same board. Something has to assign a strict `seq` order ([[0004-server-orders-clients-apply-optimistically]]), hold the live document, and fan out to peers, without one slow client stalling everyone else.

## Decision
([ARCHITECTURE.md § Server](../ARCHITECTURE.md#server), [registry.rs](../../crates/server/src/registry.rs), [board.rs](../../crates/server/src/board.rs))
- `BoardRegistry` maps `board_id → mpsc::Sender<BoardCmd>` and spawns a `BoardActor` on first join, loading the latest snapshot and replaying the ops after it.
- The actor is the **single writer** for its board: no locks. It validates, applies, assigns `seq`, persists and fans out.
- Fan-out goes through **bounded per-peer channels**. A peer whose channel fills is closed with 1013 and reconnects with `last_seq`, so one slow client can't stall a board ([[0020-byte-budgeted-queues-instead-of-drops]] later made the bound byte-based).
- Idle boards are evicted after `XTT_BOARD_IDLE_SECS` (default 60), snapshotting on the way out.
- The same actor later took on presence batching ([[0021-batch-presence-per-actor-tick]]) and access control ([[0028-board-actor-enforces-access]]).

## Alternatives considered
No alternatives are recorded. ARCHITECTURE.md lists a **scaling path (not built)**: shard by `board_id` behind a sticky load balancer, Postgres instead of SQLite, presence over Redis pub/sub.

## Consequences
- Ordering and access decisions have no races by construction.
- A board's throughput is bounded by one task; boards are independent, so the server scales across boards, not within one.
- All of a board's state lives on one machine ([[0014-one-fly-machine-with-sqlite-volume]]).
- Commands that change a board (ACL changes, delete) must go through the actor rather than straight to the DB.
