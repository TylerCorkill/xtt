# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

xtt is a real-time collaborative whiteboard. It's Rust end to end: an axum/WebSocket server (native) and a Rust→wasm32 client that renders with WebGPU through `wgpu`, falling back to WebGL2.

## Commands

```sh
make dev           # make web (wasm-pack --dev → frontend/src/pkg, then astro build → web/), then run server on http://127.0.0.1:8080
make web-release   # same with the optimized wasm: `wasm-release` profile (opt-level "s") + wasm-opt. Use for perf checks; `make dev` builds an unoptimized client
make pages         # astro build only (frontend/ changed, the wasm didn't); the running server picks it up on reload
make dist          # web-release + scripts/dist-web.sh → target/web-dist: web/ checked for unhashed asset references, plus .br/.gz siblings. Serve with XTT_WEB_DIR=target/web-dist
make test          # cargo test --workspace
make lint          # clippy native AND --target wasm32-unknown-unknown, -D warnings, then `astro check` (TypeScript) in frontend/
make e2e-build     # what the browser tests run against: make web-release (with a dummy Umami website id), xtt-server and xtt-seed
make e2e           # make e2e-build, then Playwright (tests/e2e) in webgpu + webgl2 + webkit projects (server started with XTT_DEV_LOGIN=1)
```

CI (`.github/workflows/ci.yml`) runs on every pull request and every push to `main`. The `lint-test` job runs `make web`, `make lint` and `make test`. `e2e-build` runs `make e2e-build` and uploads `web/` and the server binary; `e2e-webgl2 (1)` to `(4)` run the Playwright `webgl2` project against them in four shards, without building (each uploads a `playwright-report-webgl2-N` artifact). With `CI` set, a test whose renderer or dev login is missing fails instead of skipping. `docker` builds the `Dockerfile` (linux/amd64, no build args; nothing is pushed or started), which otherwise only `fly deploy` does; only runs on `main` write its layer cache, and pull requests read it. `.dockerignore` leaves `docs/`, `.github/` and the root `*.md` files out of the image's build context, so take an entry out if the build starts reading one. `e2e-webgpu` (`macos-26`) builds for itself and runs the `webgpu` and `webkit` projects (artifact `playwright-report-webgpu`); it runs on every pull request, is report only, and covers Safari with one test (`safari.spec.ts`). `ci-passed` (named `CI passed`) fails unless every job in its `needs` succeeded. It is the one check to require (main's ruleset requires `CI passed`); add each new job to the `needs` of `ci-passed`, except `e2e-webgpu`, which is left out so that a red run doesn't block the merge. CI leaves out `perf.spec.ts` and other speed tests, the opt-in `umami-live` specs, `cargo fmt`, coverage, and the `#[ignore]` soak and GPU tests.

- The pages are an Astro project in `frontend/` (static output, no SSR; needs Node ≥ 22, `npm ci` runs on first `make web`). It builds into `web/`, which is gitignored output: edit `frontend/`, never `web/`. The board page bundles the wasm client from `frontend/src/pkg` (wasm-pack's output, also gitignored), so the client is built before the pages.

- Run a single test with `cargo test -p xtt-client --lib shift_click_and_marquee`. The packages are `xtt-doc`, `xtt-protocol`, `xtt-server`, `xtt-client` and `xtt-integration-tests`.
- Ignored and bench tests:
  - `cargo test -p xtt-integration-tests --release --test soak -- --ignored --nocapture`
  - `cargo test -p xtt-client --release render::bench -- --ignored --nocapture` (needs a real GPU)
- e2e against a server that's already running: set `XTT_E2E_URL=http://127.0.0.1:PORT`. Run one project with `npm run test:webgpu` from `tests/e2e`.
- Server env vars:
  - `XTT_ADDR` (default `127.0.0.1:8080`)
  - `XTT_DB` (default `./xtt.db`)
  - `XTT_WEB_DIR` (default `web`)
  - `XTT_PUBLIC_ORIGIN` (default unset; e.g. `https://xtt.me`). When set, `host.rs` redirects/refuses other hosts and checks WebSocket `Origin`; `/healthz` is exempt.
  - `XTT_SECRET_KEY` (base64, 32 bytes; default unset). Encrypts the OAuth state cookie and TOTP secrets. Required once any sign-in method is on.
  - `XTT_AUTH_BASE_URL` (default: `XTT_PUBLIC_ORIGIN`). Where OAuth redirect URIs point.
  - `XTT_DEV_LOGIN=1` (default off). Enables `POST /auth/dev {name}` for tests/e2e. Startup refuses it when the public origin is https.
  - `XTT_ALLOW_SIGNUP` (default `1`). `0` disables account creation: unknown identities are refused (403 `signup_disabled`), existing users still sign in. On Fly, set it in `fly.toml` `[env]` or with `fly secrets set XTT_ALLOW_SIGNUP=0` (either restarts the machine).
  - `XTT_ALLOW_UNOWNED_BOARDS` (default `1`). `0` turns off boards without an owner: anonymous visitors can't create or open any board (close 4401, sign in), a signed-in user's new board is still claimed as private, and existing unowned boards with data are refused to everyone (4401 anonymous, 4403 signed in), export and `GET /api/boards/{id}` included. Owned public boards stay open to anyone.
  - SSO providers, each on only when all its vars are set (a partial set fails startup); they need `XTT_SECRET_KEY` and an auth base URL:
    - `XTT_GITHUB_CLIENT_ID`, `XTT_GITHUB_CLIENT_SECRET`
    - `XTT_GOOGLE_CLIENT_ID`, `XTT_GOOGLE_CLIENT_SECRET`
    - `XTT_APPLE_CLIENT_ID` (Services ID), `XTT_APPLE_TEAM_ID`, `XTT_APPLE_KEY_ID`, `XTT_APPLE_KEY_PATH` (the `.p8`). Apple needs https on a real domain, so test it through a tunnel or on staging.
    - Redirect URIs to register: `<XTT_AUTH_BASE_URL>/auth/{github,google,apple}/callback`.
  - Tuning knobs are in `crates/server/src/config.rs`.
- Accounts live in `crates/server/src/accounts/` (`db.rs` queries the pool directly, `session.rs` has the `xtt_session` cookie and `MaybeUser`/`RequireUser` extractors, `routes.rs` the `/api/me`, `/api/auth/config`, `/auth/*` routes). Non-GET `/api/*` and `/auth/*` requests need a matching `Origin` (`host::csrf_ok`), except `/auth/{provider}/callback`, which Apple POSTs cross-site and which `state` protects.
- SSO: `oauth.rs` runs the flow (`/auth/{provider}/start?next=&intent=login|link`, the callback, `DELETE /api/me/identities/{provider}`), keeping state, nonce, PKCE verifier, `next` and intent in the sealed `xtt_oauth` cookie (`crypto.rs`, AES-GCM under `XTT_SECRET_KEY`). `providers.rs` has the GitHub (`oauth2`), Google and Apple (`openidconnect`) halves. `tests/oauth.rs` runs it against a mock OIDC provider whose endpoint URLs are set in `Config`.
- TOTP: `totp.rs` has `/api/me/totp/{setup,enable,disable}` and `POST /auth/2fa {code}`. Secrets live sealed in the `totp` table (`last_step` blocks replay); recovery codes are sha256 rows in `recovery_codes`. A user with TOTP on gets an `mfa_pending` session from any sign-in (OAuth callback → `/login?next=…#2fa`, dev login → 200 `{mfa_required}`). It lasts 10 minutes, doesn't slide, and counts as signed out for `MaybeUser`, `RequireUser` and the WebSocket; `/auth/2fa` swaps it for a new full session. Five wrong codes on a session (`AppState::mfa_failures`, a `ratelimit::KeyedLimiter`) revoke it.
- Board access: `acl.rs` has the pure `decide` (unowned boards are public; a signed-in user joining an empty, unoccupied board claims it as private). The board actor holds the ACL (`boards`/`board_members` tables) and decides every join and export; refused sockets close with 4401 (sign in) or 4403 (forbidden), which the client treats as terminal and shows `#access-gate`.
- Board management: `accounts/boards.rs` has the owner-only `/api/boards/{id}` PATCH/DELETE, members and invites endpoints, plus `GET /api/boards` (paged: `?page=&limit=&filter=all|owned|shared&q=`, last edited first), `GET /api/boards/{id}/thumbnail` and `POST /api/invites/{token}/accept`. PATCH takes `{visibility?, title?}`. Invite links are `/i/{token}` (`frontend/src/pages/invite.astro`, which redeems on POST only), and `board_invites` stores only the token's sha256. After a write, the endpoint sends the running actor `BoardCmd::AclChanged`; it reloads the ACL and revokes peers it no longer allows (`PeerTx::revoke`, so the socket closes 4401/4403 instead of 1013). A delete goes through the actor (`BoardCmd::Delete`), which flushes its writes before deleting the rows, then stops. The share dialog's owner section is plain TS in `frontend/src/scripts/share-owner.ts`.
- Thumbnails: `thumbnail.rs` draws a board as SVG on the server. The actor stores one with each snapshot of an owned board (`board_thumbnails`); `GET /api/boards/{id}/thumbnail` redraws from the live actor when it's ahead, and decides access like export (404 for unowned boards).
- Signing in locally without SSO apps: `XTT_DEV_LOGIN=1 XTT_SECRET_KEY=$(openssl rand -base64 32) make dev`, then open `/login` and type any name (a new name creates that user). Keep the key fixed across restarts if you want sessions and TOTP secrets to survive. The e2e server (`tests/e2e/playwright.config.ts`) sets both; with `XTT_E2E_URL`, start yours with them too or `accounts.spec.ts` skips.
- Frontend layout (`frontend/src/`): `pages/*.astro` are the five pages (`index` is the board page, served for `/` and `/b/{id}`; `login`, `account`, `boards`, `invite`). `build.format: 'file'` emits `web/<page>.html`, the names `http.rs` routes to. `layouts/BaseLayout.astro` owns every `<head>` (the theme bootstrap is an `is:inline` script so it runs before first paint) and the icon sprite (`components/Sprite.astro`, one copy for all pages; reference icons with `<Icon name="…"/>`). `components/` also has `SiteHeader` (the `/boards` and `/account` header), `AccountChip` and `DialogHead`. `styles/style.css` is plain CSS (Vite leaves `oklch()`/`color-mix()` alone: see `cssTarget` in `astro.config.mjs`). Page scripts are framework-free TS modules in `scripts/`, each page importing them from one `<script>`; `auth.ts` types the JSON API answers.
- Account pages: `/login` (`login.astro` + `scripts/login.ts`: providers, dev form, `#2fa` step, `?next=`), `/account` (`account.astro` + `account-page.ts`: linked providers, TOTP setup, a 3-board preview; `#boards` redirects to `/boards`), `/boards` (`boards.astro` + `boards.ts`: the paged grid/list, rename, share, delete), `/i/{token}` (`invite.astro` + `invite.ts`). They share `scripts/auth.ts` and `scripts/dom.ts`; `/boards` and `/account` also import `scripts/account.ts` for the header's account chip. The board page's one module is `scripts/board.ts`: `board-ui.ts` (theme, dialogs, toasts, menus; defines `window.xtt`, which the wasm client calls), `account.ts` (the top-right chip), `share-owner.ts` (the share dialog's owner section), then the wasm client's `init()`. It also imports `shapes-panel.ts` (the `/` shapes panel: open, search, keys, Recent via `recent-shapes.ts`, drag onto the board; the wasm client fills the packs and places shapes over `xtt:*` events). `GET /api/auth/config` always answers 200 with `{enabled_providers, allow_signup, user, mfa_pending}`, so pages ask it rather than `/api/me` (a 401 would log a console error).
- In a git worktree, another checkout's server may already hold port 8080. Run with `XTT_ADDR=127.0.0.1:8081 cargo run -p xtt-server`. Each server serves its own checkout's `web/` (build it with `make web` in that checkout).
- `app.rs`, `ui/dom.rs` and `render/web.rs` compile only for wasm32. Native `cargo test`/`clippy` don't check them, so run the wasm clippy (part of `make lint`) after touching them.

## Analytics (Umami)

- Build variable `PUBLIC_UMAMI_WEBSITE_ID` (a website id, not a secret; a build argument in the Dockerfile's `web` stage). Unset or empty, the pages have no tracker. Set, `BaseLayout.astro` inlines `scripts/umami-scrub.js` and then the tracker tag (`https://stats.corkill.io/c.js`, sends only from `xtt.me`, honors Do Not Track).
- `umami-scrub.js` is the tracker's `data-before-send`: it cuts every address and referrer down to `/board`, `/invite`, `/login`, `/account` or `/boards` plus `utm_*`, and drops repeated views. Board ids, invite tokens, `next` and search text never leave the page. It doesn't clean event data or the title, so keep ids and names out of both.
- Events: `track(name, data?)` from `scripts/analytics.ts`. It never throws, waits for the tracker if it is still loading (up to 20 calls) and does nothing without the tag. Call it right before navigating, with no wait.
- e2e: `make e2e` builds with a dummy id, and `playwright.config.ts` gives every browser context an empty script in place of the tracker (`specs/umami-stub.ts`). `stubUmami(context)`, before the context's first page, records what would be sent.
- `XTT_UMAMI_LIVE=1` (opt-in) runs `specs/umami-live.spec.ts`, the real `c.js` against the local build; run it after each Umami upgrade (`docs/RELEASE.md`, Tracking).

Event list (add each new event here):

| Name | Data | When it fires |
|---|---|---|
| page view | none | A page loads, or its cleaned path changes |
| `app-ready` | `renderer`: `webgpu`, `webgl2`; `load`: `<2s`, `2–5s`, `5–15s`, `>15s` | The board's renderer started (`body[data-boot=ready]`), once |
| `app-failed` | none | The board failed to start: no WebGPU or WebGL2, or the wasm didn't load, once |
| `access-refused` | `gate`: `sign-in`, `forbidden`; `from`: `home`, `board` | The server refuses the board (`body[data-gate]`), once; `from` is the address the page was opened at |
| `connection-lost` | none | A connection that was online first drops (not by a refusal), once |
| `signin-start` | `provider`: `github`, `google`, `apple` or `dev` | A provider button on `/login` is used, or the dev form is submitted |
| `signin-done` | `provider` | A signed-in user is next seen in that tab, within 20 minutes of the start and after any two-factor code (`scripts/signin-stats.ts`) |
| `signin-error` | `code`: an own key of `ERRORS` in `scripts/auth.ts` | `/login` shows an error from `#error=`, or a submitted two-factor code fails |
| `totp-change` | `on`: `true` or `false` | The server accepts turning two-factor on or off |
| `share-open` | `from`: `board` or `boards` | A share dialog opens, on the board page or `/boards` |
| `link-copy` | `from`: `board` or `boards`; `kind`: `board` or `invite` | A copy button or menu item copies a link (not when the copy fails, or for Ctrl+C by hand) |
| `invite-create` | none | The server returns a new invite link |
| `invite-join` | `result`: `ok`, `expired`, `revoked`, `not_found` or `error` | "Join board" gets an answer (nothing for a 401, which goes to sign-in) |
| `visibility-change` | `to`: `public` or `private` | The server accepts a visibility change, on the board page or `/boards` |

## Architecture

The design doc is `docs/ARCHITECTURE.md`. The UX spec and DOM contract (ids, `data-*` attributes, shortcuts) are in `docs/DESIGN.md`. Auth strategy and sign-in setup (providers, keys, prod checklist) are in `docs/AUTH.md`. The bug tracker is `docs/notes/bugs.md`.

**Shared crates (compiled for both targets):**
- `xtt-doc` is the I/O-free document model. Each element field is an LWW register stamped `(lamport, client_id)`, kept in a fixed `Stamps` table (packed on the wire by `stamps.rs`). `Document::apply` is commutative and idempotent, so replicas converge in any order. Deletion is a tombstone field. Z-order uses fractional-index strings (`zindex::between`), with ties broken by id; `paint_cmp` is the canonical order. `oklab.rs` has the sRGB ↔ OKLab ↔ OKLCH conversions as `const fn` (plus OKLab `mix` and WCAG `contrast`).
- `xtt-protocol` defines `ClientMsg`/`ServerMsg` with the postcard codec. It is the source of truth for the wire format.

**Server (`crates/server`):** `http.rs` serves static files precompressed (`.br`/`.gz` siblings from `scripts/dist-web.sh`), with `Cache-Control: immutable` only for Astro's content-hashed `/_astro/<name>.<hash>.<ext>` (`is_hashed_asset`) and `no-cache` for the rest. New page assets go in `frontend/src/` and are imported (a CSS/TS import, or `import x from '…?url'`), so Vite hashes them into `/_astro/`; never reference a root path like `/name.ext` from a page (`dist-web.sh` fails the build on one). Files in `frontend/public/` would be copied unhashed, so there is none. `BoardRegistry` spawns one `BoardActor` per board. The actor is the single writer: it validates, applies, assigns `seq`, persists to SQLite (an op log plus periodic snapshots) and fans out through bounded per-peer channels. A slow peer gets dropped and resyncs. The server is authoritative only for ordering. Presence is rate-limited and dropped silently when it's over the limit or invalid; the actor fans it out as one shared `PeerPresenceBatch` per tick (`presence_tick`). Large server frames are lz4-compressed (`encode_server_msg` / `decode_server_msg`). `snapshots.format` versions stored snapshots (`legacy.rs` decodes old ones).

**Client (`crates/client`):** `app.rs` owns everything and runs a rAF loop:
1. `net.poll()`
2. Drain queued `AppEvent`s into `tools`
3. Ops → net (throttled while dragging)
4. Presence (throttled to ~30 Hz inside `net/engine.rs`)
5. `sync_ui`
6. Render only when the key `(store.version, camera, tools.version, peers_version, dark)` changes, or when `renderer.needs_redraw()` (snapped text settling after a zoom, path meshes still being refined).

`sync_ui` and the presence rebuild are skipped unless a cheap key changes (`Tools::ui_key()` plus store version, zoom and net state). Anything new that the DOM reflects must be part of that key.

- DOM listeners never borrow the app. They push `AppEvent`s onto a queue that the frame drains.
- `tools/` is pure Rust with no web-sys, and is unit-tested natively (`tools/tests.rs` drives it with synthetic pointer events through an `H` harness). It turns `InputEvent`/`Command` into ops via `edit::Editor`, which stamps them, applies them optimistically and records inverses for per-user undo. Undo emits new ops; it never rewinds. Call `tools.touch()` whenever overlay-visible state changes, otherwise nothing re-renders.
- `store/` wraps `xtt_doc::Document` with an `rstar` R-tree for culling, hit testing and marquee queries. The tree holds the renderer's box (`render::frame::element_aabb`); selection queries filter by the exact `Element::bounds()`. Query results are sorted by cached integer paint ranks. `Store` implements `render::SceneSource`.
- `net/` keeps a pending queue until `Ack` and re-sends after reconnect. `Hello{last_seq}` gets back a `Sync::Delta` or a `Snapshot`.
- `render/`:
  - `frame.rs` (pure, tested) turns a `Scene` into element `Content` (instances, meshes, texts, paint-order layers) and a small `OverlayData`.
  - `gpu.rs` holds the wgpu pipelines: SDF quads for shapes, `lyon` meshes for paths, `glyphon` text. It keeps the built content and its GPU buffers across camera-only frames: it rebuilds only when the content key (store version, theme, eraser preview, edited text, preview id), the zoom bucket or dpr changes, or the view leaves the overscanned cull rect (the view grown by 50% on each side). The overlay is rebuilt every rendered frame.
  - Caches key on `store.element_version`: path meshes (plus zoom bucket and theme; refinement after a bucket change is budgeted per frame) and text shaping (falls back to a content hash so moves don't re-shape). Text glyphs are rasterized at 2^(k/4) steps while zooming.
  - The overlay (selection, handles, marquee, remote cursors) is drawn as a final layer.
  - Colors come from `tokens.rs`: the design system's OKLCH ramps (DESIGN.md §8), converted to sRGB at compile time. `frontend/src/styles/style.css` defines the same ramps as `--<hue>-<step>`; the `render::tokens` tests (which `include_str!` the CSS and `frontend/src/pages/index.astro`) fail when the CSS, the ramps or the swatch `data-value`s drift apart. Keep the swatch `<button>`s literal markup in `index.astro`, not generated, so the test can read them. Don't write hex colors in CSS or the renderer; add or reference a token.
- `ui/` binds the designer-owned DOM shell in `frontend/src/pages/index.astro` (built to `web/index.html`) and `style.css`. `format.rs` holds the pure, testable helpers. `dom.rs` diffs state into the DOM.
- Text editing uses a positioned DOM `<textarea>` over the canvas.

**Performance:** per-pointer-move work in tools has to stay O(n) in the selection size. A big marquee can select thousands of elements, and the dev wasm build is unoptimized. `drain_events` merges runs of queued input with `tools::merge_input`: a pointer move is dropped when the next queued event is a move from the same pointer with the same buttons (except while drawing freehand or erasing, `Tools::can_coalesce_moves`), and consecutive wheel pans/zooms are summed. Pointer handlers read a cached canvas origin, not `getBoundingClientRect`.
- The live pen stroke lives in `State::DrawPath` and is drawn through `Overlay::preview` (world-space points, identity transform), which hides the store copy with the same id. The preview is drawn first in the per-frame overlay (not the cached content), so drawing doesn't rebuild the content. `PathCache::get_live` keeps the finished part of its tessellation and redoes only the tail. The store, and so peers, get a simplified copy at most every `LIVE_STROKE_SYNC_MS` (150 ms) and the final points on pointer-up.
- Arrow re-routing finds bound arrows through `Store::arrows_bound_to` (a reverse index kept in `Store::apply`), never by scanning the document.
- Routing is budgeted in router search steps, not time (`tools/budget.rs`): during a move, resize or rotate, arrows over the frame's budget keep the plain elbow; on release or nudge the full routes are spread over frames inside the still-open undo step, and anything that edits the board or changes undo calls `Tools::flush_routes` first.
