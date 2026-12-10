---
type: adr
project: "[[xtt]]"
summary: "Each accepted batch is serialized once and the same bytes are reused for the store row, the in-memory op log, RemoteOps and Sync::Delta, with frame builders proptested byte-identical to the normal encoder."
status: accepted
date: 2026-12-01
supersedes:
superseded_by:
---
# Encode each op batch once and reuse the bytes

## Context
The board actor re-encoded the same ops for the database, for each peer's `RemoteOps` and again for deltas, and cloned documents and elements freely. Perf Phase 4 (`0d943d8`) targeted server CPU without changing the wire format.

## Decision
- A batch's ops are **serialized once**; the bytes (`Bytes`) back the store row, the in-memory op log, `RemoteOps` and `Sync::Delta` (by concatenation).
- New `xtt_protocol::frame` builders assemble frames from pre-encoded parts and are **proptested byte-identical** to `encode()`.
- The client encodes each op once and keeps the batch frame for resends.
- `Document::apply` compares stamps before cloning; `apply_owned` takes ownership for remote ops. Elements are `Arc`-shared, so cloning a `Document` is cheap.
- The encoded Welcome snapshot section is cached per seq; cold load decodes only the ops after the snapshot, in `spawn_blocking`.

## Alternatives considered
No alternatives are recorded.

## Consequences
- Less CPU and allocation per batch, and fan-out cost no longer scales with re-encoding.
- Frame layout knowledge exists in two places (builders and serde), held together by the proptest.
