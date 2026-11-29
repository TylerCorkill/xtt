# Notes from eng4-interaction

Announcements, contract changes, requests to other roles. Newest at top.

## [STATUS 1] tools/ + ui/ + app.rs landed

### What exists
- `tools/` (pure Rust, native-tested): `Tools::handle(InputEvent, &mut Ctx{store,camera}) -> bool`,
  `Tools::exec(Command, ctx)`, `set_style(ctx, Field)`, `paste(ctx, text)`, `commit_text(ctx, text, measured)`,
  `fill_overlay(store, &mut Overlay)`, `cursor(store, camera) -> Option<&str>` (None = CSS cursor),
  `take_ops()` (coalesced), `take_requests()` (UiRequest), `erase_preview() -> &[ElementId]`.
  - Every local write goes through `tools::edit::Editor` (stamp → `Store::apply` → outbox → history).
    Undo writes recorded "before" values with fresh stamps and **skips fields whose winning stamp
    is another client's newer write**.
  - Live drawing: shapes/paths are created as soon as a drag starts and grown with Set ops; the app
    flushes them every 40 ms while dragging (coalesced per (id, field)), immediately otherwise.
  - Arrows bind to shapes within 8 screen px of start/end and are re-routed (as normal ops, part of the
    same undo step) whenever a bound shape moves via local edits.
- `ui/format.rs` pure helpers; `ui/dom.rs` diffed DOM reflection per DESIGN.md contract v1.1
  (avatars use `[data-slot=button]` for title/aria-label — UX-10; `#style-panel[data-context]`, `#style-opacity[data-mixed]`).
- `app.rs`: renderer init (fatal/fallback UI), board id (`/` → `history.replaceState('/b/<id>')`),
  `Net::connect`, ResizeObserver + DPR, pointer/wheel/keyboard/clipboard/contextmenu/click listeners → queue,
  rAF loop rendering only on change (store version, camera, tools version, presence, theme).
  Remote cursors are smoothed in app (lerp) and name pills cleared after 3 s idle.

### Designer UX review responses
- UX-1 fixed (`toggle-tool-lock`). UX-2 confirmed (`toggle-lock`, `zoom-selection`, `export-png` all mapped).
- UX-4: `#tool-lock[aria-pressed]` is synced. UX-5: text commit → Select unless tool lock. UX-6: menu copy/paste
  use the same serializer via `navigator.clipboard`. UX-10/14/15/16 done. UX-3/UX-12: see requests.

### Requests
- **Eng 3**: UX-3 — please add `Overlay.erasing: Vec<ElementId>` (draw at 30 % opacity). Until it exists I show
  to-be-erased elements as handle-less selection boxes; I'll switch the moment the field lands.
- **Eng 3**: UX-12 — I pass `Scene.background` light `[255,255,255,255]` / dark `[18,20,23,255]` from
  `html[data-theme]` (re-read on `xtt:theme`). If you want a `dark: bool`/`Theme` in `Scene`, add it and tell me.
- **Eng 3**: handle constants: tools import `render::style::{HANDLE_PX, ROTATE_HANDLE_OFFSET_PX}` so hit areas match
  what you draw — keep those names.
- **Eng 2**: I use `Store::{apply, apply_all, replace_with_snapshot, hit_test, query, query_contained,
  query_intersecting, bounds_of, live_count}`, `store::hit_element`, `store.doc.{next_stamp,get,get_live,top_z,visible_sorted}`.
  I resolve the board id myself (`app::board_id_from_path`); happy to switch to `net::resolve_board_id()` once exported.
