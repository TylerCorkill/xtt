# xtt — Design spec

Owner: Designer. Source of truth for UX, the DOM contract between `web/index.html` and
`crates/client/src/ui`, design tokens and palettes. Contract changes are announced in
`docs/notes/designer.md`.

---

## DOM contract

Status: **v1, stable**. Eng 4 binds these from Rust (web-sys). Anything not listed here is
presentational and may change without notice. **R** = Rust reads, **W** = Rust writes,
**JS** = handled by the inline presentational script in `index.html`.

### Rules of thumb
* Rust finds elements by **id** or by **data-attribute**, never by CSS class.
* State is reflected with standard attributes: `aria-pressed`, `disabled`, `hidden`,
  `aria-expanded`, `data-state`. CSS styles off those; Rust never touches `class`.
* Every clickable command is a `<button data-action="…">`. Rust attaches **one delegated
  `click` listener on `document`** and dispatches on `closest('[data-action]')`. Actions in the
  "JS-owned" list below are handled by JS and must be ignored by Rust.
* Rust's global `keydown` handler must **ignore events** when `event.target` is an
  `input`/`textarea`/`[contenteditable]` (except its own `#text-editor`), or when
  `document.querySelector('dialog[open]')` is non-null. JS owns `?` and `Escape` for dialogs.

### Root / boot
| selector | dir | meaning |
|---|---|---|
| `html[data-theme]` | JS sets, R | `light` \| `dark` — always resolved (system pref applied by JS). Listen for `xtt:theme` event on `window` (detail `{theme}`) to re-read canvas colors. |
| `body[data-boot]` | JS sets `loading`; **W** `ready` \| `failed` | Rust sets `ready` after the renderer initialised. |
| `body[data-backend]` | **W** | `webgpu` \| `webgl2` (debug/telemetry, also used by CSS). |
| `canvas#board` | R | Full-viewport canvas. Size in CSS px = `window.innerWidth/innerHeight`; Rust sets `width/height` attrs = CSS size × DPR. Has `tabindex="0"`; Rust should `focus()` it on pointerdown. |
| `body[data-tool]` | **W** | Current tool name; CSS picks the canvas cursor from it. |
| `body[data-panning]` | **W** | `"true"` while space-drag / hand-drag is in progress (grabbing cursor). |

### Toolbar
| selector | dir | meaning |
|---|---|---|
| `#toolbar` | — | `role="toolbar"`. |
| `#toolbar button[data-tool="<name>"]` | R click, **W** `aria-pressed` | One per tool: `select hand rectangle ellipse diamond line arrow pen text sticky eraser`. Exactly one has `aria-pressed="true"`. Also carries `data-shortcut` (display only). |
| `button[data-action="toggle-tool-lock"]` `#tool-lock` | **W** `aria-pressed` | Keep current tool after drawing (Q). |

### Style panel
| selector | dir | meaning |
|---|---|---|
| `#style-panel` | **W** `hidden` | Shown when the active tool draws something, or the selection is non-empty. |
| `#style-panel [data-group="<g>"]` | **W** `hidden` | Groups: `stroke fill width dash font opacity layers actions`. Hide groups that don't apply (e.g. `font` only for text/sticky; `fill` not for line/arrow/pen/text). |
| `button[data-style="stroke"][data-value="#rrggbbaa"]` | R click, **W** `aria-pressed` | Stroke color. Value = lowercase 8-digit hex = `Color([r,g,b,a])`. |
| `button[data-style="fill"][data-value="#rrggbbaa"]` | same | Fill color; `#00000000` = transparent. For sticky selections this group shows sticky colors (see `data-sticky` below). |
| `button[data-style="fill"][data-sticky]` | **W** `hidden` | Sticky-only fill swatches; Rust shows these (and hides non-sticky fill swatches, `[data-sticky="false"]`) when the tool/selection is sticky. |
| `button[data-style="width"][data-value="1\|2\|4"]` | same | Stroke width in world px. |
| `button[data-style="dash"][data-value="solid\|dashed\|dotted"]` | same | `StrokeStyle`. |
| `button[data-style="font"][data-value="16\|20\|28\|36"]` | same | Font size S/M/L/XL. |
| `input#style-opacity[data-style="opacity"]` | R `input`, **W** `value` | Range 0–100 (step 10). Rust divides by 100. |
| (mixed values) | **W** | If the selection has mixed values for a property, set `aria-pressed="false"` on all swatches of that group. |
| `[data-group="layers"] button[data-action]` | R | `send-to-back send-backward bring-forward bring-to-front`. |
| `[data-group="actions"] button[data-action]` | R | `duplicate delete`. |
| `#style-panel[data-context]` | **W** (optional) | `text` \| `sticky` \| `shape` \| `mixed`. Only relabels groups: "Stroke"→"Text color" for text, "Fill"→"Note color" for sticky. |
| `#style-panel-toggle` | JS | Mobile only: collapses panel (`aria-expanded`). |

### Bottom-left: zoom + history
| selector | dir | meaning |
|---|---|---|
| `button[data-action="zoom-out"]`, `zoom-in`, `zoom-fit` | R | Zoom by step / fit content (shift+1). |
| `button#zoom-level[data-action="zoom-reset"]` | R click, **W** `textContent` | Shows e.g. `100%`. Click resets to 100%. |
| `button#btn-undo[data-action="undo"]`, `#btn-redo[data-action="redo"]` | R click, **W** `disabled` | Disable when stack empty. |
| `button[data-action="toggle-grid"]` `#btn-grid` | R click, **W** `aria-pressed` | Grid on/off (G). |

### Top-right: presence, share, connection
| selector | dir | meaning |
|---|---|---|
| `#conn-status[data-state]` | **W** `data-state` | `connecting` \| `online` \| `reconnecting` \| `offline`. The visible label is pre-written per state in HTML (`[data-when]` spans) — Rust only sets the attribute. |
| `#conn-pending` | **W** `textContent`, `hidden` | Number of un-acked local changes (show only when > 0 and not online). |
| `#presence` | **W** children | `<ul>` of remote peers. Clone `template#tpl-avatar`'s `<li>`, fill & append; remove on `PeerLeft`. Max 5 visible, then one extra item with `data-overflow` on the `<li>` and initials `+N`. |
| `<li data-client-id>` (template root) | **W** | Set `data-client-id`, `style="--peer: rgb(..); --peer-ink: rgb(..)"` (vars inherit into the button). On `[data-slot=button]` set `title` + `aria-label` = name (+ " · <tool>" if known). On `[data-slot=initials]` set textContent = initials (1–2 chars). Click on `closest('[data-client-id]')` → Rust "jump to peer" (centre camera on their cursor/viewport). |
| `#self-avatar` | JS fills initials/title from name; **W** `style --peer/--peer-ink` after `Welcome` | Click → JS opens name dialog. |
| `button[data-action="share"]` | JS | Opens share dialog. |
| `#peer-count` | **W** `textContent` | Number of *other* people here (hidden by CSS when `0`... Rust may set `hidden`). |

### Top-right: account chip (JS, `web/account.js`)
Rust doesn't touch these; none carries `data-action`. State comes from `GET /api/auth/config`.
| selector | dir | meaning |
|---|---|---|
| `#account[data-state]` | JS | `unknown` (before the fetch) \| `signed-out` \| `signed-in`. |
| `a#account-signin` | JS `hidden`, `href` | "Sign in", shown when signed out. `href` is `/login?next=/b/<id>`, so sign-in returns to the board. |
| `button#account-btn` | JS `hidden`, `aria-expanded` | Avatar with the account's initials (`#account-initials`), shown when signed in. Opens `#account-menu` (`aria-haspopup="menu"`). Dark ink fill, so it reads differently from the presence `#self-avatar`. |
| `#account-menu` | JS `hidden` | `role="menu"` under the chip: `#account-name`, `#account-email`, then items `[data-account-item="boards"]` (→ `/boards`), `[data-account-item="account"]` (→ `/account`), `[data-account-item="sign-out"]` (POST `/auth/logout`, then reload). Closes on Escape, outside pointerdown, Tab; arrows/Home/End move focus, and keys are stopped before the canvas shortcuts. |

### Name (localStorage)
| item | dir | meaning |
|---|---|---|
| `localStorage["xtt:name"]` | JS writes (before wasm init), R | Display name. JS guarantees it exists (random fun name on first visit) **before** importing the wasm, so `Hello{name}` can read it synchronously. |
| `window` event `xtt:rename` | JS dispatches, R listen | `CustomEvent` with `detail: { name }`. Rust sends `ClientMsg::Rename`. |

### Overlays on the canvas
| selector | dir | meaning |
|---|---|---|
| `textarea#text-editor` | **W** | Hidden by default (`hidden`). Rust sets `hidden=false`, `style.left/top/width/height` (CSS px, top-left of the element on screen), `style.fontSize`, `style.color`, `style.transform` (rotation, `transform-origin` is centre), `style.textAlign`, then `focus()`. Commit on blur / Escape / ctrl+Enter; Enter inserts newline. `data-kind="text\|sticky"`. All lengths are **screen px = world × zoom**: set `style.fontSize = font_size*zoom`, and for sticky `style.padding = 16*zoom` px (CSS default 16 px assumes zoom 1). Line-height is 1.25 to match the renderer. |
| `#empty-state` | **W** `hidden` | Hint shown while the board has 0 elements. Rust hides it when count > 0. Visible by default. |
| `#context-menu` | **W** `hidden`, `style.left/top` | `role="menu"`. Rust opens it on `contextmenu` (after hit-testing/selecting). JS closes it on Escape, outside pointerdown, or after any item click. Items: `button[role=menuitem][data-action]`; items with `data-requires="selection"` → Rust sets `disabled` when selection is empty. |
| `#cursor-layer` + `template#tpl-cursor` | **optional W** | DOM fallback for remote cursors if the canvas overlay isn't ready. `style="--peer;--peer-ink;transform:translate(x,y)"`, `.cursor-name` text. Preferred: renderer draws cursors (spec in §Collaboration). |

### Notices / failures
| selector | dir | meaning |
|---|---|---|
| `#notice-fallback` | **W** `hidden=false` | "WebGPU not available — using WebGL2" banner. Dismiss button is JS. |
| `#fatal` | **W** `hidden=false` + `body[data-boot=failed]` | Hard-failure screen (no WebGPU **and** no WebGL2, or init panic). |
| `#fatal-detail` | **W** `textContent` | Technical detail (error string). |
| `#toasts` | **W** children or call `window.xtt.toast(msg, kind)` | `aria-live="polite"`. `kind` = `info` \| `success` \| `error`. |
| `#sr-status` | **W** `textContent` | Visually hidden live region for screen-reader announcements ("Rectangle created", "3 selected"). |

### Access gate (private boards)
| selector | dir | meaning |
|---|---|---|
| `#access-gate` | **W** `hidden` | Full-screen card shown when the server refuses the board (close 4401 / 4403). Terminal: the client stops reconnecting. Hides `#ui` and `#empty-state` via CSS. |
| `body[data-gate]` | **W** | `sign-in` (4401: not signed in) \| `forbidden` (4403: signed in, not the owner or a member). Absent otherwise. |
| `#access-gate-title`, `#access-gate-msg` | **W** `textContent` | Per refusal (`ui::format::gate_text`). |
| `a#access-gate-signin` | **W** `href`, `hidden` | `/login?next=<path+search>`; shown only for `sign-in`. "New board" (`/`) is always there. |

### Share dialog: owner controls (JS, `web/account.js`)
Filled from `GET /api/boards/{id}` each time `#share-dialog` opens. Non-owners see only the
link and `#share-desc`, which reads differently for a private board.
| selector | meaning |
|---|---|
| `#share-desc` | Public: "Anyone with the link can view and edit…"; private: "Only the owner and members…". |
| `#share-owner` | `hidden` unless the viewer owns the board. |
| `#share-owner [role=radio][data-visibility="private"\|"public"]` | `aria-checked`. Click PATCHes `/api/boards/{id}` `{visibility}`; reverts on failure. Arrow keys move between them. |
| `#share-invite-create` | POST `/api/boards/{id}/invites`; shows `#share-invite-new` with the link in `#share-invite-url` (`#share-invite-copy` copies it). |
| `#share-invites` | Active invite links, each with a revoke button (`aria-label="Revoke invite link"`). |
| `#share-members` | The owner, then members, each with a remove button (`aria-label="Remove <name>"`). Removing closes their socket (they get the access gate). |
| `#share-delete` | Confirms, DELETEs the board, then goes to `/`. |

### Account pages
Standalone documents (`body.page`, normal scrolling), sharing `web/auth.js` (`window.xttAuth`:
`api`, `safeNext`, `errorText`, `providerLabel`…). They read the theme from
`localStorage["xtt:theme"]` like the board.

**`/login?next=<path>`** (`web/login.html`, `web/login.js`). `next` is a board, an invite or
`/account` (else `/`), and is carried through every step. One step shows at a time
(`body[data-step]` = `loading` \| `providers` \| `2fa` \| `done`):
| selector | meaning |
|---|---|
| `#login-providers` | `a[data-provider="github"\|"google"\|"apple"]` buttons, shown when enabled, linking to `/auth/<p>/start?next=`. `form#login-dev` (`#login-dev-name`) when `XTT_DEV_LOGIN` is on. `#login-none` when nothing is. |
| `#login-error` | `role="alert"`, from `#error=<code>` (the OAuth callback's failure redirect), then removed from the URL. |
| `#login-2fa` | At `#2fa`, or whenever the session is `mfa_pending`. `#login-2fa-form` / `#login-2fa-code` take a 6-digit TOTP code or a recovery code; `#login-2fa-error`; `#login-2fa-cancel` signs out and goes back to the providers. Too many wrong codes return to the providers with an error. |
| `#login-done` | Already signed in and no `next`: name, Continue, Account settings, Sign out. With a `next`, the page goes straight there. |

**`/boards`** (`web/boards.html`, `web/boards.js`). Signed out → `/login?next=/boards`. The
same `.site-head` as `/account`: brand (→ `/`, a new board), `.site-nav` Boards / Account
(hidden under 640px, where the account chip's menu has both) and the account chip
(`web/account.js`). The page, filter and search are in the query string (`?page=&filter=&q=`).
| selector | meaning |
|---|---|
| `body[data-status]` | `loading` (skeleton `#boards-loading`) \| `ready` \| `empty` (`#boards-empty`; with a search or filter it offers `#boards-empty-clear`) \| `error` (`#boards-error`, `#boards-retry`). |
| `body[data-view]` | `grid` (`#boards-grid`) \| `list` (`#boards-list` table). Picked with `#boards-view [role=radio][data-view]`, kept in `localStorage` `xtt:boards-view`. |
| `#boards-search` | Title or id substring, debounced 250 ms; back to page 1. |
| `#boards-filter [role=radio][data-filter]` | `all` \| `owned` \| `shared`. |
| `#boards-grid li.board-card` / `#boards-rows tr.board-row` | `[data-board-id][data-role="owner"\|"member"]`: thumbnail (`.board-thumb`, `[data-thumb="ready"]` once the SVG loaded, else "No preview yet"), title ("Untitled board" when none), access, role, last edited, and `button.board-more` (`aria-expanded`). |
| `#board-menu` | One `role="menu"` placed under the ⋯ that opened it: `[data-board-action]` `open-tab`, `rename`, `share`, `copy-link`, `delete`; owner-only items `[data-owner-only]`, else the `[data-member-only]` note. Escape / outside pointerdown / Tab close it; arrows move. |
| `#rename-dialog` | `#rename-input` (≤ 120 chars; empty = untitled) → PATCH `{title}`. |
| `#boards-share-dialog` | `#share-url` + `#share-copy`, `#share-access [data-visibility]` → PATCH `{visibility}`, member and invite counts, and `#share-manage` → `/b/<id>#share` (the board's own share dialog, which `#share` opens). |
| `#delete-dialog` | `#delete-confirm` → DELETE `/api/boards/<id>`, then reload the page. |
| `#boards-pager` | Shown past 12 boards: `#boards-range` ("1–12 of 31 boards"), `#boards-prev`, `#boards-pages` (`button[aria-current="page"]`, gaps as …), `#boards-page-of` on phones, `#boards-next`. |

**`/account`** (`web/account.html`, `web/account-page.js`). Signed out → `/login?next=/account`.
`body[data-loading]` until `/api/me` answers. `#error=<code>` (a failed link) shows in `#account-error`.
`/account#boards` redirects to `/boards`. Signing out is the account chip's menu.
| selector | meaning |
|---|---|
| `#recent-boards` / `#account-boards` | The 3 most recently edited boards (`GET /api/boards?limit=3`): `li[data-board-id][data-role]` with thumbnail, title and "access · role · edited". `#account-all-boards` → `/boards`. `#account-boards-empty` when none. |
| `#account-providers` | `li[data-provider]` for every enabled or linked provider: `a[data-link]` (`/auth/<p>/start?intent=link&next=/account`) or `button[data-unlink]` (DELETE `/api/me/identities/<p>`, disabled for the last one). |
| `#two-factor` | One of `#totp-off` (`#totp-setup`), `#totp-enroll` (`#totp-qr` SVG, `#totp-secret`, `#totp-uri` otpauth link, `#totp-enable-form`), `#totp-codes` (`#totp-codes-list`, shown once, with Copy / Download / `#totp-codes-done`), `#totp-on` (`#totp-disable-form`, a code or recovery code). `#totp-badge` "On"; errors in `#totp-error`. |

**`/i/{token}`** (`web/invite.html`): signed out → `/login?next=/i/{token}`; signed in →
`#invite-join` POSTs `/api/invites/{token}/accept`, then opens the board.

### JS helper API (`window.xtt`, defined before wasm init)
```js
xtt.toast(message: string, kind?: 'info'|'success'|'error', ms?: number)
xtt.openDialog(id: 'help-dialog'|'share-dialog'|'name-dialog')
xtt.closeDialogs()
xtt.closeContextMenu()
xtt.setTheme('light'|'dark'|'system')
```
Rust may call these via `js_sys::Reflect` — e.g. `xtt.toast("Copied 3 elements")`.

### Actions
**Rust-owned** `data-action` values:
`undo redo zoom-in zoom-out zoom-reset zoom-fit zoom-selection toggle-grid toggle-tool-lock delete duplicate
copy cut paste select-all bring-forward send-backward bring-to-front send-to-back toggle-lock export-png`
(+ `data-tool`, `data-style`, `[data-client-id]` clicks).

**JS-owned** (Rust ignores): `help share copy-link close-dialog edit-name random-name toggle-theme
dismiss-notice reload toggle-style-panel`.

---

## 1. Principles & benchmarks

| | Excalidraw | tldraw | FigJam | **xtt choice** |
|---|---|---|---|---|
| Toolbar | top-center, numbered | bottom-center | bottom-center | **top-center** floating pill, numbers + letters |
| Style panel | left, contextual | right, contextual | contextual top bar | **left**, contextual, collapses to bottom sheet on mobile |
| After drawing | back to select (lock Q) | back to select | back to select | **back to select**, except pen/eraser; lock toggle (Q) |
| Cursors | arrow + name pill | arrow + name pill | arrow + name pill, fades | **arrow + name pill**, name fades after 3 s idle |
| Presence | avatars top-right | avatars top-right | avatars top-right, click to follow | **avatars top-right**, click to jump to peer |

Principles: canvas first (chrome ≤ 10 % of a 1280×800 viewport); every action reachable by
mouse, keyboard and touch; collaboration is ambient (never modal); nothing blocks drawing.

## 2. Layout

```
┌──────────────────────────────────────────────────────────────────────────────┐
│ [xtt]      ┌─ toolbar (top-center) ───────────────┐  ● Online [AB][CD][YO] [Share] [Sign in|AL▾] │
│                 │ ⌖ ✋ | ▭ ◯ ◇ ╱ → ✎ T ▢ ⌫ | 🔒        │                 │
│ ┌ style ┐       └──────────────────────────────────────┘                 │
│ │Stroke │                                                                │
│ │Fill   │                    canvas  (#board)                            │
│ │Width  │                                                                │
│ │Dash   │                 [empty-state hint]                             │
│ │Font   │                                                                │
│ │Opacity│                                                                │
│ │Layers │                                                                │
│ └───────┘                                                                │
│ [− 100% + ⤢] [↶ ↷] [#]                                              [?] │
└──────────────────────────────────────────────────────────────────────────────┘
```
* All chrome floats above the canvas at `--space-3` (12 px) from the edges, `--radius-lg`
  rounded "islands" with `--shadow-island`. Canvas gets all pointer events not on an island.
* Top-right, left to right: connection, presence (others, then you), Share, then the account
  chip ("Sign in", or your account avatar with its menu).
* **≤ 1140 px**: the toolbar drops below the top-right cluster (they'd meet otherwise).
* **≤ 720 px**: toolbar becomes horizontally scrollable (scroll-snap, fade edges), app name hidden,
  presence shows max 2 avatars + `+N`, share collapses to icon-only, the style panel becomes a
  bottom sheet above the zoom row, collapsed to a single "Style" pill until tapped.
* **≤ 420 px**: zoom row shows −/%/+ only (fit moves to the help menu shortcut), undo/redo stay.
* Safe areas: `env(safe-area-inset-*)` padding on all edge islands.

## 3. Tools

| Tool | Key | Alt | Behaviour |
|---|---|---|---|
| Select | V | 1 | Click selects, shift-click toggles, drag on empty canvas = marquee (touching items, like Excalidraw: fully-contained only; alt = touching). Drag selected = move; 8 handles resize (shift = keep aspect, alt = from centre); rotate handle above top edge (shift = 15° snaps). Double-click shape/sticky → edit text; double-click empty → new text. |
| Hand | H | — | Drag pans. Space (hold) temporarily = hand from any tool. Middle-mouse drag & wheel/trackpad pan always work; ctrl/⌘+wheel or pinch zooms around pointer. |
| Rectangle | R | 2 | Drag from corner; shift = square; alt = from centre. Click without drag → 100×100 default centred on click. |
| Ellipse | O | 3 | as rectangle (shift = circle). |
| Diamond | D | 4 | as rectangle. |
| Line | L | 5 | Drag start→end; shift snaps to 15°. |
| Arrow | A | 6 | Like line, end arrowhead. Endpoint within 8 screen px of a shape binds to it (shape outline highlights in `--accent`). |
| Pen | P | 7 | Freehand; stays active after each stroke. |
| Text | T | 8 | Click places text editor; type; blur/Escape commits; empty text is discarded. |
| Sticky | S | 9 | Click places 200×200 sticky (default yellow) and opens editor immediately. Drag = sized sticky. |
| Eraser | E | 0 | Drag over elements: they dim to 30 % while the pointer is down; release deletes them (one undo step). Escape cancels. Stays active. |

**Cursors** (CSS on `body[data-tool]`): select = default; hand = `grab` / `grabbing`;
shapes/line/arrow/sticky = `crosshair`; pen = crosshair; text = `text`; eraser = custom
circle SVG cursor.

## 4. Interaction states

| State | Visual |
|---|---|
| Hover element (select tool) | 1.5 px outline `--accent` at 50 % alpha (renderer). |
| Selected | 1 px `--accent` box, 8 white square handles 8×8 px with 1 px accent border, round rotate handle 16 px above; multi = one group box (dashed). |
| Marquee | fill `--accent` 8 % alpha, border 1 px `--accent`. |
| Remote selection | 2 px outline in peer colour, offset 3 px outside the element box, plus a 10 px name tag pill at top-left (peer colour bg, peer ink text). |
| Toolbar button | rest: transparent; hover: `--surface-hover`; pressed (`aria-pressed=true`): `--accent-soft` bg + `--accent` icon; focus-visible: 2 px `--focus` ring, 2 px offset; disabled: 40 % opacity, no hover. |
| Swatch | 24 px rounded square, 1 px `--border` ring; pressed: 2 px `--accent` ring outside; transparent = checkerboard. |
| Loading (`body[data-boot=loading]`) | Canvas shows background + "Loading board…" in empty state; tool buttons are already interactive-looking (no spinner wall). |

## 5. Empty state
Centered (pointer-events: none) muted hint: product mark, "Your board is empty",
and three keycaps: "**R** rectangle · **T** text · **S** sticky", plus "Share the link to draw
together". Hidden when ≥1 element exists. Never blocks clicks.

## 6. Collaboration UX
* **Remote cursors** (renderer overlay): arrow pointer 16 px, peer colour fill, 1.5 px white
  outline; name pill 6 px right/12 px below the tip: 12 px/600 font, peer colour background,
  `peer ink` text, radius 999, padding 2×6 px. Positions are interpolated (lerp ~100 ms) so
  30 Hz updates look smooth. After 3 s without movement the pill fades to 0 (cursor stays);
  after 60 s idle the cursor fades to 40 %. Cursor hidden when `presence.cursor` is None.
  `prefers-reduced-motion`: no interpolation easing beyond 1 frame, no fades (instant).
* **Presence avatars**: 28 px circles, peer colour bg, initials in peer ink, 2 px `--surface`
  ring, overlapping −6 px. Hover → tooltip with full name + current tool ("Ada · drawing
  rectangles"). Click → jump to peer. Self avatar is separate, rightmost, with an outline.
* **Remote selection**: see §4.
* **Connection status** (`#conn-status`): dot + label pill.
  `online` = green dot, label "Live" (label collapses to dot only after 3 s);
  `connecting` = grey pulsing dot, "Connecting…";
  `reconnecting` = amber pulsing dot, "Reconnecting…";
  `offline` = red dot, "Offline — changes will sync" (+ pending count badge).
  Editing is **never** blocked offline.
* **Share dialog**: title "Share this board", read-only URL field (`location.origin +
  /b/<id>`), primary "Copy link" button (→ toast "Link copied"), helper text "Anyone with the
  link can view and edit.", your name field shortcut. If on `/` (no id yet) Eng 4 should
  `history.replaceState` to `/b/<new id>` at boot so the URL is always shareable.
  The helper text reads "Only the owner and members can open this board." on a private
  board. **Owner section** (`#share-owner`, shown only to the board's owner; filled by
  `web/account.js` from `/api/boards/{id}` each time the dialog opens): a Private / "Anyone
  with the link" segmented radio (`[data-visibility]`, `aria-checked`); "Create invite
  link" (`#share-invite-create`) shows the new link once in `#share-invite-url` with a Copy
  button, and `#share-invites` lists live links (created / expires dates) with a revoke
  ✕; `#share-members` lists the owner and members, each member with a remove ✕; "Delete
  board" (`#share-delete`, `.btn--danger`) asks `confirm()` and then goes to `/`. Failures
  are error toasts.
* **Invite page** (`/i/{token}`, `web/invite.html`): signed out → `/login?next=/i/{token}`.
  Signed in → "You're invited to a board" with a "Join board" button that POSTs the accept
  and goes to `/b/<id>`. Expired, revoked and unknown links say so, with a "New board"
  link. Opening the page never redeems the link.
* **Name**: random fun name on first visit ("Curious Otter"), stored in `localStorage
  ["xtt:name"]`. First visit shows the name dialog pre-filled & selected (Enter accepts,
  Escape keeps the random name). Click self avatar to rename.
* **Join/leave toasts**: "Ada joined" (info, 2.5 s) — at most one toast per 2 s, coalesce
  ("Ada and 2 others joined").

## 7. Keyboard shortcuts
Mod = ⌘ on macOS, Ctrl elsewhere.

| Keys | Action | Owner |
|---|---|---|
| V / 1 | Select | Rust |
| H | Hand | Rust |
| R / 2 | Rectangle | Rust |
| O / 3 | Ellipse | Rust |
| D / 4 | Diamond | Rust |
| L / 5 | Line | Rust |
| A / 6 | Arrow | Rust |
| P / 7 | Pen | Rust |
| T / 8 | Text | Rust |
| S / 9 | Sticky | Rust |
| E / 0 | Eraser | Rust |
| Q | Toggle tool lock | Rust |
| Space (hold) | Temporary hand | Rust |
| Mod+Z / Mod+Shift+Z (and Mod+Y) | Undo / Redo | Rust |
| Delete / Backspace | Delete selection | Rust |
| Mod+D | Duplicate (offset +10,+10) | Rust (preventDefault) |
| Mod+C / Mod+X / Mod+V | Copy / Cut / Paste (at pointer) | Rust |
| Mod+A | Select all | Rust |
| Escape | Deselect / cancel draw / exit text edit | Rust (JS for dialogs/menus) |
| Arrow keys / Shift+Arrow | Nudge 1 / 10 px | Rust |
| [ / ] | Send backward / Bring forward | Rust |
| Mod+[ / Mod+] | Send to back / Bring to front | Rust |
| Mod+= / Mod+− / Mod+0 | Zoom in / out / reset to 100 % | Rust (preventDefault browser zoom) |
| Shift+1 | Zoom to fit | Rust |
| Shift+2 | Zoom to selection | Rust |
| G (also Mod+') | Toggle grid | Rust |
| Mod+Shift+L | Lock / unlock selection (locked: no move/resize/style, still selectable) | Rust |
| Mod+Shift+E | Export board as PNG | Rust |
| Enter (selection) | Edit text of selected text/sticky/shape | Rust |
| ? (Shift+/) | Keyboard help dialog | JS |

Single-letter shortcuts fire only with no modifiers and not while typing.

## 8. Design tokens
Defined in `web/style.css` `:root` (light) and `[data-theme=dark]`.

| token | light | dark |
|---|---|---|
| `--canvas-bg` | `#ffffff` rgba(255,255,255,1) | `#121417` rgba(18,20,23,1) |
| `--canvas-grid` | `#e9ecef` | `#24282e` |
| `--surface` (islands) | `#ffffff` | `#1e2126` |
| `--surface-hover` | `#f1f3f5` | `#2a2e35` |
| `--surface-sunken` | `#f8f9fa` | `#16181c` |
| `--border` | `#dee2e6` | `#343a40` |
| `--text` | `#1e1e1e` (16.8:1 on surface) | `#e9ecef` (13.6:1) |
| `--text-muted` | `#5c636a` (6.2:1) | `#a5acb4` (7.6:1) |
| `--accent` | `#5b4ccc` (6.4:1) | `#a79bff` (7.4:1) |
| `--accent-soft` | `#ece9ff` | `#2f2a52` |
| `--accent-ink` (text on accent) | `#ffffff` | `#121417` |
| `--focus` | `#1c7ed6` | `#74c0fc` |
| `--danger` | `#c92a2a` | `#ff8787` |
| `--success` | `#2b8a3e` | `#69db7c` |
| `--warning` | `#e67700` | `#ffd43b` |
| selection (renderer) | `#5b4ccc` | `#a79bff` |

Type: `--font-ui: system-ui, -apple-system, "Segoe UI", Roboto, sans-serif`;
canvas text font `--font-canvas` = same stack (glyphon: bundle Inter or use the default sans).
Sizes 12/13/14/16/20. Spacing scale 4/8/12/16/24/32 (`--space-1…6`). Radii 6/8/12/999.
Shadow island: `0 1px 2px rgba(0,0,0,.06), 0 4px 16px rgba(0,0,0,.08)` (dark: stronger alpha).
Motion: `--dur-fast 120ms`, `--dur 200ms`, `cubic-bezier(.2,.8,.2,1)`; all zeroed under
`prefers-reduced-motion: reduce`.

## 9. Palettes (RGBA, `xtt_doc::Color([r,g,b,a])`)

### 9.1 Peer palette (server assigns `peer index % 12`, in this order)
Order maximises contrast between consecutive joiners. `ink` = text colour on the peer colour
(cursor pill, avatar initials); every pair ≥ 4.5:1.

| # | name | color | ink | contrast |
|---|---|---|---|---|
| 0 | Red | `#e03131` — `[224,49,49,255]` | `#ffffff` | 4.5:1 |
| 1 | Teal | `#0b7285` — `[11,114,133,255]` | `#ffffff` | 5.6:1 |
| 2 | Amber | `#fab005` — `[250,176,5,255]` | `#1e1e1e` | 9.0:1 |
| 3 | Violet | `#7048e8` — `[112,72,232,255]` | `#ffffff` | 5.6:1 |
| 4 | Lime | `#82c91e` — `[130,201,30,255]` | `#1e1e1e` | 8.2:1 |
| 5 | Pink | `#d6336c` — `[214,51,108,255]` | `#ffffff` | 4.6:1 |
| 6 | Blue | `#1971c2` — `[25,113,194,255]` | `#ffffff` | 5.0:1 |
| 7 | Orange | `#fd7e14` — `[253,126,20,255]` | `#1e1e1e` | 6.5:1 |
| 8 | Green | `#2b7a39` — `[43,122,57,255]` | `#ffffff` | 5.3:1 |
| 9 | Magenta | `#ae3ec9` — `[174,62,201,255]` | `#ffffff` | 4.8:1 |
| 10 | Sky | `#4dabf7` — `[77,171,247,255]` | `#1e1e1e` | 6.7:1 |
| 11 | Brown | `#8d5a2b` — `[141,90,43,255]` | `#ffffff` | 5.8:1 |

Rust constant for Eng 1 (server):
```rust
/// (color, ink) — designer peer palette, assign in order.
pub const PEER_PALETTE: [([u8; 4], [u8; 4]); 12] = [
    ([224, 49, 49, 255], [255, 255, 255, 255]), // 0 Red
    ([11, 114, 133, 255], [255, 255, 255, 255]), // 1 Teal
    ([250, 176, 5, 255], [30, 30, 30, 255]), // 2 Amber
    ([112, 72, 232, 255], [255, 255, 255, 255]), // 3 Violet
    ([130, 201, 30, 255], [30, 30, 30, 255]), // 4 Lime
    ([214, 51, 108, 255], [255, 255, 255, 255]), // 5 Pink
    ([25, 113, 194, 255], [255, 255, 255, 255]), // 6 Blue
    ([253, 126, 20, 255], [30, 30, 30, 255]), // 7 Orange
    ([43, 122, 57, 255], [255, 255, 255, 255]), // 8 Green
    ([174, 62, 201, 255], [255, 255, 255, 255]), // 9 Magenta
    ([77, 171, 247, 255], [30, 30, 30, 255]), // 10 Sky
    ([141, 90, 43, 255], [255, 255, 255, 255]), // 11 Brown
];
```
The client only needs `color`; derive ink with: `ink = if relative_luminance(color) > 0.207 { [30,30,30,255] } else { [255,255,255,255] }` (0.207 is where contrast vs #1e1e1e equals contrast vs white)
(matches this table).

### 9.2 Stroke palette (8) — style panel order
| name | hex | rgba |
|---|---|---|
| Ink (default) | `#1e1e1e` | 30,30,30,255 |
| Gray | `#868e96` | 134,142,150,255 |
| Red | `#e03131` | 224,49,49,255 |
| Orange | `#f08c00` | 240,140,0,255 |
| Green | `#2f9e44` | 47,158,68,255 |
| Blue | `#1971c2` | 25,113,194,255 |
| Violet | `#6741d9` | 103,65,217,255 |
| Pink | `#c2255c` | 194,37,92,255 |

**Dark theme:** the renderer draws the default ink `[30,30,30,255]` as `[233,236,239,255]`
when `html[data-theme=dark]` (theme-adaptive ink, like Excalidraw/tldraw). Other colours render as stored.

### 9.3 Fill palette (8)
| name | hex | rgba |
|---|---|---|
| Transparent (default) | — | 0,0,0,0 |
| Gray | `#e9ecef` | 233,236,239,255 |
| Red | `#ffc9c9` | 255,201,201,255 |
| Orange | `#ffd8a8` | 255,216,168,255 |
| Yellow | `#ffec99` | 255,236,153,255 |
| Green | `#b2f2bb` | 178,242,187,255 |
| Blue | `#a5d8ff` | 165,216,255,255 |
| Violet | `#d0bfff` | 208,191,255,255 |

### 9.4 Sticky notes (6) — fill; text is always ink `#1e1e1e`
| name | hex | rgba |
|---|---|---|
| Yellow (default) | `#ffe066` | 255,224,102,255 |
| Pink | `#faa2c1` | 250,162,193,255 |
| Blue | `#74c0fc` | 116,192,252,255 |
| Green | `#8ce99a` | 140,233,154,255 |
| Orange | `#ffc078` | 255,192,120,255 |
| Violet | `#b197fc` | 177,151,252,255 |
Sticky: 200×200 default, radius 6 px, drop shadow `0 2 6 rgba(0,0,0,.15)`, padding 16 px,
font M (20), text top-left aligned, stroke none.

### 9.5 Other style values
* Stroke widths: thin **1**, medium **2** (default), bold **4** (world px).
* Stroke style: solid (default), dashed (dash 8 gap 6 × width), dotted (dot = width, gap 2×width + 2).
* Font sizes: S **16**, M **20** (default), L **28**, XL **36**; line-height 1.25.
* Opacity: 0–100 step 10, default 100.
* Defaults for new elements: stroke Ink, fill Transparent, width 2, solid, opacity 100, font 20.
  The style panel edits the **current style** (used for the next element) when nothing is
  selected, and the selection's style when something is selected (and also updates the current style).

## 10. Accessibility
* Focus: `:focus-visible` ring 2 px `--focus` + 2 px offset on every control; never removed.
* Toolbar: `role="toolbar"` `aria-label="Tools"`; each tool `aria-pressed`, `aria-label`
  "Rectangle", `aria-keyshortcuts="R 2"`, `title` "Rectangle — R". Arrow-key roving between
  tools is handled by JS (presentational focus movement only).
* Style panel: `role="region"` `aria-label="Style"`; each group is `role="group"` with a
  visible label; swatches have `aria-label` ("Stroke: red") + `aria-pressed`.
* Canvas: `role="application"` `aria-label="Whiteboard canvas"` + `aria-describedby` hint
  text; Rust should keep a visually-hidden live region (`#sr-status`, `aria-live="polite"`) updated
  with "3 elements selected", "Rectangle created", etc. (W, textContent).
* Dialogs: native `<dialog>` (focus trap, Escape, `aria-labelledby`); focus returns to opener.
* Contrast: UI text ≥ 4.5:1, icons/borders of controls ≥ 3:1, peer ink pairs ≥ 4.5:1.
* `prefers-reduced-motion`: no transitions/animations; cursor interpolation off.
* Touch targets ≥ 40 px on coarse pointers (`@media (pointer: coarse)`).

## 11. JS vs Rust responsibilities
**JS (inline in index.html, ~150 lines, no app state):** theme resolution & toggle; random name
generation + localStorage + `xtt:rename`; opening/closing help/share/name dialogs; `?` key;
copy share link to clipboard; toast rendering; context-menu closing; notice dismissal;
mobile style-panel collapse; toolbar roving focus; showing `#fatal` if `init()` rejects.
`web/account.js` (also plain JS, no canvas state) runs the account chip and the share
dialog's owner controls.

**Rust (crates/client/src/ui + app):** everything that reflects or changes board/app state:
tool selection, style values, selection-dependent panel visibility, undo/redo enablement,
zoom label, grid, connection state, presence avatars, cursors, text editor placement, context
menu opening and items, empty-state visibility, backend notice, fatal errors, all shortcuts
except `?`.
