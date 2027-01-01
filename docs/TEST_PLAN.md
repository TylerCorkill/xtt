# xtt — Test Plan

Owner: QA. Living document; re-read `docs/notes/qa.md` for current status and
`docs/notes/bugs.md` for open defects.

## 1. Scope

In scope: the wire protocol (`xtt-protocol`), the document model (`xtt-doc`),
the server (`xtt-server`: HTTP, WS, board actors, SQLite persistence, export
API), and the browser client (`xtt-client` wasm + `web/` shell): tools, editing,
styles, undo/redo, presence, reconnect and offline queue, rendering (WebGPU and
WebGL2), export PNG, shortcuts, a11y basics.

The render benchmark (`cargo test -p xtt-client --release render::bench -- --ignored
--nocapture`, needs a GPU) draws 5,000 elements, built-in and library, at 2560x1600 and fails
above 16.7 ms a frame.

Out of scope for v1: horizontal scaling and sharding, auth and permissions,
mobile touch gestures beyond basic pointer events, load beyond a single host.

## 2. Risk-based priorities

| P | Area | Why | Main coverage |
|---|---|---|---|
| P0 | Convergence / data loss | A silent divergence or a lost op destroys trust | `tests/integration` (converge, same-field LWW, reconnect, resend, restart), xtt-doc unit/proptests |
| P1 | Sync latency and robustness | "Real-time" is the product | soak latency stats, slow client, malformed frames |
| P2 | Tools and editing | Core UX | Playwright e2e plus manual exploratory |
| P3 | Rendering correctness | Wrong pixels are visible but recoverable | pixel probes in e2e, manual on both backends |
| P4 | Visual polish | Lowest risk | manual review against docs/DESIGN.md |

Bugs are given severity S1 (data loss, divergence, crash, board unusable), S2
(feature broken, has a workaround), S3 (cosmetic or minor).

## 3. Test levels and inventory

| Level | Location | Command |
|---|---|---|
| Unit / property | `crates/*/src` (owned by engineers) | `cargo test --workspace` |
| Black-box server integration | `tests/integration` (crate `xtt-integration-tests`) | `cargo test -p xtt-integration-tests` (`-- --ignored` for the soak) |
| Browser e2e | `tests/e2e` (Playwright) | `make e2e` |
| Lint | workspace | `make lint` |
| Exploratory | manual, port 8085 | `make web && XTT_ADDR=127.0.0.1:8085 cargo run -p xtt-server` |

The integration tests are black-box. They spawn `target/debug/xtt-server` with
`XTT_ADDR=127.0.0.1:<free port>`, `XTT_DB=<tempdir>/xtt.db`, `XTT_WEB_DIR=web`,
and talk to it only through WS (`/ws/{board}`, postcard binary frames) and HTTP
(`/healthz`, `/api/boards/{id}/export`).

## 4. Test matrix

| Configuration | How | Automated? |
|---|---|---|
| Chromium + WebGPU | Playwright project `webgpu` (`--enable-unsafe-webgpu`, `--enable-features=Vulkan` where needed) | yes |
| Chromium, WebGPU disabled, so WebGL2 fallback | Playwright project `webgl2` (`--disable-webgpu`, init script removes `navigator.gpu`) | yes |
| Firefox (WebGL2 path; WebGPU behind flag) | manual, plus optional Playwright `firefox` project | manual |
| Safari 18+ (WebGPU) | manual on macOS | manual |
| Window sizes | 1440x900, 1024x768, 375x667 (tiny) | e2e default 1280x800; `shapes.spec.ts` and `arrowheads.spec.ts` also run at phone widths |
| DPR | 1 and 2 | manual (retina) |

## 5. Acceptance criteria per feature

**Tools** (select, hand, rectangle, rounded rectangle, ellipse, diamond, line, arrow, double arrow, freehand, text, sticky, eraser)
- Each creation tool makes exactly one element of the right `ElementKind` whose transform matches the drag box within 1 css px at zoom 1.
- A click without a drag makes no zero-size garbage element, or makes a default-sized one, as the design specifies.
- Tools are chosen by toolbar click and by shortcut; the active button has `aria-pressed="true"` and every other has `"false"`.

**Editing**
- Select by click and by marquee; shift-click toggles selection. Move, resize (8 handles), rotate; a single arrow has end handles instead and is resized or rotated only in a group.
- Delete and Backspace tombstone the element (`Deleted(true)`) and do not remove it from the log.
- Copy/paste and duplicate produce new ids. Z-order (bring forward, send back) uses `zindex::between` and converges.
- Locked elements can't be moved or edited.
- Text: a DOM textarea overlay; IME composition, emoji, RTL and multi-line text all round-trip through `Field::Text`.

**Arrows** (protocol version 5, snapshot format 4; `routing`, `waypoints`, `anchors`)
- An arrow drawn between two shapes is attached to both, without a pin when drawn from deep inside to deep inside, and an elbow arrow goes around a shape dropped on it.
- A dragged segment stays as placed when a shape is dropped on it; dragging an end re-attaches or pins it and keeps the other bends.
- A pin keeps its spot on the shape through move, resize, rotation, copy and paste, and after a reload.
- Attachment points show near a shape with an arrow tool, while drawing and while an end is dragged, and an end near one pins exactly there.
- Every part of the above works from the keyboard (DESIGN.md, "Arrow ends and segments").
- Everyone on the board, and everyone after a reload, has the same stored arrow fields.

**Style**
- Stroke color, fill, stroke width, stroke style (solid, dashed, dotted), opacity and font size apply to the whole selection as one undo step, and reach peers.

**Undo/redo isolation**
- Undo only reverts the local user's actions, by emitting new `Set` ops with fresh stamps.
- Undo in A never removes or alters B's elements. If B changed the same field after A, A's undo still applies (LWW: newest wins), and the result is the same on every replica.
- Redo after undo restores the value. A new local action clears the redo stack.

**Cursors and presence**
- A remote cursor with the peer's name label and server-assigned color is visible within 200 ms of movement.
- Presence updates are throttled to about 30 Hz. Presence is not persisted: a late joiner sees only peers that are currently connected.
- `PeerLeft` removes the cursor.

**Reconnect and offline queue**
- Edits made offline are shown locally at once, queued, and sent after reconnect. There are no duplicates or losses, and the doc converges.
- `Hello{last_seq}` within the retention window gets `Sync::Delta`; outside it gets `Sync::Snapshot`.
- A batch re-sent after reconnect, or sent twice, is idempotent.

**Persistence**
- Killing the server (SIGKILL) and restarting it keeps every acked batch. Export before and after are identical.
- Snapshot and truncate keep the state identical to a full replay.

**Export PNG**
- The PNG covers the bounds of all visible elements plus padding. It is not blank, and it matches the on-screen render within a tolerance. Transparent and white backgrounds are both possible.

**Shortcuts**
- V, H, R, O, D, L, A, P, T, S, E (per DESIGN.md); Cmd/Ctrl+Z and Shift+Cmd/Ctrl+Z; Delete; Cmd+D; Cmd+A; arrows nudge; `+`, `-` and `0` zoom.
- Shortcuts are ignored while typing in a textarea or input.

**A11y basics**
- Every toolbar button has an accessible name. Focus order is logical; there is a visible focus ring; buttons work with keyboard alone.
- The canvas has `role="img"` or `application` with an aria-label. Color contrast is AA in the UI chrome.

**Server robustness**
- A protocol version mismatch gets `Error{VersionMismatch}` and then close.
- A frame over 1 MiB gets `Error{TooLarge}` or a close. Garbage bytes get `Error{BadMessage}` or a close.
- None of these affects other peers on the same board, or the board state.
- A slow or non-reading client is dropped and never stalls the others.

## 6. Performance targets

| Metric | Target | How measured |
|---|---|---|
| Frame rate at 5k elements (pan/zoom) | 60 fps (p95 frame time under 16.7 ms) on an M-series Mac with Chrome WebGPU; at least 30 fps on WebGL2 | e2e perf probe (seed 5k elements via WS, measure rAF deltas); manual DevTools |
| Remote op visible on localhost | under 200 ms p99 (server fan-out p99 under 20 ms) | integration soak prints p50/p95/p99 send to RemoteOps |
| Soak | 20 clients for 30 s: no errors, all converge, p99 fan-out under 50 ms | `cargo test -p xtt-integration-tests --release --test soak -- --ignored --nocapture` (random and freehand traffic; release tests use a release server) |
| Cold join of a 5k-element board | Welcome under 500 ms | `cold_join.rs` prints Hello → Welcome for a loaded board and after a restart; asserted under `--release` |
| Dragging a shape with 200 elbow arrows on 1,000 shapes | p95 frame under 20 ms (WebGPU), 34 ms (WebGL2); after release no frame over 50 ms and every arrow routed within 2 s | e2e probe "hub with 200 arrows: drag" (soft) |

One route in the browser (XTT-28; `wasm-release`, Chromium WebGPU, M-series Mac, 2026-12-30), obstacle queries included, p50 / p95 in ms over 200 routes on the `hub` seed board. The timer's resolution is 0.1 ms. A drag goes around at most 64 obstacles and a release 256; over the limit the arrow takes the plain elbow.

| shapes | neighbouring, drag or release | across the board, drag | across the board, release |
|---|---|---|---|
| 200 | under 0.1 / 0.1 | 0.1 / 0.2 | 0.1 / 0.2 |
| 1,000 | under 0.1 / 0.1 | 0.1 / 0.3 (172 of 200 within the limit) | 0.1 / 0.5 |
| 3,000 | under 0.1 / 0.1 | 0.1 / 0.2 (12 of 200 within the limit) | 0.8 / 1.0 |

The router does about 1,500 to 3,000 search steps a millisecond on long routes, which sets `DRAG_BUDGET` and `RELEASE_BUDGET` in `crates/client/src/tools/budget.rs`. With them, the 200-arrow probe measured p95 16.8 ms while dragging, a longest release frame of 16.7 ms, and every arrow routed in about 90 ms (WebGPU and GPU-backed WebGL2).

## 7. Entry and exit criteria

Entry: the server has a WS endpoint and the export API; the client is built with `make web`.

Exit (release go):
- No open S1 bugs. S2 bugs only with an agreed workaround.
- All P0 and P1 integration tests pass.
- e2e passes on both the webgpu and webgl2 projects.
- `make test` and `make lint` are clean.

## 8. Automated test inventory (current)

Integration tests live in `tests/integration/tests/`. There are 33 tests; `soak` and `soak_freehand` are ignored by default. Under `--release` the harness builds and spawns a release server (`XTT_SERVER_BIN` still overrides it).

| file | tests |
|---|---|
| sync.rs | 5-client random concurrent ops converge (client↔client with stamps, client↔export); ack seq monotonic and not echoed; same-field tie gives the identical winner (highest client id); late joiner snapshot including tombstones; Welcome peers, PeerJoined and PeerLeft; reconnect with last_seq gets Delta and converges with offline-queued ops; resent un-acked batch is idempotent and a stale Set loses; board isolation; Ping/Pong; Rename relay |
| robustness.rs | version mismatch gives Error then close; garbage, empty, text, truncated and second-Hello frames are rejected and the board survives; Ops before Hello; frame over 1 MiB; 880 KB batch (accepted or cleanly rejected); ghost Set and NaN/inf ops leave the export parseable; slow non-reading peer is dropped while 4 senders keep ack latency under 1 s |
| persistence.rs | SIGKILL + restart preserves the board and seq never goes backwards; 300 batches with snapshot_every=50 and retain=100 survive a restart, last_seq outside retention gets a Snapshot; presence is relayed, not persisted and doesn't consume seq; presence flood is tolerated; HTTP routes and bad ids |
| edge.rs | duplicate client_id (duplicated tab); conflicting Create kinds; last_seq ahead of server gets a Snapshot; delete vs concurrent move; reconnect storm |
| soak.rs | mini_soak and mini_soak_freehand (5×3 s, always on); soak (20×30 s random batches, `--ignored`) and soak_freehand (20×30 s, each client streams a growing pen stroke as `Set Points` every 40 ms, `--ignored`); all print latency p50/p95/p99 and upload volume |
| cold_join.rs | seed 5k elements, time a fresh Hello → Welcome snapshot with the board loaded and after a server restart (500 ms target asserted under `--release`); prints the Welcome size on the wire and uncompressed |
| presence.rs | N clients move cursors at 30 Hz; prints frames, bytes and presence updates per receiver per second and cursor latency; every receiver ends on each sender's last cursor |

E2E specs live in `tests/e2e/specs/`. Each runs under the `webgpu` and `webgl2` projects (`safari.spec.ts` under `webkit` only).

| file | specs |
|---|---|
| collab.spec.ts | A's rectangle appears in B (export plus pixels); remote cursor and avatar; undo isolation plus redo; reload persistence; offline then online sync; peer-left avatar removal |
| ui.spec.ts | letter and number shortcuts set aria-pressed; shortcuts are ignored in the text editor (emoji and RTL round-trip); tool returns to select unless locked; undo/redo disabled state; Delete tombstones; a11y names and roles; backend matches project and the fallback notice; zoom extremes |
| paths.spec.ts | Hand-placed paths, each asserting the backend: a dragged segment unchanged (export and pixels in two browsers) when a shape is dropped on it, which does re-route an automatic arrow, also after a reload; one undo restores the automatic path; two people dragging one after the other (the first one's undo leaves the second's path) and at once (one whole path wins); a touch drag from 15 px off a segment |
| keyboard.spec.ts | choose, move and reset a segment with the keyboard alone (`#sr-status`, exported points, focus leaving the canvas); attach an end to a shape, pin it and reload, by keys; Tab moves focus as usual otherwise; the help dialog rows |
| connectors.spec.ts | Two people: an elbow arrow between two shapes, routed around a third, a dragged segment with a fourth shape dropped on it, the head pinned a quarter down the third, each reloading in turn (export and each own copy match, `seq` unchanged), then the third shape moved |
| shapes.spec.ts | The shapes panel by mouse, keyboard, pen and touch (375 and 320 px, a wide touch screen): search, Recent, drag, the phone sheet. Finish lines: twelve shapes labelled, joined, changed, compared on two screens, in the PNG and thumbnail; all 24 found by name; the four ways of placing make the same element |
| labels.spec.ts | An arrow label by mouse and keyboard; a composition's label and heads after its shapes move, for two people, in the app, PNG, thumbnail and /boards card |
| arrowheads.spec.ts | A head per end by mouse, keyboard and touch; mixed selection; phone layout |
| flowchart.spec.ts | A labelled flowchart built from the panel by mouse, touch and keyboard: moved, reloaded, exported, thumbnailed |
| hardware-theory-diagrams.spec.ts | Finish line: a full adder, a three-state automaton with a loop and a small neural network built from the panel; every end on its shape and pin (export), the adder again after a move and a reload; light, dark, PNG and thumbnail attached |
| samples.spec.ts | Finish line: a BPMN order process in a pool with two lanes and a wireframe login screen built from the panel; export before and after a reload, ink in the PNG, labels in the thumbnail; the help dialog's Shapes group |
| hardware.spec.ts, theory.spec.ts, process.spec.ts, wireframe.spec.ts | A NAND wired on its pin; an array's cells typed as lines; turned pool and lane titles, events and gateways joined; the eight wireframe shapes over a reload |
| software.spec.ts, systems-networks.spec.ts | The UML and database packs, and the systems and networks packs, placed from the panel |
| software-diagrams.spec.ts | Finish line: a class, a sequence, a state and an ER diagram built from the panel and arrows; heads, line styles, labels and attachments in the export and after a reload; shapes moved; screenshots in both themes, PNG and thumbnail |
| systems-diagrams.spec.ts | Finish line: a C4, a network and a threat-model diagram built the same way; upright routes that enter no other shape and cross zones straight; PNG ink and a thumbnail path per shape; screenshots in both themes |
| reset.spec.ts | Reset path from the style panel and the context menu |
| perf.spec.ts | Boards seeded by `xtt-seed`; each probe prints rAF frame p50/p95 plus `build_ms` and re-tessellation / re-shape counts from `window.__xtt_render_stats` (`localStorage['xtt:stats']`). Probes: 5k pan (soft p95 budget 20 ms WebGPU, 34 ms WebGL2), ~3k-point freehand stroke on 5k, dragging a 1k selection, dragging a shape with 200 attached arrows (soft budgets, also for the release), dragging 500 joined pairs (numbers only), marquee over 5k, zoom on 5k text elements |

## 9. CI

GitHub Actions (`.github/workflows/ci.yml`) runs on every pull request and every push to `main`.

| job | what it does |
|---|---|
| `lint-test` | `make web`, `make lint`, `make test` |
| `e2e-build` | `make e2e-build`; uploads `web/` and the server binary for the shards |
| `e2e-webgl2 (1)` to `(4)` | the Playwright `webgl2` project in four shards; each uploads its report and traces (`playwright-report-webgl2-N`, 14 days) |
| `docker` | builds the `Dockerfile` (linux/amd64, no build args, nothing pushed or started); required like the others. Pull requests read the layer cache, only `main` writes it |
| `e2e-webgpu` | on macOS (`macos-26`): `make e2e-build`, then the Playwright `webgpu` and `webkit` projects in one run, no shards; uploads its report and traces (`playwright-report-webgpu`, 14 days). Report only |
| `ci-passed` (named `CI passed`) | fails unless every job in its `needs` succeeded |

`CI passed` is the one check to require (main's ruleset requires `CI passed`). A new job goes into the `needs` of `ci-passed`, with one exception: `e2e-webgpu` is report only, so it is left out. A red run shows on the pull request and doesn't block the merge.

CI requires every spec in the `webgl2` project, except `perf.spec.ts` (left out when `CI` is set) and the opt-in `umami-live.spec.ts` (skipped without `XTT_UMAMI_LIVE=1`). With `CI` set, a test whose renderer or dev login is missing fails instead of skipping.

`e2e-webgpu` runs on every pull request (and every push to `main`) and covers WebGPU in Chromium and in WebKit, with the same two exceptions. Safari is covered by one test, `safari.spec.ts`, which fails on any renderer other than its project's.

Not run in CI: `perf.spec.ts` and other speed tests, `cargo fmt`, coverage, and the `#[ignore]` soak and GPU tests.
