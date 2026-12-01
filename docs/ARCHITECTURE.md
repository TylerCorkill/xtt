# xtt — Architecture

Real-time collaborative whiteboard (Excalidraw/tldraw scope). Rust everywhere:
native server, wasm32 client rendering with WebGPU (via `wgpu`, WebGL2 fallback).

```
 Browser (wasm32)                                     Server (tokio)
 ┌──────────────────────────────────────────┐        ┌───────────────────────────────┐
 │ ui/ (DOM shell from web/)                │        │ axum: /, /b/{id}, /ws/{id},   │
 │   ↕                                      │        │       /api/boards/{id}/export │
 │ app.rs  rAF loop ── tools/ (input→ops)   │  WS    │        │                      │
 │   │        │                             │ binary │  BoardRegistry                │
 │   │      store/ (xtt-doc + R-tree)       │postcard│   └─ BoardActor (1 per board) │
 │   │        ↕                             │◄──────►│       xtt-doc::Document       │
 │   │      net/ (pending queue, reconnect) │        │       seq, peers, op log      │
 │   └──► render/ (wgpu: SDF, lyon, glyphon)│        │        │                      │
 └──────────────────────────────────────────┘        │  SQLite (ops + snapshots)     │
                                                     └───────────────────────────────┘
```

## Crates
| crate | target | purpose | owner |
|---|---|---|---|
| `xtt-doc` | both | element model, LWW merge, fractional z-index | Eng 2 |
| `xtt-protocol` | both | `ClientMsg`/`ServerMsg`, postcard codec | Eng 2 |
| `xtt-server` | native | HTTP/WS, board actors, persistence | Eng 1 |
| `xtt-client` | wasm32 | app, tools, net, store, render, ui | Eng 2/3/4 |

## Consistency model
* Element fields are **LWW registers** stamped `(lamport, client_id)`; `Document::apply` is
  commutative/idempotent → all replicas converge regardless of order. Deletion is a tombstone field.
* Server is authoritative for **ordering only**: assigns per-board `seq` to each accepted batch,
  appends to op log, fans out `RemoteOps` to other peers, `Ack`s the sender.
* Client applies local ops **optimistically**, keeps them in a pending queue until `Ack`,
  re-sends un-acked batches after reconnect (server dedups by applying idempotently).
* Reconnect: `Hello{last_seq}` → server replies `Sync::Delta` if the log still has it, else `Snapshot`.
  On snapshot the client rebuilds the doc and re-applies pending ops.
* **Undo** is per user: each local action records inverse `Field` values; undo emits *new* Set ops
  with fresh stamps (never rewinds others' work).
* **Presence** (cursor, selection, viewport, tool) is ephemeral, ~30 Hz throttled, not persisted.
  The server coalesces it: at most one shared `PeerPresenceBatch` frame per board per tick (33 ms).
* Z-order: fractional index strings (`xtt_doc::zindex::between`); ties broken by element id.

## Protocol
See `crates/protocol/src/lib.rs` (source of truth). Handshake:
```
C→S Hello{version, board_id, client_id, name, last_seq}
S→C Welcome{client_id, color, seq, sync: Snapshot|Delta, peers}
S→others PeerJoined
C→S Ops{batch_id, ops}      S→C Ack{batch_id, seq}     S→others RemoteOps{from, seq, ops}
C→S Presence(..)            S→all PeerPresenceBatch[(client_id, presence)] (per tick)
```
Limits: frame ≤ 1 MiB, per-connection rate limit, protocol version mismatch → `Error` + close.
Server frames ≥ 1 KiB go out lz4-compressed (`ServerMsg::Compressed`) when that saves ≥ 1/8;
`decode_server_msg` unwraps them. Snapshots pack each element's stamps (`xtt-doc` `stamps.rs`):
a stamp equal to the element's `kind_stamp` costs one bit. Protocol history: `PROTOCOL_VERSION` docs.

## Server
* `BoardRegistry`: `board_id → mpsc::Sender<BoardCmd>`; spawns a `BoardActor` on first join,
  loading latest snapshot + replaying ops after it.
* `BoardActor` is the single writer for a board (no locks): validates ops, applies, assigns seq,
  persists, fans out via **bounded** per-peer channels. A peer whose channel is full is dropped
  (it reconnects and resyncs) so one slow client can't stall a board.
* Persistence: SQLite `ops(board_id, seq, bytes)` appended per batch; snapshot every N ops / on
  idle eviction, then older ops are truncated beyond a retention window used for deltas.
  `snapshots.format` says how a snapshot is encoded (`server/src/legacy.rs`); a board loaded from
  an older format rewrites its snapshot in the current one straight away.
* Scaling path (not built): boards are independent → shard by `board_id` behind a sticky
  load balancer; swap SQLite for Postgres; presence could move to Redis pub/sub.

## Client
* `app.rs` owns everything and runs a `requestAnimationFrame` loop; renders only when dirty.
* `camera.rs` is the shared world↔screen contract (CSS px; renderer applies DPR).
* `render/` implements `Renderer` (trait in `render/mod.rs`): instanced SDF quads for
  rect/ellipse/diamond/sticky, `lyon` tessellation for lines/arrows/freehand, `glyphon` text,
  overlay pass for selection/handles/marquee/remote cursors.
* Text editing uses a positioned DOM `<textarea>` over the canvas (IME + accessibility for free).

## Build / run
```
make dev    # wasm-pack build → web/pkg, then cargo run -p xtt-server → http://127.0.0.1:8080
make dist   # release wasm + scripts/dist-web.sh → target/web-dist (hashed /pkg/<hash>/, .br/.gz siblings)
make test   # cargo test --workspace
make lint
make e2e    # Playwright, 2+ browser contexts
```

Static delivery: the Docker image serves the `make dist` layout. `index.html` imports the client
from `/pkg/<content hash>/`, which the server marks `Cache-Control: public, max-age=31536000,
immutable`; every other static response is `no-cache` (revalidated with `Last-Modified`), so a
deploy shows up on the next load and a repeat visit downloads no wasm. `ServeDir`/`ServeFile`
pick the prebuilt `.br`/`.gz` sibling by `Accept-Encoding`, so the server never compresses at
request time. A plain `web/` (from `make dev`) has no hash or siblings and is served as is.
