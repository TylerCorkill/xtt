//! TEMPORARY debug entry (Eng 3): draws sample elements without app.rs.
//!
//! From the browser console / a test page (after `init()` of the wasm pkg):
//!   `await render_demo("canvas-id", 0)`     → static showcase of every element kind + overlay
//!   `await render_demo("canvas-id", 5000)`  → N mixed elements, animated pan/zoom (perf test)
//! Stats are written to `window.__xtt_render_stats` (JSON string) every frame and
//! `window.__xtt_export_png()` returns a Promise<Uint8Array> of a PNG export.

use super::{Overlay, RemoteCursor, Renderer, Scene, SelectionBox};
use crate::camera::Camera;
use std::cell::RefCell;
use std::rc::Rc;
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;
use xtt_doc::{Color, Element, ElementId, ElementKind, Point, StrokeStyle, Transform};
use xtt_protocol::Rect;

fn mk(kind: ElementKind, x: f32, y: f32, w: f32, h: f32) -> Element {
    let mut e = Element::new(ElementId::new(), kind);
    e.transform = Transform { x, y, w, h, rotation: 0.0 };
    e
}

pub fn showcase() -> Vec<Element> {
    let mut v = Vec::new();
    let mut r = mk(ElementKind::Rectangle, 40.0, 40.0, 180.0, 110.0);
    r.fill_color = Color([186, 225, 255, 255]);
    v.push(r);
    let mut r2 = mk(ElementKind::Rectangle, 260.0, 40.0, 180.0, 110.0);
    r2.stroke_style = StrokeStyle::Dashed;
    r2.stroke_width = 3.0;
    r2.transform.rotation = 0.15;
    v.push(r2);
    let mut e = mk(ElementKind::Ellipse, 480.0, 40.0, 180.0, 110.0);
    e.fill_color = Color([255, 201, 201, 255]);
    e.stroke_style = StrokeStyle::Dotted;
    e.stroke_width = 3.0;
    v.push(e);
    let mut d = mk(ElementKind::Diamond, 700.0, 30.0, 140.0, 130.0);
    d.fill_color = Color([200, 240, 200, 255]);
    d.stroke_width = 4.0;
    d.opacity = 0.7;
    v.push(d);
    let mut s = mk(ElementKind::Sticky, 40.0, 200.0, 200.0, 200.0);
    s.text = "Sticky note: text wraps inside the note and is centered.".into();
    v.push(s);
    let mut t = mk(ElementKind::Text, 280.0, 200.0, 260.0, 60.0);
    t.text = "Text element wrapped to its width — glyphon + Inter.".into();
    t.font_size = 22.0;
    v.push(t);
    let mut l = mk(ElementKind::Line, 280.0, 320.0, 200.0, 60.0);
    l.points = vec![Point { x: 0.0, y: 60.0 }, Point { x: 100.0, y: 0.0 }, Point { x: 200.0, y: 60.0 }];
    l.stroke_width = 3.0;
    l.stroke_style = StrokeStyle::Dashed;
    v.push(l);
    let mut a = mk(ElementKind::Arrow, 520.0, 300.0, 220.0, 100.0);
    a.points = vec![Point { x: 0.0, y: 100.0 }, Point { x: 220.0, y: 0.0 }];
    a.stroke_width = 2.5;
    a.stroke_color = Color([200, 50, 50, 255]);
    v.push(a);
    let mut f = mk(ElementKind::Freehand, 60.0, 440.0, 500.0, 120.0);
    f.points = (0..120)
        .map(|i| {
            let t = i as f32 / 119.0;
            Point { x: t * 500.0, y: 60.0 + (t * 12.0).sin() * 45.0 * (1.0 - t * 0.5) }
        })
        .collect();
    f.stroke_width = 3.0;
    f.stroke_color = Color([40, 80, 200, 255]);
    v.push(f);
    v
}

pub fn stress(n: usize) -> Vec<Element> {
    let kinds = [ElementKind::Rectangle, ElementKind::Ellipse, ElementKind::Diamond, ElementKind::Arrow, ElementKind::Freehand, ElementKind::Text, ElementKind::Sticky, ElementKind::Line];
    let cols = (n as f32).sqrt().ceil() as usize;
    (0..n)
        .map(|i| {
            let k = kinds[i % kinds.len()];
            let (x, y) = ((i % cols) as f32 * 90.0, (i / cols) as f32 * 90.0);
            let mut e = mk(k, x, y, 70.0, 60.0);
            e.fill_color = if i % 3 == 0 { Color([255, 220, 180, 255]) } else { Color::TRANSPARENT };
            e.transform.rotation = (i % 7) as f32 * 0.05;
            match k {
                ElementKind::Arrow | ElementKind::Line => e.points = vec![Point { x: 0.0, y: 60.0 }, Point { x: 70.0, y: 0.0 }],
                ElementKind::Freehand => {
                    e.points = (0..40).map(|j| Point { x: j as f32 * 1.75, y: 30.0 + (j as f32 * 0.4 + i as f32).sin() * 25.0 }).collect()
                }
                ElementKind::Text => e.text = format!("item {i}"),
                ElementKind::Sticky => e.text = format!("note {i}"),
                _ => {}
            }
            e
        })
        .collect()
}

struct DemoState {
    renderer: Box<dyn Renderer>,
    elements: Vec<Element>,
    camera: Camera,
    overlay: Overlay,
    t: f64,
    animate: bool,
}

thread_local! {
    static DEMO: RefCell<Option<Rc<RefCell<DemoState>>>> = const { RefCell::new(None) };
}

#[wasm_bindgen]
pub async fn render_demo(canvas_id: String, count: u32) -> Result<String, JsValue> {
    let win = web_sys::window().ok_or("no window")?;
    let doc = win.document().ok_or("no document")?;
    let canvas: web_sys::HtmlCanvasElement = doc.get_element_by_id(&canvas_id).ok_or("no canvas")?.dyn_into()?;
    let mut renderer = super::create(canvas.clone()).await?;
    let dpr = win.device_pixel_ratio() as f32;
    let (cw, ch) = (canvas.client_width().max(1) as f32, canvas.client_height().max(1) as f32);
    renderer.resize(cw, ch, dpr);
    let backend = renderer.backend_name();
    let elements = if count == 0 { showcase() } else { stress(count as usize) };
    let dark = doc.document_element().and_then(|h| h.get_attribute("data-theme")).as_deref() == Some("dark");
    let theme = if dark { super::Theme::Dark } else { super::Theme::Light };
    let mut overlay = Overlay { show_grid: true, theme, ..Default::default() };
    if count == 0 {
        let el = &elements[1];
        overlay.selection.push(SelectionBox {
            id: Some(el.id),
            rect: Rect { x: el.transform.x, y: el.transform.y, w: el.transform.w, h: el.transform.h },
            rotation: el.transform.rotation,
            show_handles: true,
        });
        overlay.hover = Some(elements[2].id);
        overlay.erasing.push(elements[0].id);
        overlay.selection.push(SelectionBox { id: None, rect: Rect { x: 30.0, y: 190.0, w: 520.0, h: 220.0 }, rotation: 0.0, show_handles: false });
        overlay.remote_selections.push((elements[3].id, Color([230, 100, 30, 255])));
        overlay.marquee = Some(Rect { x: 600.0, y: 420.0, w: 220.0, h: 140.0 });
        overlay.remote_cursors.push(RemoteCursor { world: Point { x: 660.0, y: 200.0 }, color: Color([156, 39, 176, 255]), name: "Alice".into() });
        overlay.remote_cursors.push(RemoteCursor { world: Point { x: 300.0, y: 520.0 }, color: Color([0, 150, 136, 255]), name: "Bob the Builder".into() });
    }
    let camera = Camera { x: 0.0, y: 0.0, zoom: 1.0, width: cw, height: ch, dpr };
    let state = Rc::new(RefCell::new(DemoState { renderer, elements, camera, overlay, t: 0.0, animate: count > 0 }));
    DEMO.with(|d| *d.borrow_mut() = Some(state.clone()));

    // export hook
    let export = Closure::<dyn FnMut() -> js_sys::Promise>::new(|| {
        wasm_bindgen_futures::future_to_promise(async {
            let st = DEMO.with(|d| d.borrow().clone()).ok_or("no demo")?;
            let fut = {
                let mut s = st.borrow_mut();
                let s = &mut *s;
                let refs: Vec<&Element> = s.elements.iter().collect();
                let b = super::content_bounds(&refs, 20.0).unwrap_or_default();
                s.renderer.export_png(&refs, b, 1.0, Color([255, 255, 255, 255]))
            };
            let png = fut.await.map_err(|e| JsValue::from_str(&e))?;
            Ok(js_sys::Uint8Array::from(&png[..]).into())
        })
    });
    js_sys::Reflect::set(&win, &"__xtt_export_png".into(), export.as_ref())?;
    export.forget();

    // rAF loop
    type RafCb = Rc<RefCell<Option<Closure<dyn FnMut(f64)>>>>;
    let cb: RafCb = Rc::new(RefCell::new(None));
    let cb2 = cb.clone();
    *cb.borrow_mut() = Some(Closure::new(move |ts: f64| {
        let mut s = state.borrow_mut();
        let s = &mut *s;
        if s.animate {
            s.t = ts / 1000.0;
            // whole board in view (all elements visible), gentle pan + zoom
            let side = (s.elements.len() as f32).sqrt().ceil() * 90.0;
            s.camera.zoom = s.camera.width.min(s.camera.height) / side * (1.0 + 0.05 * (s.t * 0.5).sin() as f32);
            s.camera.x = (s.t * 0.3).sin() as f32 * 40.0;
            s.camera.y = (s.t * 0.2).cos() as f32 * 40.0;
        }
        let refs: Vec<&Element> = s.elements.iter().collect();
        let scene = Scene { camera: &s.camera, elements: &refs, overlay: &s.overlay, background: s.overlay.theme.background() };
        s.renderer.render(&scene);
        let st = s.renderer.stats();
        let json = format!(
            "{{\"backend\":\"{}\",\"cpu_ms\":{:.3},\"avg_cpu_ms\":{:.3},\"build_ms\":{:.3},\"frames\":{},\"elements\":{},\"draw_calls\":{},\"layers\":{},\"shapes\":{},\"path_tris\":{},\"texts\":{},\"retess\":{},\"reshaped\":{},\"ts\":{:.1}}}",
            s.renderer.backend_name(), st.cpu_ms, st.avg_cpu_ms, st.build_ms, st.frames, st.elements, st.draw_calls, st.layers, st.shape_instances, st.path_triangles, st.text_items, st.retessellated, st.reshaped_text, ts
        );
        if let Some(w) = web_sys::window() {
            let _ = js_sys::Reflect::set(&w, &"__xtt_render_stats".into(), &json.into());
            if (s.animate || st.frames < 3)
                && let Some(c) = cb2.borrow().as_ref()
            {
                let _ = w.request_animation_frame(c.as_ref().unchecked_ref());
            }
        }
    }));
    win.request_animation_frame(cb.borrow().as_ref().unwrap().as_ref().unchecked_ref())?;
    std::mem::forget(cb);
    Ok(backend.to_string())
}
