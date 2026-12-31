//! web-sys side of the DOM contract (docs/DESIGN.md §DOM contract). Every write is
//! diffed against the value last written, which is kept on the Rust side, so `sync` doesn't
//! read the DOM back (each read crosses the JS boundary).

use super::format::*;
use super::Mixed;
use crate::camera::Camera;
use crate::net::Denied;
use crate::tools::{Style, TextEdit, Tool, ToolGroup};
use xtt_doc::geom::{ARROW_LABEL_WRAP, LabelAlign};
use std::collections::HashMap;
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{Document, Element, HtmlCanvasElement, HtmlElement, HtmlInputElement, HtmlTextAreaElement};
use xtt_doc::shapes::ShapeDef;
use xtt_doc::{ClientId, Color, ElementKind, Point};

pub fn window() -> web_sys::Window {
    web_sys::window().expect("window")
}

pub fn document() -> Document {
    window().document().expect("document")
}

pub fn by_id<T: JsCast>(id: &str) -> Option<T> {
    document().get_element_by_id(id).and_then(|e| e.dyn_into::<T>().ok())
}

fn query_all(root: &Document, sel: &str) -> Vec<Element> {
    let mut out = Vec::new();
    if let Ok(list) = root.query_selector_all(sel) {
        for i in 0..list.length() {
            if let Some(e) = list.get(i).and_then(|n| n.dyn_into::<Element>().ok()) {
                out.push(e);
            }
        }
    }
    out
}

fn set_attr(e: &Element, name: &str, value: &str) {
    if e.get_attribute(name).as_deref() != Some(value) {
        let _ = e.set_attribute(name, value);
    }
}

fn set_hidden(e: &Element, hidden: bool) {
    if let Some(h) = e.dyn_ref::<HtmlElement>()
        && h.hidden() != hidden
    {
        h.set_hidden(hidden);
    }
}

fn remove_attr(e: &Element, name: &str) {
    if e.has_attribute(name) {
        let _ = e.remove_attribute(name);
    }
}

fn set_disabled(e: &Element, disabled: bool) {
    if disabled {
        set_attr(e, "disabled", "");
    } else if e.has_attribute("disabled") {
        let _ = e.remove_attribute("disabled");
    }
}

fn set_text(e: &Element, text: &str) {
    if e.text_content().as_deref() != Some(text) {
        e.set_text_content(Some(text));
    }
}

fn style(e: &Element, prop: &str, value: &str) {
    if let Some(h) = e.dyn_ref::<HtmlElement>() {
        let _ = h.style().set_property(prop, value);
    }
}

/// Call `window.xtt.<name>(args…)` if the designer's JS helper exists.
pub fn xtt_call(name: &str, args: &[JsValue]) {
    let Ok(xtt) = js_sys::Reflect::get(&window(), &"xtt".into()) else { return };
    let Ok(f) = js_sys::Reflect::get(&xtt, &name.into()) else { return };
    if let Some(f) = f.dyn_ref::<js_sys::Function>() {
        let arr: js_sys::Array = args.iter().cloned().collect();
        let _ = f.apply(&xtt, &arr);
    }
}

pub fn toast(msg: &str, kind: &str) {
    xtt_call("toast", &[msg.into(), kind.into()]);
}

/// Everything the DOM reflects, gathered by the app each frame.
pub struct View<'a> {
    pub tool: Tool,
    /// Rectangle variant the shared toolbar button shows (`Tools::rect_variant`).
    pub rect_variant: Tool,
    /// Arrow variant the shared toolbar button shows (`Tools::arrow_variant`).
    pub arrow_variant: Tool,
    pub tool_lock: bool,
    pub style: Style,
    pub mixed: Mixed,
    /// Every selected arrow is a self-loop (`ui::straight_disabled`).
    pub straight_disabled: bool,
    /// Kinds of the selected elements (or of the active drawing tool).
    pub kinds: &'a [ElementKind],
    pub has_selection: bool,
    /// A selected arrow has a label, so the text size applies.
    pub labelled_arrow: bool,
    /// Every selected element takes no label: see `format::labelless`.
    pub labelless: bool,
    /// Show the style panel's Reset path (`Tools::can_reset_path`).
    pub can_reset_path: bool,
    pub zoom: f32,
    pub can_undo: bool,
    pub can_redo: bool,
    pub show_grid: bool,
    pub conn: &'static str,
    pub pending: usize,
    pub element_count: usize,
    pub cursor: Option<&'static str>,
    pub panning: bool,
    /// The server refused access: show `#access-gate`.
    pub gate: Option<Denied>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PeerView {
    pub id: ClientId,
    pub name: String,
    pub color: [u8; 4],
    pub tool: Option<String>,
}

/// Values last written by [`Ui::sync`] (None = not written yet).
#[derive(Default)]
struct Reflected {
    tool_lock: Option<bool>,
    zoom: Option<f32>,
    can_undo: Option<bool>,
    can_redo: Option<bool>,
    show_grid: Option<bool>,
    conn: Option<&'static str>,
    pending: Option<(usize, bool)>,
    empty: Option<bool>,
    panning: Option<bool>,
    gate: Option<Option<Denied>>,
}

/// Set `slot` to `v`; true when it changed.
fn changed<T: PartialEq>(slot: &mut Option<T>, v: T) -> bool {
    if slot.as_ref() == Some(&v) {
        return false;
    }
    *slot = Some(v);
    true
}

/// Where the text editor was last placed.
#[derive(Clone, Debug, PartialEq)]
struct EditorPos {
    camera: Camera,
    origin: Point,
    size: Point,
    font_size: f32,
    rotation: f32,
    kind: ElementKind,
    color: Color,
    align: (LabelAlign, LabelAlign),
}

fn px(v: f32) -> String {
    format!("{v}px")
}

/// Parse an inline `"123.4px"` style value.
fn parse_px(s: &str) -> Option<f32> {
    s.strip_suffix("px")?.trim().parse().ok()
}

struct Swatch {
    el: Element,
    style: String,
    value: String,
    sticky: Option<bool>,
}

/// What [`Ui::sync_style`] reflects: style, mixed, has a selection, kinds, the select tool,
/// Straight disabled, Reset path shown.
type StyleKey = (Style, Mixed, bool, Vec<ElementKind>, bool, bool, bool, bool, bool);

pub struct Ui {
    pub doc: Document,
    pub body: HtmlElement,
    pub canvas: HtmlCanvasElement,
    pub text_editor: Option<HtmlTextAreaElement>,
    tool_buttons: Vec<(Element, Tool)>,
    /// Toolbar buttons shared by a group's variants (`data-tool-group="rect"` / `"arrow"`).
    group_buttons: Vec<(Element, ToolGroup)>,
    /// `#rect-menu` / `#arrow-menu` items, one per variant.
    group_items: Vec<(Element, ToolGroup, Tool)>,
    swatches: Vec<Swatch>,
    /// The Start and End arrowhead buttons (true: start), which show the current head.
    head_buttons: Vec<(Element, bool)>,
    groups: Vec<(Element, String)>,
    opacity: Option<HtmlInputElement>,
    el: HashMap<&'static str, Element>,
    // diff caches
    last_tool: Option<(Tool, Tool, Tool)>,
    last_style: Option<StyleKey>,
    last_cursor: Option<Option<&'static str>>,
    reflected: Reflected,
    last_peers: Option<Vec<PeerView>>,
    editor_pos: Option<EditorPos>,
    /// Canvas top-left in client px (reading it forces layout; cleared on resize).
    canvas_origin: Option<(f32, f32)>,
    last_announce: String,
}

impl Ui {
    pub fn new(canvas: HtmlCanvasElement) -> Self {
        let doc = document();
        let body = doc.body().expect("body");
        let tool_buttons = query_all(&doc, "#toolbar [data-tool]:not([data-tool-group])")
            .into_iter()
            .filter_map(|e| {
                let t = Tool::from_name(&e.get_attribute("data-tool")?)?;
                Some((e, t))
            })
            .collect();
        let mut group_buttons = Vec::new();
        let mut group_items = Vec::new();
        for g in ToolGroup::ALL {
            if let Some(b) = query_all(&doc, &format!("#toolbar [data-tool-group=\"{}\"]", g.name())).into_iter().next() {
                group_buttons.push((b, g));
            }
            for e in query_all(&doc, &format!("#{}-menu [data-tool]", g.name())) {
                if let Some(t) = e.get_attribute("data-tool").and_then(|n| Tool::from_name(&n)) {
                    group_items.push((e, g, t));
                }
            }
        }
        build_shapes_panel(&doc);
        let swatches = query_all(&doc, "#style-panel button[data-style]")
            .into_iter()
            .filter_map(|e| {
                let style = e.get_attribute("data-style")?;
                let value = e.get_attribute("data-value")?;
                let sticky = e.get_attribute("data-sticky").map(|s| s == "true");
                Some(Swatch { el: e, style, value, sticky })
            })
            .collect();
        let head_buttons = query_all(&doc, "#style-panel [data-head-end]")
            .into_iter()
            .map(|e| {
                let start = e.get_attribute("data-head-end").as_deref() == Some("start");
                (e, start)
            })
            .collect();
        let groups = query_all(&doc, "#style-panel [data-group]")
            .into_iter()
            .filter_map(|e| {
                let g = e.get_attribute("data-group")?;
                Some((e, g))
            })
            .collect();
        let mut el = HashMap::new();
        for id in [
            "style-panel", "zoom-level", "btn-undo", "btn-redo", "btn-grid", "tool-lock", "conn-status",
            "conn-pending", "presence", "peer-count", "empty-state", "context-menu", "sr-status",
            "notice-fallback", "fatal", "fatal-detail", "self-avatar", "tpl-avatar", "access-gate",
            "access-gate-title", "access-gate-msg", "access-gate-signin",
        ] {
            if let Some(e) = doc.get_element_by_id(id) {
                el.insert(id, e);
            }
        }
        Self {
            text_editor: by_id("text-editor"),
            opacity: by_id("style-opacity"),
            doc,
            body,
            canvas,
            tool_buttons,
            group_buttons,
            group_items,
            swatches,
            head_buttons,
            groups,
            el,
            last_tool: None,
            last_style: None,
            last_cursor: None,
            reflected: Reflected::default(),
            last_peers: None,
            editor_pos: None,
            canvas_origin: None,
            last_announce: String::new(),
        }
    }

    /// The canvas may have moved or resized: re-read its position on next use.
    pub fn invalidate_layout(&mut self) {
        self.canvas_origin = None;
        self.editor_pos = None;
    }

    fn canvas_origin(&mut self) -> (f32, f32) {
        *self.canvas_origin.get_or_insert_with(|| {
            let r = self.canvas.get_bounding_client_rect();
            (r.left() as f32, r.top() as f32)
        })
    }

    fn get(&self, id: &str) -> Option<&Element> {
        self.el.get(id)
    }

    pub fn set_boot(&self, state: &str) {
        set_attr(&self.body, "data-boot", state);
    }

    pub fn set_backend(&self, backend: &str) {
        set_attr(&self.body, "data-backend", backend);
        if backend == "webgl2"
            && let Some(n) = self.get("notice-fallback")
        {
            set_hidden(n, false);
        }
    }

    pub fn show_fatal(&self, detail: &str) {
        self.set_boot("failed");
        if let Some(f) = self.get("fatal") {
            set_hidden(f, false);
        }
        if let Some(d) = self.get("fatal-detail") {
            set_text(d, detail);
        }
    }

    /// Protocol version mismatch: the server closed with 4001, retries stopped.
    pub fn show_reload(&self) {
        if let Some(t) = self.doc.get_element_by_id("fatal-title") {
            set_text(&t, "A new version of xtt is available");
        }
        if let Some(m) = self.doc.get_element_by_id("fatal-msg") {
            set_text(&m, "This tab is running an older client than the server. Reload to keep drawing — your synced work is safe.");
        }
        if let Some(d) = self.get("fatal-detail") {
            set_text(d, "protocol version mismatch (close 4001)");
        }
        if let Some(f) = self.get("fatal") {
            set_hidden(f, false);
        }
    }

    /// Show or hide `#access-gate` for a refusal (close 4401 / 4403).
    fn sync_gate(&self, gate: Option<Denied>) {
        let el = &self.el;
        let Some(d) = gate else {
            remove_attr(&self.body, "data-gate");
            if let Some(g) = el.get("access-gate") {
                set_hidden(g, true);
            }
            return;
        };
        set_attr(&self.body, "data-gate", gate_attr(d));
        let (title, msg) = gate_text(d);
        if let Some(t) = el.get("access-gate-title") {
            set_text(t, title);
        }
        if let Some(m) = el.get("access-gate-msg") {
            set_text(m, msg);
        }
        if let Some(a) = el.get("access-gate-signin") {
            let loc = window().location();
            let next = format!("{}{}", loc.pathname().unwrap_or_default(), loc.search().unwrap_or_default());
            set_attr(a, "href", &login_href(&next));
            set_hidden(a, d != Denied::SignInRequired);
        }
        if let Some(g) = el.get("access-gate") {
            set_hidden(g, false);
        }
    }

    pub fn set_self_color(&self, color: [u8; 4]) {
        if let Some(a) = self.get("self-avatar") {
            style(a, "--peer", &css_rgba(color));
            style(a, "--peer-ink", &css_rgba(ink_for(color)));
        }
    }

    pub fn announce(&mut self, msg: &str) {
        let Some(s) = self.get("sr-status") else { return };
        // A screen reader only speaks a change, so a repeat gets a trailing no-break space.
        let text = if msg == self.last_announce { format!("{msg}\u{a0}") } else { msg.to_string() };
        set_text(s, &text);
        self.last_announce = text;
    }

    /// Reflect app state into the DOM (diffed).
    pub fn sync(&mut self, v: &View) {
        let key = (v.tool, v.rect_variant, v.arrow_variant);
        if self.last_tool != Some(key) {
            for (b, t) in &self.tool_buttons {
                set_attr(b, "aria-pressed", if *t == v.tool { "true" } else { "false" });
            }
            let variant = |g: ToolGroup| match g {
                ToolGroup::Rect => v.rect_variant,
                ToolGroup::Arrow => v.arrow_variant,
            };
            for (b, g) in &self.group_buttons {
                let t = variant(*g);
                set_attr(b, "data-tool", t.name());
                set_attr(b, "aria-label", tool_label(t));
                set_attr(b, "aria-pressed", if v.tool.group() == Some(*g) { "true" } else { "false" });
                if let Ok(Some(u)) = b.query_selector("use") {
                    set_attr(&u, "href", &format!("#i-{}", t.name()));
                }
            }
            for (b, g, t) in &self.group_items {
                set_attr(b, "aria-checked", if *t == variant(*g) { "true" } else { "false" });
            }
            set_attr(&self.body, "data-tool", v.tool.name());
            self.last_tool = Some(key);
        }
        let tf = |b: bool| if b { "true" } else { "false" };
        let (r, el) = (&mut self.reflected, &self.el);
        if changed(&mut r.tool_lock, v.tool_lock)
            && let Some(b) = el.get("tool-lock")
        {
            set_attr(b, "aria-pressed", tf(v.tool_lock));
        }
        if changed(&mut r.zoom, v.zoom)
            && let Some(z) = el.get("zoom-level")
        {
            set_text(z, &zoom_label(v.zoom));
            // Exact, for the drag outline of the shapes panel.
            set_attr(z, "data-zoom", &v.zoom.to_string());
        }
        if changed(&mut r.can_undo, v.can_undo)
            && let Some(b) = el.get("btn-undo")
        {
            set_disabled(b, !v.can_undo);
        }
        if changed(&mut r.can_redo, v.can_redo)
            && let Some(b) = el.get("btn-redo")
        {
            set_disabled(b, !v.can_redo);
        }
        if changed(&mut r.show_grid, v.show_grid)
            && let Some(b) = el.get("btn-grid")
        {
            set_attr(b, "aria-pressed", tf(v.show_grid));
        }
        if changed(&mut r.conn, v.conn)
            && let Some(c) = el.get("conn-status")
        {
            set_attr(c, "data-state", v.conn);
        }
        let pending_hidden = v.pending == 0 || v.conn == "online";
        if changed(&mut r.pending, (v.pending, pending_hidden))
            && let Some(p) = el.get("conn-pending")
        {
            set_text(p, &v.pending.to_string());
            set_hidden(p, pending_hidden);
        }
        if changed(&mut r.empty, v.element_count > 0)
            && let Some(e) = el.get("empty-state")
        {
            set_hidden(e, v.element_count > 0);
        }
        if changed(&mut r.panning, v.panning) {
            set_attr(&self.body, "data-panning", tf(v.panning));
        }
        if changed(&mut r.gate, v.gate) {
            self.sync_gate(v.gate);
        }
        if self.last_cursor != Some(v.cursor) {
            let _ = self.canvas.style().set_property("cursor", v.cursor.unwrap_or(""));
            self.last_cursor = Some(v.cursor);
        }
        self.sync_style(v);
    }

    fn sync_style(&mut self, v: &View) {
        let key = (v.style, v.mixed, v.has_selection, v.kinds.to_vec(), v.tool == Tool::Select, v.straight_disabled, v.can_reset_path, v.labelled_arrow, v.labelless);
        if self.last_style.as_ref() == Some(&key) {
            return;
        }
        self.last_style = Some(key);
        let show_panel = v.has_selection || tool_kind(v.tool).is_some();
        if let Some(p) = self.get("style-panel") {
            set_hidden(p, !show_panel);
        }
        if let Some(p) = self.get("style-panel") {
            let ctx = match v.kinds {
                [] => "shape",
                ks if ks.iter().all(|k| *k == ElementKind::Text) => "text",
                ks if ks.iter().all(|k| *k == ElementKind::Sticky) => "sticky",
                ks if ks.iter().all(|k| !matches!(k, ElementKind::Text | ElementKind::Sticky)) => "shape",
                _ => "mixed",
            };
            set_attr(p, "data-context", ctx);
        }
        let mut groups = style_groups(v.kinds, v.has_selection, v.labelled_arrow);
        groups.retain(|g| !(v.labelless && *g == "font"));
        for (g, name) in &self.groups {
            let shown = if name == "path" { v.can_reset_path } else { groups.contains(&name.as_str()) };
            set_hidden(g, !shown);
        }
        let sticky_ctx = !v.kinds.is_empty() && v.kinds.iter().all(|k| *k == ElementKind::Sticky);
        let s = &v.style;
        for sw in &self.swatches {
            if let Some(is_sticky) = sw.sticky {
                set_hidden(&sw.el, is_sticky != sticky_ctx);
            }
            let (mixed, current) = match sw.style.as_str() {
                "stroke" => (v.mixed.stroke, color_to_hex(s.stroke_color)),
                "fill" => (v.mixed.fill, color_to_hex(s.fill_color)),
                "width" => (v.mixed.width, num_value(s.stroke_width)),
                "dash" => (v.mixed.dash, dash_value(s.stroke_style).to_string()),
                "head-start" => (v.mixed.head_start, head_value(s.arrowheads.start).to_string()),
                "head-end" => (v.mixed.head_end, head_value(s.arrowheads.end).to_string()),
                "routing" => (v.mixed.routing, routing_value(s.routing).to_string()),
                "font" => (v.mixed.font, num_value(s.font_size)),
                _ => continue,
            };
            let pressed = !mixed && sw.value.eq_ignore_ascii_case(&current);
            set_attr(&sw.el, "aria-pressed", if pressed { "true" } else { "false" });
            if sw.style == "routing" && sw.value == "straight" {
                if v.straight_disabled {
                    set_attr(&sw.el, "disabled", "");
                } else {
                    remove_attr(&sw.el, "disabled");
                }
            }
        }
        for (button, start) in &self.head_buttons {
            let (mixed, head, end) = if *start {
                (v.mixed.head_start, s.arrowheads.start, "Start")
            } else {
                (v.mixed.head_end, s.arrowheads.end, "End")
            };
            let value = if mixed { "mixed" } else { head_value(head) };
            let name = format!("{end} head: {}", if mixed { "mixed" } else { head_name(head) });
            set_attr(button, "data-value", value);
            set_attr(button, "aria-label", &name);
            set_attr(button, "title", &name);
            if let Some(u) = button.query_selector("use").ok().flatten() {
                set_attr(&u, "href", &format!("#i-head-{value}"));
            }
        }
        if let Some(o) = &self.opacity {
            if v.mixed.opacity {
                set_attr(o, "data-mixed", "");
            } else if o.has_attribute("data-mixed") {
                let _ = o.remove_attribute("data-mixed");
            }
            let val = ((s.opacity * 100.0 / 10.0).round() * 10.0).to_string();
            if o.value() != val {
                o.set_value(&val);
            }
        }
    }

    /// Rebuild presence avatars when membership / names / tools change.
    pub fn sync_peers(&mut self, peers: Vec<PeerView>) {
        if self.last_peers.as_ref() == Some(&peers) {
            return;
        }
        self.last_peers = Some(peers.clone());
        let peers = &peers[..];
        let (Some(list), Some(tpl)) = (self.get("presence").cloned(), self.get("tpl-avatar").cloned()) else { return };
        list.set_inner_html("");
        const MAX: usize = 5;
        let tpl: web_sys::HtmlTemplateElement = match tpl.dyn_into() {
            Ok(t) => t,
            Err(_) => return,
        };
        let make = |p: Option<&PeerView>, overflow: usize| -> Option<Element> {
            let node = tpl.content().first_element_child()?.clone_node_with_deep(true).ok()?;
            let li: Element = node.dyn_into().ok()?;
            let btn = li.query_selector("[data-slot=\"button\"]").ok().flatten().unwrap_or_else(|| li.clone());
            let initials_el = li.query_selector("[data-slot=\"initials\"], .avatar-initials").ok().flatten();
            match p {
                Some(p) => {
                    let _ = li.set_attribute("data-client-id", &p.id.to_string());
                    let _ = li.set_attribute(
                        "style",
                        &format!("--peer: {}; --peer-ink: {}", css_rgba(p.color), css_rgba(ink_for(p.color))),
                    );
                    let label = match tool_activity(p.tool.as_deref()) {
                        Some(a) => format!("{} · {a}", p.name),
                        None => p.name.clone(),
                    };
                    let _ = btn.set_attribute("title", &format!("{label} — click to jump to their view"));
                    let _ = btn.set_attribute("aria-label", &format!("{label}. Jump to their view"));
                    if let Some(i) = &initials_el {
                        i.set_text_content(Some(&initials(&p.name)));
                    }
                }
                None => {
                    let _ = li.remove_attribute("data-client-id");
                    let _ = btn.set_attribute("data-overflow", "");
                    let _ = btn.set_attribute("title", &format!("{overflow} more"));
                    let _ = btn.set_attribute("aria-label", &format!("{overflow} more people"));
                    if let Some(i) = &initials_el {
                        i.set_text_content(Some(&format!("+{overflow}")));
                    }
                }
            }
            Some(li)
        };
        let visible = if peers.len() > MAX { MAX - 1 } else { peers.len() };
        for p in &peers[..visible] {
            if let Some(li) = make(Some(p), 0) {
                let _ = list.append_child(&li);
            }
        }
        if peers.len() > visible
            && let Some(li) = make(None, peers.len() - visible)
        {
            let _ = list.append_child(&li);
        }
        if let Some(c) = self.get("peer-count") {
            set_text(c, &peers.len().to_string());
        }
    }

    // ───────────────────────── text editor ─────────────────────────

    /// Show + focus the editor for a new session.
    pub fn open_text_editor(&mut self, edit: &TextEdit, camera: &Camera) {
        let Some(ta) = self.text_editor.clone() else { return };
        ta.set_value(&edit.text);
        let kind = match () {
            _ if edit.sections => "sections",
            _ if edit.cells => "cells",
            _ => editor_kind(edit.kind),
        };
        let _ = ta.set_attribute("data-kind", kind);
        self.editor_pos = None;
        self.position_text_editor(edit, camera);
        ta.set_hidden(false);
        let _ = ta.focus();
        if !edit.text.is_empty() {
            ta.select();
        }
        autosize_editor(&ta);
    }

    /// Keep the editor glued to the element as the camera moves. Called every frame while
    /// editing, so it does nothing unless something changed, and a camera change only moves
    /// (and, on zoom, rescales) the textarea without reading layout back. A full placement
    /// (new session, or the edit itself changed) also autosizes the text editor once; while
    /// typing the `input` listener autosizes.
    pub fn position_text_editor(&mut self, edit: &TextEdit, camera: &Camera) {
        let Some(ta) = self.text_editor.clone() else { return };
        let pos = EditorPos {
            camera: *camera,
            origin: edit.origin,
            size: edit.size,
            font_size: edit.font_size,
            rotation: edit.rotation,
            kind: edit.kind,
            color: edit.color,
            align: edit.align,
        };
        let prev = self.editor_pos.replace(pos.clone());
        let camera_only = match &prev {
            Some(p) if *p == pos => return,
            Some(p) => EditorPos { camera: *camera, ..p.clone() } == pos,
            None => false,
        };
        let (cx, cy) = self.canvas_origin();
        let p = camera.world_to_screen(edit.origin);
        let z = camera.zoom;
        let s = ta.style();
        // An arrow's label is edited at the width it wraps to, its aligned side on the box's.
        let (align_x, align_y) = edit.align;
        // A little under the wrap width: the board's estimate of the text errs wide, so it
        // breaks lines slightly sooner than the textarea would.
        let width = if edit.kind == ElementKind::Arrow { ARROW_LABEL_WRAP * 0.96 } else { edit.size.x };
        let _ = s.set_property("left", &px(cx + p.x + (edit.size.x - width) * align_x.fraction() * z));
        let _ = s.set_property("top", &px(cy + p.y));
        let old_zoom = prev.as_ref().map_or(z, |p| p.camera.zoom);
        if camera_only && old_zoom == z {
            return;
        }
        let sticky = edit.kind == ElementKind::Sticky;
        let _ = s.set_property("font-size", &px(edit.font_size * z));
        if edit.sections {
            // Raw text from the top left, unwrapped: at least the box, wider and taller as
            // the lines need (`autosize_sections`).
            let _ = ta.set_attribute("data-box-w", &(edit.size.x * z).to_string());
            let _ = ta.set_attribute("data-box-h", &(edit.size.y * z).to_string());
            for (name, value) in [("padding", "0px"), ("min-height", ""), ("box-sizing", "content-box")] {
                let _ = s.set_property(name, value);
            }
            let _ = s.set_property("white-space", "pre");
            let _ = s.set_property("text-align", "left");
            let _ = s.set_property("transform", "none");
            let _ = s.set_property("color", &self.ink_css(edit.color));
            autosize_sections(&ta);
            return;
        }
        if edit.cells {
            // One value a line, centred on the cells and unwrapped: at least the shape's
            // width, growing evenly to both sides (`autosize_cells`).
            let _ = ta.set_attribute("data-box-w", &(edit.size.x * z).to_string());
            let _ = ta.set_attribute("data-box-h", &(edit.size.y * z).to_string());
            for (name, value) in [("padding", "0px"), ("min-height", ""), ("box-sizing", "content-box")] {
                let _ = s.set_property(name, value);
            }
            let _ = s.set_property("white-space", "pre");
            let _ = s.set_property("text-align", "center");
            let _ = s.set_property("color", &self.ink_css(edit.color));
            autosize_cells(&ta);
            return;
        }
        if is_label(edit.kind) {
            // A label: a shape's is the label box's width, an arrow's its wrap width, aligned
            // as `TextEdit::align` says (`autosize_label`).
            // The renderer draws labels upright, so there's no rotation; zooming lays it out again.
            let _ = ta.set_attribute("data-box-h", &(edit.size.y * z).to_string());
            let _ = ta.set_attribute("data-anchor", &align_y.fraction().to_string());
            let _ = s.set_property("width", &px(width * z));
            let _ = s.set_property("min-height", "");
            let _ = s.set_property("padding", "0px");
            let _ = s.set_property("box-sizing", "border-box");
            // A fixed band holds one line, which scrolls rather than wraps.
            let _ = s.set_property("white-space", if edit.one_line { "pre" } else { "pre-wrap" });
            let align = match align_x {
                LabelAlign::Start => "left",
                LabelAlign::Middle => "center",
                LabelAlign::End => "right",
            };
            let _ = s.set_property("text-align", align);
            let _ = s.set_property("color", &self.ink_css(edit.color));
            autosize_label(&ta);
            return;
        }
        if sticky {
            let _ = s.set_property("width", &px(edit.size.x * z));
            let _ = s.set_property("min-height", &px(edit.size.y * z));
            let _ = s.set_property("height", &px(edit.size.y * z));
            let _ = s.set_property("padding", &px(16.0 * z));
        }
        if camera_only {
            if !sticky {
                // Scale the autosized box with the zoom instead of measuring it again.
                let k = z / old_zoom;
                for prop in ["width", "height"] {
                    if let Some(v) = s.get_property_value(prop).ok().as_deref().and_then(parse_px) {
                        let _ = s.set_property(prop, &px(v * k));
                    }
                }
            }
            return;
        }
        let _ = s.set_property("transform", &format!("rotate({}rad)", edit.rotation));
        let _ = s.set_property("text-align", "left");
        if sticky {
            let _ = s.set_property("white-space", "pre-wrap");
            let _ = s.set_property("box-sizing", "border-box");
            // Sticky text is the light ink in both themes (render::style::STICKY_TEXT).
            let _ = s.set_property("color", "var(--sticky-ink)");
        } else {
            let _ = s.set_property("padding", "0px");
            let _ = s.set_property("white-space", "pre");
            let _ = s.set_property("min-height", "");
            let _ = s.set_property("box-sizing", "content-box");
            let _ = s.set_property("color", &self.ink_css(edit.color));
            autosize(&ta, false);
        }
    }

    /// CSS color for text of `color`. Default ink follows the theme (designer: CSS --text);
    /// other palette colors take their dark variant on the dark theme, as the renderer draws them.
    fn ink_css(&self, color: Color) -> String {
        if color == xtt_doc::Color::BLACK {
            return String::new();
        }
        let dark = self.doc.document_element().and_then(|e| e.get_attribute("data-theme")).as_deref() == Some("dark");
        let theme = if dark { crate::render::Theme::Dark } else { crate::render::Theme::Light };
        css_rgba(theme.color(color).0)
    }

    pub fn close_text_editor(&mut self) {
        if let Some(ta) = &self.text_editor {
            ta.set_hidden(true);
            ta.set_value("");
        }
        self.editor_pos = None;
    }

    /// Current text + measured world size of the editor contents.
    pub fn text_editor_value(&self, camera: &Camera, kind: ElementKind) -> Option<(String, xtt_doc::Point)> {
        let ta = self.text_editor.as_ref()?;
        let z = camera.zoom;
        let (w, h) = if kind == ElementKind::Sticky {
            (ta.offset_width() as f32, ta.scroll_height() as f32)
        } else if is_label(kind) {
            (ta.offset_width() as f32, autosize_label(ta))
        } else {
            autosize(ta, false);
            (ta.scroll_width() as f32 + 2.0, ta.scroll_height() as f32)
        };
        Some((ta.value(), xtt_doc::Point { x: w / z, y: h / z }))
    }

    // ───────────────────────── context menu ─────────────────────────

    pub fn open_context_menu(&self, client_x: f32, client_y: f32, has_selection: bool, can_reset_path: bool) {
        let Some(menu) = self.get("context-menu") else { return };
        if let Ok(list) = menu.query_selector_all("[data-requires=\"selection\"]") {
            for i in 0..list.length() {
                if let Some(e) = list.get(i).and_then(|n| n.dyn_into::<Element>().ok()) {
                    set_disabled(&e, !has_selection);
                }
            }
        }
        if let Ok(Some(item)) = menu.query_selector("[data-action=\"reset-path\"]") {
            set_hidden(&item, !can_reset_path);
        }
        set_hidden(menu, false);
        // Keep on screen.
        let win = window();
        let vw = win.inner_width().ok().and_then(|v| v.as_f64()).unwrap_or(1e4) as f32;
        let vh = win.inner_height().ok().and_then(|v| v.as_f64()).unwrap_or(1e4) as f32;
        let (mw, mh) = menu
            .dyn_ref::<HtmlElement>()
            .map(|h| (h.offset_width() as f32, h.offset_height() as f32))
            .unwrap_or((200.0, 300.0));
        let x = client_x.min(vw - mw - 8.0).max(8.0);
        let y = client_y.min(vh - mh - 8.0).max(8.0);
        style(menu, "left", &format!("{x}px"));
        style(menu, "top", &format!("{y}px"));
        if let Ok(Some(first)) = menu.query_selector("button:not([disabled])")
            && let Some(h) = first.dyn_ref::<HtmlElement>()
        {
            let _ = h.focus();
        }
    }
}

/// Kinds whose text is edited as a label: shapes and arrows.
fn is_label(kind: ElementKind) -> bool {
    kind.has_label() || kind == ElementKind::Arrow
}

/// `data-kind` of the text editor while editing an element of `kind`.
fn editor_kind(kind: ElementKind) -> &'static str {
    match kind {
        ElementKind::Sticky => "sticky",
        k if is_label(k) => "label",
        _ => "text",
    }
}

/// Columns of each grid of the shapes panel.
const SHAPE_COLUMNS: usize = 5;

/// Fill `#shapes-packs` with the catalogue: per pack a heading that opens and closes a grid
/// of previews. `scripts/shapes-panel.ts` does the rest; this enables `#btn-insert`, which
/// tells it the panel is ready.
fn build_shapes_panel(doc: &Document) {
    const SVG: &str = "http://www.w3.org/2000/svg";
    let Some(packs) = doc.get_element_by_id("shapes-packs") else {
        return;
    };
    let node = |tag: &str, attrs: &[(&str, &str)]| -> Result<Element, JsValue> {
        let e = doc.create_element(tag)?;
        for (name, value) in attrs {
            e.set_attribute(name, value)?;
        }
        Ok(e)
    };
    let svg_node = |tag: &str, attrs: &[(&str, &str)]| -> Result<Element, JsValue> {
        let e = doc.create_element_ns(Some(SVG), tag)?;
        for (name, value) in attrs {
            e.set_attribute(name, value)?;
        }
        Ok(e)
    };
    let tile = |def: &'static ShapeDef| -> Result<Element, JsValue> {
        let (w, h) = (def.width.to_string(), def.height.to_string());
        let button = node(
            "button",
            &[
                ("type", "button"),
                ("class", "shape-tile"),
                ("tabindex", "-1"),
                ("data-shape", def.id),
                ("data-w", &w),
                ("data-h", &h),
                ("aria-label", def.name),
                ("title", def.name),
            ],
        )?;
        let (view, stroked, filled) = shape_icon(def);
        let svg = svg_node("svg", &[("viewBox", &view), ("aria-hidden", "true")])?;
        for (class, d) in [("shape-stroke", stroked), ("shape-fill", filled)] {
            if !d.is_empty() {
                let path = svg_node("path", &[("class", class), ("d", &d)])?;
                svg.append_child(&path)?;
            }
        }
        button.append_child(&svg)?;
        Ok(button)
    };
    let pack = |i: usize, pack: &xtt_doc::shapes::Pack| -> Result<(), JsValue> {
        let open = i == 0;
        let grid_id = format!("shapes-pack-{}", pack.id);
        let head = node(
            "button",
            &[
                ("type", "button"),
                ("class", "shapes-head"),
                ("aria-expanded", if open { "true" } else { "false" }),
                ("aria-controls", &grid_id),
            ],
        )?;
        let chevron = svg_node("svg", &[("class", "icon"), ("aria-hidden", "true")])?;
        let glyph = svg_node("use", &[("href", "#i-chevron")])?;
        chevron.append_child(&glyph)?;
        head.append_child(&chevron)?;
        let name = node("span", &[("class", "shapes-head-name")])?;
        name.set_text_content(Some(pack.name));
        head.append_child(&name)?;
        let count = node("span", &[("class", "shapes-count")])?;
        count.set_text_content(Some(&pack.shapes.len().to_string()));
        head.append_child(&count)?;
        let h3 = node("h3", &[("class", "shapes-pack")])?;
        h3.append_child(&head)?;
        packs.append_child(&h3)?;

        let grid = node(
            "div",
            &[
                ("role", "grid"),
                ("class", "shapes-grid"),
                ("id", &grid_id),
                ("aria-label", pack.name),
            ],
        )?;
        if !open {
            grid.set_attribute("hidden", "")?;
        }
        for row in pack.shapes.chunks(SHAPE_COLUMNS) {
            let line = node("div", &[("role", "row"), ("class", "shapes-row")])?;
            for def in row {
                let cell = node("div", &[("role", "gridcell")])?;
                let button = tile(def)?;
                cell.append_child(&button)?;
                line.append_child(&cell)?;
            }
            grid.append_child(&line)?;
        }
        packs.append_child(&grid)?;
        Ok(())
    };
    for (i, p) in xtt_doc::shapes::PACKS.iter().enumerate() {
        if let Err(e) = pack(i, p) {
            web_sys::console::error_1(&e);
        }
    }
    if let Some(b) = doc.get_element_by_id("btn-insert") {
        set_disabled(&b, false);
    }
}

/// Fit the text editor to its content, by its `data-kind` (the `input` listener calls this).
pub fn autosize_editor(ta: &HtmlTextAreaElement) {
    match ta.get_attribute("data-kind").as_deref() {
        Some("label") => {
            autosize_label(ta);
        }
        Some("sections") => autosize_sections(ta),
        Some("cells") => autosize_cells(ta),
        kind => autosize(ta, kind == Some("sticky")),
    }
}

/// Size the editor of a shape with sections: its box (`data-box-w`/`-h`, screen px), or as
/// much as its lines need.
fn autosize_sections(ta: &HtmlTextAreaElement) {
    autosize(ta, false);
    let s = ta.style();
    for (attr, property) in [("data-box-w", "width"), ("data-box-h", "height")] {
        let min = ta.get_attribute(attr).and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0);
        if s.get_property_value(property).ok().as_deref().and_then(parse_px).is_none_or(|v| v < min) {
            let _ = s.set_property(property, &px(min));
        }
    }
}

/// Size the editor of a shape with cells as [`autosize_sections`] does, then shift it so
/// that it stays centred on its box (`data-box-w`/`-h`).
fn autosize_cells(ta: &HtmlTextAreaElement) {
    autosize_sections(ta);
    let s = ta.style();
    let grown = |attr: &str, property: &str| {
        let min = ta.get_attribute(attr).and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0);
        s.get_property_value(property).ok().as_deref().and_then(parse_px).map_or(0.0, |v| v - min)
    };
    let (x, y) = (grown("data-box-w", "width"), grown("data-box-h", "height"));
    let _ = s.set_property("transform", &format!("translate({}, {})", px(-x / 2.0), px(-y / 2.0)));
}

/// Lay out a label editor in its box (`data-box-h`, screen px), keeping the `data-anchor`
/// side of the text (0 top, ½ middle, 1 bottom) on the box's, as the renderer places it: a
/// centred label grows evenly above and below, a top one downwards, an arrow's away from
/// its line.
/// Returns the content height in screen px.
pub fn autosize_label(ta: &HtmlTextAreaElement) -> f32 {
    let s = ta.style();
    let box_h = ta.get_attribute("data-box-h").and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0);
    let anchor = ta.get_attribute("data-anchor").and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.5);
    let _ = s.set_property("padding-top", "0px");
    let _ = s.set_property("height", "1px");
    let content = ta.scroll_height() as f32;
    let h = box_h.max(content);
    let _ = s.set_property("padding-top", &px((h - content) * anchor));
    let _ = s.set_property("height", &px(h));
    let _ = s.set_property("transform", &format!("translateY({})", px((box_h - h) * anchor)));
    content
}

/// Grow a textarea to fit its content (text: both axes; sticky: height only).
pub fn autosize(ta: &HtmlTextAreaElement, sticky: bool) {
    let s = ta.style();
    if !sticky {
        let _ = s.set_property("width", "1px");
        let w = ta.scroll_width().max(4);
        let _ = s.set_property("width", &format!("{}px", w + 2));
    }
    let _ = s.set_property("height", "1px");
    let h = ta.scroll_height();
    let _ = s.set_property("height", &format!("{h}px"));
}
