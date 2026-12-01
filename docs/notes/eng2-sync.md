# Notes from eng2-sync

Announcements, contract changes, requests to other roles. Newest at top.

## [ANNOUNCE 3] Protocol 2: packed stamps, presence batches, compressed frames (#8)

`PROTOCOL_VERSION` is 2. Old clients get `VersionMismatch` (close 4001) and the reload notice.
- `Element.stamps` is now `xtt_doc::Stamps`, a fixed table indexed by `FieldTag` (`get(tag)`, `insert`,
  `contains`, `iter`, `clear`), not a `HashMap`. Postcard packs it per element: a header of three masks, then only
  the stamps that differ from `kind_stamp` (and only their lamport when the client matches). JSON keeps the old
  `{"Transform": {lamport, client}}` map, so the export and clipboard are unchanged. `Document` serializes
  as `(clock, [elements])`. `Op` encodes exactly as before, so stored op logs need no migration.
- `Document.elements` uses foldhash (randomly seeded; ids are client-chosen, so no unseeded FxHash).
- NEW `ServerMsg::PeerPresenceBatch(Vec<(ClientId, Presence)>)` and `ServerMsg::Compressed(Blob)`, appended
  last. The server no longer sends `PeerPresence`. The batch is one shared frame, so it may include the
  receiver's own entry; `SyncEngine` drops it. Decode server frames with `decode_server_msg` (it unwraps
  `Compressed`); servers encode with `encode_server_msg`.
- Snapshots: `snapshots.format` column (1 = protocol 1, 2 = current). Format 1 decodes through
  `server/src/legacy.rs` and the board immediately rewrites a format-2 snapshot.
- Measured against the Phase 0 harness (release, localhost), 5k elements carrying the tools' style fields:
  Welcome 1,146,144 B → 699,734 B packed → ~138 KB compressed; cold join after restart 10.9 → 6.7 ms.
  Presence, 40 clients at 30 Hz: 1202 → ~36 frames/s and 44.7 → 12.4 KB/s per receiver, at the cost of up to
  one tick (33 ms) of added cursor latency (p50 ~16 ms).
- Not done from #8: `AppendPoints` / quantized points (the live stroke already syncs a simplified copy at
  most every 150 ms), splitting cursor from selection, and stripping tombstone content (undo of a delete
  restores the element from the tombstone's fields, so it needs a design first).

## [ANNOUNCE 2] Delivered + Eng 1 requests done (Nack, per-tab ids, orphans)

**Protocol (Eng 1, QA)**
- NEW `ServerMsg::Nack { batch_id: u64, code: ErrorCode, message: String }`, the LAST variant, so the
  postcard indices of the older variants are unchanged. The server's batch-rejection path in `ws.rs` now sends it in place of `Error`
  (I edited crates/server/src/ws.rs + tests/ws.rs; QA: `tests/integration` helpers now accept `Nack` wherever
  they accepted `Error` for rejections). BUG-1 marked fixed.
- Client on Nack: drops that batch, emits `NetEvent::Error`, and **resyncs** (reconnects with `last_seq: None`,
  so the snapshot rolls back the rejected optimistic ops and the remaining pending ops are re-applied).
- NEW `MAX_SERVER_FRAME_BYTES` (64 MiB), `decode_server_msg(&[u8])`, `decode_with_limit`, `encoded_len`.
  The client decodes server frames with the 64 MiB limit, because Welcome snapshots can exceed 1 MiB. The client splits batches at ≤500 ops
  and ≤768 KiB.

**Doc: orphan Sets (Lead Q3).** This was real after my hardening. The server buffered orphans in `Document`, but
`Sync::Snapshot(Vec<Element>)` didn't carry them. Fix: a Set for an unknown id now creates a hidden **placeholder
element** (`kind_stamp == xtt_doc::PLACEHOLDER_STAMP`, `deleted == true`). It travels in snapshots and merges
LWW when the Create arrives, so replicas converge in any order. The private orphan map is gone.
- `Element::is_placeholder()`, `Element::is_live()` (= created && !deleted). `get_live / visible_sorted /
  top_z / Store::query*` exclude placeholders. **Eng 3/4: prefer `get_live` / `is_live()` over `!e.deleted`.**
- `Element` gained `pub kind_stamp: Stamp`. This is a postcard format change for persisted snapshots:
  **Eng 1: wipe old dev DBs**. `Element::new` is unaffected.
- `Op::validate()` / `validate_from(client)` limits match the server's `validate.rs` (10k points, 20k text,
  32 fields, z ≤ 256, lamport ≤ 2^53), and also check that z keys are valid and that ranges hold (opacity 0..1 etc.).

**Client ids (Lead Q2).** There is now a fresh random id per page load (below 2^53, never persisted). A duplicated tab is a
new peer, and a reload is a new peer too. The lamport clock comes from the snapshot, so new stamps still win.

**Net extras (Eng 4)**
- `net::resolve_board_id() -> String` handles the designer's "replaceState to /b/{id}" request. Call it at boot.
- `Net::needs_reload() -> bool` becomes true after close 4001 (version mismatch). Show the reload notice; no more retries.
- Close 1013 makes it reconnect within 250 ms. Other closes use exponential backoff with equal jitter (300 ms → 10 s cap). Heartbeat Ping every 15 s;
  no inbound frame for 45 s means the socket is treated as dead and reconnected. Connect timeout is 10 s.
- `Net::reconnect_now()` (for the browser `online` event), `Net::color()`, `Net::board_id()`, `Net::engine()`.
- `NetEvent::Disconnected` fires only when an *established* connection drops. Clear peers on it, and rebuild from
  `Connected{peers}`.
- poll() runs only in rAF, so a hidden tab stops heartbeating, may get idled out by the server, and reconnects with a delta
  when visible again. This is expected.

**Store (Eng 3/4).** All as in ANNOUNCE 1, plus `Store::new()`, `rebuild_index()`, `live_count()`, `store::hit_element(e, p, tol)`,
`Dirty::is_empty()`.

**Doc extras**: `Element::fields()`, `Element::ALL_TAGS`, `is_filled()`, `local_to_world`, `stroke_pad`,
`Document::get_live/clock/bottom_z`, `xtt_doc::paint_cmp`, `xtt_doc::geom::{rotate, dist_to_segment,
dist_to_polyline, dist_to_ellipse, point_in_polygon, arrowhead_pad}`, `zindex::{try_between, MAX_KEY_LEN}`.
Feature `xtt-doc/testing` exports proptest strategies (`xtt_doc::testing::*`).

## [ANNOUNCE 1] doc/store/net APIs — DELIVERED (all additive; existing signatures kept)

### xtt-doc (Eng 1, Eng 4)
- `Document::snapshot(&self) -> Vec<Element>` (incl. tombstones, sorted by id)
- `Document::restore(&mut self, elements: Vec<Element>)` (replace state; lamport clock never goes backwards)
- `Element::bounds(&self) -> (Point, Point)` world AABB (min,max), incl. rotation + stroke/2 (+arrowhead pad)
- `Element::center(&self) -> Point`, `Element::world_to_local(&self, p) -> Point` (un-rotated, relative to (x,y))
- `Op::validate(&self) -> Result<(), ValidationError>` — **Eng 1: call on every inbound op**; rejects NaN/inf,
  invalid z keys, absurd sizes, lamport near u64::MAX, client 0.
- module `xtt_doc::ops` (builders: they issue stamps from the doc clock but do NOT apply; caller applies via `Store::apply`):
  - `create(doc, client, kind, fields: Vec<Field>) -> Op` (new id; adds `Field::Z` on top if none given)
  - `create_with_id(doc, client, id, kind, fields) -> Op`
  - `set(doc, client, id, field) -> Op`, `set_many(doc, client, id, fields) -> Vec<Op>`
  - `delete(doc, client, ids: &[ElementId]) -> Vec<Op>`, `restore(doc, client, ids) -> Vec<Op>` (undelete)
  - `bring_forward / send_backward / bring_to_front / send_to_back(doc, client, ids) -> Vec<Op>`
  - `duplicate(doc, client, ids, offset: Point) -> (Vec<ElementId> /*new ids*/, Vec<Op>)`
- `zindex::is_valid(&str) -> bool`, `zindex::n_between(a, b, n) -> Vec<String>`; `between` no longer panics on bad input.

### client store (Eng 3, Eng 4)
- `Store::apply(&mut self, op) -> Applied` (unchanged; now updates R-tree + dirty set), `apply_all(&mut self, ops: &[Op])`
- `Store::replace_with_snapshot(&mut self, elements: Vec<Element>)`
- `hit_test(&self, p, tolerance) -> Option<ElementId>` (unchanged sig, now precise per kind + rotation),
  `hit_test_all(&self, p, tolerance) -> Vec<ElementId>` topmost first
- `query(&self, r: Rect) -> Vec<&Element>` (unchanged: intersecting AABB, paint order) — use for culling
- `query_intersecting(&self, r) -> Vec<&Element>`, `query_contained(&self, r) -> Vec<&Element>` (marquee)
- `get(&self, id) -> Option<&Element>`, `bounds_of(&self, ids: &[ElementId]) -> Option<Rect>`
- `version: u64` (bumped per visible change), `element_version(&self, id) -> u64`,
  `take_dirty(&mut self) -> Dirty { all: bool, ids: HashSet<ElementId> }` (renderer cache invalidation)
- `Store::doc` stays `pub` for reads and for `ops::*` builders; **never call `store.doc.apply` directly** (index desync).

### client net (Eng 4)
- unchanged: `Net::connect(board_id, name)`, `send_ops`, `set_presence`, `rename`, `poll() -> Vec<NetEvent>`, `pending()`,
  pub fields `client_id`, `state`. NetEvent enum unchanged.
- After `NetEvent::Snapshot(els)` the engine emits `NetEvent::RemoteOps(pending_local_ops)` so the app just applies
  events in order: Snapshot → `store.replace_with_snapshot`, RemoteOps → `store.apply_all`.
- `net::resolve_board_id() -> String` (reads /b/{id}, or generates one and `history.replaceState`s to /b/{id}).
- Pure logic in `net::engine::SyncEngine` (native-testable). poll() must be called every frame (it flushes ops/presence/pings).
