---
type: adr
project: "[[xtt]]"
summary: "Production runs as exactly one always-on Fly machine with SQLite on a mounted volume, forced HTTPS and a /healthz check, because each board lives in one in-process actor."
status: accepted
date: 2026-11-30
supersedes:
superseded_by:
---
# Deploy as one Fly machine with SQLite on a volume

## Context
Each board is a single in-process actor backed by SQLite ([[0005-one-single-writer-actor-per-board]], [[0006-sqlite-op-log-plus-snapshots]]). WebGPU requires a secure context ([[0002-wgpu-webgpu-with-webgl2-fallback]]). `47e4254` added the first deployment.

## Decision
- A multi-stage [Dockerfile](../../Dockerfile) builds the release wasm client and the pages (a Node stage, none at runtime) and `xtt-server`, shipped on `debian:bookworm-slim`.
- [fly.toml](../../fly.toml) runs **exactly one always-on machine**, with a volume at `/data` for `XTT_DB=/data/xtt.db`, `force_https = true`, and a `/healthz` check.
- Secrets (`XTT_SECRET_KEY`, provider credentials) go in `fly secrets`, never in `fly.toml`.

## Alternatives considered
No alternatives are recorded. fly.toml explains the constraint: a second machine would split boards. The unbuilt scaling path is in [ARCHITECTURE.md § Server](../ARCHITECTURE.md#server).

## Consequences
- Simple and cheap; no external database.
- No horizontal scaling or zero-downtime failover; a deploy restarts every board (clients reconnect with 1012 and resync).
- The volume is the only copy of the data unless backed up separately.
- Fly's `<app>.fly.dev` hostname stays reachable, which led to [[0015-enforce-canonical-public-origin]].
