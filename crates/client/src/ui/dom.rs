//! web-sys side of the DOM contract (docs/DESIGN.md §DOM contract). Every write is
//! diffed against the last reflected value so the per-frame `sync` is cheap.

use super::format::*;
use super::Mixed;
use crate::camera::Camera;
use crate::tools::{Style, TextEdit, Tool};
use std::collections::HashMap;
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{Document, Element, HtmlCanvasElement, HtmlElement, HtmlInputElement, HtmlTextAreaElement};
use xtt_doc::{ClientId, ElementKind};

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
    pub tool_lock: bool,
    pub style: Style,
    pub mixed: Mixed,
    /// Kinds of the selected elements (or of the active drawing tool).
    pub kinds: &'a [ElementKind],
    pub has_selection: bool,
    pub zoom: f32,
    pub can_undo: bool,
    pub can_redo: bool,
    pub show_grid: bool,
    pub conn: &'static str,
    pub pending: usize,
    pub element_count: usize,
    pub cursor: Option<&'static str>,
    pub panning: bool,
}

pub struct PeerView {
    pub id: ClientId,
    pub name: String,
    pub color: [u8; 4],
    pub tool: Option<String>,
}

struct Swatch {
    el: Element,
    style: String,
    value: String,
    sticky: Option<bool>,
}

pub struct Ui {
    pub doc: Document,
    pub body: HtmlElement,
    pub canvas: HtmlCanvasElement,
    pub text_editor: Option<HtmlTextAreaElement>,
    tool_buttons: Vec<(Element, Tool)>,
    swatches: Vec<Swatch>,
    groups: Vec<(Element, String)>,
    opacity: Option<HtmlInputElement>,
    el: HashMap<&'static str, Element>,
    // diff caches
    last_tool: Option<Tool>,
    last_style: Option<(Style, Mixed, bool, Vec<ElementKind>, bool)>,
    last_cursor: Option<Option<&'static str>>,
    peers_key: String,
    editor_key: String,
    last_announce: String,
}

impl Ui {
    pub fn new(canvas: HtmlCanvasElement) -> Self {
        let doc = document();
        let body = doc.body().expect("body");
        let tool_buttons = query_all(&doc, "#toolbar [data-tool]")
            .into_iter()
            .filter_map(|e| {
                let t = Tool::from_name(&e.get_attribute("data-tool")?)?;
                Some((e, t))
            })
            .collect();
        let swatches = query_all(&doc, "#style-panel button[data-style]")
            .into_iter()
            .filter_map(|e| {
                let style = e.get_attribute("data-style")?;
                let value = e.get_attribute("data-value")?;
                let sticky = e.get_attribute("data-sticky").map(|s| s == "true");
                Some(Swatch { el: e, style, value, sticky })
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
            "notice-fallback", "fatal", "fatal-detail", "self-avatar", "tpl-avatar",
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
            swatches,
            groups,
            el,
            last_tool: None,
            last_style: None,
            last_cursor: None,
            peers_key: String::new(),
            editor_key: String::new(),
            last_announce: String::new(),
        }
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

    pub fn set_self_color(&self, color: [u8; 4]) {
        if let Some(a) = self.get("self-avatar") {
            style(a, "--peer", &css_rgba(color));
            style(a, "--peer-ink", &css_rgba(ink_for(color)));
        }
    }

    pub fn announce(&mut self, msg: &str) {
        if msg != self.last_announce
            && let Some(s) = self.get("sr-status")
        {
            set_text(s, msg);
            self.last_announce = msg.to_string();
        }
    }

    /// Reflect app state into the DOM (diffed).
    pub fn sync(&mut self, v: &View) {
        if self.last_tool != Some(v.tool) {
            for (b, t) in &self.tool_buttons {
                set_attr(b, "aria-pressed", if *t == v.tool { "true" } else { "false" });
            }
            set_attr(&self.body, "data-tool", v.tool.name());
            self.last_tool = Some(v.tool);
        }
        if let Some(b) = self.get("tool-lock") {
            set_attr(b, "aria-pressed", if v.tool_lock { "true" } else { "false" });
        }
        if let Some(z) = self.get("zoom-level") {
            set_text(z, &zoom_label(v.zoom));
        }
        if let Some(b) = self.get("btn-undo") {
            set_disabled(b, !v.can_undo);
        }
        if let Some(b) = self.get("btn-redo") {
            set_disabled(b, !v.can_redo);
        }
        if let Some(b) = self.get("btn-grid") {
            set_attr(b, "aria-pressed", if v.show_grid { "true" } else { "false" });
        }
        if let Some(c) = self.get("conn-status") {
            set_attr(c, "data-state", v.conn);
        }
        if let Some(p) = self.get("conn-pending") {
            set_text(p, &v.pending.to_string());
            set_hidden(p, v.pending == 0 || v.conn == "online");
        }
        if let Some(e) = self.get("empty-state") {
            set_hidden(e, v.element_count > 0);
        }
        set_attr(&self.body, "data-panning", if v.panning { "true" } else { "false" });
        if self.last_cursor != Some(v.cursor) {
            let _ = self.canvas.style().set_property("cursor", v.cursor.unwrap_or(""));
            self.last_cursor = Some(v.cursor);
        }
        self.sync_style(v);
    }

    fn sync_style(&mut self, v: &View) {
        let key = (v.style, v.mixed, v.has_selection, v.kinds.to_vec(), v.tool == Tool::Select);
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
        let groups = style_groups(v.kinds, v.has_selection);
        for (g, name) in &self.groups {
            set_hidden(g, !groups.contains(&name.as_str()));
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
                "font" => (v.mixed.font, num_value(s.font_size)),
                _ => continue,
            };
            let pressed = !mixed && sw.value.eq_ignore_ascii_case(&current);
            set_attr(&sw.el, "aria-pressed", if pressed { "true" } else { "false" });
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
    pub fn sync_peers(&mut self, peers: &[PeerView]) {
        let key: String = peers
            .iter()
            .map(|p| format!("{}:{}:{:?}:{:?};", p.id, p.name, p.color, p.tool))
            .collect();
        if key == self.peers_key {
            return;
        }
        self.peers_key = key;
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
        let _ = ta.set_attribute("data-kind", if edit.kind == ElementKind::Sticky { "sticky" } else { "text" });
        self.editor_key.clear();
        self.position_text_editor(edit, camera);
        ta.set_hidden(false);
        let _ = ta.focus();
        if !edit.text.is_empty() {
            ta.select();
        }
        autosize(&ta, edit.kind == ElementKind::Sticky);
    }

    /// Keep the editor glued to the element as the camera moves.
    pub fn position_text_editor(&mut self, edit: &TextEdit, camera: &Camera) {
        let Some(ta) = &self.text_editor else { return };
        let key = format!("{:?}{:?}{}{}{}", camera, edit.origin, edit.size.x, edit.size.y, edit.font_size);
        if key == self.editor_key {
            return;
        }
        self.editor_key = key;
        let rect = self.canvas.get_bounding_client_rect();
        let p = camera.world_to_screen(edit.origin);
        let z = camera.zoom;
        let s = ta.style();
        let _ = s.set_property("left", &format!("{}px", rect.left() as f32 + p.x));
        let _ = s.set_property("top", &format!("{}px", rect.top() as f32 + p.y));
        let _ = s.set_property("font-size", &format!("{}px", edit.font_size * z));
        let _ = s.set_property("transform", &format!("rotate({}rad)", edit.rotation));
        let _ = s.set_property("text-align", "left");
        if edit.kind == ElementKind::Sticky {
            let _ = s.set_property("width", &format!("{}px", edit.size.x * z));
            let _ = s.set_property("min-height", &format!("{}px", edit.size.y * z));
            let _ = s.set_property("height", &format!("{}px", edit.size.y * z));
            let _ = s.set_property("padding", &format!("{}px", 16.0 * z));
            let _ = s.set_property("white-space", "pre-wrap");
            let _ = s.set_property("box-sizing", "border-box");
            let _ = s.set_property("color", "#1e1e1e");
        } else {
            let _ = s.set_property("padding", "0px");
            let _ = s.set_property("white-space", "pre");
            let _ = s.set_property("min-height", "");
            let _ = s.set_property("box-sizing", "content-box");
            let c = edit.color.0;
            // Default ink follows the theme (designer: CSS --text); others render as stored.
            if c == xtt_doc::Color::BLACK.0 {
                let _ = s.set_property("color", "");
            } else {
                let _ = s.set_property("color", &css_rgba(c));
            }
            autosize(ta, false);
        }
    }

    pub fn close_text_editor(&mut self) {
        if let Some(ta) = &self.text_editor {
            ta.set_hidden(true);
            ta.set_value("");
        }
        self.editor_key.clear();
    }

    /// Current text + measured world size of the editor contents.
    pub fn text_editor_value(&self, camera: &Camera, kind: ElementKind) -> Option<(String, xtt_doc::Point)> {
        let ta = self.text_editor.as_ref()?;
        let z = camera.zoom;
        let (w, h) = if kind == ElementKind::Sticky {
            (ta.offset_width() as f32, ta.scroll_height() as f32)
        } else {
            autosize(ta, false);
            (ta.scroll_width() as f32 + 2.0, ta.scroll_height() as f32)
        };
        Some((ta.value(), xtt_doc::Point { x: w / z, y: h / z }))
    }

    // ───────────────────────── context menu ─────────────────────────

    pub fn open_context_menu(&self, client_x: f32, client_y: f32, has_selection: bool) {
        let Some(menu) = self.get("context-menu") else { return };
        if let Ok(list) = menu.query_selector_all("[data-requires=\"selection\"]") {
            for i in 0..list.length() {
                if let Some(e) = list.get(i).and_then(|n| n.dyn_into::<Element>().ok()) {
                    set_disabled(&e, !has_selection);
                }
            }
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
