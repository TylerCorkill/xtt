//! Clipboard: elements serialize to JSON with a marker so we can recognise our own
//! payloads; any other text pastes as a new text element.

use super::geom::*;
use super::*;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use xtt_doc::{Anchors, Arrowheads, Bindings, Color, Routing};

pub const MARKER: &str = "xtt/elements";

#[derive(Serialize, Deserialize)]
struct ClipElement {
    id: ElementId,
    kind: ElementKind,
    transform: Transform,
    points: Vec<Point>,
    text: String,
    stroke_color: Color,
    fill_color: Color,
    stroke_width: f32,
    stroke_style: StrokeStyle,
    opacity: f32,
    font_size: f32,
    bindings: Bindings,
    /// Absent from clipboards copied before arrowheads existed: an end head.
    #[serde(default)]
    arrowheads: Arrowheads,
    /// The next four default the same way.
    #[serde(default)]
    routing: Routing,
    #[serde(default)]
    waypoints: Vec<Point>,
    #[serde(default)]
    anchors: Anchors,
    #[serde(default)]
    shape: String,
}

#[derive(Serialize, Deserialize)]
struct ClipPayload {
    #[serde(rename = "type")]
    ty: String,
    version: u32,
    elements: Vec<ClipElement>,
}

impl Tools {
    /// Serialize the selection (in paint order) to clipboard JSON.
    pub fn copy_selection(&self, store: &Store) -> Option<String> {
        let mut els = self.selected_elements(store);
        if els.is_empty() {
            return None;
        }
        els.sort_by(|a, b| a.z.cmp(&b.z).then(a.id.cmp(&b.id)));
        let payload = ClipPayload {
            ty: MARKER.into(),
            version: 1,
            elements: els
                .into_iter()
                .map(|e| ClipElement {
                    id: e.id,
                    kind: e.kind,
                    transform: e.transform,
                    points: e.points.clone(),
                    text: e.text.clone(),
                    stroke_color: e.stroke_color,
                    fill_color: e.fill_color,
                    stroke_width: e.stroke_width,
                    stroke_style: e.stroke_style,
                    opacity: e.opacity,
                    font_size: e.font_size,
                    bindings: e.bindings,
                    arrowheads: e.arrowheads,
                    routing: e.routing,
                    waypoints: e.waypoints.clone(),
                    anchors: e.anchors,
                    shape: e.shape.clone(),
                })
                .collect(),
        };
        serde_json::to_string(&payload).ok()
    }

    /// Paste clipboard text at the cursor (or viewport center). Our JSON → elements,
    /// anything else → a text element.
    pub fn paste(&mut self, ctx: &mut Ctx, text: &str) {
        self.flush_routes(ctx);
        let at = self.cursor_world().unwrap_or_else(|| {
            let v = ctx.camera.view_rect();
            pt(v.x + v.w / 2.0, v.y + v.h / 2.0)
        });
        if self.paste_json(ctx, text, Some(at)) {
            return;
        }
        let text = text.trim_end();
        if text.is_empty() {
            return;
        }
        let fs = self.style.font_size;
        let lines = text.lines().count().max(1) as f32;
        let longest = text.lines().map(|l| l.chars().count()).max().unwrap_or(1) as f32;
        let (w, h) = (longest * fs * 0.6, lines * fs * 1.25);
        let id = ElementId::new();
        let mut fields = self.style.fields(ElementKind::Text);
        fields.push(Field::Transform(Transform { x: at.x - w / 2.0, y: at.y - h / 2.0, w, h, rotation: 0.0 }));
        fields.push(Field::Text(text.to_string()));
        fields.push(Field::Z(xtt_doc::zindex::between(ctx.store.doc.top_z(), None)));
        self.editor.create(ctx.store, id, ElementKind::Text, fields);
        self.set_tool(Tool::Select, ctx);
        self.selection = vec![id];
        self.touch();
    }

    /// Paste our JSON payload. `at` = world point for the pasted bbox center; None =
    /// duplicate in place with a small offset. Returns false if `text` isn't ours.
    pub fn paste_json(&mut self, ctx: &mut Ctx, text: &str, at: Option<Point>) -> bool {
        self.flush_routes(ctx);
        let Ok(payload) = serde_json::from_str::<ClipPayload>(text) else { return false };
        if payload.ty != MARKER || payload.elements.is_empty() {
            return false;
        }
        let mut bounds: Option<Rect> = None;
        for e in &payload.elements {
            let mut tmp = Element::new(e.id, e.kind);
            tmp.transform = e.transform;
            let r = element_aabb(&tmp);
            bounds = Some(match bounds {
                None => r,
                Some(b) => rect_union(b, r),
            });
        }
        let b = bounds.unwrap_or_default();
        let offset = match at {
            Some(p) => pt(p.x - (b.x + b.w / 2.0), p.y - (b.y + b.h / 2.0)),
            None => pt(10.0, 10.0),
        };
        let ids: HashMap<ElementId, ElementId> = payload.elements.iter().map(|e| (e.id, ElementId::new())).collect();
        let mut z = ctx.store.doc.top_z().map(str::to_string);
        let mut new_ids = Vec::new();
        self.editor.begin();
        for e in payload.elements {
            let id = ids[&e.id];
            let nz = xtt_doc::zindex::between(z.as_deref(), None);
            z = Some(nz.clone());
            let bindings = Bindings {
                start: e.bindings.start.and_then(|s| ids.get(&s).copied()),
                end: e.bindings.end.and_then(|s| ids.get(&s).copied()),
            };
            // A pin goes with its binding.
            let anchors = Anchors {
                start: e.anchors.start.filter(|_| e.bindings.start.is_none() || bindings.start.is_some()),
                end: e.anchors.end.filter(|_| e.bindings.end.is_none() || bindings.end.is_some()),
            };
            let t = Transform { x: e.transform.x + offset.x, y: e.transform.y + offset.y, ..e.transform };
            // Bends are board positions, so they move too. Ones the server would refuse are
            // dropped, and the arrow still pastes.
            let bends = e.waypoints.iter().map(|p| pt(p.x + offset.x, p.y + offset.y)).collect();
            let valid = |field: Field, or: Field| if field.validate().is_ok() { field } else { or };
            let bends = valid(Field::Waypoints(bends), Field::Waypoints(Vec::new()));
            let fields = vec![
                Field::Transform(t),
                Field::Points(e.points),
                Field::Text(e.text),
                Field::StrokeColor(e.stroke_color),
                Field::FillColor(e.fill_color),
                Field::StrokeWidth(e.stroke_width),
                Field::StrokeStyle(e.stroke_style),
                Field::Opacity(e.opacity),
                Field::FontSize(e.font_size),
                Field::Z(nz),
                Field::Locked(false),
                Field::Bindings(bindings),
                Field::Arrowheads(e.arrowheads),
                Field::Routing(e.routing),
                bends,
                valid(Field::Anchors(anchors), Field::Anchors(Anchors::default())),
                valid(Field::Shape(e.shape), Field::Shape(String::new())),
            ];
            self.editor.create(ctx.store, id, e.kind, fields);
            new_ids.push(id);
        }
        if self.tool != Tool::Select {
            self.tool = Tool::Select;
        }
        self.selection = new_ids.clone();
        // `paste` comes straight from the app, so nothing after this routes.
        self.routes.defer();
        self.release(ctx, &new_ids);
        self.commit_release(ctx);
        self.touch();
        true
    }
}
