# xtt — Architecture

Real-time collaborative whiteboard (Excalidraw/tldraw scope). Rust everywhere:
native server, wasm32 client rendering with WebGPU (via `wgpu`, WebGL2 fallback).
Decisions and their reasons are recorded as ADRs in [`arch/`](arch/README.md).
Releasing a change to the stored format is in [`RELEASE.md`](RELEASE.md).

```
 Browser (wasm32)                                     Server (tokio)
 ┌──────────────────────────────────────────┐        ┌───────────────────────────────┐
 │ ui/ (DOM shell from frontend/)           │        │ axum: /, /b/{id}, /ws/{id},   │
 │   ↕                                      │        │  /login, /account, /i/{tok},  │
 │                                          │        │  /auth/*, /api/*              │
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

## Shape catalogue
`crates/doc/src/shapes/` describes each library shape once, for the client and the server
([ADR 0039](arch/0039-shape-catalogue-in-the-shared-doc-crate.md)). A `Shape` element stores
only an id (`flow.database`); `shapes::of` finds its `ShapeDef`, and an unknown or empty id
finds nothing, so it stays a rectangle. Entries are Rust constants in the coordinates of their
default size; `ShapeDef::geometry`, `label_area` and `attachments` stretch them to a box.
`ShapeDef::words` holds the other words people search for, and `ShapeDef::starting_text` the
text a new element starts with.

`ShapeDef::sections` splits an element's one text field into sections at `---` lines.
`geom::section_layout` places them and their dividers from line counts alone, for the
renderer (and so PNG export), the text editor's box and thumbnails; only the client measures
widths, in the board's font, to grow the box when the text or font size changes. Such shapes
stay upright. `ShapeDef::underline` underlines every line of a label or, with sections, the
last line of the first one.
To add a pack: write `shapes/<pack>.rs` with a `pub const PACK: Pack`, then add its `mod` line
and its line in `shapes::PACKS`, in the order given there. The tests in `shapes/tests.rs` run
over every entry. Ids are permanent once released. Entries that exist only for tests are in
`shapes/testing.rs` (feature `testing`).

An entry can also say, all without any stored field:

* `label_left`: the label is left-aligned, still centred from top to bottom.
* `label_outside_outline`: the label area is in the box but off the outline. It is clicked and
  double-clicked even when empty (`geom::outside_label_area`); arrows still attach to the
  outline only.
* `fixed_x` / `fixed_y`: spans of the default width or height that keep their size while the
  rest stretches, and shrink together in a box smaller than they are. The map applies to
  everything the entry draws or places (outline, lines, label area, pins), so a centred part
  needs as much held, and as much free, on both sides of it. Because a resize can then leave a
  saved pin fraction off the outline, `tools::pins::settle` moves it back.
* `heavy`: lines stroked at twice the element's stroke width (in thumbnails, twice the width
  after the minimum).
* `band`: `Band::Fixed` makes the label one line with no padding above or below, typed line
  breaks as spaces, cut off at the area's end; the shape never grows for it. `Band::Title` is
  a fixed band that alone edits the title: a double-click elsewhere in the shape acts as on
  empty board, and the band selects the shape even unfilled (`title::on_title`;
  `ShapeDef::title_band` is the band in a box). `Band::Tight` is a line centred in an area that stretches with the box, with no padding: a
  longer one runs on past the area to both sides (the bus, clock and power labels, a tensor's
  and a layer's).
* `label_turned`: with `Band::Title`, the title reads from bottom to top along a band down the
  shape, a quarter turn from it at any angle ([ADR 0040](arch/0040-turned-titles-as-glyph-outlines.md)).
  `shape_text::turned_title` is its frame, which the renderer (glyph outlines, `render/turned.rs`)
  and thumbnails read; it is edited in an upright box centred on the band.
* `line_areas`: in place of one label, each typed line has its own area, one line, cut off at
  its edge: stacked areas (a text input's label and placeholder) or equal columns of a row with
  dividers down the shape (a data grid). `shape_text::line_boxes` and `column_dividers` place
  them for the renderer and thumbnails, and the editor takes them as raw lines.

Settings for entries that don't follow the general rules:
* **Points only** (`pins_only`, such as the logic gates, and the topic and access point,
  whose gaps a straight arrow would pass through): arrows attach only at `pins`. An end
  dropped on, inside or near the shape is pinned to the nearest one, and an unpinned end leaves
  from one too. A point may be off the outline, at the end of an extra line (a lead).
* **No label** (`Label::None`): no editor opens, and the style panel hides Font size when every
  selected element is such a shape.
* **No outline** (an empty `outline`, such as ground and power): the shape is only lines, so
  nothing is filled, and its whole box is what is clicked and attached to.
* **Outline not drawn** (`unseen_outline`, such as the stack and queue): the outline is where
  the box is clicked and arrows attach, and only the lines and cells are drawn.
* **Starting text**: `starting_text` is what a new element says and `starting_size` its font
  size (0 keeps the style's). Closing the editor on unchanged text never grows the shape.
* **Fixed letters** (`letters`: a glyph, a centre line, a baseline and a size in entry
  coordinates; the multiplexer's 0, 1 and M, the neuron's Σ and f): drawn as line glyphs from
  one set in `shapes/letters.rs`, so the board, PNG export and thumbnails agree without a font.
  They are solid, in the stroke colour, whatever the stroke style and width, and keep their
  proportions: their centre moves with the box and their size follows the smaller of its two
  scales, as do the dots of `round_details`. A bar over a letter is a glyph of its own.

### Cells
`ShapeDef::cells` fills an area of a shape with cells made from the element's text, and
nothing else: `ShapeDef::cell_layout(box, text)` (`shapes/cells.rs`) gives their boxes,
dividers, dots, muted index digits and values to the renderer, hit testing and thumbnails
alike, so there is no stored count and nothing to measure. The shape never grows; a line makes
a cell, blank ones at the end included (the editor's commit keeps them, unlike other labels),
and there is always at least one. At most 32 are made, and the last then shows "…". A value is
upright, centred in its (turned) cell, no larger than the font size or 70% of the cell's
height, and cut off at the cell. Such a shape's editor is upright, centred on the cells, at
least as wide as the box and unwrapped.

* **Array, stack, queue, register, memory layout** (`CellRule::Across` / `Down`): a line a
  cell, the area shared equally, across or down (line 1 is the stack's top). The stack and
  queue draw each cell as a box. The array numbers its cells underneath, and hides all the
  numbers when the widest doesn't fit its cell with 2 to spare.
* **Memory** (`CellRule::Memory`): a line a row; the first word is the address, in the left
  column, and the rest of the line the data. A blank line is a blank row.
* **Matrix** (`CellRule::Matrix`): a line a row, split on spaces and tabs; as many columns as
  the longest row (shorter rows end blank), at most 16 and 32 rows, with "…" at the limit.
* **Hash table** (`CellRule::HashTable`): a line a bucket, split on spaces into its chain of
  entries, at most 4 (more and the fourth shows "…"). A filled bucket has a dot with a link to
  its chain. All entries are one width, and their height follows the bucket's. Entries are part
  of the shape: clicking one selects the table.

### Shape catalogue size
Brotli bytes of the board page's assets (`index.html` and the `/_astro/` files it loads) after
`make dist`, with the flowchart pack as is and with its `SHAPES` emptied (measured 30 December
2026, shapes panel included):

| Flowchart pack | Bytes | Added to empty | Per shape |
|---|---|---|---|
| empty | 1,534,580 | | |
| 24 shapes, with search words | 1,539,805 | 5,225 | 218 |

The difference includes library code the empty build's optimiser drops, so it errs high. At
218 bytes a shape, 152 shapes come to about 33,000 bytes, under the 150,000 above which packs
would load on demand.

With all eight packs (measured the same way on 31 December 2026, at phase 3):

| Build | Bytes | |
|---|---|---|
| all packs | 1,595,450 | |
| flowchart only | 1,566,322 | the seven new packs' entries: 29,128 |
| no packs | 1,559,356 | all entries: 36,094 |
| phase 2 (`2923ef2`) | 1,539,038 | phase 3 adds 56,412, code included |
| before the library (`34df9a6`) | 1,497,820 | the whole library adds 97,630 |

The whole library, panel and code included, is under the 150,000 limit, so packs still ship
with the client.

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
A refused join gets `Error{SignInRequired|Forbidden}` and a close with **4401** (not signed
in) or **4403** (signed in, not allowed). The client treats both as terminal: no reconnect,
it shows `#access-gate`. The same codes close a connected peer whose access is revoked.
Limits: frame ≤ 1 MiB, per-connection rate limit, protocol version mismatch → `Error` + close.
Server frames ≥ 1 KiB go out lz4-compressed (`ServerMsg::Compressed`) when that saves ≥ 1/8;
`decode_server_msg` unwraps them. Snapshots pack each element's stamps (`xtt-doc` `stamps.rs`):
a stamp equal to the element's `kind_stamp` costs one bit. Protocol history: `PROTOCOL_VERSION` docs.
The current version is **6**: v2 packed stamps, batched presence and compressed frames; v3
added access control (the error codes and close codes above); v4 added the `Arrowheads` field
(heads at either end of an arrow); v5 added the `Routing`, `Waypoints`, `Anchors` and `Shape`
fields and `ElementKind::Shape`, which widens the packed stamps to 18 fields; v6 added ten
arrowheads (`Arrowhead` variants 2 to 11, appended), with no snapshot format change. Identity never travels in
`Hello`: the server reads the `xtt_session` cookie on the WebSocket upgrade.

## Server
* `BoardRegistry`: `board_id → mpsc::Sender<BoardCmd>`; spawns a `BoardActor` on first join,
  loading latest snapshot + replaying ops after it.
* `BoardActor` is the single writer for a board (no locks): validates ops, applies, assigns seq,
  persists, fans out via **bounded** per-peer channels. A peer whose channel is full is dropped
  (it reconnects and resyncs) so one slow client can't stall a board.
* Persistence: SQLite `ops(board_id, seq, bytes)` appended per batch; snapshot every N ops / on
  idle eviction, then older ops are truncated beyond a retention window used for deltas.
  `snapshots.format` says how a snapshot is encoded (`server/src/legacy.rs`); a board loaded from
  an older format rewrites its snapshot in the current one straight away. Format 4 is current.
  Formats 3 (before `routing`, `waypoints`, `anchors` and `shape`) and 2 (also before
  `arrowheads`) decode with the missing fields at their defaults: arrows are straight, nothing
  is pinned, and they have an end head.
* Access: the actor also holds the board's ACL and decides every join and export (see
  [Accounts and access](#accounts-and-access)).
* Scaling path (not built): boards are independent → shard by `board_id` behind a sticky
  load balancer; swap SQLite for Postgres; presence could move to Redis pub/sub.

## Accounts and access
Accounts are optional: an anonymous visitor can still create and edit public boards. The code
is in `crates/server/src/accounts/` and `acl.rs`; the pages are `login.astro`,
`account.astro`, `boards.astro`, `invite.astro` in `frontend/src/pages/`, plus the account chip
and the share dialog's owner section (`frontend/src/scripts/account.ts`, `share-owner.ts`). The full strategy and setup guide (env vars, provider
registration, production checklist) is `docs/AUTH.md`.

* **Sessions** (`session.rs`): the `xtt_session` cookie (`HttpOnly`, `SameSite=Lax`, `Secure`
  on https) holds 32 random bytes; the DB keeps only their sha256. A session lasts 30 days
  from last use, sliding at most once a minute. `MaybeUser` / `RequireUser` extract it.
  Non-GET `/api/*` and `/auth/*` requests need a matching `Origin` (`host::csrf_ok`).
* **Providers** (`oauth.rs`, `providers.rs`): GitHub (OAuth2), Google and Apple (OIDC), each on
  when its env vars are set. `/auth/{p}/start?next=&intent=login|link` seals state, nonce,
  PKCE verifier, `next` and the intent into the `xtt_oauth` cookie (AES-GCM under
  `XTT_SECRET_KEY`); the callback checks it, then signs in, signs up or links. `next` is
  limited to `/b/…`, `/i/…` or `/account`. Identities are never linked by email: a signed-in
  user links another provider explicitly from `/account`. `XTT_ALLOW_SIGNUP=0` refuses new
  identities. `XTT_DEV_LOGIN=1` adds `POST /auth/dev {name}` for tests.
* **TOTP** (`totp.rs`): optional second factor with sealed secrets, replay protection
  (`last_step`) and ten single-use recovery codes, stored hashed. A user with TOTP on gets an
  `mfa_pending` session from any sign-in (10 minutes, no sliding, signed out everywhere);
  `/login#2fa` posts the code to `/auth/2fa`, which swaps it for a full session. Five wrong
  codes revoke the pending session.
* **ACL in the actor** (`acl.rs`, `board.rs`): a board with no `boards` row is unowned and
  public, forever. The **claim rule**: a signed-in user who joins a board id with no data
  (seq 0) and no other peers claims it, and it starts private. A private board admits its
  owner and members; a public one admits everyone. The actor runs `acl::decide` for every
  join and export, so a claim can't race another joiner. `XTT_ALLOW_UNOWNED_BOARDS=0` turns
  unowned boards off: anonymous joins need sign-in, signed-in users can still claim an empty
  board, and an unowned board with data is refused to everyone.
* **Management** (`accounts/boards.rs`): the owner changes visibility, makes invite links
  (`/i/{token}`, 7 days, stored as sha256, redeemed by POST only so link previews can't use
  them), removes members and deletes the board. Each write sends the actor
  `BoardCmd::AclChanged`; it reloads the ACL and closes peers who lost access with 4401/4403.
  `GET /api/boards?page=&limit=&filter=&q=` lists the boards a user owns or belongs to, a
  page at a time, last edited first (`boards.edited_at`, set by the op writer when it commits
  a board's ops); it backs `/boards`. The owner can also rename a board (`boards.title`).
* **Thumbnails** (`thumbnail.rs`): an SVG drawn on the server from the document (no GPU
  needed; a few KB, sharp at any size), stored in `board_thumbnails` with the seq it shows.
  The actor draws one with each snapshot of an owned board (so also when it's evicted), and
  `GET /api/boards/{id}/thumbnail` redraws from the running actor's document when that's
  ahead of the stored seq, or from the DB for a board never drawn. It decides access like
  export, answers `private, no-cache` with the seq as ETag, and keeps nothing for unowned
  boards (404). The default ink is a CSS class that `prefers-color-scheme: dark` flips, which
  an `<img>` follows from the page's `color-scheme`.
  Arrowheads, the line's stops and gaps under them, and arrow labels come from the board's
  geometry (`xtt_doc::geom`), sized from the thickened line width: heads stay solid on dashed
  arrows, open heads have no fill, and a label is drawn as its wrapped lines, upright, in the
  arrow's colour. A library shape's label wraps between words to its label area (`geom::wrap_words`);
  built-in shapes' labels break only where typed. Saved points are used as they are (no routing), and stored thumbnails are
  redrawn only when the board is next edited.
* `GET /api/auth/config` always answers 200 with the enabled providers and the signed-in user
  (or null, and `mfa_pending`), so the board page's chip never logs a 401.

## Client
* `app.rs` owns everything and runs a `requestAnimationFrame` loop; renders only when dirty.
* `tools/router.rs` is the elbow arrow router (pure geometry). It keeps a 16-unit margin around
  every box, the arrow's own two included. Where two boxes are closer than 32 units each keeps
  half the gap (a free end closer than 16 takes the whole gap), and boxes that touch or overlap
  leave no way between them. The cost of a path is its length plus 60 per bend; equal costs are
  settled by the side left, then the side entered (bottom, top, right, left), then by staying on
  the line halfway between the two ends, then by a fixed direction order.
* New arrows have `Routing::Elbow`. `tools/arrows.rs` routes them while they are drawn and, through
  `update_bound_arrows`, when an attached shape changes; only the client making the change
  routes, and the finished points are what gets stored and sent. The style panel's Arrow type
  switches existing arrows (`arrows::set_routing`).
* Elbow arrows go around shapes and sticky notes (`arrows::clear_route`), found in rounds: start
  with the obstacles within 32 units of the two end shapes, route, ask the store what the path
  comes within 16 units of, add that and route again until nothing is new. The limit is 64
  obstacles while a gesture is in progress (`DRAG_OBSTACLE_LIMIT`) and 256 when the change is
  final (`RELEASE_OBSTACLE_LIMIT`: release, nudge, paste…), end shapes not counted. Past the
  limit, or with no way through, the arrow is the plain elbow, which may cross shapes. Straight
  arrows, arrows with waypoints and self-loops are never routed around anything. Undo, redo and
  Escape put saved paths back without routing, unless someone else has since moved an attached
  shape.
* A **frame** is a library shape that holds other things, such as a cloud region or a trust
  boundary. A pack marks one with `frame: true` on its `ShapeDef`; it is the entry's, not the
  element's, so nothing about it is stored (a filled, locked or rotated one is still a frame).
  Arrows pass it because `store::obstacle_box` answers `None` for it. An end attaches to it only
  within `BIND_DISTANCE_PX` of its outline, from either side (`arrows::attaches_at`); farther
  inside, the end is free or takes what is there. As one of an arrow's own ends it is an ordinary
  end shape, except when the other end is inside it: the router then leaves and enters it from
  inside, still going around the shapes in it (`router::container`). Only its title area hits
  when unfilled and edits its label; a double-click elsewhere inside acts as on an empty board.
  `xtt_doc::title::on_title` alone decides where that is, for frames and title bands: a title
  band where it is and where its title is drawn, otherwise the drawn text, or one line's height
  where the text would start.
* Dragging a segment saves the path's corners in `Waypoints` (board positions, start to end; empty
  means automatic). Such a hand-placed arrow is never routed again: `tools/bends.rs` moves only the
  end whose shape changed and slides the bend next to it, working from the path and shapes as the
  gesture began, and adds in `Points` whatever corners it takes to leave the shape at a right angle.
  Remote changes never trigger a write.
* A path is written with one function (`arrows::write_path`): `Transform`, `Points` and `Waypoints`,
  all three, in that order, with consecutive stamps, whenever any of them changes. Undo and redo
  write them back in the same order, and all three or none (`edit.rs`, `write_groups`). The LWW
  comparison then picks the same writer for each field, so two people's paths never mix: the later
  write wins whole. If someone else writes a hand-placed path during your shape drag, their path is
  the new start and that arrow leaves your undo step and your Escape restore.
* A path is automatic again when its bends are cleared: by Reset path (`tools/arrows.rs`, routed
  within the frame budget), or when a segment drag or keyboard move ends back on the automatic
  route.
* A pin (`Anchors`, fractions across the shape's unrotated box; `tools/pins.rs`) keeps its value
  through resizes and rotations, so it keeps its proportion and turns with its shape. A group
  resize or rotate, copy, paste and duplicate keep an attachment and its pin only along with the
  shape. The outline and attachment points an arrow tool shows (`Tools::refresh_hint`) are overlay
  state, redone each frame since a peer can move a shape under a still pointer.
* The keyboard shapes a path too (`tools/keys.rs`): Tab chooses an end or a segment, which is view
  state and never synced; each arrow key or Backspace is one `write_path` and one undo step (an
  end's change shares `tools/ends.rs` with the drag). Enter on an end picks a shape, previewed
  locally until Enter again. Tab on the focused
  canvas is the one input a DOM listener hands to the tools at once instead of queuing it, because
  `preventDefault` depends on the answer.
* When both of an arrow's shapes move by the same amount (or the one it is attached to, if the
  arrow is moving with it), the arrow is shifted whole instead: only its position changes, and on
  release a shifted elbow arrow is routed again only if it came to rest across something.
* Routing has a budget per frame (`tools/budget.rs`), counted in router search steps so that the
  result doesn't depend on the computer. While shapes are moved, resized or rotated, at least one
  arrow gets a full route each frame; one that doesn't fit the budget takes the plain elbow until
  the gesture ends. On release, and on a nudge, the arrows attached to, crossed by or shifted
  onto shapes are routed a frame's budget at a time inside the still-open undo step. Editing the
  board, undo, redo and losing window focus finish them first; pan, zoom and peers' edits don't.
  Closing the tab leaves the unfinished ones as plain elbows.
* `camera.rs` is the shared world↔screen contract (CSS px; renderer applies DPR).
* `render/` implements `Renderer` (trait in `render/mod.rs`): instanced SDF quads for
  rect/rounded rect/ellipse/diamond/sticky, `lyon` tessellation for lines/arrows/freehand, `glyphon` text,
  overlay pass for selection/handles/marquee/remote cursors.
* A `Shape` with a known catalogue id is drawn from `ShapeDef::geometry` through the path
  pipeline (`render/paths.rs`): fill the outline, stroke its edges and extra lines, fill details in
  the stroke colour. Meshes are cached like other paths (the key includes the id), selection is by
  the same outline (`store/hit.rs`), and labels sit in the entry's label area. An unknown or empty
  id draws as a rectangle and keeps its id.
* Text editing uses a positioned DOM `<textarea>` over the canvas (IME + accessibility for free).

## Build / run
```
make dev    # wasm-pack build → frontend/src/pkg, astro build → web/, then cargo run -p xtt-server → http://127.0.0.1:8080
make dist   # release wasm + pages, then scripts/dist-web.sh → target/web-dist (.br/.gz siblings)
make test   # cargo test --workspace
make lint
make e2e    # Playwright, 2+ browser contexts
```

Static delivery: the pages are an Astro project (`frontend/`, static output; the Rust server is
the only server) built into `web/`, and the Docker image serves the `make dist` copy of it. Vite
bundles every page's CSS and TypeScript, and the board page's import of the wasm client (whose
`.wasm` it emits beside the JS), into `/_astro/<name>.<content hash>.<ext>`; the favicon is
inlined. The server marks those `Cache-Control: public, max-age=31536000, immutable`; every
other static response (in practice the HTML pages) is `no-cache` (revalidated with
`Last-Modified`). So a deploy shows up on the next load, a repeat visit costs one conditional
request per page and downloads nothing else, and changing one file busts only that file (and
the chunks importing it). `dist-web.sh` fails the build if a page references a root
`.css`/`.js`/`.svg`/`.wasm` that is not a hashed `/_astro/` file.
A tab left open across a deploy keeps running its old client; if the wire format changed
(`PROTOCOL_VERSION`), the server's `VersionMismatch` tells it to reload. `ServeDir`/`ServeFile`
pick the prebuilt `.br`/`.gz` sibling by `Accept-Encoding`, so the server never compresses at
request time. A plain `web/` (from `make dev`) has no siblings and is served as is.
