---
type: adr
project: "[[xtt]]"
summary: "Board thumbnails are SVG drawn on the server from the document, stored with each snapshot of an owned board and redrawn from the live actor when it is ahead, under the same access check as export."
status: accepted
date: 2026-12-01
supersedes:
superseded_by:
---
# Server-drawn SVG thumbnails stored per snapshot

## Context
The `/boards` page (`4f759f2`, mocks in #44) shows a grid of the user's boards and needs a preview of each.

## Decision
([thumbnail.rs](../../crates/server/src/thumbnail.rs), [ARCHITECTURE.md § Accounts and access](../ARCHITECTURE.md#accounts-and-access))
- `thumbnail.rs` draws the document as **SVG on the server**: no GPU needed, a few KB, sharp at any size.
- Stored in `board_thumbnails` with the seq it shows, drawn by the actor **with each snapshot of an owned board** (so also on eviction; see [[0019-snapshot-by-logged-bytes]]).
- `GET /api/boards/{id}/thumbnail` redraws from the running actor when it's ahead of the stored seq, or from the DB for a board never drawn; `private, no-cache` with the seq as ETag.
- Access is decided like export ([[0028-board-actor-enforces-access]]); unowned boards get 404 and nothing is stored for them.
- Default ink is a CSS class that `prefers-color-scheme: dark` flips.
- Shape labels and arrowheads render in thumbnails too.

## Alternatives considered
No alternatives are recorded. ARCHITECTURE.md lists the reasons for SVG (no GPU, small, resolution-independent).

## Consequences
- A second, simplified renderer to keep in step with the wgpu one when shapes or styles change.
- Thumbnails cost a little CPU per snapshot, not per view.
