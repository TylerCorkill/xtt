---
type: adr
project: "[[xtt]]"
summary: "Undo is per user: each local action records the fields' previous values, and undo writes them back as new ops with fresh stamps, skipping fields another client has since overwritten."
status: accepted
date: 2026-11-29
supersedes:
superseded_by:
---
# Per-user undo that emits new ops

## Context
On a shared board, a global undo would roll back other people's work, and rewinding the op log is impossible once others have built on it. Undo landed with the tools in `b612356`.

## Decision
([ARCHITECTURE.md § Consistency model](../ARCHITECTURE.md#consistency-model), [eng4-interaction notes](../notes/eng4-interaction.md))
- Every local write goes through `tools::edit::Editor`, which stamps the op, applies it optimistically, queues it for the network and records the **previous field values** as the inverse.
- Undo/redo **emits new Set ops with fresh stamps**; it never rewinds the log.
- Undo **skips fields whose winning stamp is another client's newer write**, so it never reverts someone else's change.
- One user action (for example a move plus the arrow re-routes it causes) is one undo step.
- Undo survives a snapshot resync: changes to vanished or placeholder elements are skipped.

## Alternatives considered
No alternatives are recorded.

## Consequences
- Undo is just more ops, so it syncs, persists and merges like any edit.
- Undo of a delete restores the element from its tombstone's fields, which is why tombstone content can't simply be stripped ([[0003-lww-registers-per-field]]).
- History is per tab and lost on reload.
