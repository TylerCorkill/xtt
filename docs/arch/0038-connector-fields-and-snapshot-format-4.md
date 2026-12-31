---
type: adr
project: "[[xtt]]"
summary: The four connector and shape-library fields and the Shape kind were all appended at once, raising the protocol to 5 and the snapshot format to 4.
status: accepted
date: 2026-12-30
supersedes:
superseded_by:
---
# Add all connector and shape fields at once, in snapshot format 4

## Context
The connector and shape-library work needs to store how an arrow runs, hand-placed bends,
pinned ends and which library shape an element is. Field stamps used 16-bit masks with 14
fields, so only two more fit. A new snapshot format can't be read by the old server, which makes
the release that introduces it one that can't be rolled back by redeploying.

## Decision
- Append `Routing`, `Waypoints`, `Anchors` and `Shape` fields and `ElementKind::Shape`, as
  [[0029-append-only-schema-evolution]] requires (commit `8b97b64`).
- Add all four with the first slice, so stored boards change format once. Masks widen to 32 bits.
- Protocol 4 → 5 and snapshot format 3 → 4, with a reader for format 3 as in
  [[0023-versioned-snapshot-format-with-legacy-decoders]].
- A missing value reads as before: arrows are straight, nothing is pinned.
- The server checks the new fields: at most 64 waypoints, anchors within 0–1 and shape ids of
  at most 48 plain characters (`8d78dd9`). A client draws a shape id it doesn't know as a
  labelled rectangle (`e1b6cd4`).
- Release with a copy of the database taken first ([RELEASE.md](../RELEASE.md)).

## Alternatives considered
- Adding each field in the slice that first uses it — several format changes, each a release
  that can't be undone, and the third field would have forced the mask widening anyway.

## Consequences
- Later slices of phase 1 need no further format change for paths, pins or library shapes.
- Some fields are stored before anything writes them.
- The first release with format 4 can only be undone by restoring the database copy, which
  loses every edit made since.
