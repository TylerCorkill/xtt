//! Placing library shapes from the shapes panel (`scripts/shapes-panel.ts`): by a click or
//! Enter at the insert point, or by a drop.

use super::*;
use crate::render::frame::TextSink;
use xtt_doc::geom::{section_lines, sections_size};
use xtt_doc::shapes::{LIFELINE_HEAD, ShapeDef, head_height};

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
        let (w, h) = self.placed_size(def);
        let t = Transform { x: at.x - w / 2.0, y: at.y - h / 2.0, w, h, rotation: 0.0 };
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

    /// The entry's default size; with sections, larger where its starting text needs it in
    /// the current style.
    fn placed_size(&mut self, def: &'static ShapeDef) -> (f32, f32) {
        if def.lifeline {
            // Its head follows the font size; the line keeps its length.
            let mut e = Element::new(ElementId::new(), ElementKind::Shape);
            e.shape = def.id.into();
            (e.font_size, e.stroke_width) = (self.style.font_size, self.style.stroke_width);
            return (def.width, def.height + head_height(&e) - LIFELINE_HEAD);
        }
        if def.sections.is_none() {
            return (def.width, def.height);
        }
        let mut e = Element::new(ElementId::new(), ElementKind::Shape);
        e.shape = def.id.into();
        e.text = def.starting_text.into();
        (e.font_size, e.stroke_width) = (self.style.font_size, self.style.stroke_width);
        let need = self.sections_need(&e);
        (def.width.max(need.x), def.height.max(need.y))
    }

    /// The box that shows all of `e`'s sections, its lines measured in the board's font.
    fn sections_need(&mut self, e: &Element) -> Point {
        let fonts = self.fonts.get_or_insert_with(Default::default);
        // A table's names start past its key column.
        let lines = section_lines(e).into_iter();
        let widest = lines.map(|(l, indent)| fonts.measure(l, e.font_size) + indent).fold(0.0, f32::max);
        sections_size(e, widest)
    }

    /// Grow `id`, if it has sections, to show all of its text, its top and left staying put.
    /// It never shrinks. Returns whether it grew; call inside a transaction.
    pub(crate) fn grow_to_sections(&mut self, ctx: &mut Ctx, id: ElementId) -> bool {
        let Some(e) = ctx.store.doc.get_live(id) else { return false };
        if e.locked || e.text.is_empty() || !xtt_doc::shapes::has_sections(e) {
            return false;
        }
        let need = self.sections_need(e);
        let t = e.transform;
        let (w, h) = (t.w.abs(), t.h.abs());
        if need.x <= w && need.y <= h {
            return false;
        }
        let grown = Transform { x: t.x.min(t.x + t.w), y: t.y.min(t.y + t.h), w: w.max(need.x), h: h.max(need.y), ..t };
        self.editor.set(ctx.store, id, Field::Transform(grown));
        true
    }
}

/// What a new library shape adds to the current style: its id, and the entry's own starting
/// fill and dashes.
fn library_fields(def: &ShapeDef, fields: &mut Vec<Field>) {
    fields.push(Field::Shape(def.id.into()));
    if !def.starting_text.is_empty() {
        fields.push(Field::Text(def.starting_text.into()));
    }
    if def.starting_size > 0.0 {
        fields.retain(|f| !matches!(f, Field::FontSize(_)));
        fields.push(Field::FontSize(def.starting_size));
    }
    if def.no_fill {
        fields.retain(|f| !matches!(f, Field::FillColor(_)));
        fields.push(Field::FillColor(Color::TRANSPARENT));
    }
    if def.dashed {
        fields.retain(|f| !matches!(f, Field::StrokeStyle(_)));
        fields.push(Field::StrokeStyle(StrokeStyle::Dashed));
    }
}
