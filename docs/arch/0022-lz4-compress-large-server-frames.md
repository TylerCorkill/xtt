---
type: adr
project: "[[xtt]]"
summary: "Server frames of 1 KiB or more are lz4-compressed into ServerMsg::Compressed when that saves at least an eighth, and decode_server_msg unwraps them with the size limit enforced."
status: accepted
date: 2026-12-01
supersedes:
superseded_by:
---
# lz4-compress large server frames

## Context
Welcome snapshots and deltas for big boards are hundreds of KB even after packed stamps ([[0008-versioned-postcard-wire-format]]). WebSocket per-message deflate isn't used. Part of protocol v2 (`1237fbf`).

## Decision
- `encode_server_msg` compresses frames **≥ 1 KiB** with lz4 into `ServerMsg::Compressed(Blob)` when it saves **≥ 1/8**; smaller or incompressible frames go out as is.
- `decode_server_msg` unwraps `Compressed` and enforces the 64 MiB server-frame limit on the decompressed size.
- `Compressed` was appended last ([[0029-append-only-schema-evolution]]).

## Alternatives considered
No alternatives are recorded.

## Consequences
- 5k-element Welcome: ~700 KB packed → ~138 KB compressed; cold join after restart 10.9 → 6.7 ms.
- Small frames (ops, presence) pay nothing.
- Client→server frames stay uncompressed.
