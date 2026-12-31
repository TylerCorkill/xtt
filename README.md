# xtt — collaborative whiteboard

Real-time multi-user whiteboard (Excalidraw/tldraw scope). Rust end to end: an axum/WebSocket
server and a Rust→WebAssembly client that renders with **WebGPU** (wgpu, WebGL2 fallback).

## Run
```sh
make dev            # build the wasm client and the pages (frontend/, Astro; needs Node ≥ 22) into web/, start the server on http://127.0.0.1:8080
make dist           # release build + content-hashed, precompressed copy in target/web-dist (what Docker serves)
```
Open the URL, then share the `/b/<id>` link (or open it in a second window) to collaborate.
Env: `XTT_ADDR` (listen addr), `XTT_DB` (SQLite path, default `./xtt.db`), `XTT_WEB_DIR` (default `web`), `XTT_PUBLIC_ORIGIN` (e.g. `https://xtt.me`; when set, other hosts such as `*.fly.dev` are redirected to it or refused, and WebSocket `Origin` must match).

## Features
Infinite canvas (pan/zoom/fit, grid) · select, hand, rectangle, rounded rectangle, ellipse, diamond, line, arrow and double arrow (binds to
shapes), a shape library (`/`: flowchart, UML, databases, systems and cloud, networks and security, hardware,
theory/data/ML, BPMN and wireframe), pen, text, sticky, eraser · move/resize/rotate, multi-select, duplicate, copy/paste, z-order,
lock · style panel (stroke, fill, width, dash, arrowheads, opacity, font size) · per-user undo/redo · live cursors,
presence avatars, remote selections · offline edit queue + reconnect resync · persistence · PNG export ·
light/dark · keyboard shortcuts (`?`).

## Privacy
[xtt.me](https://xtt.me) counts page views and a few actions, such as sharing a board, with a self-hosted copy of Umami; it sends no board content, board or invite links, names or emails, and it respects Do Not Track. A copy you host yourself sends nothing.

## Test
```sh
make test           # cargo test --workspace (unit, property, server + black-box integration)
make lint           # clippy native + wasm32, -D warnings
make e2e            # Playwright, two browser contexts per board (WebGPU + WebGL2 projects)
```

## Docs
- `docs/ARCHITECTURE.md` — system design, consistency model, protocol, scaling path
- `docs/DESIGN.md` — UX spec, DOM contract, tokens, shortcuts
- `docs/RELEASE.md` — releasing 1.1: copy the database, deploy, check, restore
- `docs/TEST_PLAN.md` — QA plan; `docs/notes/bugs.md` — bug tracker; `docs/notes/*` — team notes

## License
xtt is licensed under the GNU Affero General Public License v3.0 or later (AGPL-3.0-or-later). See [LICENSE](LICENSE).
