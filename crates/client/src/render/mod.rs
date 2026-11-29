//! Rendering. OWNER: Eng 3.
//!
//! Contract: the app builds a [`Scene`] each dirty frame and calls
//! [`Renderer::render`]. The renderer never mutates app state. The trait keeps
//! the backend swappable (wgpu WebGPU primary, wgpu WebGL2 fallback).

use crate::camera::Camera;
use xtt_doc::{Color, Element, ElementId, Point};
use xtt_protocol::Rect;

/// Transient, non-document visuals drawn above elements.
#[derive(Clone, Debug, Default)]
pub struct Overlay {
    /// Local selection: bounding boxes with handles.
    pub selection: Vec<SelectionBox>,
    /// Marquee drag rectangle (world space).
    pub marquee: Option<Rect>,
    /// Element being drawn right now (not yet committed), rendered like a normal element.
    pub preview: Option<Element>,
    /// Hovered element outline.
    pub hover: Option<ElementId>,
    pub remote_cursors: Vec<RemoteCursor>,
    /// Elements selected by peers, outlined in the peer's color.
    pub remote_selections: Vec<(ElementId, Color)>,
    /// Element currently being text-edited via the DOM overlay (renderer should skip its text).
    pub editing_text: Option<ElementId>,
    pub show_grid: bool,
}

#[derive(Clone, Debug)]
pub struct SelectionBox {
    pub id: Option<ElementId>, // None = group box around a multi-selection
    pub rect: Rect,
    pub rotation: f32,
    pub show_handles: bool,
}

#[derive(Clone, Debug)]
pub struct RemoteCursor {
    pub world: Point,
    pub color: Color,
    pub name: String,
}

pub struct Scene<'a> {
    pub camera: &'a Camera,
    /// Visible elements already culled and in paint order.
    pub elements: &'a [&'a Element],
    pub overlay: &'a Overlay,
    pub background: Color,
}

pub trait Renderer {
    fn resize(&mut self, width_css: f32, height_css: f32, dpr: f32);
    fn render(&mut self, scene: &Scene);
    /// Which backend actually initialized, e.g. "webgpu" or "webgl2" (shown in debug UI).
    fn backend_name(&self) -> &'static str;
}

// TODO(eng3): pub async fn create(canvas: web_sys::HtmlCanvasElement) -> Result<Box<dyn Renderer>, JsValue>
