---
type: adr
project: "[[xtt]]"
summary: "Client and server speak postcard-encoded ClientMsg/ServerMsg defined in xtt-protocol, with an explicit PROTOCOL_VERSION that forces old clients to reload, and per-element stamps packed into a fixed table."
status: accepted
date: 2026-11-28
supersedes:
superseded_by:
---
# Versioned postcard wire format with packed stamps

## Context
Board traffic is high-frequency binary data (ops, presence, snapshots of thousands of elements). Both ends are Rust sharing one crate ([[0001-rust-end-to-end-with-wasm-client]]). Snapshots carry a stamp per field per element ([[0003-lww-registers-per-field]]), which dominated their size.

## Decision
- `xtt-protocol` is the **source of truth** for `ClientMsg`/`ServerMsg`, encoded with **postcard** over binary WebSocket frames ([ARCHITECTURE.md § Protocol](../ARCHITECTURE.md#protocol)).
- `PROTOCOL_VERSION` is checked in `Hello`; a mismatch gets `Error` + close **4001**, and the client shows a "new version" reload notice instead of retrying.
- Limits: client frames ≤ 1 MiB; server frames decoded with a 64 MiB limit because Welcome snapshots can be large.
- **Packed stamps (v2, `1237fbf`):** `Element.stamps` is a fixed `Stamps` table indexed by `FieldTag` instead of a `HashMap`. Postcard writes a header of masks, then only stamps that differ from `kind_stamp` (one bit otherwise), and only the lamport when the client matches. JSON (export, clipboard) keeps the old map shape. `Op` encoding didn't change, so stored op logs needed no migration.
- **v4 (`1a82192`)** widened the masks to 14 fields for `Arrowheads`.
- Version history: v2 packed stamps, presence batches and compressed frames; v3 access-control error/close codes; v4 arrowheads.

## Alternatives considered
- **Stamps as a `HashMap<FieldTag, Stamp>`** was the original encoding; replaced in v2 for size (Welcome for 5k elements: 1,146,144 B → 699,734 B before compression, [eng2-sync notes](../notes/eng2-sync.md)).
- JSON or another codec: not recorded as considered.

## Consequences
- Compact frames and no hand-written serializers.
- Postcard encodes enum variants by index, so the schema can only grow by appending ([[0029-append-only-schema-evolution]]).
- Every wire change bumps `PROTOCOL_VERSION` and forces open tabs to reload after a deploy.
- Further size cuts came from [[0021-batch-presence-per-actor-tick]] and [[0022-lz4-compress-large-server-frames]].
