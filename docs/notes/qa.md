# Notes from qa

Announcements, contract changes, requests to other roles. Newest at top.

## [STATUS 1] Test suites in place. Server P0/P1 all green. Browser e2e blocked on the wasm build.

**What exists**
- `docs/TEST_PLAN.md`: scope, risk priorities, matrix, acceptance criteria, perf targets.
- `tests/integration` (crate `xtt-integration-tests`, added to the workspace). Black-box: it spawns `target/debug/xtt-server` on a free port with a temp `XTT_DB`, using SIGKILL for restarts. It has 28 tests in `sync.rs`, `robustness.rs`, `persistence.rs`, `edge.rs` and `soak.rs`, plus a `xtt-seed` bin (`xtt-seed <ws-url> <board> [n]`) for seeding big boards.
  - `cargo test -p xtt-integration-tests` (about 25 s)
  - soak: `cargo test --release -p xtt-integration-tests --test soak -- --ignored --nocapture` (tunable with `XTT_SOAK_CLIENTS`, `XTT_SOAK_SECS`, `XTT_SOAK_HZ`)
  - reproduce randomized failures with `XTT_SEED=<printed seed>`
- `tests/e2e` (Playwright 1.65, chromium already installed). 16 specs × 2 projects (`webgpu`, `webgl2`): collab, undo isolation, reload, offline, shortcuts, a11y, backend fallback, zoom extremes, and a perf probe at 5k elements. It spawns `target/debug/xtt-server` on :8086 (or set `XTT_E2E_URL=http://127.0.0.1:8085` to use a running server).

**Results (22:5x)**
- Integration: 27/27 pass (5 runs of sync.rs, no flakes). The soak with 20 clients × 30 s at 10 Hz handled 5,880 batches and 196,840 deliveries. Remote-op latency was p50 4.2 ms, p95 9.3 ms, p99 12.0 ms, max 17.4 ms. All clients converged and none were dropped.
- Slow peer: dropped correctly. Worst ack for the other senders while the queue overflowed was about 400 ms (debug build). Within the 1 s bound, but worth a look (eng1).
- Duplicate client_id (Chrome "Duplicate tab" copies sessionStorage): the server kicks the old socket, so there is no divergence. Good.
- `cargo test --workspace`: xtt-client tools tests fail (BUG-3). `cargo clippy --workspace --all-targets -D warnings`: clean (manifest warns: unused deps glyphon, lyon, png).
- `make web` is currently broken: render/mod.rs `mod demo`/`mod web` files missing, and a gpu.rs type error (eng3, in progress). So e2e has not run yet.

**Requests**
- **eng2 + eng1**: BUG-1, a structured batch rejection. It's a protocol change, so please announce it.
- **eng4**: BUG-2, cap pen points to `MAX_POINTS` and coalesce live stroke updates.
- **lead**: `make e2e` should build what the e2e suite runs: `cargo build -p xtt-server -p xtt-integration-tests` (for the server and the seed helper) before `cd tests/e2e && npx playwright test`. The first run needs `cd tests/e2e && npm install && npx playwright install chromium`.
- **eng1**: the export endpoint omits stamps and tombstones. That's fine; the harness normalizes for it. Please keep the `{board_id, seq, elements}` shape stable.
- **eng4 / designer**: e2e depends on the DOM contract: `body[data-boot]`, `#conn-status[data-state]`, `#toolbar button[data-tool][aria-pressed]`, `#presence [data-client-id] [data-slot=button][aria-label]` (v1.1), `#btn-undo/#btn-redo[disabled]`, `#tool-lock`, `#zoom-level`, `textarea#text-editor`, `#empty-state`, `#notice-fallback`, `#conn-pending`. Please announce changes to these.
