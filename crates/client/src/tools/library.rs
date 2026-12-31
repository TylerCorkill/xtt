//! Adding library shapes from the Shapes menu (`Tool::Shape`). A stopgap until the shapes
//! panel: arming a shape and drag-to-draw go with the menu, the placement and style rules stay.

use super::*;
use xtt_doc::shapes::{self, ShapeDef};

/// A keyboard placement that would land on another element's centre moves this far.
const PLACE_STEP: f32 = 16.0;

impl Tools {
    /// Arm the shape tool with `def`: the next drag or click on the board draws it.
    pub fn arm_shape(&mut self, def: &'static ShapeDef, ctx: &mut Ctx) {
        self.library_shape = def.id;
        self.set_tool(Tool::Shape, ctx);
        self.announce(def.name);
    }

    /// Place `def` at its catalogue size in the middle of the view and select it (chosen with
    /// the keyboard). With tool lock on the shape stays armed, else the tool is Select.
    pub fn place_shape(&mut self, def: &'static ShapeDef, ctx: &mut Ctx) {
        self.library_shape = def.id;
        self.set_tool(Tool::Shape, ctx);
        let view = ctx.camera.view_rect();
        let mut at = pt(view.x + view.w / 2.0, view.y + view.h / 2.0);
        let taken = |store: &Store, p: Point| {
            let near = Rect { x: p.x - 1.0, y: p.y - 1.0, w: 2.0, h: 2.0 };
            store.query(near).iter().any(|e| dist(e.center(), p) <= 1.0)
        };
        while taken(ctx.store, at) {
            at = pt(at.x + PLACE_STEP, at.y + PLACE_STEP);
        }
        let id = ElementId::new();
        let fields = self.shape_fields(ctx.store, ElementKind::Shape, self.default_box(ElementKind::Shape, at));
        self.editor.begin();
        self.editor.create(ctx.store, id, ElementKind::Shape, fields);
        self.release(ctx, &[id]);
        self.editor.commit();
        if !self.tool_lock {
            self.tool = Tool::Select;
        }
        self.selection = vec![id];
        self.announce(format!("{} selected", def.name));
        self.touch();
    }

    /// Catalogue size of the armed shape.
    pub(crate) fn library_size(&self) -> (f32, f32) {
        shapes::get(self.library_shape).map_or((DEFAULT_SHAPE_SIZE, DEFAULT_SHAPE_SIZE), |d| (d.width, d.height))
    }

    /// Fields a new library shape adds to the current style: its id, and the entry's own
    /// starting fill and dashes.
    pub(crate) fn library_fields(&self, fields: &mut Vec<Field>) {
        let def = shapes::get(self.library_shape);
        fields.push(Field::Shape(self.library_shape.into()));
        if def.is_some_and(|d| d.no_fill) {
            fields.retain(|f| !matches!(f, Field::FillColor(_)));
            fields.push(Field::FillColor(Color::TRANSPARENT));
        }
        if def.is_some_and(|d| d.dashed) {
            fields.retain(|f| !matches!(f, Field::StrokeStyle(_)));
            fields.push(Field::StrokeStyle(StrokeStyle::Dashed));
        }
    }
}
