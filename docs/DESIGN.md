# xtt — Design spec

Owner: Designer. Source of truth for UX, the DOM contract between `frontend/src/pages/index.astro` and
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
| `#toolbar button[data-tool="<name>"]` | R click, **W** `aria-pressed` | One per tool: `select hand rectangle ellipse diamond line arrow pen text sticky eraser`. Exactly one has `aria-pressed="true"`. Also carries `data-shortcut` (display only). The rectangle variants share one button marked `data-tool-group="rect"`: Rust sets its `data-tool` (`rectangle` or `rounded-rectangle`), `aria-label` and icon `<use href>` to the last variant used. Hovering it with a mouse, or ArrowDown while it has focus, opens `#rect-menu` (JS; **W** `aria-expanded`). It has no `title`, which would cover the menu. The arrow variants share one button the same way: `data-tool-group="arrow"`, `data-tool` `arrow` or `double-arrow`, menu `#arrow-menu`. |
| `#rect-menu` / `#arrow-menu` `[role=menuitemradio][data-tool]` | R click, **W** `aria-checked` | Icon-only tool buttons in a column (`aria-label` and a `title` with the shortcut), one per variant of the group, centred under its tool, outside `#toolbar` (which scrolls). Click picks that tool (Rust) and closes the menu (JS); the current variant has `aria-checked="true"`. The menu closes 200 ms after the pointer leaves both the button and the menu, on Escape and on an outside click. |
| `button#btn-insert` | R click, **W** `disabled` | "Insert shape", bottom centre, `aria-keyshortcuts="/"`. `disabled` until Rust has filled the panel. Toggles `#shapes-panel` (JS; `aria-expanded`). Moves up, or on a phone right, to clear the zoom row and the Style pill. JS sets `--insert-top` on its parent; toasts and notices sit above that. |
| `#shapes-panel` `[role=dialog]` "Insert a shape" | JS | Opened by `/` or the button (`body[data-shapes-open]`). 340 px wide, at most 364 px tall: beside the pointer for `/` over the board, else above the button, always inside the window. At most 720 px wide it is a 400 px sheet above the zoom row with a title and `#shapes-close`. Escape clears the search, then closes; an outside press, the button, Tab past the last stop and Shift+Tab before the first close it. No key or clipboard event in it reaches the board. |
| `#shapes-search` `[role=combobox]`, `#shapes-clear` | JS; Rust searches (`search_shapes(query)` export) | Focused on open, except when the button was tapped. Matches name, other words (`ShapeDef::words`) and pack name. `#shapes-results [role=listbox]` of `[role=option][data-shape]`; Up/Down move the highlight, Enter places it. `#shapes-count` ("2 shapes") is repeated in `#sr-status` after a 500 ms pause. `#shapes-none` when nothing matches. |
| `#shapes-packs` | **W** (Rust, from the catalogue) | Per pack: `button.shapes-head[aria-expanded]` and `div[role=grid]#shapes-pack-<id>` with rows of 5 `button.shape-tile[data-shape][data-w][data-h]`. Each grid is one Tab stop; arrows, Home and End move in it, Up from the top row goes to the search box. |
| `#shapes-recent` | JS | The last 5 shapes placed from the panel, newest first; hidden when empty or searching. `localStorage["xtt:recent-shapes"]` is a JSON array of ids; unknown ids are skipped. |
| `#shapes-scroll` > `#shapes-browse` (`#shapes-recent` with `#shapes-recent-title` and `#shapes-recent-grid`, then `#shapes-packs`), `#shapes-found`, `#shapes-none` (`#shapes-none-clear`) | JS | The panel's scrolling middle: the groups, or while searching the results (`#shapes-option-<n>`) or the "No shapes found" text. |
| `#shapes-hint` | JS | What a click or drag does, the hovered or focused shape's name, or what Enter and Escape do while searching. |
| `svg#shapes-ghost`, `body[data-shape-drag]` | JS | A mouse or pen drag of a shape past 4 px: its outline at board size (`#zoom-level[data-zoom]`), `over` \| `invalid`. Releasing on the board places it there; anywhere else, Escape, blur or `pointercancel` cancels. Touch swipes scroll. |
| `window` events `xtt:shapes-open` `{x?,y?}`, `xtt:place-shape` `{id,x?,y?,exact?}`, `xtt:shape-drag` `{x?,y?}` | JS dispatches, Rust listens | Client coordinates. Opening saves the insert point (none: middle of the view). Placing uses the catalogue size and current style, selects the shape and switches to Select; unless `exact` (a drop) it steps 16 units right and down while an element's centre is within 1 unit. `xtt:shape-drag` moves the presence cursor. |
| `button[data-action="toggle-tool-lock"]` `#tool-lock` | **W** `aria-pressed` | Keep current tool after drawing (Q). |

### Style panel
| selector | dir | meaning |
|---|---|---|
| `#style-panel` | **W** `hidden` | Shown when the active tool draws something, or the selection is non-empty. |
| `#style-panel [data-group="<g>"]` | **W** `hidden` | Groups: `stroke fill width dash routing arrowheads path font opacity layers actions`. Hide groups that don't apply (e.g. `font` only for text/sticky, and for selected shapes and labelled arrows, where it sizes the label, except when every selected shape takes no label; `fill` not for line/arrow/pen/text; `routing` and `arrowheads` only when the selection has an arrow). |
| `button[data-style="stroke"][data-value="#rrggbbaa"]` | R click, **W** `aria-pressed` | Stroke color. Value = lowercase 8-digit hex = `Color([r,g,b,a])`. |
| `button[data-style="fill"][data-value="#rrggbbaa"]` | same | Fill color; `#00000000` = transparent. For sticky selections this group shows sticky colors (see `data-sticky` below). |
| `button[data-style="fill"][data-sticky]` | **W** `hidden` | Sticky-only fill swatches; Rust shows these (and hides non-sticky fill swatches, `[data-sticky="false"]`) when the tool/selection is sticky. |
| `button[data-style="width"][data-value="1\|2\|4"]` | same | Stroke width in world px. |
| `button[data-style="dash"][data-value="solid\|dashed\|dotted"]` | same | `StrokeStyle`. |
| `button[data-style="routing"][data-value="straight\|elbow"]` | R click, **W** `aria-pressed`, `disabled` | Arrow type ("Straight arrow", "Elbow arrow") of the selected arrows. Switching redraws the unlocked ones in one undo step: straight is a direct line between the two ends (4-unit gap at bound ends), elbow is routed. Mixed when the selected arrows differ, locked ones included. `straight` is `disabled` when every selected arrow is a self-loop (an elbow arrow with both ends on one shape), and self-loops stay elbow. Not shown for the arrow tool alone: new arrows are always elbow. |
| `button[data-style="head-start\|head-end"][data-value="none\|arrow\|filled-triangle\|open-triangle\|filled-diamond\|open-diamond\|circle\|bar\|exactly-one\|zero-or-one\|one-or-many\|zero-or-many"]` | R click, **W** `aria-pressed` | The head at the start (first point) or end of the selected arrows: twelve choices, 4 across, in `#head-menu-start` / `#head-menu-end`, each with its name as `aria-label` and `title`. Picking one changes that end of every selected unlocked arrow, and nothing else, in one undo step. Locked arrows count towards pressed and mixed. A mixed end has no choice pressed. Not shown for the arrow tool alone: its variant decides new arrows' heads. |
| `button[data-head-end="start\|end"]` | JS click (`popovertarget`), **W** `data-value`, `aria-label`, `title`, icon `<use href>`, `aria-expanded` (JS) | Shows its end's head (`data-value` as above, or `mixed`), named "Start head: Filled diamond" or "End head: mixed". Opens its grid, a popover (top layer, so the panel doesn't clip it) beside the panel, or above the button in the bottom sheet, with focus on the pressed choice. Arrow keys, Home and End move in the grid; Enter or Space picks. It closes on a pick or Escape (focus returns to the button, the selection stays), Tab or an outside click. Icons point left for Start and right for End. |
| `[data-group="path"] button[data-action="reset-path"]` | R click, **W** `hidden` (the group) | "Reset path", directly under the arrow options. Shown only while an unlocked elbow arrow with saved bends is selected. Clears the bends of every such arrow and routes them again, in one undo step. Focus then goes to the canvas, and `#sr-status` says "Path reset" (or "3 paths reset"). |
| `button[data-style="font"][data-value="16\|20\|28\|36"]` | same | Font size S/M/L/XL. |
| `input#style-opacity[data-style="opacity"]` | R `input`, **W** `value` | Range 0–100 (step 10). Rust divides by 100. |
| (mixed values) | **W** | If the selection has mixed values for a property, set `aria-pressed="false"` on all swatches of that group. |
| `[data-group="layers"] button[data-action]` | R | `send-to-back send-backward bring-forward bring-to-front`. |
| `[data-group="actions"] button[data-action]` | R | `duplicate delete`. |
| `#style-panel[data-context]` | **W** (optional) | `text` \| `sticky` \| `shape` \| `mixed`. Only relabels groups: "Stroke"→"Text color" for text, "Fill"→"Note color" for sticky. |
| `.segmented .seg` | | 30px high for a mouse; at least 40×40px on touch screens (`pointer: coarse`). Enter and Space press a button that has keyboard focus; after a mouse click, Space still pans. |
| `#style-panel-toggle` | JS | Mobile only: collapses panel (`aria-expanded`). |

### Bottom-left: zoom + history
| selector | dir | meaning |
|---|---|---|
| `button[data-action="zoom-out"]`, `zoom-in`, `zoom-fit` | R | Zoom by step / fit content (shift+1). |
| `button#zoom-level[data-action="zoom-reset"]` | R click, **W** `textContent` | Shows e.g. `100%`; `data-zoom` is the exact factor. Click resets to 100%. |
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

### Top-right: account chip (TS, `frontend/src/scripts/account.ts`)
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
| `textarea#text-editor` | **W** | Hidden by default (`hidden`). Rust sets `hidden=false`, `style.left/top/width/height` (CSS px, top-left of the element on screen), `style.fontSize`, `style.color`, `style.transform` (rotation, `transform-origin` is centre), `style.textAlign`, then `focus()`. Commit on blur / Escape / ctrl+Enter; Enter inserts newline. `data-kind="text\|sticky\|label\|sections"`. A shape with sections (`sections`) shows its raw text, `---` lines included, left-aligned from the top left of its box without wrapping, and wider or taller than the box as the lines need; its drawn text and dividers are hidden meanwhile. A shape's label (`label`) is edited upright over the shape's label box: Rust sets `width` to the box width, `text-align: center`, and a `padding-top`, `height` and `transform: translateY(…)` that keep the text centred on the shape as it grows. An arrow's label uses `label` too: `width` is just under its 200-unit wrap width, `text-align` and `data-anchor` (0 top, ½ middle, 1 bottom) keep the side facing the arrow in place, the editor follows the arrow when it moves, and closes, discarding the text, if the arrow is deleted or locked. All lengths are **screen px = world × zoom**: set `style.fontSize = font_size*zoom`, and for sticky `style.padding = 16*zoom` px (CSS default 16 px assumes zoom 1). Line-height is 1.25 to match the renderer. |
| `#empty-state` | **W** `hidden` | Hint shown while the board has 0 elements. Rust hides it when count > 0. Visible by default. |
| `#context-menu` | **W** `hidden`, `style.left/top` | `role="menu"`. Rust opens it on `contextmenu` (after hit-testing/selecting). JS closes it on Escape, outside pointerdown, or after any item click. Items: `button[role=menuitem][data-action]`; items with `data-requires="selection"` → Rust sets `disabled` when selection is empty. "Reset path" (`reset-path`, just above "Lock / unlock", no shortcut) is `hidden`, not disabled, when it can't apply. Arrow keys skip disabled and hidden items. |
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

### Share dialog: owner controls (TS, `frontend/src/scripts/share-owner.ts`)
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
Standalone documents (`body.page`, normal scrolling), sharing `frontend/src/scripts/auth.ts` (imported by each page's script:
`api`, `safeNext`, `errorText`, `providerLabel`…, and the API's answer types). They read the theme from
`localStorage["xtt:theme"]` like the board.

**`/login?next=<path>`** (`pages/login.astro`, `scripts/login.ts`). `next` is a board, an invite or
`/account` (else `/`), and is carried through every step. One step shows at a time
(`body[data-step]` = `loading` \| `providers` \| `2fa` \| `done`):
| selector | meaning |
|---|---|
| `#login-providers` | `a[data-provider="github"\|"google"\|"apple"]` buttons, shown when enabled, linking to `/auth/<p>/start?next=`. `form#login-dev` (`#login-dev-name`) when `XTT_DEV_LOGIN` is on. `#login-none` when nothing is. |
| `#login-error` | `role="alert"`, from `#error=<code>` (the OAuth callback's failure redirect), then removed from the URL. |
| `#login-2fa` | At `#2fa`, or whenever the session is `mfa_pending`. `#login-2fa-form` / `#login-2fa-code` take a 6-digit TOTP code or a recovery code; `#login-2fa-error`; `#login-2fa-cancel` signs out and goes back to the providers. Too many wrong codes return to the providers with an error. |
| `#login-done` | Already signed in and no `next`: name, Continue, Account settings, Sign out. With a `next`, the page goes straight there. |

**`/boards`** (`pages/boards.astro`, `scripts/boards.ts`). Signed out → `/login?next=/boards`. The
same `.site-head` as `/account`: brand (→ `/`, a new board), `.site-nav` Boards / Account
(hidden under 640px, where the account chip's menu has both) and the account chip
(`scripts/account.ts`; the header is `components/SiteHeader.astro`). The page, filter and search are in the query string (`?page=&filter=&q=`).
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

**`/account`** (`pages/account.astro`, `scripts/account-page.ts`). Signed out → `/login?next=/account`.
`body[data-loading]` until `/api/me` answers. `#error=<code>` (a failed link) shows in `#account-error`.
`/account#boards` redirects to `/boards`. Signing out is the account chip's menu.
| selector | meaning |
|---|---|
| `#recent-boards` / `#account-boards` | The 3 most recently edited boards (`GET /api/boards?limit=3`): `li[data-board-id][data-role]` with thumbnail, title and "access · role · edited". `#account-all-boards` → `/boards`. `#account-boards-empty` when none. |
| `#account-providers` | `li[data-provider]` for every enabled or linked provider: `a[data-link]` (`/auth/<p>/start?intent=link&next=/account`) or `button[data-unlink]` (DELETE `/api/me/identities/<p>`, disabled for the last one). |
| `#two-factor` | One of `#totp-off` (`#totp-setup`), `#totp-enroll` (`#totp-qr` SVG, `#totp-secret`, `#totp-uri` otpauth link, `#totp-enable-form`), `#totp-codes` (`#totp-codes-list`, shown once, with Copy / Download / `#totp-codes-done`), `#totp-on` (`#totp-disable-form`, a code or recovery code). `#totp-badge` "On"; errors in `#totp-error`. |

**`/i/{token}`** (`pages/invite.astro`, `scripts/invite.ts`): signed out → `/login?next=/i/{token}`; signed in →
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
copy cut paste select-all bring-forward send-backward bring-to-front send-to-back toggle-lock export-png reset-path`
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
| Select | V | 1 | Click selects, shift-click toggles, drag on empty canvas = marquee (touching items, like Excalidraw: fully-contained only; alt = touching). Drag selected = move; 8 handles resize (shift = keep aspect, alt = from centre); rotate handle above top edge (shift = 15° snaps). A single selected, unlocked arrow has a handle at each end instead (move cursor), so it can't be resized or rotated by a handle. Dragging an end moves that end with the pointer: onto anything an arrow binds to (within 8 screen px, text, locked elements and the inside of unfilled shapes included) it attaches there, over empty board it is left free and that side unbound. The other end stays attached, its tip perhaps turning to face the new position. An elbow arrow can have both ends on one shape (a self-loop); a straight arrow's dragged end is left free there. Saved bends are always kept, the one nearest the moved end sliding so its segment stays horizontal or vertical. Shift snaps a straight arrow to 15° steps about its other end. The drag is one undo step (losing focus keeps it); Escape or a second finger puts the arrow back; a click on a handle, or a drop leaving the arrow under 2 px long, changes nothing. Only its line and ends are the arrow: empty space inside its bounds acts as empty board (press, drag and right-click). A selected elbow arrow also has a handle on each segment, and the pointer over a segment shows the matching resize cursor. Dragging a segment moves it sideways (the pieces either side stretch; an end segment first gets a short piece so its end stays put) and saves the path's corners, so xtt no longer chooses the route. It stops 16 units from an attached shape, snaps to a parallel segment within 6 px and merges with it, and is one undo step; Escape or a second finger puts the path back. A drag released with the path back on the automatic route (the same segments, each within 6 px) clears the saved corners, so xtt chooses the route again ("Path is automatic again"). Reset path, and switching the arrow type, clear them too. To move a selected arrow by dragging, deselect it first, or use the arrow keys. Double-click text/sticky → edit text; double-click a rectangle, rounded rectangle, ellipse or diamond (anywhere inside, filled or not) → edit its label; double-click an arrow (its line, a handle or its label; double-tap too) → edit the arrow's label; double-click empty → new text. Enter on a single selected element does the same, except while Tab has an arrow end chosen. A locked arrow's label can't be edited. **Arrow labels:** an arrow or double arrow's text (lines have none) is drawn upright in its stroke colour and opacity beside the middle of its longest segment, 6 units plus half the stroke width from it: above a horizontal segment, right of a vertical one, above a sloped one, or on the other side when only that one is clear of the rest of the arrow and its heads. It wraps at 200 units, keeping typed line breaks, is never saved as a position, and counts as part of the arrow for clicking, erasing, marquee and export. A library shape is selected by its outline and extra lines (inside too when filled, or in its label when it has one), not by its box, and double-click inside it edits its label. One with no outline, such as Ground, is selected anywhere in its box. Some take no label (the logic gates): double-click does nothing, and Font size is hidden when only such shapes are selected. A label taller than its area grows the shape about its centre, except a label below the shape and a label in a fixed band (one line, cut off at its end), which never resize it. Some shapes have a left-aligned label, or a label area beside the outline, inside the box, that selects and edits even when empty. In a shape with a title band only the band selects it when unfilled and edits its title; a double-click elsewhere inside acts as on empty board, and Enter still edits the title. A frame (a container, such as a region) differs: only its title area (the drawn text, or one line where it would start) edits the label, by double-click or the Text tool, and selects it when unfilled; elsewhere inside, a double-click makes new text. Elbow arrows run through frames, and an end attaches to one only within 8 screen px of its outline. |
| Hand | H | — | Drag pans. Space (hold) temporarily = hand from any tool. Middle-mouse drag & wheel/trackpad pan always work; ctrl/⌘+wheel or pinch zooms around pointer. |
| Rectangle | R | 2 | Shares a toolbar button with Rounded rectangle; hovering the button opens a menu of both. R / 2 picks the last variant used, and pressing it again while a variant is active switches to the next. Drag from corner; shift = square; alt = from centre. Click without drag → 100×100 default centred on click. |
| Rounded rectangle | R R | 2 2 | as rectangle. Corner radius is a quarter of the short side, capped at 32 world units, so it scales with the shape. |
| Ellipse | O | 3 | as rectangle (shift = circle). |
| Diamond | D | 4 | as rectangle. |
| Library shape | — | / | Placed from the shapes panel (click, Enter, tap or drag onto the board) at its catalogue size in the current style, as one undo step; then it is selected and the tool is Select, tool lock or not. |
| Shape with sections (`uml.class`) | — | / | A library shape whose one text is split into sections by `---` lines. A line of exactly `---` (trailing spaces allowed; `----`, ` ---` and `--- x` are ordinary text) draws a divider across the full width in the outline's colour, width and line style. The first section is centred, later ones left-aligned; with no `---` the text is a title, centred both ways. An empty section (a leading or trailing `---` makes one) is a blank line tall. One weight and size. It starts with the catalogue's starting text (`ClassName`, `---`, `+ field: Type`, `---`, `+ method()`). Lines never wrap. Saving changed text or changing the font size grows the box, to the right and down, to fit; it never shrinks by itself, and spare height goes below the last section. Placed at a large font size it is placed larger. Resized smaller than its text, it cuts text and dividers off at its edge until the text or font size changes. It can't be rotated: no rotate handle, and rotating a group moves it upright. |
| UML pack (`uml.*`) | — | / | Class, Interface, Enumeration, Object, Package, Component, Node, Artifact, Actor, Use case, System boundary, Lifeline, Activation bar, Fragment, State, Composite state, Start, End, Fork / join, Choice, History, Destroy, Provided interface, Required interface. Interface, Enumeration and Object have sections and starting text (an object's first line is underlined). Actor and the interfaces take their label below, the box holding the figure only. Package, System boundary, Fragment and Composite state are frames. A package's name is at the top of its body, centred under the tab. |
| Database pack (`db.*`) | — | / | Table, Entity, Weak entity, Relationship, Identifying relationship, Attribute, Key attribute (label underlined), Multivalued attribute. **Table text:** the title, `---`, then one row per line. A row starting `PK`, `FK` or `PK,FK` and a space puts that key in the key column (3.2 × the font size wide, always there once there is a `---`); the rest is the name. Every blank line is an empty row and is kept on save. With no `---` it is a title only; a second `---` is another divider. Rows never wrap; the box grows down and right and never shrinks; it can't be rotated. It starts with `table`, `---`, `PK id`, `FK other_id`, `name`. |
| Systems and cloud pack (`sys.*`) | — | / | 20 shapes, for architecture and C4 diagrams: `sys.server`, `sys.client`, `sys.browser`, `sys.phone`, `sys.service`, `sys.function`, `sys.container`, `sys.queue`, `sys.topic`, `sys.cache`, `sys.object-store`, `sys.load-balancer`, `sys.gateway`, `sys.cdn`, `sys.worker`, `sys.scheduler`, `sys.region`, `sys.c4-person`, `sys.c4-system`, `sys.c4-container`. Region is a frame, placed with no fill and dashed. A Topic takes an arrow dropped anywhere in its box. |
| Networks and security pack (`net.*`) | — | / | 18 shapes, for networks, data flows and threat models: `net.router`, `net.switch`, `net.hub`, `net.firewall`, `net.access-point`, `net.modem`, `net.lan`, `net.internet`, `net.workstation`, `net.laptop`, `net.printer`, `net.rack`, `net.data-store`, `net.process`, `net.trust-boundary`, `net.key`, `net.lock`, `net.attacker`. Trust boundary is a frame, placed with no fill and dashed. An Access point takes an arrow dropped anywhere in its box. |
| Fragment and composite state | — | / | **Fragment text:** the first line is the operator, in a tab at the top left; each `---` starts another part under a dashed divider; parts are written at the top left of their part, and blank lines push the next divider down. It starts with `alt`, `[condition]`, two blank lines, `---`, `[else]`. A composite state's text is its title, in a band as tall as the title and at least 28 units. Neither wraps or rotates; text past the box is cut off. |
| Hardware pack (`hw.*`) | — | / | AND, OR, NOT, NAND, NOR, XOR, XNOR and Buffer gates; multiplexer, demultiplexer, decoder, flip-flop, register, adder, ALU, memory, bus, clock, ground and power. Arrows attach to all but the bus only at their pins, at the ends of short leads: an end dropped on, inside or near one is pinned to the nearest. Gates take no label. Multiplexer, flip-flop and adder letters are drawn, not typed. Register and memory cells come from their text. The bus, clock and power labels are one line that runs on past its area rather than growing the shape. |
| Theory, data and ML pack (`th.*`) | — | / | Start, plain and accepting states; array, stack, queue, linked-list and doubly linked nodes, null pointer, tree node, subtree, hash table and memory layout; tensor, layer, neuron, operator and matrix. Array, stack, queue, hash table, memory layout and matrix draw a cell for every typed line and never grow. The neuron and matrix take arrows only at their points. An arrow from a state back to itself is drawn by dragging out of the circle and back onto it, and loops outside it. |
| Process and wireframe pack (`bp.*`) | — | / | BPMN start, intermediate, end, timer and message events (label below) and exclusive, parallel and inclusive gateways; task and subprocess; pool and lane, frames whose title is turned to read bottom to top in a band on the left, and only that band selects or edits them when unfilled. Wireframe window, phone screen, button, text input (the first line is the field's name, the second its placeholder), checkbox, menu (`---` divides it), image and data grid (a line heads each column). Window and phone screen are frames. |
| Messages (lifelines) | — | / | A lifeline's head is 44 units or as tall as its text, which never wraps and widens the box about its centre; resizing changes the line only, and a box shorter than the head has no line. An arrow end attaches to the head, or anywhere along the line within the usual distance, and leaves left or right toward its other end (a tie goes right); an elbow arrow with both ends on one line loops to the right. Where an activation bar covers the line, the bar takes the end. Resizing a lifeline or bar vertically keeps each attached end at its height on the board, stopping at the end of the line or bar, in the same undo step. Elbow arrows cross lifelines, activation bars and destroy marks. |
| Line | L | 5 | Drag start→end; shift snaps to 15°. Always straight, and attaches to nothing. |
| Arrow | A | 6 | Drag start→end, end arrowhead. New arrows are elbow arrows: horizontal and vertical segments, updated while you drag, so shift does nothing. An end within 8 screen px of a shape binds to it and the tip touches the outline. **Outline and attachment points:** the shape an end would attach to (the topmost, whatever decides the binding) has a solid 1.5 px `--accent` outline, and a rectangle, rounded rectangle, ellipse, diamond or sticky note also shows four points, at the middle of its top, right, bottom and left, turned with it: radius 4 screen px, filled with `--canvas-bg`, 1.5 px `--accent` stroke, the one the end would snap to filled with `--accent`. They show while the Arrow or Double arrow tool hovers (mouse or pen; not while panning), while an arrow is drawn and while an end is dragged, never in ordinary selection, and go on release or Escape once the tool is back to Select. An end within 8 screen px of a point (20 for touch), but never more than a quarter of the shape's shorter side, jumps to it and pins exactly there, the start too, and this wins over Shift's angle. A shape under 32 screen px on its shorter side has the outline but no points. A shape the drag starts in takes neither end until the pointer has gone more than 8 screen px outside it, so dragging within a shape or container attaches nothing to it. Leaving a shape and releasing on it draws a self-loop from its top to its right side. Elbow arrows are routed again when an attached shape moves, resizes, rotates, grows or is deleted (that end then stays put). Dragging an arrow by itself detaches it and keeps its path; resizing or rotating it routes it again, upright, detaching each end whose shape isn't selected too. Elbow arrows go around shapes and sticky notes. Dropping a shape or sticky note on an elbow arrow re-routes it on release (also after a resize, rotate, draw, paste, duplicate, nudge or text growth), in the same undo step; selected and locked arrows, self-loops and arrows with no clear way around keep their path. A hand-placed path (one with saved bends) is never routed: moving, nudging, resizing, duplicating and pasting it carry the bends along, rotating it keeps every segment horizontal or vertical (to the nearest quarter turn), and when an attached shape changes only that end and the bend next to it move. Nudging an arrow without its shapes detaches it. Arrows drawn before elbow routing stay straight and keep a 4-unit gap. **Library shapes:** an end attaches inside or within 8 screen px of the catalogue's outline (or of an extra line holding an attachment point that is off the outline, such as a lead; decoration that only runs up to the outline does not count), not its box; a straight arrow stops 4 units outside the farthest crossing of the line from the centre, an elbow arrow ends on a catalogue attachment point, and those points are the dots; pins sit on the outline. Unknown ids behave as a rectangle. Shares a toolbar button with Double arrow, like the rectangle variants: hovering opens a menu of both; A / 6 picks the last variant used, and again switches to the next. Either end of a selected arrow can be dragged to another shape or to empty board (see Select). **Pins:** an end dropped on the outline of a rectangle, rounded rectangle, ellipse, diamond or sticky note is pinned there, both when drawing (the start where the pointer went down, and the end) and when dragging an end. The pin zone is 8 screen px outside the outline and 8 screen px inside it, but never deeper than a quarter of the shape's shorter side; the topmost shape wins. The pin is the nearest point of the outline, and stays at that spot as shapes move. Deeper inside, the end is attached without a pin and picks its side itself; other kinds (text among them) never pin. An elbow arrow leaves a pin horizontally or vertically, whichever is nearest the outline's way out there, rotation counted (a corner takes the average of its edges; a tie goes to the top or bottom), with its tip on the outline; saved bends are kept, gaining a corner if needed to leave that way. A straight arrow's pinned tip stands 4 units straight out from the pin, may cross its own shape, and its other, unpinned end aims at the pin. Dropping deeper inside or on empty board unpins; moving or nudging the arrow without its shapes clears attachment and pin together; deleting a shape leaves both stored. A pin keeps its proportion through a resize (growth from text too; on a rounded rectangle whose corner no longer reaches it, it is routed to where the line from the centre meets the outline) and turns with its shape. A group resize or rotate keeps an end attached and pinned only when its shape is selected too. Copy, paste and duplicate keep a pin only when the shape is copied with the arrow. Deleting a shape moves no end: an elbow arrow is routed again from there, a straight one keeps its points. Each end of a selected arrow gets its head from the style panel's Arrowheads group (see Arrowheads below). Its Arrow type group switches it between straight and elbow. |
| Double arrow | A A | 6 6 | as arrow, with a head at both ends. |
| Pen | P | 7 | Freehand; stays active after each stroke. |
| Text | T | 8 | Click places text editor; type; blur/Escape commits; empty text is discarded. Clicking text, a sticky, a shape or an arrow edits its text or label instead (on a locked arrow it starts a new text element). |
| Sticky | S | 9 | Click places 200×200 sticky (default yellow) and opens editor immediately. Drag = sized sticky. |
| Eraser | E | 0 | Drag over elements: they dim to 30 % while the pointer is down; release deletes them (one undo step). Escape cancels. Stays active. |

**Cursors** (CSS on `body[data-tool]`): select = default; hand = `grab` / `grabbing`;
shapes/line/arrow/sticky = `crosshair`; pen = crosshair; text = `text`; eraser = custom
circle SVG cursor.

### Arrowheads

Each end of an arrow has its own head. Start is the first point. Geometry for all of them is in
`xtt_doc::geom` (`arrow_heads`, `arrow_line`, `head_pad`), drawn in the arrow's colour, solid on
dashed and dotted arrows too. Sizes below are at stroke width 2, tip at 0,0, arrow pointing right.

| Head | Shape | Line stops short by |
|---|---|---|
| Arrow | today's open two-line head (below) | 0 |
| Filled triangle | `M-14 -8L0 0L-14 8Z`, filled | 13 |
| Open triangle | `M-15 -9L-1 0L-15 9Z` | 15 |
| Filled diamond | `M-24 0L-12 -7L0 0L-12 7Z`, filled | 23 |
| Open diamond | `M-25 0L-13 -7L-1 0L-13 7Z` | 25 |
| Circle | centre -7, radius 6 | 13 |
| Bar | `M-9 -8V8` | 0 |
| Exactly one | `M-8 -8V8M-15 -8V8` | 0 |
| Zero or one | `M-8 -8V8`, circle at -19, radius 6 | 0, gap 13 to 25 |
| One or many | `M0 -9L-14 0L0 9M-20 -8V8` | 0 |
| Zero or many | `M0 -9L-14 0L0 9`, circle at -20, radius 6 | 0, gap 14 to 26 |

* **Scale:** every size and stop distance of the ten shapes scales by `(4w + 8) / 16`. Open heads
  are unfilled. The line stops at the outline's edge and, at a circle, is left out across it.
* **Short segments:** a new head shrinks, stop distance included, so that its full length fits
  the segment it sits on, down to half size; past that it overhangs. Two heads on one segment get
  half of it each. It points along the nearest non-zero segment at its end. The line is trimmed
  along its path, past a bend if need be; if the two trims meet, no line is drawn.
* **Dashed and dotted:** the line is solid under a new head, and 2w beyond it.
* **Arrow:** the open head is `4w + 8` long at about 26° each side, at most 60% of its segment and
  at least `2w`. It trims nothing.
* **Clicks and bounds:** a click selects the arrow inside a new head's outline or near its strokes,
  and the bounds grow enough for the head.

## 4. Interaction states

| State | Visual |
|---|---|
| Hover element (select tool) | 1.5 px outline `--accent` at 50 % alpha (renderer). |
| Selected | 1 px `--accent` box, 8 white square handles 8×8 px with 1 px accent border, round rotate handle 16 px above; multi = one group box (dashed). A single unlocked arrow has no box or those handles: a round 10 px handle (`handle_fill`, 1 px accent border) sits on its first and last point, at the same screen size at every zoom, hidden while the arrow moves. An end is found within 7 px (20 px for touch), but on a short arrow no further than a third of the space between the ends (never under 7 px); where both reach, the nearer wins, the last point on a tie. A locked arrow keeps the box, without handles. One unlocked, upright elbow arrow also gets a round 10 px handle (`handle_fill`, 1 px accent border) in the middle of each horizontal or vertical segment of 20 px or more. A segment is found anywhere along it, within 7 px (20 px for touch); an end handle wins over a segment's. |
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
  `scripts/share-owner.ts` from `/api/boards/{id}` each time the dialog opens): a Private / "Anyone
  with the link" segmented radio (`[data-visibility]`, `aria-checked`); "Create invite
  link" (`#share-invite-create`) shows the new link once in `#share-invite-url` with a Copy
  button, and `#share-invites` lists live links (created / expires dates) with a revoke
  ✕; `#share-members` lists the owner and members, each member with a remove ✕; "Delete
  board" (`#share-delete`, `.btn--danger`) asks `confirm()` and then goes to `/`. Failures
  are error toasts.
* **Invite page** (`/i/{token}`, `pages/invite.astro`): signed out → `/login?next=/i/{token}`.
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
| / | Insert a shape (opens the shapes panel; in it: arrows, Home/End, Enter/Space, Esc) | JS |
| V / 1 | Select | Rust |
| H | Hand | Rust |
| R / 2 | Rectangle (last variant used); again: next variant (Rounded rectangle) | Rust |
| O / 3 | Ellipse | Rust |
| D / 4 | Diamond | Rust |
| L / 5 | Line | Rust |
| A / 6 | Arrow (last variant used); again: next variant (Double arrow) | Rust |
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
| Tab / Shift+Tab | Next / previous arrow end or segment | Rust |
| Arrow keys / Shift+Arrow (segment chosen) | Move segment 1 / 10 board units | Rust |
| Backspace (segment chosen) | Reset segment | Rust |
| Escape (segment chosen) | Let go of the segment; again: deselect | Rust |
| Arrow keys / Shift+Arrow (end chosen) | Move a free end, or slide an attached one along its shape, by 1 / 10 board units | Rust |
| Backspace (end chosen) | Pinned end: unpin. Attached end: detach. Free end: nothing | Rust |
| Delete (end or segment chosen) | Delete the arrow | Rust |
| Enter (end chosen) | Pick a shape to attach the end to | Rust |
| Tab / Shift+Tab (picking) | Next / previous shape | Rust |
| Enter (picking) | Attach the end | Rust |
| Escape (picking) | Stop picking, changing nothing; again: let go of the end; again: deselect | Rust |
| [ / ] | Send backward / Bring forward | Rust |
| Mod+[ / Mod+] | Send to back / Bring to front | Rust |
| Mod+= / Mod+− / Mod+0 | Zoom in / out / reset to 100 % | Rust (preventDefault browser zoom) |
| Shift+1 | Zoom to fit | Rust |
| Shift+2 | Zoom to selection | Rust |
| G (also Mod+') | Toggle grid | Rust |
| Mod+Shift+L | Lock / unlock selection (locked: no move/resize/style, still selectable) | Rust |
| Mod+Shift+E | Export board as PNG | Rust |
| Enter (selection) | Edit text of selected text/sticky, or the label of a shape or arrow | Rust |
| ? (Shift+/) | Keyboard help dialog | JS |

Single-letter shortcuts fire only with no modifiers and not while typing.

**Arrow ends and segments.** With one unlocked arrow selected and the canvas focused, Tab
chooses its start, then each segment in path order (upright elbow arrows only; zero-length pieces
are skipped), then its end. Tab past the end, or Shift+Tab before the start, lets go and moves
focus on as usual; with nothing chosen Shift+Tab leaves at once. Only Tab chooses; pressing on the canvas, losing focus, or changing the
selection or tool lets go. The chosen segment's handle is filled with `--accent`, shown however
short the segment is, and panned into view (no zoom) when off screen. Arrow keys move it
sideways by 1 or 10 board units, one undo step per press; keys along it do nothing. Nothing is
merged, so the same piece stays chosen, and a path moved exactly back onto the automatic route
hands the arrow back to it. Backspace (the Mac "delete" key) removes the bends at the segment's
two ends and rejoins the rest; Delete still deletes the arrow. After undo, redo or someone
else's change, the choice stays only if the segment count and its direction are unchanged.
`#sr-status` says "Segment 2 of 4, horizontal", "Segment 2 of 4 moved to y 235", "Segment 2
reset, 3 segments", "Nothing to reset", "Segment can't move further", "Path is automatic again"
or "Arrow selected".

**A chosen end** is filled with `--accent` and ringed (so it differs by shape, not only colour),
panned into view when off screen, and shows no attachment points. Arrow keys move a free end by 1
or 10 board units, never attaching it. An attached end slides along its shape's outline the way
pressed, pinned from then on; a long step stops at a corner, a key that fits two ways takes the
closer and then clockwise, and a key that can't move it does nothing. On a shape that takes no pin
they do nothing. Backspace unpins, then detaches, then does nothing; it never deletes the arrow.
Enter offers the shapes in view, nearest first, without the one the end is on (and, for a straight
arrow, the other end's): the shape is outlined, the arrow previewed for this user only, and Enter
attaches with an automatic side. One undo step per key press; hand-placed bends stay. `#sr-status`
says "Arrow start, attached to Rectangle" (with the shape's text), "Arrow end, free", "… 2 of 5",
"End pinned. Right side, 25%", "Right side, 30%", "Moved right 10", "End unpinned", "Detached" or
"No shapes in view".

## 8. Design tokens
Colors are authored in **OKLCH** (issue #40). Nine hue ramps (neutral 262°, accent 284°, blue
252°, red 25°, orange 52°, yellow 88°, green 148°, violet 292°, pink 355°) share thirteen steps
(25, 50, 100, 200 … 900, 950, 975). A step fixes OKLab lightness (0.995 … 0.205) and a chroma
curve, so it looks equally light in every hue. Dark mode mirrors the step (s → 1000 − s) unless
noted below.

Where they live:
* `frontend/src/styles/style.css`: the ramps as `--<hue>-<step>: oklch(…)`, then the semantic tokens in `:root`
  (light) and `:root[data-theme=dark]`. UI rules use only semantic tokens; blends use
  `color-mix(in oklab, …)`.
* `crates/client/src/render/tokens.rs`: the same ramps, converted to sRGB at compile time by
  `xtt_doc::oklab` (`const fn`). Its tests fail if the CSS, the Rust ramps or the swatch
  `data-value`s drift apart.
* The document still stores sRGB `Color([u8; 4])`; the wire format and stored data are unchanged.

| token | light | dark | role |
|---|---|---|---|
| `--canvas-bg` | neutral-25 | neutral-975 | board background (renderer too) |
| `--canvas-grid` | neutral-100 | neutral-900 | dot grid (renderer too) |
| `--surface` | neutral-25 | neutral-950 | islands, dialogs (dark: mirror + one step lift) |
| `--surface-hover` | neutral-100 | neutral-900 | |
| `--surface-sunken` | neutral-50 | neutral-975 | segmented track, kbd |
| `--border` | neutral-200 | neutral-800 | |
| `--border-strong` | neutral-600 | neutral-400 | control edges, 3:1 |
| `--text` | neutral-950 | neutral-50 | body text; the canvas draws default ink with it |
| `--text-muted` | neutral-700 | neutral-400 | |
| `--accent` | accent-700 | accent-400 | primary action, pressed tool |
| `--accent-hover` | accent-800 | accent-300 | |
| `--accent-soft` | accent-100 | accent-950 | |
| `--accent-ink` | neutral-25 | neutral-975 | text on accent |
| `--focus` | blue-600 | blue-400 | |
| `--danger` / `-soft` / `-ink` | red-700 / red-100 / neutral-25 | red-400 / red-950 / neutral-975 | |
| `--success` / `-soft` | green-700 / green-100 | green-400 / green-950 | also `--online` |
| `--warning` / `-soft` | orange-700 / orange-100 | orange-400 / orange-950 | also `--reconnect` |
| `--selection` | accent-600 | accent-400 | selection box, handles, marquee (renderer) |
| `--idle` | neutral-600 | neutral-400 | |
| `--sticky-ink` | neutral-950 | neutral-950 | sticky text |
| `--fill-default` | neutral-500 at 15% | same | reserved for #42 |

`--offline` = `--danger`, `--checker` = `--border`, `--ink` = `--text`.

Type: `--font-ui: system-ui, -apple-system, "Segoe UI", Roboto, sans-serif`;
canvas text font `--font-canvas` = same stack (glyphon: bundle Inter or use the default sans).
Sizes 12/13/14/16/20/28 (`--fs-xs…2xl`). Spacing scale 4/8/12/16/24/32/48 (`--space-1…7`). Radii 6/8/12/999.
Shadows are OKLCH with alpha: neutral-975 in light, black (stronger alpha) in dark.
Motion: `--dur-fast 120ms`, `--dur 200ms`, `cubic-bezier(.2,.8,.2,1)`; all zeroed under
`prefers-reduced-motion: reduce`.

## 9. Palettes (RGBA, `xtt_doc::Color([r,g,b,a])`)

### 9.1 Peer palette (server assigns `peer index % 12`, in this order)
Order maximises contrast between consecutive joiners. `ink` = text colour on the peer colour
(cursor pill, avatar initials). The peer colors predate the OKLCH ramps and are unchanged; the
ink drawn is neutral-950 where this table says `#1e1e1e` and neutral-25 where it says `#ffffff`.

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
The client only needs `color`; it derives ink with `render::style::ink_for`: whichever of
neutral-950 and neutral-25 is farther from the color in OKLab lightness (threshold L ≈ 0.625).
That matches this table.

### 9.2 Stroke palette (8) — style panel order
Ink, then step 600 of gray (neutral), red, orange, green, blue, violet, pink
(`render::tokens::STROKE_PALETTE`). Yellow has no stroke: at 600 it falls under 3:1 on the canvas.

**Ink** is stored as `Color::BLACK` (`[30,30,30,255]`, unchanged so existing boards keep working)
and drawn with the theme's ink, neutral-950 on light and neutral-50 on dark.

**Dark theme (#42):** the document stores the light value; on the dark theme the renderer draws
the same hue at the mirrored step (s → 1000 − s: strokes 600 → 400, fills 200 → 800), through
`Theme::color` and `render::style::DARK_PAIRS`. The swatch values from before the OKLCH palette
(strokes `#868e96 #e03131 #f08c00 #2f9e44 #1971c2 #6741d9 #c2255c`, fills `#e9ecef #ffc9c9
#ffd8a8 #ffec99 #b2f2bb #a5d8ff #d0bfff`) map to the dark variant of their hue too. Other colours
render as stored on both themes. Each swatch carries `--c` (light) and `--cd` (dark), and the
`render::tokens` tests keep them in step with the renderer. PNG export draws in the theme shown.

### 9.3 Fill palette — style panel order
None (`Color::TRANSPARENT`, `[0,0,0,0]`), default grey, then step 200 of red, orange, yellow,
green, blue, violet. `FILL_PALETTE` also has gray (neutral-200): it maps to neutral-800 on dark
for boards that use it but isn't in the picker.

**Default grey** is `--fill-default`, neutral-500 at 15 % (`#9399a226`, `style::DEFAULT_FILL`),
drawn as stored on both themes. New rectangles, ellipses and diamonds get it; lines, arrows,
freehand and text start with none. "None" is a stored value, so it survives a reload and sticks
for the next shape.

### 9.4 Sticky notes (6) — fill; text is always neutral-950
Step 300 of yellow (default), pink, blue, green, orange, violet (`STICKY_PALETTE`), the same in
both themes. The pre-OKLCH sticky colours (`LEGACY_STICKY`) still count as sticky colours.
Sticky: 200×200 default, radius 6 px, drop shadow `0 2 6 rgba(0,0,0,.15)`, padding 16 px,
font M (20), text top-left aligned, stroke none.

### 9.5 Other style values
* Stroke widths: thin **1**, medium **2** (default), bold **4** (world px).
* Stroke style: solid (default), dashed (dash 8 gap 6 × width), dotted (dot = width, gap 2×width + 2).
* Font sizes: S **16**, M **20** (default), L **28**, XL **36**; line-height 1.25.
* Opacity: 0–100 step 10, default 100.
* Defaults for new elements: stroke Ink, fill Default grey (rectangle, ellipse, diamond; none for the rest), width 2, solid, opacity 100, font 20.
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
**JS (`frontend/src/scripts/board-ui.ts`, ~200 lines, no app state):** theme resolution & toggle; random name
generation + localStorage + `xtt:rename`; opening/closing help/share/name dialogs; `?` key;
copy share link to clipboard; toast rendering; context-menu closing; notice dismissal;
mobile style-panel collapse; toolbar roving focus; showing `#fatal` if `init()` rejects.
`account.ts` and `share-owner.ts` (also plain DOM, no canvas state) run the account chip and
the share dialog's owner controls. `board.ts` imports these in that order, then calls the wasm
client's `init()`.

**Rust (crates/client/src/ui + app):** everything that reflects or changes board/app state:
tool selection, style values, selection-dependent panel visibility, undo/redo enablement,
zoom label, grid, connection state, presence avatars, cursors, text editor placement, context
menu opening and items, empty-state visibility, backend notice, fatal errors, all shortcuts
except `?`.
