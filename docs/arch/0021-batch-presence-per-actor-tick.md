---
type: adr
project: "[[xtt]]"
summary: "The board actor coalesces presence updates and sends one shared PeerPresenceBatch frame to every peer per 33 ms tick, sending an update after a quiet tick at once, and presence is never persisted."
status: accepted
date: 2026-12-01
supersedes:
superseded_by:
---
# Batch presence once per actor tick

## Context
Presence (cursor, selection, viewport, tool) is ephemeral and arrives at ~30 Hz from every client. Forwarding each update to every peer is O(n²) frames: 40 clients produced ~1,200 frames/s per receiver. Part of protocol v2 (`1237fbf`).

## Decision
([ARCHITECTURE.md § Consistency model](../ARCHITECTURE.md#consistency-model), [eng2-sync notes](../notes/eng2-sync.md))
- Clients throttle presence to ~30 Hz (`net/engine.rs`).
- The server rate-limits presence on its own token bucket and **drops it silently** when over the limit or invalid.
- The actor marks peers dirty and, at most once per `presence_tick` (`XTT_PRESENCE_TICK_MS`, 33 ms), sends **one shared `PeerPresenceBatch(Vec<(ClientId, Presence)>)`** to every peer. An update after a quiet tick goes out at once.
- The batch may include the receiver's own entry; `SyncEngine` drops it.
- `ServerMsg::PeerPresence` is no longer sent.

## Alternatives considered
- **Per-update fan-out** (`PeerPresence`) was the v1 design.
- Splitting cursor from selection was proposed in #8 and not done.

## Consequences
- 40 clients: ~1,202 → ~36 frames/s and 44.7 → 12.4 KB/s per receiver.
- Up to one tick (33 ms) of added cursor latency (p50 ~16 ms); the client smooths remote cursors anyway.
