---
type: adr
project: "[[xtt]]"
summary: "Static assets ship with prebuilt .br/.gz siblings and content-hashed names; only hashed assets are served immutable for a year, HTML is no-cache, and the build fails if a page references an unhashed root asset."
status: accepted
date: 2026-12-01
supersedes:
superseded_by:
---
# Precompressed, content-hashed static assets

## Context
Every visitor downloads a multi-MB wasm client plus CSS, JS and a font ([[0001-rust-end-to-end-with-wasm-client]]). Compressing per request costs CPU on a single machine ([[0014-one-fly-machine-with-sqlite-volume]]), and deploys must show up on the next load without stale caches. Cost issue #14.

## Decision
([http.rs](../../crates/server/src/http.rs), [dist-web.sh](../../scripts/dist-web.sh))
- `scripts/dist-web.sh` (run by `make dist` and the Docker build) writes **`.br`/`.gz` siblings** for every text/wasm asset; `ServeDir`/`ServeFile` pick one by `Accept-Encoding`. The server never compresses at request time.
- Content-hashed assets get `Cache-Control: public, max-age=31536000, immutable`; everything else (in practice the HTML pages) is `no-cache`, revalidated by `Last-Modified`.
- The build **fails if a page references a root `.css`/`.js`/`.svg`/`.wasm`** that isn't hashed.
- Inter is subset to Latin + punctuation/symbols (411 KB → 201 KB).

The hashing mechanism changed twice:
1. `59bfd6a`: the wasm client moved under `/pkg/<content hash>/`.
2. `50e96cc`: `dist-web.sh` fingerprinted every top-level CSS/JS/SVG into `/pkg/<hash>/` by rewriting HTML with sed.
3. `98bb2c3`: Astro/Vite hashes everything into `/_astro/<name>.<hash>.<ext>` ([[0036-astro-static-pages-with-plain-ts]]); `is_hashed_asset` matches that, and the sed step was dropped.

## Alternatives considered
- **sed fingerprinting in `dist-web.sh`** was used, then replaced by the bundler's hashing when the pages moved to Astro.

## Consequences
- A repeat visit costs one conditional request per page; a change busts only the files that changed.
- New page assets must be imported so Vite hashes them; `frontend/public/` stays empty.
- `make dev` serves plain, uncompressed `web/`.
