---
type: adr
project: "[[xtt]]"
summary: "Z-order is a fractional-index string field (zindex::between) with ties broken by element id, so any client can insert between two elements without renumbering others."
status: accepted
date: 2026-11-28
supersedes:
superseded_by:
---
# Fractional-index strings for z-order

## Context
Paint order has to merge like every other field ([[0003-lww-registers-per-field]]). An integer order would force renumbering many elements on every "bring forward", which creates conflicting writes.

## Decision
- Each element's `Z` field is a fractional-index string; `xtt_doc::zindex::between(a, b)` makes a key between two neighbours, and `n_between` makes several.
- Equal keys (concurrent inserts) are **broken by element id**; `xtt_doc::paint_cmp` is the canonical order.
- Keys are validated (`zindex::is_valid`, length ≤ 256) on every op.
- The client caches integer paint ranks for fast sorting ([[0009-r-tree-store-for-spatial-queries]]).

## Alternatives considered
No alternatives are recorded.

## Consequences
- Reordering writes one field on the moved elements only.
- Keys can grow. BUG-4 (`b612356`): inserting on top grew keys linearly and hit the server's 256-character cap at ~1.3k shapes; the fix makes a top insert increment a length-prefixed integer head (`a1`…`az`, `b11`…), about 4 characters after 5,000 inserts ([bugs.md](../notes/bugs.md) BUG-4).
- Paint order depends on both key and id, so every consumer must use `paint_cmp`, not the key alone.
