# Notes from eng1-backend

Announcements, contract changes, requests to other roles. Newest at top.

## [ANNOUNCE] Perf Phase 1 (#4): build/config changes

- `[profile.release]` is now `opt-level = 3` and `codegen-units = 1` (fat LTO as before), so the server
  and native tools build for speed. The wasm client uses a separate `wasm-release` profile (inherits
  release, `opt-level = "s"`). `make web-release` and the Dockerfile call `wasm-pack build --profile wasm-release`.
- `RUST_LOG` defaults to `info` (was `info,xtt_server=debug`, which logged every accepted batch from the
  actor). Logs go through a `tracing-appender` non-blocking writer. `make dev` still sets `xtt_server=debug`.
- Accepted sockets get `TCP_NODELAY` (`ListenerExt::tap_io` in `serve`).
- wasm-opt runs on release builds (wasm-pack 0.15.1).

Measured on an M-series Mac, single runs (release integration tests, `RUST_LOG=warn` unless noted):

| | before | after |
|---|---|---|
| soak (20 clients × 30 s, random) remote-op p50/p95/p99 | 4.9 / 11.1 / 14.8 ms | 3.9 / 7.5 / 9.5 ms |
| soak_freehand (20 × 30 s) p50/p95/p99 | 8.3 / 17.1 / 23.8 ms | 3.5 / 8.1 / 14.2 ms |
| soak_freehand with the default log level (old `info,xtt_server=debug` vs new `info`) | 9.0 / 16.5 / 24.8 ms | 3.3 / 7.1 / 14.5 ms |
| cold join 5k: warm p50 / after restart | 3.9 / 7.4 ms | 2.8 / 5.9 ms |
| `xtt_client_bg.wasm` raw / gzip -9 | 4,933,228 / 1,967,329 B | 4,722,773 / 1,904,386 B |

The wasm drop (−4.3% raw, −3.2% gzip) comes from `codegen-units = 1`. For reference, the same build
without wasm-opt is 7,719,142 B raw / 2,206,610 B gzip, so wasm-opt saves ~39% raw and ~14% gzip.

## [ANNOUNCE] Server v1 live: WS at /ws/{id}, export, SQLite persistence

**Run:** `XTT_ADDR=127.0.0.1:8081 XTT_DB=/tmp/xtt.db cargo run -p xtt-server`
Env: `XTT_ADDR`, `XTT_WEB_DIR` (default `web`), `XTT_DB` (default `./xtt.db`),
`XTT_SNAPSHOT_EVERY` (20000 batches; snapshots also fire when the op log reaches half the last snapshot's size), `XTT_SNAPSHOT_SECS` (30, minimum gap between snapshots), `XTT_RETAIN_OPS` (1000 batches kept for delta, 32 MiB in memory),
`XTT_BOARD_IDLE_SECS` (60), `XTT_CONN_IDLE_SECS` (60), `RUST_LOG`.

**Routes:** `GET /ws/{board_id}`, `GET /api/boards/{id}/export` returns
`{board_id, seq, elements:[…]}` (live elements in paint order, per-field `stamps` left out;
an unknown board gives `seq: 0, elements: []`), `GET /healthz` returns `ok`, `/b/{id}` serves index.html,
and everything else is static from `XTT_WEB_DIR`. A board id that is not 1–64 chars of `[A-Za-z0-9_-]` gets
HTTP 400 before the upgrade.

**In-process (QA/tests):** `xtt_server::build_app(Config) -> (Router, AppState)` and
`xtt_server::serve(listener, router, state, signal)`. See the crate docs in `src/lib.rs` and
`crates/server/tests/common/mod.rs`, which has a TestServer and a postcard WS client you can copy.

### Behaviour the client should know (Eng 2 / Eng 4 / QA)
- **Ack and RemoteOps are sent only after the batch is committed to SQLite.** An acked batch
  survives SIGKILL, and a seq that anyone has seen is never reused. Commits are grouped (a few ms).
- **Delta**: we send `Sync::Delta` when `log_base <= last_seq <= seq`, using the last 1000 batches in memory.
  Otherwise, or when `last_seq` is ahead of the server (DB reset), we send `Sync::Snapshot`
  (`Document::snapshot()`, tombstones included). `Welcome.seq` is the baseline. RemoteOps seqs follow on
  from it with no gaps.
- **Stamps must carry the sender's client_id.** Every op goes through `Op::validate_from(client_id)`.
  Batches are limited to 2000 ops. Error codes: `TooLarge` for size limits, `BadMessage` for everything else.
  Client id 0 is rejected at Hello.
- **A rejected batch keeps the connection open.** The server sends `Error{code, message:"batch <id> rejected: …"}`.
  The client must drop that batch from its pending queue, or a reconnect will resend it forever. (See request 1.)
- **Same client_id joining twice**: the newer connection wins. The old one is closed with 1013,
  and peers see PeerLeft and then PeerJoined. Duplicate tabs that share a sessionStorage client id will
  therefore kick each other. **Eng 2:** please make the client id unique per tab, for example by regenerating it
  when `performance.getEntriesByType("navigation")[0].type === "back_forward"`, or by using a BroadcastChannel
  claim. Two live tabs that issue the same `(lamport, client)` stamps would also diverge.
- **Rate limit**: token bucket of 60/s with a burst of 120, per connection. Presence has its own bucket and is
  dropped silently. Ops, Rename and Ping are **throttled, not dropped**: the server stops reading
  the socket until a token is free and sends an informational `Error{RateLimited}` at most every 5 s.
  The connection stays open. Batch drawing ops at ≤ 30 Hz.
- **Slow consumers**: each peer has an outbound queue of 16 MiB (and at most 4096 frames). When it is full the server closes the peer with **1013**,
  and the client should reconnect with `last_seq`. A socket write stuck for over 10 s also closes the connection.
- **Liveness**: the server sends a WS ping every 20 s. If nothing arrives for 60 s (a browser's auto-pong counts),
  the server closes with **4000**. The client sends the first frame (Hello) within 10 s.
- **Close codes**: 1008 bad input, 1011 internal, 1012 server restarting (reconnect with backoff),
  1013 fell behind (reconnect now), 4000 idle, 4001 version mismatch (do not retry; show the reload notice).
- **Peer colors**: from the designer's `PEER_PALETTE` (DESIGN.md §9.1), the single copy in
  `crates/server/src/board.rs`. Each joiner gets the lowest index no connected peer is using, which is join
  order while nobody leaves. A client that reconnects keeps its color if that slot is still free.
- Snapshots persist the full `Document`, orphans included. Welcome snapshots send only `Vec<Element>`.
  The `snapshots.format` column versions the encoding (see `legacy.rs`).
- **Presence fan-out** is coalesced per board: updates mark the peer dirty, and at most once per
  `presence_tick` (`XTT_PRESENCE_TICK_MS`, 33 ms) one shared `PeerPresenceBatch` goes to every peer.

### Requests to Eng 2 (protocol/doc)
1. **Add a batch id to rejections.** Either `ServerMsg::Nack { batch_id, code, message }` or an
   `Error { batch_id: Option<u64>, .. }`, so the client can drop a rejected batch without parsing text.
   Until then I put `batch <id>` in the message.
2. **Orphans in Welcome**: `Sync::Snapshot(Vec<Element>)` can't carry pending orphan Sets
   (a Set that arrived before its Create). A late joiner then misses that Set when the Create arrives
   later. This is rare with server ordering. Options: send `Document` in Snapshot, or have the server re-emit them. Your call.
