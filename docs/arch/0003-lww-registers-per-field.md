---
type: adr
project: "[[xtt]]"
summary: "Every element field is a last-writer-wins register stamped (lamport, client_id), so Document::apply is commutative and idempotent and replicas converge in any order; deletes are tombstones and Sets for unknown ids create hidden placeholders."
status: accepted
date: 2026-11-28
supersedes:
superseded_by:
---
# Per-field last-writer-wins registers for the document

## Context
Several people edit the same board at once, often the same element: one moves a shape while another recolours it. Clients apply their own edits optimistically and receive others' edits in arbitrary interleavings, sometimes after reconnecting. The model has to converge without the server resolving conflicts ([[0004-server-orders-clients-apply-optimistically]]).

## Decision
In `xtt-doc` ([ARCHITECTURE.md § Consistency model](../ARCHITECTURE.md#consistency-model)):
- Each element field is an **LWW register** stamped `(lamport, client_id)`. The higher stamp wins; the client id breaks ties.
- `Document::apply` is **commutative and idempotent**, so ops can be applied in any order and re-applied safely (re-sent batches after reconnect are harmless).
- **Deletion is a tombstone field**, not removal, so a concurrent edit can't resurrect or lose a delete.
- Edits to different fields of one element don't conflict.
- **Orphan Sets** (a Set that arrives before its Create) create a hidden **placeholder element** (`kind_stamp == PLACEHOLDER_STAMP`, deleted). It travels in snapshots and merges by LWW when the Create arrives ([eng2-sync notes](../notes/eng2-sync.md), ANNOUNCE 2).
- Each page load gets a fresh random client id (below 2^53, never persisted), so two tabs never issue the same stamps.

## Alternatives considered
- **Orphans, as listed in the eng1 → eng2 request:** send the whole `Document` in `Snapshot` (including a private orphan buffer), or have the server re-emit buffered orphans. Placeholders won because they converge with no special path: they're just elements.
- **Client ids kept in sessionStorage per tab** (eng1's suggestion): duplicated tabs would share an id, kick each other off and issue identical stamps. A fresh id per load avoids both.
- A general CRDT/OT library: not recorded as considered.

## Consequences
- Convergence is checked with proptests in `xtt-doc`.
- Field-level LWW can't merge inside a value: two people editing the same text field concurrently means one version wins.
- Tombstones and placeholders stay in the document and snapshots forever; stripping tombstone content is open, because undo of a delete restores from the tombstone ([[0011-per-user-undo-emits-new-ops]]).
- Every new field needs a stamp slot, which shaped the packed stamps in [[0008-versioned-postcard-wire-format]].
