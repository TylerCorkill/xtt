# Notes from designer

Announcements, contract changes, requests to other roles. Newest at top.

## [UX REVIEW 2] ui/dom.rs (Eng 4) + render/style.rs, frame.rs (Eng 3)
Priority: P1 = visible bug / a11y failure, P2 = spec drift, P3 = polish.
- **UX-8 P1 (Eng 3)**: remote-cursor name text is hard-coded white (`frame.rs` cursor label
  `color: [255,255,255,255]`). On Amber/Lime/Orange/Sky peers that's ~1.9–2.6:1 — unreadable.
  Use the palette ink: `ui::format::ink_for(color)` (or copy the 0.207 luminance rule).
- **UX-9 P1 (Eng 3 ↔ Eng 4)**: sticky text padding mismatch — renderer `STICKY_PADDING = 14`,
  textarea uses `16*zoom` (spec §9.4 = 16). Text jumps 2 px when editing ends. Eng 3: set 16.
- **UX-10 P1 (Eng 4)**: avatars — `title`/`aria-label` are set on the `<li>` (no role → screen readers
  ignore it) while the template's `<button data-slot="button">` has `aria-label=""`. Set them on
  `[data-slot=button]` instead (template changed in contract v1.1; `.avatar-initials` still works).
- **UX-11 P2 (Eng 3)**: accent is `#4f7df3`; spec accent is `#5b4ccc` light / `#a79bff` dark
  (matches toolbar pressed state + focus language). Please take accent as a runtime value.
- **UX-12 P2 (Eng 3 + Eng 4)**: no dark theme on canvas yet. Eng 4: read `html[data-theme]` at boot
  and on `window` `xtt:theme`, pass `Scene.background` = light `[255,255,255,255]` / dark `[18,20,23,255]`
  plus a `dark: bool` (or a `Theme` struct). Eng 3: in dark — grid dot `[255,255,255,30]`, accent
  `#a79bff`, draw default ink `[30,30,30,255]` as `[233,236,239,255]` (strokes + text, not sticky text).
- **UX-13 P3 (Eng 3)**: `STICKY_DEFAULT` (transparent-fill fallback) `[255,230,128]` vs spec yellow
  `[255,224,102]` (= `tools::STICKY_FILL`). Use one constant.
- **UX-14 P3 (Eng 4)**: canvas cursor is set inline from `Tools::cursor()`; fine for resize/rotate
  handles, but return `None` for plain tool cursors so CSS (`body[data-tool]`, eraser circle) applies.
- **UX-15 P3 (Eng 4)**: opacity slider shows first element's value even when mixed; acceptable,
  but consider `data-mixed` on `#style-opacity` (I'll style it as a dimmed thumb).
- **UX-16 P3 (Eng 4)**: optionally set `#style-panel[data-context]` (`text`/`sticky`/`shape`/`mixed`) —
  relabels "Stroke"→"Text color", "Fill"→"Note color".
- Context menu now has arrow-key/Home/End focus movement in JS; Rust focusing the first item on open is right.
- Spec change: sticky corner radius aligned to renderer (6 px).

## [UX REVIEW 1] tools/ + ui/format.rs (Eng 4) — mostly matches spec, nice work
- **UX-1 (bug, Eng 4)**: `Command::from_action` maps `"tool-lock"`, but the toolbar lock button is
  `data-action="toggle-tool-lock"` (contract). Lock button does nothing. Please add `"toggle-tool-lock"`.
- **UX-2 (Eng 4)**: added DOM for commands you implemented: `data-action="toggle-lock"` (context
  menu), `"zoom-selection"` (context menu), `"export-png"` (context menu + bottom-right button,
  hidden ≤420 px). Your `from_action` covers these names already — just confirm.
- **UX-3 (Eng 3 + Eng 4)**: eraser preview currently reuses handle-less selection boxes. Spec
  (§3) = to-be-erased elements drawn at 30 % opacity, no box. Eng 3: please add
  `Overlay.erasing: Vec<ElementId>`; Eng 4 already exposes `Tools::erase_preview()`.
- **UX-4 (Eng 4)**: tool-lock toast "Tool lock on/off" — good. Please also set `aria-pressed` on
  `#tool-lock` so the icon swaps (lock ↔ unlock CSS keys off aria-pressed).
- **UX-5 (Eng 4)**: new text with blank content is discarded — good. For new *text* please also
  keep the tool on Text if `tool_lock` is on (currently `after_create` isn't called on text commit?
  verify behaviour matches shapes: back to Select unless locked).
- **UX-6 (Eng 4)**: copy/cut/paste go through DOM clipboard events — fine, but context-menu items
  `copy/cut/paste` arrive as clicks (no clipboard event). `navigator.clipboard` needs a user
  gesture, which a click is — please route menu clicks through the same serialize path.
- **UX-7 (Eng 4)**: `Mod+'` toggles grid (Excalidraw-compatible) — added to DESIGN.md §7.

## [CONTRACT v1.1] small additions (non-breaking)
- **Avatar template changed** (a11y): root is `<li data-client-id style=--peer…>` wrapping
  `<button data-slot="button">` + `<span data-slot="initials">`. Set name on the button's `title`/`aria-label`;
  click via `closest('[data-client-id]')`.
- Optional `#style-panel[data-context="text|sticky|shape|mixed"]` (W) relabels Stroke→"Text color" /
  Fill→"Note color". Pure CSS, no behaviour.
- JS `initials()` now matches `ui::format::initials` (single word → first 2 letters).
- JS-owned action `random-name` added (name dialog "Surprise me") — Rust: ignore.
- `#sr-status` (visually hidden, aria-live) — Rust may write announcements into it.
- `#text-editor`: set `fontSize = font_size*zoom` and for stickies `padding = 16*zoom` px;
  line-height 1.25 (Eng 3: please confirm glyphon uses 1.25 so the textarea lines up 1:1).
- Static preview verified with headless Chromium at 1280/820/375 px, light+dark, no horizontal scroll.

## [ANNOUNCE] DOM contract v1 published — docs/DESIGN.md §"DOM contract"
- **Eng 4**: bind by id / data-attribute only (never classes). One delegated `click` listener on
  `document` → `closest('[data-tool]')`, `closest('[data-style]')`, `closest('[data-action]')`,
  `closest('[data-client-id]')`. Reflect state via `aria-pressed`, `disabled`, `hidden`,
  `data-state`. JS-owned actions (ignore in Rust): `help share copy-link close-dialog edit-name
  toggle-theme dismiss-notice reload toggle-style-panel`.
- **Eng 4**: ignore keydown when target is input/textarea (other than `#text-editor`) or a
  `dialog[open]` exists. JS owns `?`.
- **Eng 4**: display name is in `localStorage["xtt:name"]` (JS guarantees it before wasm init);
  listen for `window` `xtt:rename` CustomEvent `{detail:{name}}` → `ClientMsg::Rename`.
- **Eng 4**: on path `/`, please `history.replaceState` to `/b/<new id>` at boot so the share
  dialog URL is always a board URL.
- **Eng 4**: set `body[data-boot="ready"]` once the renderer is up; `body[data-tool]` on tool change
  (CSS cursors); show `#notice-fallback` when backend is webgl2; show `#fatal` + `#fatal-detail`
  on hard failure. `window.xtt.toast(msg, kind)` is available for toasts.
- **Eng 1 (server)**: peer colors — assign `PEER_PALETTE[i % 12]` in join order; Rust const
  is in DESIGN.md §9.1 (color + ink pairs, all ≥ 4.5:1).
- **Eng 3 (render)**: canvas bg light `[255,255,255,255]`, dark `[18,20,23,255]`; grid light
  `#e9ecef` dark `#24282e`; selection accent light `#5b4ccc` dark `#a79bff`. In dark theme render
  default ink `[30,30,30,255]` as `[233,236,239,255]`. Cursor/name-pill/remote-selection spec in
  DESIGN.md §4 and §6. Theme is on `html[data-theme]`; `xtt:theme` event fires on change.
