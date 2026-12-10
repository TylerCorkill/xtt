---
type: adr
project: "[[xtt]]"
summary: "The web pages are an Astro project in frontend/ with static output and framework-free TypeScript modules, building into web/, which the Rust server keeps serving; Node runs only at build time."
status: accepted
date: 2026-12-02
supersedes:
superseded_by:
---
# Astro static pages with framework-free TypeScript

## Context
By the accounts work there were five pages (board, login, account, boards, invite) of hand-written HTML in `web/` with copied `<head>` markup, icons and headers, plain JS with no types for the JSON API, and fingerprinting done by sed ([[0026-precompressed-content-hashed-static-assets]]). `98bb2c3` (#52) ported them.

## Decision
([ARCHITECTURE.md § Build / run](../ARCHITECTURE.md#build--run))
- Pages are an **Astro project in `frontend/`**, **static output, no SSR**, building into `web/` (gitignored); the Rust server still serves `XTT_WEB_DIR` and is the only server.
- `BaseLayout.astro` owns every `<head>` (inline theme bootstrap before first paint) and one icon sprite; `SiteHeader`, `AccountChip`, `DialogHead` and `Icon` components replace copied markup.
- Page scripts are **framework-free TypeScript modules**, with `auth.ts` typing API answers; `astro check` runs in `make lint`.
- The board page bundles the wasm client from `frontend/src/pkg`, so CSS/JS/wasm are all content-hashed under `/_astro/`.
- The Dockerfile gains a Node build stage; **no Node at runtime**.
- The DOM contract ([[0010-dom-shell-bound-by-contract]]) is unchanged.

## Alternatives considered
- **Hand-written HTML/JS in `web/`** was the previous approach, replaced here.
- A UI framework (React etc.) or SSR: not recorded as considered; the port deliberately kept page scripts framework-free.

## Consequences
- Shared layout and components, type-checked page code, bundler hashing.
- Build needs Node ≥ 22 and `npm ci`; the client must be built before the pages.
- `web/` is output only: edit `frontend/`.
