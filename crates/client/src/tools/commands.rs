//! Discrete commands (keyboard shortcuts, toolbar/menu buttons) and the key map.

use super::geom::*;
use super::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Command {
    SetTool(Tool),
    /// R / 2: pick the rectangle tool, or switch to the next rectangle variant when one is
    /// already active (see [`Tool::RECTS`]).
    CycleRect,
    /// A / 6: pick the arrow tool, or switch to the next arrow variant when one is already
    /// active (see [`Tool::ARROWS`]).
    CycleArrow,
    ToggleToolLock,
    Undo,
    Redo,
    /// Copy/Cut emit `UiRequest::WriteClipboard`; Paste emits `UiRequest::ReadClipboard`.
    Copy,
    Cut,
    Paste,
    Duplicate,
    SelectAll,
    Delete,
    BringForward,
    SendBackward,
    BringToFront,
    SendToBack,
    ToggleLock,
    ZoomIn,
    ZoomOut,
    ZoomReset,
    ZoomToFit,
    ZoomToSelection,
    ToggleGrid,
    ExportPng,
    Deselect,
    Nudge(f32, f32),
    /// Edit the single selected text/sticky (Enter).
    EditSelected,
    /// Clear the saved bends of the selected, unlocked elbow arrows and route them again.
    ResetPath,
}

impl Command {
    pub fn repeatable(self) -> bool {
        matches!(self, Command::Undo | Command::Redo | Command::Nudge(..) | Command::ZoomIn | Command::ZoomOut)
    }

    /// Stable names for `data-action` attributes in the DOM shell.
    pub fn from_action(s: &str) -> Option<Command> {
        Some(match s {
            "undo" => Command::Undo,
            "redo" => Command::Redo,
            "copy" => Command::Copy,
            "cut" => Command::Cut,
            "paste" => Command::Paste,
            "duplicate" => Command::Duplicate,
            "select-all" => Command::SelectAll,
            "delete" => Command::Delete,
            "reset-path" => Command::ResetPath,
            "bring-forward" => Command::BringForward,
            "send-backward" => Command::SendBackward,
            "bring-to-front" => Command::BringToFront,
            "send-to-back" => Command::SendToBack,
            "lock" | "toggle-lock" => Command::ToggleLock,
            "zoom-in" => Command::ZoomIn,
            "zoom-out" => Command::ZoomOut,
            "zoom-reset" => Command::ZoomReset,
            "zoom-fit" | "zoom-to-fit" => Command::ZoomToFit,
        "zoom-selection" => Command::ZoomToSelection,
            "grid" | "toggle-grid" => Command::ToggleGrid,
            "export" | "export-png" => Command::ExportPng,
            "toggle-tool-lock" | "tool-lock" => Command::ToggleToolLock,
            _ => return None,
        })
    }
}

/// Keyboard shortcut map. Copy/cut/paste are deliberately absent: the UI handles the
/// DOM `copy`/`cut`/`paste` events so the system clipboard works synchronously.
pub fn command_for_key(key: &str, code: &str, m: Modifiers) -> Option<Command> {
    let k = key.to_ascii_lowercase();
    if m.cmd() {
        return Some(match (k.as_str(), m.shift) {
            ("z", false) => Command::Undo,
            ("z", true) | ("y", _) => Command::Redo,
            ("d", _) => Command::Duplicate,
            ("a", _) => Command::SelectAll,
            ("]", _) | ("}", _) => Command::BringToFront,
            ("[", _) | ("{", _) => Command::SendToBack,
            ("l", true) => Command::ToggleLock,
            ("=", _) | ("+", _) => Command::ZoomIn,
            ("-", _) | ("_", _) => Command::ZoomOut,
            ("0", _) => Command::ZoomReset,
            ("'", _) => Command::ToggleGrid,
            ("e", true) => Command::ExportPng,
            _ => return None,
        });
    }
    if m.alt {
        return None;
    }
    let step = if m.shift { 10.0 } else { 1.0 };
    Some(match k.as_str() {
        "arrowleft" => Command::Nudge(-step, 0.0),
        "arrowright" => Command::Nudge(step, 0.0),
        "arrowup" => Command::Nudge(0.0, -step),
        "arrowdown" => Command::Nudge(0.0, step),
        "delete" | "backspace" => Command::Delete,
        "enter" => Command::EditSelected,
        "]" => Command::BringForward,
        "[" => Command::SendBackward,
        "!" if code == "Digit1" => Command::ZoomToFit,
        "@" | "\"" if code == "Digit2" => Command::ZoomToSelection,
        "1" if m.shift => Command::ZoomToFit,
        "2" if m.shift => Command::ZoomToSelection,
        "v" | "1" => Command::SetTool(Tool::Select),
        "h" => Command::SetTool(Tool::Hand),
        "r" | "2" => Command::CycleRect,
        "o" | "3" => Command::SetTool(Tool::Ellipse),
        "d" | "4" => Command::SetTool(Tool::Diamond),
        "l" | "5" => Command::SetTool(Tool::Line),
        "a" | "6" => Command::CycleArrow,
        "p" | "7" => Command::SetTool(Tool::Pen),
        "t" | "8" => Command::SetTool(Tool::Text),
        "s" | "9" => Command::SetTool(Tool::Sticky),
        "e" | "0" => Command::SetTool(Tool::Eraser),
        "q" => Command::ToggleToolLock,
        "g" => Command::ToggleGrid,
        "+" | "=" => Command::ZoomIn,
        "-" => Command::ZoomOut,
        _ => return None,
    })
}

pub(crate) fn exec(tools: &mut Tools, cmd: Command, ctx: &mut Ctx) {
    use Command::*;
    // What edits the board or changes undo waits for the last release's routes. A nudge
    // does too, once it is known not to be a pan.
    if matches!(
        cmd,
        Undo | Redo | Cut | Duplicate | Delete | BringForward | SendBackward | BringToFront | SendToBack | ToggleLock | ResetPath
    ) {
        tools.flush_routes(ctx);
    }
    match cmd {
        Command::SetTool(t) => tools.set_tool(t, ctx),
        Command::CycleRect => {
            let next = if tools.tool.is_rect() { tools.tool.next_in_group() } else { tools.rect_variant };
            tools.set_tool(next, ctx);
        }
        Command::CycleArrow => {
            let next = if tools.tool.is_arrow() { tools.tool.next_in_group() } else { tools.arrow_variant };
            tools.set_tool(next, ctx);
        }
        Command::ToggleToolLock => {
            tools.tool_lock = !tools.tool_lock;
            let msg = if tools.tool_lock { "Tool lock on" } else { "Tool lock off" };
            tools.request(UiRequest::Toast(msg.into()));
            tools.touch();
        }
        Command::Undo | Command::Redo => {
            if !matches!(tools.state, State::Idle) {
                return;
            }
            let touched =
                if cmd == Command::Undo { tools.editor.undo(ctx.store) } else { tools.editor.redo(ctx.store) };
            if !touched.is_empty() {
                let live: Vec<ElementId> = touched
                    .into_iter()
                    .filter(|id| ctx.store.doc.get_live(*id).is_some())
                    .collect();
                tools.selection = live;
            }
            tools.touch();
        }
        Command::Copy | Command::Cut => {
            if let Some(json) = tools.copy_selection(ctx.store) {
                tools.clipboard_fallback = Some(json.clone());
                tools.request(UiRequest::WriteClipboard(json));
                if cmd == Command::Cut {
                    delete_selection(tools, ctx);
                }
            }
        }
        Command::Paste => tools.request(UiRequest::ReadClipboard),
        Command::Duplicate => {
            if tools.selected_elements(ctx.store).is_empty() {
                return;
            }
            // Next: it cancels any gesture, and the copies' undo step must not be that.
            tools.set_tool(Tool::Select, ctx);
            let ids: Vec<ElementId> = tools.selected_elements(ctx.store).iter().map(|e| e.id).collect();
            if ids.is_empty() {
                return;
            }
            let client = tools.editor.client;
            let (new_ids, ops) = xtt_doc::ops::duplicate(&mut ctx.store.doc, client, &ids, pt(10.0, 10.0));
            tools.editor.begin();
            tools.editor.apply_ops(ctx.store, ops);
            tools.select(new_ids.clone());
            tools.routes.defer();
            tools.release(ctx, &new_ids);
            tools.commit_release(ctx);
        }
        Command::SelectAll => {
            let ids = ctx.store.doc.visible_sorted().into_iter().filter(|e| !e.locked).map(|e| e.id).collect();
            tools.set_tool(Tool::Select, ctx);
            tools.select(ids);
        }
        Command::Delete => delete_selection(tools, ctx),
        Command::BringForward => reorder(tools, ctx, Reorder::Forward),
        Command::SendBackward => reorder(tools, ctx, Reorder::Backward),
        Command::BringToFront => reorder(tools, ctx, Reorder::Front),
        Command::SendToBack => reorder(tools, ctx, Reorder::Back),
        Command::ToggleLock => {
            let els = tools.selected_elements(ctx.store);
            if els.is_empty() {
                return;
            }
            let lock = !els.iter().all(|e| e.locked);
            let ids: Vec<ElementId> = els.iter().map(|e| e.id).collect();
            tools.editor.begin();
            for id in ids {
                tools.editor.set(ctx.store, id, Field::Locked(lock));
            }
            tools.editor.commit();
            tools.touch();
        }
        Command::ZoomIn => zoom_center(ctx.camera, 1.25),
        Command::ZoomOut => zoom_center(ctx.camera, 0.8),
        Command::ZoomReset => {
            let c = pt(ctx.camera.width / 2.0, ctx.camera.height / 2.0);
            let z = ctx.camera.zoom;
            ctx.camera.zoom_at(c, 1.0 / z);
        }
        Command::ZoomToFit => zoom_to_fit(ctx.store, ctx.camera, None),
        Command::ZoomToSelection => {
            let sel = tools.selection.clone();
            if !sel.is_empty() {
                zoom_to_fit(ctx.store, ctx.camera, Some(&sel));
            }
        }
        Command::ToggleGrid => {
            tools.show_grid = !tools.show_grid;
            tools.touch();
        }
        Command::ExportPng => tools.request(UiRequest::ExportPng),
        Command::Deselect => tools.select(Vec::new()),
        Command::Nudge(dx, dy) => {
            let els: Vec<(ElementId, Transform)> = tools
                .selected_elements(ctx.store)
                .into_iter()
                .filter(|e| !e.locked)
                .map(|e| (e.id, e.transform))
                .collect();
            if els.is_empty() {
                // No selection: arrow keys pan the canvas.
                ctx.camera.pan(-dx * 10.0, -dy * 10.0);
                return;
            }
            tools.flush_routes(ctx);
            // The flush wrote arrows only, so `els` still holds.
            tools.editor.begin();
            let ids: Vec<ElementId> = els.iter().map(|(id, _)| *id).collect();
            tools.unbind_detached_arrows(ctx, &els);
            for (id, t) in els {
                arrows::carry(&mut tools.editor, ctx.store, id, Transform { x: t.x + dx, y: t.y + dy, ..t });
            }
            tools.routes.defer();
            tools.release(ctx, &ids);
            tools.commit_release(ctx);
            tools.touch();
        }
        Command::ResetPath => arrows::reset_path(tools, ctx),
        Command::EditSelected => {
            if let [id] = tools.selection.as_slice() {
                let id = *id;
                tools.edit_element(ctx.store, id);
            }
        }
    }
}

fn zoom_center(cam: &mut Camera, f: f32) {
    let c = pt(cam.width / 2.0, cam.height / 2.0);
    cam.zoom_at(c, f);
}

/// Fit all live content (or `only` these ids) in the viewport with padding, zoom ≤ 200%.
pub fn zoom_to_fit(store: &Store, cam: &mut Camera, only: Option<&[ElementId]>) {
    let r = match only {
        Some(ids) => store.bounds_of(ids),
        None => store.bounds_of(&store.doc.visible_sorted().into_iter().map(|e| e.id).collect::<Vec<_>>()),
    };
    let Some(r) = r else {
        cam.x = -cam.width / 2.0 / cam.zoom;
        cam.y = -cam.height / 2.0 / cam.zoom;
        return;
    };
    let pad = 48.0;
    let zx = (cam.width - 2.0 * pad).max(1.0) / r.w.max(1.0);
    let zy = (cam.height - 2.0 * pad).max(1.0) / r.h.max(1.0);
    let z = zx.min(zy).clamp(crate::camera::MIN_ZOOM, 2.0);
    cam.zoom = z;
    cam.x = r.x + r.w / 2.0 - cam.width / 2.0 / z;
    cam.y = r.y + r.h / 2.0 - cam.height / 2.0 / z;
}

pub(crate) fn delete_selection(tools: &mut Tools, ctx: &mut Ctx) {
    let ids: Vec<ElementId> = tools.selected_elements(ctx.store).iter().filter(|e| !e.locked).map(|e| e.id).collect();
    if ids.is_empty() {
        return;
    }
    let client = tools.editor.client;
    let ops = xtt_doc::ops::delete(&mut ctx.store.doc, client, &ids);
    tools.editor.apply_ops(ctx.store, ops);
    tools.selection.retain(|s| !ids.contains(s));
    tools.touch();
}

#[derive(Clone, Copy, PartialEq)]
enum Reorder {
    Forward,
    Backward,
    Front,
    Back,
}

/// Z-order via the shared `xtt_doc::ops` builders (per-element step semantics), recorded
/// for undo. Builder stamps are discarded: the editor re-stamps each write itself.
fn reorder(tools: &mut Tools, ctx: &mut Ctx, how: Reorder) {
    let ids = tools.selection.clone();
    if ids.is_empty() {
        return;
    }
    let client = tools.editor.client;
    let doc = &mut ctx.store.doc;
    let ops = match how {
        Reorder::Forward => xtt_doc::ops::bring_forward(doc, client, &ids),
        Reorder::Backward => xtt_doc::ops::send_backward(doc, client, &ids),
        Reorder::Front => xtt_doc::ops::bring_to_front(doc, client, &ids),
        Reorder::Back => xtt_doc::ops::send_to_back(doc, client, &ids),
    };
    tools.editor.apply_ops(ctx.store, ops);
    tools.touch();
}
