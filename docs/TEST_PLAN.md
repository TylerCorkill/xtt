# xtt — Test Plan

Owner: QA. Living document; re-read `docs/notes/qa.md` for current status and
`docs/notes/bugs.md` for open defects.

## 1. Scope

In scope: the wire protocol (`xtt-protocol`), the document model (`xtt-doc`),
the server (`xtt-server`: HTTP, WS, board actors, SQLite persistence, export
API), and the browser client (`xtt-client` wasm + `web/` shell): tools, editing,
styles, undo/redo, presence, reconnect and offline queue, rendering (WebGPU and
WebGL2), export PNG, shortcuts, a11y basics.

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
| Window sizes | 1440x900, 1024x768, 375x667 (tiny) | e2e default 1280x800; tiny is manual |
| DPR | 1 and 2 | manual (retina) |

## 5. Acceptance criteria per feature

**Tools** (select, hand, rectangle, rounded rectangle, ellipse, diamond, line, arrow, double arrow, freehand, text, sticky, eraser)
- Each creation tool makes exactly one element of the right `ElementKind` whose transform matches the drag box within 1 css px at zoom 1.
- A click without a drag makes no zero-size garbage element, or makes a default-sized one, as the design specifies.
- Tools are chosen by toolbar click and by shortcut; the active button has `aria-pressed="true"` and every other has `"false"`.

**Editing**
- Select by click and by marquee; shift-click toggles selection. Move, resize (8 handles), rotate.
- Delete and Backspace tombstone the element (`Deleted(true)`) and do not remove it from the log.
- Copy/paste and duplicate produce new ids. Z-order (bring forward, send back) uses `zindex::between` and converges.
- Locked elements can't be moved or edited.
- Text: a DOM textarea overlay; IME composition, emoji, RTL and multi-line text all round-trip through `Field::Text`.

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

E2E specs live in `tests/e2e/specs/`. There are 43, each run under the `webgpu` and `webgl2` projects.

| file | specs |
|---|---|
| collab.spec.ts | A's rectangle appears in B (export plus pixels); remote cursor and avatar; undo isolation plus redo; reload persistence; offline then online sync; peer-left avatar removal |
| ui.spec.ts | letter and number shortcuts set aria-pressed; shortcuts are ignored in the text editor (emoji and RTL round-trip); tool returns to select unless locked; undo/redo disabled state; Delete tombstones; a11y names and roles; backend matches project and the fallback notice; zoom extremes |
| perf.spec.ts | Boards seeded by `xtt-seed`; each probe prints rAF frame p50/p95 plus `build_ms` and re-tessellation / re-shape counts from `window.__xtt_render_stats` (`localStorage['xtt:stats']`). Probes: 5k pan (soft p95 budget 20 ms WebGPU, 34 ms WebGL2), ~3k-point freehand stroke on 5k, dragging a 1k selection, marquee over 5k, zoom on 5k text elements |
| boards.spec.ts | the /boards page: paging with thumbnails, rename, share, list view, delete; filters all/owned/shared, case-insensitive search over titles and ids, empty states, paging edges (past the end clamps, bad pages are page 1, exactly 12 has no pager, API limit cap and bad filter); rename and clear a title, delete (a connected member gets 4403; thumbnail 404s, the id is unowned and empty again) |
| access.spec.ts | `#access-gate` for 4401 and 4403 (UI, raw join and API); removing a connected member closes them with 4403; making a public board private closes an anonymous viewer with 4401; on a second server, `XTT_ALLOW_UNOWNED_BOARDS=0` (anonymous refused, a signed-in user's new board is private, an old unowned board with data refused to everyone) and `XTT_ALLOW_SIGNUP=0` (unknown name gets `signup_disabled`, an existing user still signs in) |
| login.spec.ts | `?next=` returns to the board, invite, /boards or /account, unsafe targets go home; TOTP with codes generated in the test (`otpauth`): enable, the `#2fa` step, replay refused, recovery codes (single use), cancel, five wrong codes revoke the pending session, disable |
| invite.spec.ts | GETs of `/i/{token}` never redeem, Join does; a link is multi-use until revoked; revoked and unknown tokens; joining again or as the owner changes nothing |

`fixtures.ts`'s accounts block has `joinWs` (a hand-encoded `Hello` over a raw WebSocket, which claims boards without the wasm client) and `accountsTest`, whose worker-scoped `xttServer(env)` spawns a second server with its own temp DB for env overrides.
