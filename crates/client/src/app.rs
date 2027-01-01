//! App glue: owns Store, Net, tools, Camera, Renderer; runs the rAF loop. OWNER: Eng 4.
//!
//! Per frame:
//!   1. net.poll()      → apply remote ops / snapshots to store, update peers
//!   2. input events    → tools → local ops → store.apply + net.send_ops (+ undo stack)
//!   3. presence        → net.set_presence when it changed (throttled inside Net)
//!   4. ui sync         → reflect tool/style/selection/peers/conn state in DOM (skipped
//!      unless a cheap UI key changed)
//!   5. if dirty        → renderer.render(Scene { source: &store, … }) (the renderer culls
//!      and keeps its content across camera-only frames)
//!
//! DOM listeners never borrow the app: they push [`AppEvent`]s into a shared queue
//! that the frame drains (focus/blur can fire synchronously inside our own calls).

use wasm_bindgen::JsValue;

/// Things that happen between frames, queued by DOM listeners.
#[derive(Clone, Debug)]
pub enum AppEvent {
    Input(crate::tools::InputEvent),
    Command(crate::tools::Command),
    SetTool(crate::tools::Tool),
    Style(xtt_doc::Field),
    /// The shapes panel opened, with the pointer at this canvas point, or not on the board.
    ShapesOpen(Option<xtt_doc::Point>),
    /// Place a library shape: centred on canvas point `at`, else on the insert point. A drop
    /// (`exact`) doesn't step aside from what is there.
    PlaceShape { id: String, at: Option<xtt_doc::Point>, exact: bool },
    /// A shape is being dragged from the panel over the board at this canvas point (`None`:
    /// no longer), so peers see the cursor move.
    ShapeDrag(Option<xtt_doc::Point>),
    /// The style panel picked a head for one end (`true`: the start) of the selected arrows.
    Head(bool, xtt_doc::Arrowhead),
    Paste(String),
    /// Text editor lost focus / Escape / ctrl+Enter.
    CommitText,
    CanvasBlur,
    JumpToPeer(xtt_doc::ClientId),
    Rename(String),
    ContextMenu { screen: xtt_doc::Point, client: xtt_doc::Point },
    Resize,
    Theme,
}

#[cfg(not(target_arch = "wasm32"))]
pub async fn run() -> Result<(), JsValue> {
    Err("xtt client only runs in the browser".into())
}

#[cfg(target_arch = "wasm32")]
pub async fn run() -> Result<(), JsValue> {
    imp::run().await
}

/// Lerp factor for remote cursor smoothing (~100 ms to converge, DESIGN.md §6).
pub fn smoothing(dt_ms: f64) -> f32 {
    (1.0 - (-dt_ms / 35.0).exp()) as f32
}

#[cfg(target_arch = "wasm32")]
mod imp {
    use super::*;
    use crate::camera::Camera;
    use crate::net::{ConnState, Denied, Net, NetEvent};
    use crate::render::{self, Overlay, RemoteCursor, Renderer, Scene};
    use crate::store::Store;
    use crate::tools::{self, Command, Ctx, InputEvent, Modifiers, PointerInfo, Tool, Tools, UiRequest};
    use crate::ui::dom::{self, PeerView, Ui, View};
    use crate::ui::{format, selection_style, straight_disabled};
    use std::cell::{Cell, RefCell};
    use std::collections::BTreeMap;
    use std::rc::Rc;
    use wasm_bindgen::JsCast;
    use wasm_bindgen::prelude::*;
    use web_sys::{Element, HtmlCanvasElement, KeyboardEvent, PointerEvent, WheelEvent};
    use xtt_doc::{ClientId, Color, Element as DocElement, ElementId, Point};
    use xtt_protocol::{Peer, Presence};

    /// While dragging, flush live ops at most every N ms (peers still see shapes grow).
    const LIVE_FLUSH_MS: f64 = 40.0;
    const NAME_FADE_MS: f64 = 3000.0;
    const TOAST_COALESCE_MS: f64 = 2000.0;

    type Queue = Rc<RefCell<Vec<AppEvent>>>;

    /// Everything `sync_ui` reflects; when unchanged, `sync_ui` is skipped.
    #[derive(Clone, Copy, PartialEq)]
    struct UiKey {
        store: u64,
        tools: tools::UiKey,
        zoom: f32,
        conn: ConnState,
        ever_online: bool,
        pending: usize,
        gate: Option<Denied>,
    }

    struct PeerState {
        peer: Peer,
        /// Smoothed cursor position actually drawn.
        shown: Option<Point>,
        last_move_ms: f64,
    }

    struct App {
        canvas: HtmlCanvasElement,
        renderer: Box<dyn Renderer>,
        store: Store,
        net: Net,
        camera: Camera,
        tools: Tools,
        /// World position of a drag from the shapes panel, which the canvas doesn't see.
        shape_drag: Option<Point>,
        overlay: Overlay,
        ui: Ui,
        peers: BTreeMap<ClientId, PeerState>,
        peers_version: u64,
        outgoing: Vec<xtt_doc::Op>,
        last_flush_ms: f64,
        last_frame_ms: f64,
        last_render_key: Option<(u64, Camera, u64, u64, bool)>,
        last_ui_key: Option<UiKey>,
        last_peers_synced: Option<u64>,
        last_presence: Presence,
        ever_online: bool,
        dark: bool,
        first_sync: bool,
        pending_toasts: Vec<String>,
        last_toast_ms: f64,
        last_selection_len: usize,
        last_dpr: f32,
        reload_shown: bool,
        /// `localStorage['xtt:debug']` set → log queued events.
        debug: bool,
        /// `localStorage['xtt:stats']` (or `xtt:debug`) set → publish renderer stats as
        /// `window.__xtt_render_stats` (JSON string) after every rendered frame.
        stats: bool,
        queue: Queue,
        /// Read by the keydown listener without borrowing the app.
        tab_stops: Rc<Cell<tools::keys::TabStops>>,
    }

    fn now() -> f64 {
        dom::window().performance().map(|p| p.now()).unwrap_or(0.0)
    }

    /// True when `localStorage[key]` is set (any value).
    fn local_flag(key: &str) -> bool {
        dom::window().local_storage().ok().flatten().and_then(|s| s.get_item(key).ok().flatten()).is_some()
    }

    fn is_dark() -> bool {
        dom::document().document_element().and_then(|e| e.get_attribute("data-theme")).as_deref() == Some("dark")
    }

    fn display_name() -> String {
        dom::window()
            .local_storage()
            .ok()
            .flatten()
            .and_then(|s| s.get_item("xtt:name").ok().flatten())
            .filter(|n| !n.trim().is_empty())
            .unwrap_or_else(|| "Anonymous".into())
    }

    pub async fn run() -> Result<(), JsValue> {
        let canvas: HtmlCanvasElement =
            dom::by_id("board").ok_or_else(|| JsValue::from_str("canvas#board not found"))?;
        let ui = Ui::new(canvas.clone());
        let renderer = match render::create(canvas.clone()).await {
            Ok(r) => r,
            Err(e) => {
                let detail = e.as_string().unwrap_or_else(|| format!("{e:?}"));
                ui.show_fatal(&format!("Could not initialise WebGPU or WebGL2: {detail}"));
                return Err(e);
            }
        };
        ui.set_backend(renderer.backend_name());

        let board_id = crate::net::resolve_board_id();
        let name = display_name();
        let net = Net::connect(&board_id, &name);
        let mut tools = Tools::new(net.client_id);
        tools.set_client(net.client_id);
        let queue: Queue = Rc::new(RefCell::new(Vec::new()));

        let app = Rc::new(RefCell::new(App {
            canvas: canvas.clone(),
            renderer,
            store: Store::default(),
            net,
            camera: Camera::default(),
            tools,
            shape_drag: None,
            overlay: Overlay::default(),
            ui,
            peers: BTreeMap::new(),
            peers_version: 0,
            outgoing: Vec::new(),
            last_flush_ms: 0.0,
            last_frame_ms: now(),
            last_render_key: None,
            last_ui_key: None,
            last_peers_synced: None,
            last_presence: Presence::default(),
            ever_online: false,
            dark: is_dark(),
            first_sync: true,
            pending_toasts: Vec::new(),
            last_toast_ms: -1e9,
            last_selection_len: 0,
            last_dpr: 0.0,
            reload_shown: false,
            debug: local_flag("xtt:debug"),
            stats: local_flag("xtt:stats") || local_flag("xtt:debug"),
            queue: queue.clone(),
            tab_stops: Default::default(),
        }));
        app.borrow_mut().resize();
        install_listeners(&app, &queue)?;
        app.borrow().ui.set_boot("ready");
        start_loop(app);
        Ok(())
    }

    // ───────────────────────── listeners ─────────────────────────

    fn push(q: &Queue, e: AppEvent) {
        q.borrow_mut().push(e);
    }

    /// Run queued events now if the app isn't already mid-frame (re-entrant events stay queued).
    fn drain_now(app: &Rc<RefCell<App>>) {
        if let Ok(mut a) = app.try_borrow_mut() {
            a.drain_events();
        }
    }

    fn mods_of(e: &web_sys::MouseEvent) -> Modifiers {
        Modifiers { shift: e.shift_key(), ctrl: e.ctrl_key(), alt: e.alt_key(), meta: e.meta_key() }
    }

    /// Canvas top-left in client coordinates, cached so input handlers don't force a layout
    /// read (`getBoundingClientRect`) per event. Refreshed by the ResizeObserver and on
    /// window resize/scroll.
    type CanvasOrigin = Rc<std::cell::Cell<Point>>;

    fn read_origin(canvas: &HtmlCanvasElement) -> Point {
        let r = canvas.get_bounding_client_rect();
        Point { x: r.left() as f32, y: r.top() as f32 }
    }

    fn to_canvas(o: &CanvasOrigin, client_x: i32, client_y: i32) -> Point {
        let o = o.get();
        Point { x: client_x as f32 - o.x, y: client_y as f32 - o.y }
    }

    fn pointer_info(o: &CanvasOrigin, e: &PointerEvent) -> PointerInfo {
        let screen = to_canvas(o, e.client_x(), e.client_y());
        PointerInfo {
            screen,
            world: screen,
            button: e.button(),
            buttons: e.buttons(),
            mods: mods_of(e),
            pressure: e.pressure(),
            time_ms: e.time_stamp(),
            pointer_id: e.pointer_id(),
            is_touch: e.pointer_type() == "touch",
        }
    }

    /// Should the global keydown handler ignore this event (typing / dialog open)?
    fn typing_target(e: &web_sys::Event) -> bool {
        let doc = dom::document();
        if doc.query_selector("dialog[open]").ok().flatten().is_some() {
            return true;
        }
        let Some(t) = e.target().and_then(|t| t.dyn_into::<Element>().ok()) else { return false };
        let tag = t.tag_name().to_ascii_lowercase();
        tag == "input" || tag == "textarea" || tag == "select" || t.closest("[contenteditable]").ok().flatten().is_some()
    }

    fn listen<E: wasm_bindgen::convert::FromWasmAbi + 'static>(
        target: &web_sys::EventTarget,
        ty: &str,
        passive: Option<bool>,
        f: impl FnMut(E) + 'static,
    ) -> Result<(), JsValue> {
        let cb = Closure::<dyn FnMut(E)>::new(f);
        match passive {
            Some(p) => {
                let opts = web_sys::AddEventListenerOptions::new();
                opts.set_passive(p);
                target.add_event_listener_with_callback_and_add_event_listener_options(
                    ty,
                    cb.as_ref().unchecked_ref(),
                    &opts,
                )?;
            }
            None => target.add_event_listener_with_callback(ty, cb.as_ref().unchecked_ref())?,
        }
        cb.forget(); // listeners live for the page lifetime
        Ok(())
    }

    fn install_listeners(app: &Rc<RefCell<App>>, q: &Queue) -> Result<(), JsValue> {
        let win = dom::window();
        let doc = dom::document();
        let canvas = app.borrow().canvas.clone();
        let cv: &web_sys::EventTarget = canvas.as_ref();
        let origin: CanvasOrigin = Rc::new(std::cell::Cell::new(read_origin(&canvas)));
        {
            let (o, c) = (origin.clone(), canvas.clone());
            listen::<web_sys::Event>(&win, "resize", None, move |_| o.set(read_origin(&c)))?;
        }
        {
            // Capture: scrolling any ancestor can move the canvas.
            let (o, c) = (origin.clone(), canvas.clone());
            let cb = Closure::<dyn FnMut(web_sys::Event)>::new(move |_: web_sys::Event| o.set(read_origin(&c)));
            let opts = web_sys::AddEventListenerOptions::new();
            opts.set_capture(true);
            opts.set_passive(true);
            win.add_event_listener_with_callback_and_add_event_listener_options("scroll", cb.as_ref().unchecked_ref(), &opts)?;
            cb.forget();
        }

        // Pointer input on the canvas.
        {
            let (q, c, o) = (q.clone(), canvas.clone(), origin.clone());
            listen::<PointerEvent>(cv, "pointerdown", None, move |e| {
                let _ = c.set_pointer_capture(e.pointer_id());
                let _ = c.focus(); // may blur the text editor → CommitText (queued first, fine)
                dom::xtt_call("closeContextMenu", &[]);
                push(&q, AppEvent::Input(InputEvent::PointerDown(pointer_info(&o, &e))));
                if e.button() == 1 {
                    e.prevent_default(); // no autoscroll
                }
            })?;
        }
        {
            let (q, o) = (q.clone(), origin.clone());
            listen::<PointerEvent>(cv, "pointermove", None, move |e| {
                push(&q, AppEvent::Input(InputEvent::PointerMove(pointer_info(&o, &e))));
            })?;
        }
        {
            let (q, o, a) = (q.clone(), origin.clone(), app.clone());
            listen::<PointerEvent>(cv, "pointerup", None, move |e| {
                push(&q, AppEvent::Input(InputEvent::PointerUp(pointer_info(&o, &e))));
                // After the browser's mousedown focus handling, so the text editor keeps focus.
                drain_now(&a);
            })?;
        }
        {
            let (q, o) = (q.clone(), origin.clone());
            listen::<PointerEvent>(cv, "pointercancel", None, move |e| {
                push(&q, AppEvent::Input(InputEvent::PointerCancel(pointer_info(&o, &e))));
            })?;
        }
        {
            let q = q.clone();
            listen::<PointerEvent>(cv, "pointerleave", None, move |_| push(&q, AppEvent::Input(InputEvent::PointerLeave)))?;
        }
        {
            let (q, c, o) = (q.clone(), canvas.clone(), origin.clone());
            listen::<WheelEvent>(cv, "wheel", Some(false), move |e| {
                e.prevent_default();
                let scale = match e.delta_mode() {
                    1 => 16.0,
                    2 => c.client_height() as f64,
                    _ => 1.0,
                };
                let screen = to_canvas(&o, e.client_x(), e.client_y());
                push(
                    &q,
                    AppEvent::Input(InputEvent::Wheel {
                        screen,
                        dx: (e.delta_x() * scale) as f32,
                        dy: (e.delta_y() * scale) as f32,
                        mods: mods_of(&e),
                    }),
                );
            })?;
        }
        {
            let (q, c) = (q.clone(), canvas.clone());
            listen::<web_sys::MouseEvent>(cv, "contextmenu", None, move |e| {
                e.prevent_default();
                let r = c.get_bounding_client_rect();
                let client = Point { x: e.client_x() as f32, y: e.client_y() as f32 };
                let screen = Point { x: client.x - r.left() as f32, y: client.y - r.top() as f32 };
                push(&q, AppEvent::ContextMenu { screen, client });
            })?;
        }
        // Safari pinch gestures: block page zoom (pinch arrives as ctrl+wheel in Chrome/Firefox).
        {
            listen::<web_sys::Event>(&doc, "gesturestart", Some(false), |e| e.prevent_default())?;
        }

        // Whether the focused element got its focus from the keyboard. Recorded as it gets it:
        // by the next key press Chromium calls a clicked button `:focus-visible` too.
        let key_focus = Rc::new(Cell::new(false));
        {
            let key_focus = key_focus.clone();
            listen::<web_sys::Event>(&doc, "focusin", None, move |e| {
                let target = e.target().and_then(|t| t.dyn_into::<Element>().ok());
                key_focus.set(target.is_some_and(|t| t.matches(":focus-visible").unwrap_or(false)));
            })?;
        }
        {
            // Clicking the button that already has focus moves no focus.
            let key_focus = key_focus.clone();
            listen::<web_sys::Event>(&doc, "pointerdown", None, move |_| key_focus.set(false))?;
        }

        {
            let q = q.clone();
            listen::<web_sys::Event>(cv, "blur", None, move |_| push(&q, AppEvent::CanvasBlur))?;
        }

        // Keyboard (window-level).
        {
            let (q, canvas) = (q.clone(), canvas.clone());
            let tab_stops = app.borrow().tab_stops.clone();
            listen::<KeyboardEvent>(&win, "keydown", None, move |e| {
                if typing_target(&e) {
                    return;
                }
                let mods = Modifiers { shift: e.shift_key(), ctrl: e.ctrl_key(), alt: e.alt_key(), meta: e.meta_key() };
                let key = e.key();
                let code = e.code();
                // Whether Tab chooses a segment or moves focus is decided from what the last
                // frame left in `tab_stops`, stepped here so that quick presses stay right.
                // A Tab from anywhere else must not reach the tools at all.
                if key == "Tab" {
                    let mut stops = tab_stops.get();
                    if !(mods.ctrl || mods.meta || mods.alt)
                        && e.target().is_some_and(|t| t.loose_eq(canvas.as_ref()))
                    {
                        let taken = stops.step(mods.shift).is_some();
                        tab_stops.set(stops);
                        if taken {
                            e.prevent_default();
                            push(&q, AppEvent::Input(InputEvent::KeyDown { key, code, mods, repeat: e.repeat() }));
                        }
                    }
                    return;
                }
                // Enter and Space press a button the keyboard focused; Enter follows a link.
                let pressed = match key.as_str() {
                    " " => "button",
                    "Enter" => "button, a[href]",
                    _ => "",
                };
                if key_focus.get()
                    && !pressed.is_empty()
                    && !(mods.ctrl || mods.meta || mods.alt)
                    && e.target()
                        .and_then(|t| t.dyn_into::<Element>().ok())
                        .is_some_and(|t| t.closest(pressed).ok().flatten().is_some())
                {
                    return;
                }
                // Decide preventDefault synchronously from the key map (the app handles it next frame).
                let handled = key == " " || key == "Escape" || tools::command_for_key(&key, &code, mods).is_some();
                if handled {
                    e.prevent_default();
                }
                push(&q, AppEvent::Input(InputEvent::KeyDown { key, code, mods, repeat: e.repeat() }));
            })?;
        }
        {
            let q = q.clone();
            listen::<KeyboardEvent>(&win, "keyup", None, move |e| {
                let mods = Modifiers { shift: e.shift_key(), ctrl: e.ctrl_key(), alt: e.alt_key(), meta: e.meta_key() };
                push(&q, AppEvent::Input(InputEvent::KeyUp { key: e.key(), code: e.code(), mods }));
            })?;
        }
        {
            let q = q.clone();
            listen::<web_sys::Event>(&win, "blur", None, move |_| push(&q, AppEvent::Input(InputEvent::Blur)))?;
        }

        // Clipboard: DOM events give synchronous system clipboard access.
        for ty in ["copy", "cut"] {
            let app = app.clone();
            let cut = ty == "cut";
            listen::<web_sys::ClipboardEvent>(&doc, ty, None, move |e| {
                if typing_target(&e) {
                    return;
                }
                let Ok(mut a) = app.try_borrow_mut() else { return };
                if a.tools.editing.is_some() {
                    return;
                }
                let Some(json) = a.tools.copy_selection(&a.store) else { return };
                if let Some(dt) = e.clipboard_data() {
                    let _ = dt.set_data("text/plain", &json);
                    e.prevent_default();
                }
                a.tools.clipboard_fallback = Some(json);
                let n = a.tools.selection.len();
                drop(a);
                if cut {
                    push(&app.borrow().queue, AppEvent::Command(Command::Delete));
                }
                dom::toast(&format!("{} {n} element{}", if cut { "Cut" } else { "Copied" }, if n == 1 { "" } else { "s" }), "success");
            })?;
        }
        {
            let q = q.clone();
            listen::<web_sys::ClipboardEvent>(&doc, "paste", None, move |e| {
                if typing_target(&e) {
                    return;
                }
                if let Some(text) = e.clipboard_data().and_then(|dt| dt.get_data("text/plain").ok()) {
                    e.prevent_default();
                    push(&q, AppEvent::Paste(text));
                }
            })?;
        }

        // Delegated clicks on the DOM shell (tools, style swatches, actions, avatars).
        {
            let q = q.clone();
            listen::<web_sys::MouseEvent>(&doc, "click", None, move |e| {
                let Some(t) = e.target().and_then(|t| t.dyn_into::<Element>().ok()) else { return };
                if let Ok(Some(b)) = t.closest("button[data-tool]") {
                    if let Some(tool) = b.get_attribute("data-tool").and_then(|n| Tool::from_name(&n)) {
                        push(&q, AppEvent::SetTool(tool));
                    }
                    return;
                }
                if let Ok(Some(b)) = t.closest("button[data-style]") {
                    if let (Some(s), Some(v)) = (b.get_attribute("data-style"), b.get_attribute("data-value")) {
                        if let Some(f) = format::style_field(&s, &v) {
                            push(&q, AppEvent::Style(f));
                        } else if let Some((start, head)) = format::head_choice(&s, &v) {
                            push(&q, AppEvent::Head(start, head));
                        }
                    }
                    return;
                }
                if let Ok(Some(b)) = t.closest("button[data-action], [role=menuitem][data-action]") {
                    if b.has_attribute("disabled") {
                        return;
                    }
                    if let Some(cmd) = b.get_attribute("data-action").and_then(|a| Command::from_action(&a)) {
                        push(&q, AppEvent::Command(cmd));
                    }
                    return;
                }
                if let Ok(Some(av)) = t.closest("#presence [data-client-id]")
                    && let Some(id) = av.get_attribute("data-client-id").and_then(|s| s.parse().ok())
                {
                    push(&q, AppEvent::JumpToPeer(id));
                }
            })?;
        }
        // Avatars are <li role=button>: Enter/Space jumps too.
        if let Some(list) = doc.get_element_by_id("presence") {
            let q = q.clone();
            listen::<KeyboardEvent>(&list, "keydown", None, move |e| {
                if e.key() != "Enter" && e.key() != " " {
                    return;
                }
                if let Some(av) = e.target().and_then(|t| t.dyn_into::<Element>().ok()).and_then(|t| t.closest("[data-client-id]").ok().flatten())
                    && let Some(id) = av.get_attribute("data-client-id").and_then(|s| s.parse().ok())
                {
                    e.prevent_default();
                    push(&q, AppEvent::JumpToPeer(id));
                }
            })?;
        }
        if let Some(op) = doc.get_element_by_id("style-opacity") {
            let q = q.clone();
            let input: web_sys::HtmlInputElement = op.clone().dyn_into()?;
            listen::<web_sys::Event>(&op, "input", None, move |_| {
                if let Some(f) = format::style_field("opacity", &input.value()) {
                    push(&q, AppEvent::Style(f));
                }
            })?;
        }

        // Text editor: commit on blur / Escape / ctrl+Enter; grow while typing.
        if let Some(ta) = app.borrow().ui.text_editor.clone() {
            let target: &web_sys::EventTarget = ta.as_ref();
            {
                let q = q.clone();
                listen::<web_sys::FocusEvent>(target, "blur", None, move |_| push(&q, AppEvent::CommitText))?;
            }
            {
                let q = q.clone();
                listen::<KeyboardEvent>(target, "keydown", None, move |e| {
                    e.stop_propagation();
                    if e.key() == "Escape" || (e.key() == "Enter" && (e.ctrl_key() || e.meta_key())) {
                        e.prevent_default();
                        push(&q, AppEvent::CommitText);
                    }
                })?;
            }
            {
                let ta2 = ta.clone();
                listen::<web_sys::Event>(target, "input", None, move |_| dom::autosize_editor(&ta2))?;
            }
        }

        // The shapes panel (scripts/shapes-panel.ts), in client coordinates.
        for ty in ["xtt:shapes-open", "xtt:place-shape", "xtt:shape-drag"] {
            let (q, o) = (q.clone(), origin.clone());
            listen::<web_sys::CustomEvent>(&win, ty, None, move |e| {
                let detail = e.detail();
                let get = |key: &str| js_sys::Reflect::get(&detail, &key.into()).ok();
                let num = |key: &str| get(key).and_then(|v| v.as_f64()).map(|v| v as f32);
                let origin = o.get();
                let at = num("x").zip(num("y")).map(|(x, y)| Point {
                    x: x - origin.x,
                    y: y - origin.y,
                });
                push(
                    &q,
                    match ty {
                        "xtt:shapes-open" => AppEvent::ShapesOpen(at),
                        "xtt:shape-drag" => AppEvent::ShapeDrag(at),
                        _ => {
                            let Some(id) = get("id").and_then(|v| v.as_string()) else {
                                return;
                            };
                            let exact = get("exact").is_some_and(|v| v.is_truthy());
                            AppEvent::PlaceShape { id, at, exact }
                        }
                    },
                );
            })?;
        }

        // Rename, theme, resize.
        {
            let q = q.clone();
            listen::<web_sys::CustomEvent>(&win, "xtt:rename", None, move |e| {
                let name = js_sys::Reflect::get(&e.detail(), &"name".into()).ok().and_then(|v| v.as_string());
                if let Some(n) = name {
                    push(&q, AppEvent::Rename(n));
                }
            })?;
        }
        {
            let app = app.clone();
            listen::<web_sys::Event>(&win, "online", None, move |_| {
                if let Ok(mut a) = app.try_borrow_mut() {
                    a.net.reconnect_now();
                }
            })?;
        }
        {
            let q = q.clone();
            listen::<web_sys::Event>(&win, "xtt:theme", None, move |_| push(&q, AppEvent::Theme))?;
        }
        {
            let (q, o, c) = (q.clone(), origin.clone(), canvas.clone());
            let cb = Closure::<dyn FnMut(js_sys::Array)>::new(move |_entries| {
                o.set(read_origin(&c));
                push(&q, AppEvent::Resize);
            });
            let ro = web_sys::ResizeObserver::new(cb.as_ref().unchecked_ref())?;
            ro.observe(&canvas);
            cb.forget();
            std::mem::forget(ro);
        }
        Ok(())
    }

    fn start_loop(app: Rc<RefCell<App>>) {
        type FrameCb = Rc<RefCell<Option<Closure<dyn FnMut(f64)>>>>;
        let f: FrameCb = Rc::new(RefCell::new(None));
        let g = f.clone();
        *g.borrow_mut() = Some(Closure::new(move |t: f64| {
            if let Ok(mut a) = app.try_borrow_mut() {
                a.frame(t);
            }
            if let Some(cb) = f.borrow().as_ref() {
                let _ = dom::window().request_animation_frame(cb.as_ref().unchecked_ref());
            }
        }));
        if let Some(cb) = g.borrow().as_ref() {
            let _ = dom::window().request_animation_frame(cb.as_ref().unchecked_ref());
        }
    }

    // ───────────────────────── frame ─────────────────────────

    impl App {
        fn resize(&mut self) {
            let win = dom::window();
            let rect = self.canvas.get_bounding_client_rect();
            let (mut w, mut h) = (rect.width() as f32, rect.height() as f32);
            if w < 1.0 || h < 1.0 {
                w = win.inner_width().ok().and_then(|v| v.as_f64()).unwrap_or(800.0) as f32;
                h = win.inner_height().ok().and_then(|v| v.as_f64()).unwrap_or(600.0) as f32;
            }
            let dpr = win.device_pixel_ratio() as f32;
            self.camera.width = w;
            self.camera.height = h;
            self.camera.dpr = dpr;
            self.last_dpr = dpr;
            self.renderer.resize(w, h, dpr);
            self.ui.invalidate_layout();
            self.last_render_key = None;
        }

        fn ctx(&mut self) -> (&mut Tools, Ctx<'_>) {
            (&mut self.tools, Ctx { store: &mut self.store, camera: &mut self.camera })
        }

        /// Process queued input and UI requests. Also called synchronously from pointer
        /// listeners so that opening the text editor (and focusing it) happens inside the
        /// user gesture: otherwise keys typed before the next frame act as tool shortcuts,
        /// and iOS only shows the keyboard for focus() during a gesture.
        fn drain_events(&mut self) {
            let events: Vec<AppEvent> = std::mem::take(&mut *self.queue.borrow_mut());
            let mut events = events.into_iter().peekable();
            while let Some(mut ev) = events.next() {
                // Merge runs of queued input that replay to the same result (a move superseded
                // by the next move of the same pointer, consecutive wheel pans/zooms): replaying
                // every queued sample makes slow gestures (a large marquee) fall further behind
                // each frame until the page freezes.
                while let (AppEvent::Input(a), Some(AppEvent::Input(b))) = (&ev, events.peek()) {
                    let Some(merged) = tools::merge_input(a, b, self.tools.can_coalesce_moves()) else { break };
                    events.next();
                    ev = AppEvent::Input(merged);
                }
                if self.debug && !matches!(ev, AppEvent::Input(InputEvent::PointerMove(_))) {
                    web_sys::console::log_1(&format!("xtt ev {ev:?} tool={:?} editing={}", self.tools.tool, self.tools.editing.is_some()).into());
                }
                // What came before a Tab is announced first, so the segment's is heard last.
                if matches!(&ev, AppEvent::Input(InputEvent::KeyDown { key, .. }) if key == "Tab") {
                    self.handle_requests();
                    self.sync_ui();
                }
                self.on_event(ev);
            }
            self.handle_requests();
            self.tab_stops.set(self.tools.tab_stops(&self.store));
        }

        fn frame(&mut self, t: f64) {
            let dt = (t - self.last_frame_ms).clamp(0.0, 250.0);
            self.last_frame_ms = t;
            let dpr = dom::window().device_pixel_ratio() as f32;
            if dpr != self.last_dpr {
                self.resize();
            }

            // 1. network
            let store_v = self.store.version;
            for ev in self.net.poll() {
                self.on_net(ev, t);
            }
            if self.store.version != store_v {
                self.tools.prune(&self.store);
            }
            if self.net.needs_reload() && !self.reload_shown {
                self.reload_shown = true;
                self.ui.show_reload();
            }

            // 2. queued input / UI events, then what is left of a release's routes
            self.drain_events();
            let (tools, mut ctx) = self.ctx();
            tools.route_queued(&mut ctx);
            tools.begin_frame();
            // The board may have moved under a still pointer.
            tools.refresh_hint(ctx.store, ctx.camera);
            // Routing and remote changes can change the number of segments.
            self.tab_stops.set(self.tools.tab_stops(&self.store));

            // Ops → network (live while dragging, throttled; immediately otherwise).
            let ops = self.tools.take_ops();
            self.outgoing.extend(ops);
            if !self.outgoing.is_empty() && (!self.tools.is_dragging() || t - self.last_flush_ms >= LIVE_FLUSH_MS) {
                let batch = tools::edit::coalesce(std::mem::take(&mut self.outgoing));
                self.net.send_ops(batch);
                self.last_flush_ms = t;
            }

            // 3. presence: compare in place, build (and clone the selection) only on change
            let cursor = self
                .shape_drag
                .or(self.tools.cursor_world())
                .map(|p| [p.x, p.y]);
            let viewport = Some(self.camera.view_rect());
            let tool = self.tools.tool.name();
            let lp = &self.last_presence;
            if lp.cursor != cursor || lp.viewport != viewport || lp.tool.as_deref() != Some(tool) || lp.selection != self.tools.selection {
                let presence = Presence { cursor, selection: self.tools.selection.clone(), viewport, tool: Some(tool.to_string()) };
                self.net.set_presence(presence.clone());
                self.last_presence = presence;
            }

            // Toasts for joins (coalesced).
            if !self.pending_toasts.is_empty() && t - self.last_toast_ms >= TOAST_COALESCE_MS {
                let names = std::mem::take(&mut self.pending_toasts);
                let msg = match names.len() {
                    1 => format!("{} joined", names[0]),
                    n => format!("{} and {} other{} joined", names[0], n - 1, if n == 2 { "" } else { "s" }),
                };
                dom::toast(&msg, "info");
                self.last_toast_ms = t;
            }

            // 4. UI
            self.sync_ui();

            // Remote cursor smoothing (keeps rendering until converged).
            let animating = self.update_cursors(t, dt);

            // 5. render when dirty
            let key = (self.store.version, self.camera, self.tools.version, self.peers_version, self.dark);
            if animating || self.last_render_key != Some(key) || self.renderer.needs_redraw() {
                self.last_render_key = Some(key);
                self.render();
            }
        }

        fn render(&mut self) {
            self.tools.fill_overlay(&self.store, &mut self.overlay);
            self.overlay.remote_selections.clear();
            self.overlay.remote_cursors.clear();
            for ps in self.peers.values() {
                let color = Color(ps.peer.color);
                for id in &ps.peer.presence.selection {
                    self.overlay.remote_selections.push((*id, color));
                }
                if let Some(w) = ps.shown {
                    let idle = self.last_frame_ms - ps.last_move_ms;
                    let name = if idle > NAME_FADE_MS { String::new() } else { ps.peer.name.clone() };
                    let mut c = color;
                    if idle > 60_000.0 {
                        c.0[3] = 102;
                    }
                    self.overlay.remote_cursors.push(RemoteCursor { world: w, color: c, name });
                }
            }
            let theme = if self.dark { render::Theme::Dark } else { render::Theme::Light };
            self.overlay.theme = theme;
            let background = theme.background();
            self.renderer.render(&Scene { camera: &self.camera, source: &self.store, overlay: &self.overlay, background });
            if self.stats {
                self.publish_stats();
            }
        }

        /// `window.__xtt_render_stats`: renderer stats plus the camera (so probes can map world
        /// to screen), the store size and the selection size.
        fn publish_stats(&self) {
            let c = &self.camera;
            let extra = format!(
                "\"camera\":{{\"x\":{},\"y\":{},\"zoom\":{}}},\"store_elements\":{},\"selected\":{}",
                c.x,
                c.y,
                c.zoom,
                self.store.live_count(),
                self.tools.selection.len()
            );
            let json = self.renderer.stats().to_json(self.renderer.backend_name(), self.last_frame_ms, &extra);
            let _ = js_sys::Reflect::set(&dom::window(), &"__xtt_render_stats".into(), &json.into());
        }

        /// Ease drawn cursor positions toward the latest presence. Returns true while moving.
        fn update_cursors(&mut self, t: f64, dt: f64) -> bool {
            let k = smoothing(dt);
            let mut moving = false;
            for ps in self.peers.values_mut() {
                let target = ps.peer.presence.cursor.map(|[x, y]| Point { x, y });
                ps.shown = match (ps.shown, target) {
                    (_, None) => None,
                    (None, Some(tg)) => Some(tg),
                    (Some(s), Some(tg)) => {
                        let d = ((tg.x - s.x).powi(2) + (tg.y - s.y).powi(2)).sqrt() * self.camera.zoom;
                        if d < 0.3 {
                            Some(tg)
                        } else {
                            moving = true;
                            Some(Point { x: s.x + (tg.x - s.x) * k, y: s.y + (tg.y - s.y) * k })
                        }
                    }
                };
                // Name pill fade / idle dimming are time-based: re-render when crossing thresholds.
                let idle = t - ps.last_move_ms;
                if ps.shown.is_some() && ((idle - NAME_FADE_MS).abs() < dt || (idle - 60_000.0).abs() < dt) {
                    moving = true;
                }
            }
            moving
        }

        fn on_net(&mut self, ev: NetEvent, t: f64) {
            match ev {
                NetEvent::Connected { client_id, color, peers } => {
                    self.ever_online = true;
                    self.tools.set_client(client_id);
                    self.ui.set_self_color(color);
                    self.peers.clear();
                    for p in peers {
                        if p.client_id != client_id {
                            self.peers.insert(p.client_id, PeerState { peer: p, shown: None, last_move_ms: t });
                        }
                    }
                    self.peers_version += 1;
                    // Re-send presence to the new connection.
                    self.last_presence = Presence::default();
                }
                NetEvent::Snapshot(els) => {
                    self.store.replace_with_snapshot(els);
                    if self.first_sync {
                        self.first_sync = false;
                        let view = self.camera.view_rect();
                        if self.store.live_count() > 0 && self.store.query(view).is_empty() {
                            tools::commands::zoom_to_fit(&self.store, &mut self.camera, None);
                        }
                    }
                }
                NetEvent::RemoteOps(ops) => {
                    self.store.apply_all_owned(ops);
                }
                NetEvent::PeerJoined(p) => {
                    self.pending_toasts.push(p.name.clone());
                    self.peers.insert(p.client_id, PeerState { peer: p, shown: None, last_move_ms: t });
                    self.peers_version += 1;
                }
                NetEvent::PeerLeft(id) => {
                    if self.peers.remove(&id).is_some() {
                        self.peers_version += 1;
                    }
                }
                NetEvent::PeerPresence { client_id, presence } => {
                    if let Some(ps) = self.peers.get_mut(&client_id) {
                        if ps.peer.presence.cursor != presence.cursor {
                            ps.last_move_ms = t;
                        }
                        ps.peer.presence = presence;
                        self.peers_version += 1;
                    }
                }
                NetEvent::PeerRenamed { client_id, name } => {
                    if let Some(ps) = self.peers.get_mut(&client_id) {
                        ps.peer.name = name;
                        self.peers_version += 1;
                    }
                }
                NetEvent::Disconnected => {
                    // Peers are rebuilt from the next Connected{peers}.
                    if !self.peers.is_empty() {
                        self.peers.clear();
                        self.peers_version += 1;
                    }
                }
                NetEvent::Error(e) => {
                    web_sys::console::warn_1(&format!("xtt net (temp XTT-89): {e}").into());
                }
                // Terminal; `sync_ui` shows the access gate from `net.denied()`.
                NetEvent::Denied(d) => {
                    web_sys::console::info_1(&format!("xtt net: access denied ({d:?})").into());
                }
            }
        }

        fn on_event(&mut self, ev: AppEvent) {
            match ev {
                AppEvent::Input(ie) => {
                    let (tools, mut ctx) = self.ctx();
                    tools.handle(ie, &mut ctx);
                }
                AppEvent::Command(cmd) => {
                    if self.tools.editing.is_some() {
                        self.commit_text();
                    }
                    let (tools, mut ctx) = self.ctx();
                    tools.exec(cmd, &mut ctx);
                    // Its button and menu item hide, so focus would be left on nothing.
                    if cmd == Command::ResetPath {
                        let _ = self.canvas.focus();
                    }
                }
                AppEvent::SetTool(tool) => {
                    if self.tools.editing.is_some() {
                        self.commit_text();
                    }
                    let (tools, mut ctx) = self.ctx();
                    tools.set_tool(tool, &mut ctx);
                }
                AppEvent::ShapesOpen(at) => {
                    let world = at.map(|p| self.camera.screen_to_world(p));
                    self.tools.open_shapes(world);
                }
                AppEvent::PlaceShape { id, at, exact } => {
                    self.shape_drag = None;
                    if self.tools.editing.is_some() {
                        self.commit_text();
                    }
                    let Some(def) = xtt_doc::shapes::get(&id) else { return };
                    let at = at.map(|p| self.camera.screen_to_world(p));
                    let (tools, mut ctx) = self.ctx();
                    tools.place_shape(def, at, exact, &mut ctx);
                    // Announced by the placement, every time: not again by `sync_ui`.
                    self.last_selection_len = self.tools.selection.len();
                    let _ = self.canvas.focus();
                }
                AppEvent::ShapeDrag(at) => {
                    self.shape_drag = at.map(|p| self.camera.screen_to_world(p))
                }
                AppEvent::Style(field) => {
                    let (tools, mut ctx) = self.ctx();
                    tools.set_style(&mut ctx, field);
                }
                AppEvent::Head(start, head) => {
                    let (tools, mut ctx) = self.ctx();
                    tools.set_head(&mut ctx, start, head);
                }
                AppEvent::Paste(text) => {
                    let (tools, mut ctx) = self.ctx();
                    tools.paste(&mut ctx, &text);
                }
                AppEvent::CommitText => self.commit_text(),
                AppEvent::CanvasBlur => self.tools.drop_chosen(),
                AppEvent::JumpToPeer(id) => {
                    if let Some(ps) = self.peers.get(&id) {
                        let target = ps.peer.presence.cursor.map(|[x, y]| Point { x, y }).or_else(|| {
                            ps.peer.presence.viewport.map(|v| Point { x: v.x + v.w / 2.0, y: v.y + v.h / 2.0 })
                        });
                        if let Some(p) = target {
                            self.camera.x = p.x - self.camera.width / 2.0 / self.camera.zoom;
                            self.camera.y = p.y - self.camera.height / 2.0 / self.camera.zoom;
                        }
                    }
                }
                AppEvent::Rename(name) => self.net.rename(&name),
                AppEvent::ContextMenu { screen, client } => {
                    let world = self.camera.screen_to_world(screen);
                    self.tools.context_select(&self.store, &self.camera, world);
                    let has_sel = !self.tools.selection.is_empty();
                    let can_reset = self.tools.can_reset_path(&self.store);
                    self.ui.open_context_menu(client.x, client.y, has_sel, can_reset);
                }
                AppEvent::Resize => self.resize(),
                AppEvent::Theme => {
                    self.dark = is_dark();
                }
            }
        }

        fn commit_text(&mut self) {
            let Some(edit) = self.tools.editing.clone() else { return };
            let (text, size) = self.ui.text_editor_value(&self.camera, edit.kind).unwrap_or_default();
            let (tools, mut ctx) = self.ctx();
            tools.commit_text(&mut ctx, &text, Some(size));
        }

        fn handle_requests(&mut self) {
            for r in self.tools.take_requests() {
                match r {
                    UiRequest::BeginTextEdit(edit) => self.ui.open_text_editor(&edit, &self.camera),
                    UiRequest::EndTextEdit => {
                        if self.tools.editing.is_none() {
                            self.ui.close_text_editor();
                            let _ = self.canvas.focus();
                        }
                    }
                    UiRequest::WriteClipboard(text) => {
                        let n = self.tools.selection.len();
                        let cb = dom::window().navigator().clipboard();
                        let _ = cb.write_text(&text);
                        dom::toast(&format!("Copied {n} element{}", if n == 1 { "" } else { "s" }), "success");
                    }
                    UiRequest::ReadClipboard => {
                        let q = self.queue.clone();
                        let fallback = self.tools.clipboard_fallback.clone();
                        let promise = dom::window().navigator().clipboard().read_text();
                        wasm_bindgen_futures::spawn_local(async move {
                            let text = wasm_bindgen_futures::JsFuture::from(promise)
                                .await
                                .ok()
                                .and_then(|v| v.as_string())
                                .filter(|s| !s.is_empty())
                                .or(fallback);
                            match text {
                                Some(t) => push(&q, AppEvent::Paste(t)),
                                None => dom::toast("Clipboard is empty or not accessible — use Ctrl/⌘+V", "info"),
                            }
                        });
                    }
                    UiRequest::ExportPng => self.export_png(),
                    UiRequest::Toast(msg) => dom::toast(&msg, "info"),
                    UiRequest::Announce(msg) => self.ui.announce(&msg),
                }
            }
            if let Some(edit) = self.tools.editing.clone() {
                self.ui.position_text_editor(&edit, &self.camera);
            }
        }

        fn export_png(&mut self) {
            let ids: Vec<ElementId> = if self.tools.selection.is_empty() {
                self.store.doc.visible_sorted().iter().map(|e| e.id).collect()
            } else {
                self.tools.selection.clone()
            };
            let els: Vec<&DocElement> = ids.iter().filter_map(|id| self.store.doc.get_live(*id)).collect();
            let Some(bounds) = render::content_bounds(&els, 24.0) else {
                dom::toast("Nothing to export", "info");
                return;
            };
            let theme = if self.dark { render::Theme::Dark } else { render::Theme::Light };
            let fut = self.renderer.export_png(&els, bounds, 2.0, theme);
            wasm_bindgen_futures::spawn_local(async move {
                match fut.await {
                    Ok(bytes) => {
                        if let Err(e) = download_png(&bytes) {
                            web_sys::console::error_1(&e);
                            dom::toast("Export failed", "error");
                        } else {
                            dom::toast("Exported PNG", "success");
                        }
                    }
                    Err(e) => dom::toast(&format!("Export failed: {e}"), "error"),
                }
            });
        }

        fn sync_ui(&mut self) {
            if self.net.state == ConnState::Online {
                self.ever_online = true;
            }
            if self.last_peers_synced != Some(self.peers_version) {
                self.last_peers_synced = Some(self.peers_version);
                let peers: Vec<PeerView> = self
                    .peers
                    .values()
                    .map(|ps| PeerView {
                        id: ps.peer.client_id,
                        name: ps.peer.name.clone(),
                        color: ps.peer.color,
                        tool: ps.peer.presence.tool.clone(),
                    })
                    .collect();
                self.ui.sync_peers(peers);
            }
            let key = UiKey {
                store: self.store.version,
                tools: self.tools.ui_key(),
                zoom: self.camera.zoom,
                conn: self.net.state,
                ever_online: self.ever_online,
                pending: self.net.pending(),
                gate: self.net.denied(),
            };
            if self.last_ui_key == Some(key) {
                return;
            }
            self.last_ui_key = Some(key);
            let sel = self.tools.selected_elements(&self.store);
            let (style, mixed) = selection_style(&sel, self.tools.style);
            // Distinct kinds (few) — not one entry per element, which grows with a big selection.
            let mut kinds: Vec<xtt_doc::ElementKind> = Vec::new();
            for e in &sel {
                if !kinds.contains(&e.kind) {
                    kinds.push(e.kind);
                }
            }
            if kinds.is_empty()
                && let Some(k) = format::tool_kind(self.tools.tool)
            {
                kinds.push(k);
            }
            let has_selection = !sel.is_empty();
            let sel_len = sel.len();
            let one_label = match sel.as_slice() {
                [one] => Some(format::element_label(one)),
                _ => None,
            };
            let element_count = self.store.live_count();
            let conn = format::conn_state_attr(self.net.state, self.ever_online);
            let view = View {
                tool: self.tools.tool,
                rect_variant: self.tools.rect_variant,
                arrow_variant: self.tools.arrow_variant,
                tool_lock: self.tools.tool_lock,
                style,
                mixed,
                straight_disabled: straight_disabled(&self.store, &sel),
                kinds: &kinds,
                has_selection,
                labelled_arrow: sel.iter().any(|e| e.kind == xtt_doc::ElementKind::Arrow && !e.text.trim().is_empty()),
                labelless: format::labelless(sel.iter().copied()),
                can_reset_path: self.tools.can_reset_path(&self.store),
                zoom: self.camera.zoom,
                can_undo: self.tools.can_undo(),
                can_redo: self.tools.editor.can_redo(),
                show_grid: self.tools.show_grid,
                conn,
                pending: self.net.pending(),
                element_count,
                cursor: self.tools.cursor(&self.store, &self.camera),
                panning: self.tools.is_panning(),
                gate: self.net.denied(),
            };
            self.ui.sync(&view);
            if sel_len != self.last_selection_len {
                self.last_selection_len = sel_len;
                let announce = match (sel_len, one_label) {
                    (0, _) => None,
                    (_, Some(label)) => Some(format!("{label} selected")),
                    (n, None) => Some(format!("{n} elements selected")),
                };
                if let Some(a) = announce {
                    self.ui.announce(&a);
                }
            }
        }
    }

    fn download_png(bytes: &[u8]) -> Result<(), JsValue> {
        let arr = js_sys::Uint8Array::from(bytes);
        let parts = js_sys::Array::of1(&arr);
        let opts = web_sys::BlobPropertyBag::new();
        opts.set_type("image/png");
        let blob = web_sys::Blob::new_with_u8_array_sequence_and_options(&parts, &opts)?;
        let url = web_sys::Url::create_object_url_with_blob(&blob)?;
        let a: web_sys::HtmlAnchorElement = dom::document().create_element("a")?.dyn_into()?;
        a.set_href(&url);
        a.set_download("xtt-board.png");
        a.click();
        web_sys::Url::revoke_object_url(&url)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smoothing_converges() {
        assert!(smoothing(16.0) > 0.3 && smoothing(16.0) < 0.5);
        assert!(smoothing(0.0) == 0.0);
    }
}
