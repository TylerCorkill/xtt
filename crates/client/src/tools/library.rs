//! Placing library shapes from the shapes panel (`scripts/shapes-panel.ts`): by a click or
//! Enter at the insert point, or by a drop.

use super::*;
use xtt_doc::shapes::ShapeDef;

/// A placement that would land on another element's centre moves this far.
const PLACE_STEP: f32 = 16.0;

impl Tools {
    /// The shapes panel opened, with the pointer at `at` (world) on the board, or not on it.
    pub fn open_shapes(&mut self, at: Option<Point>) {
        self.insert_at = at;
    }

    /// Place `def` at its catalogue size and select it with the Select tool, as one undo step.
    /// It lands centred on `at`, or else on the insert point, or else mid-view. Unless `exact`
    /// (a drop), it steps aside while another element is centred there.
    pub fn place_shape(
        &mut self,
        def: &'static ShapeDef,
        at: Option<Point>,
        exact: bool,
        ctx: &mut Ctx,
    ) {
        self.flush_routes(ctx);
        self.set_tool(Tool::Select, ctx);
        let view = ctx.camera.view_rect();
        let mut at = at
            .or(self.insert_at)
            .unwrap_or(pt(view.x + view.w / 2.0, view.y + view.h / 2.0));
        let taken = |store: &Store, p: Point| {
            let near = Rect { x: p.x - 1.0, y: p.y - 1.0, w: 2.0, h: 2.0 };
            store.query(near).iter().any(|e| dist(e.center(), p) <= 1.0)
        };
        while !exact && taken(ctx.store, at) {
            at = pt(at.x + PLACE_STEP, at.y + PLACE_STEP);
        }
        let id = ElementId::new();
        let t = Transform { x: at.x - def.width / 2.0, y: at.y - def.height / 2.0, w: def.width, h: def.height, rotation: 0.0 };
        let mut fields = self.shape_fields(ctx.store, ElementKind::Shape, t);
        library_fields(def, &mut fields);
        self.editor.begin();
        self.editor.create(ctx.store, id, ElementKind::Shape, fields);
        self.release(ctx, &[id]);
        self.editor.commit();
        self.selection = vec![id];
        self.announce(format!("{} added", def.name));
        self.touch();
    }
}

/// What a new library shape adds to the current style: its id, and the entry's own starting
/// fill and dashes.
fn library_fields(def: &ShapeDef, fields: &mut Vec<Field>) {
    fields.push(Field::Shape(def.id.into()));
    if def.no_fill {
        fields.retain(|f| !matches!(f, Field::FillColor(_)));
        fields.push(Field::FillColor(Color::TRANSPARENT));
    }
    if def.dashed {
        fields.retain(|f| !matches!(f, Field::StrokeStyle(_)));
        fields.push(Field::StrokeStyle(StrokeStyle::Dashed));
    }
}
