---
type: adr
project: "[[xtt]]"
summary: "Stored snapshots carry a format number; older formats decode through legacy decoders and the board rewrites its snapshot in the current format on load, while the op log encoding stays stable."
status: accepted
date: 2026-12-01
supersedes:
superseded_by:
---
# Versioned snapshot format with legacy decoders

## Context
Packed stamps (`1237fbf`) changed how `Document` serializes, and earlier the `kind_stamp` addition had forced dev databases to be wiped ([eng2-sync notes](../notes/eng2-sync.md)). Production data can't be wiped, so stored snapshots needed a migration path.

## Decision
([legacy.rs](../../crates/server/src/legacy.rs), [ARCHITECTURE.md § Server](../ARCHITECTURE.md#server))
- `snapshots.format` records each snapshot's encoding.
- Older formats decode through `legacy.rs` (format 1) or `xtt_doc::DocumentV2` (format 2, before `arrowheads`; heads default to an end head), and the board **rewrites the snapshot in the current format** as soon as it loads.
- Format 3 is current (`1a82192`).
- The **op log encoding stays unchanged** across these bumps, because `Op` is only ever extended by appending ([[0029-append-only-schema-evolution]]).

## Alternatives considered
- **Wipe old databases** on format changes, as done in development before this; not acceptable once there's real data.

## Consequences
- Old boards load transparently and migrate lazily.
- Every snapshot format change needs a legacy decoder and a test; the decoders accumulate.
