---
type: adr
project: "[[xtt]]"
summary: "Native builds use opt-level 3 with one codegen unit and fat LTO, while the wasm client uses a separate wasm-release profile at opt-level \"s\" followed by wasm-opt."
status: accepted
date: 2026-11-30
supersedes:
superseded_by:
---
# A separate size-optimized release profile for wasm

## Context
The server wants speed; the wasm client is downloaded by every visitor, so its size matters as much as its speed. Perf Phase 1 (`86e2bf4`) split the profiles.

## Decision
([Cargo.toml](../../Cargo.toml), [eng1-backend notes](../notes/eng1-backend.md))
- `[profile.release]`: `opt-level = 3`, `codegen-units = 1`, fat LTO, for the server and native tools.
- `[profile.wasm-release]` inherits release with `opt-level = "s"`; `make web-release`, `make dist` and the Dockerfile build the client with `wasm-pack build --profile wasm-release`.
- **wasm-opt** runs on release builds. It was disabled for wasm-pack 0.10's outdated copy (`b612356`) and re-enabled with wasm-pack ≥ 0.13 (`d32a16f`).
- `make dev` keeps an unoptimized client; perf checks use `make web-release`.

## Alternatives considered
No alternatives are recorded. Measurements: `codegen-units = 1` cut the wasm by 4.3% raw / 3.2% gzip; wasm-opt saves ~39% raw / ~14% gzip.

## Consequences
- Release wasm ~4.7 MB raw / ~1.9 MB gzip at the time.
- Release builds are slower (single codegen unit, LTO, wasm-opt).
- Dev and release clients differ a lot in speed, so perf claims must name the build.
