---
type: adr
project: "[[xtt]]"
summary: "New ElementKind, Field, FieldTag, ServerMsg and ErrorCode variants are only ever appended so postcard indices of stored data never shift, and a missing new field reads as the old behaviour."
status: accepted
date: 2026-12-01
supersedes:
superseded_by:
---
# Evolve the schema by appending enum variants and fields

## Context
Postcard encodes enum variants by index ([[0008-versioned-postcard-wire-format]]), and op logs are stored forever ([[0006-sqlite-op-log-plus-snapshots]]). Inserting a variant in the middle would silently change the meaning of every stored op after it. The rule was applied first for `Nack` and `Compressed`, then for access error codes (`3be4bb5`), `ElementKind::RoundedRectangle` (`fef476a`) and `Field::Arrowheads` (`1a82192`).

## Decision
- New variants of `ElementKind`, `Field`, `FieldTag`, `ServerMsg` and `ErrorCode` are **appended last**.
- A new field has a default that reproduces the old look: arrows that never wrote `Arrowheads` read as an end head; existing stickies and the stored default ink keep their values ([[0035-theme-mapped-palette]]).
- Encoding-stability tests pin the bytes of existing variants.
- When a change does alter snapshot encoding (e.g. stamp masks), it bumps the snapshot format with a legacy decoder ([[0023-versioned-snapshot-format-with-legacy-decoders]]) and `PROTOCOL_VERSION`.

## Alternatives considered
No alternatives are recorded.

## Consequences
- Old op logs decode with no migration.
- Enum order in source is history, not grouping; reordering for readability is forbidden.
- Old clients still need a protocol bump to learn new variants.
