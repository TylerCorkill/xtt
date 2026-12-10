---
type: adr
project: "[[xtt]]"
summary: "The server is authoritative only for ordering: it validates each batch, assigns a per-board seq, persists and fans it out, and acks only after commit, while clients apply their own ops optimistically and resend unacked batches."
status: accepted
date: 2026-11-28
supersedes:
superseded_by:
---
# The server orders ops; clients apply optimistically

## Context
With LWW registers ([[0003-lww-registers-per-field]]) the document converges without a central arbiter, but clients still need a durable, gap-free stream to catch up from after a disconnect, and local edits must feel instant.

## Decision
([ARCHITECTURE.md § Consistency model](../ARCHITECTURE.md#consistency-model), [eng1-backend notes](../notes/eng1-backend.md))
- The server **validates** each batch (`Op::validate_from(client_id)`; stamps must carry the sender's id; ≤ 2000 ops), **applies** it, assigns the next per-board **`seq`**, **persists** it and fans out `RemoteOps` to other peers.
- **`Ack` and `RemoteOps` are sent only after the batch is committed to SQLite**, so an acked batch survives SIGKILL and a seq anyone has seen is never reused.
- Clients apply local ops **optimistically**, keep them in a pending queue until `Ack`, and resend unacked batches after reconnect (harmless thanks to idempotent apply).
- Reconnect sends `Hello{last_seq}`; the server answers `Sync::Delta` if its log still covers it, else `Sync::Snapshot` ([[0006-sqlite-op-log-plus-snapshots]]).
- A rejected batch gets `ServerMsg::Nack{batch_id, …}`. The client drops that batch and resyncs from a snapshot, which rolls back the rejected optimistic ops.

## Alternatives considered
- **Rejection signalling:** eng1 proposed `Nack{batch_id}` or `Error{batch_id: Option<u64>}`; until then the batch id was parsed from the error text. `Nack` was added as the last `ServerMsg` variant.
- A server that resolves conflicts itself: not recorded as considered.

## Consequences
- Local edits never wait on the network.
- The server stays simple: ordering, validation, durability and fan-out, no merge logic of its own beyond `Document::apply`.
- Commit-before-ack adds a few milliseconds (commits are grouped).
- A Nack costs a full resync for that client.
