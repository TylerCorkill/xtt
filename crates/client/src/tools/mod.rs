//! Tools, input handling, selection, transforms, undo/redo. OWNER: Eng 4.
//! Tool names match `data-tool` attributes in web/index.html (designer contract).

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Tool {
    #[default]
    Select,
    Hand,
    Rectangle,
    Ellipse,
    Diamond,
    Line,
    Arrow,
    Pen,
    Text,
    Sticky,
    Eraser,
}

impl Tool {
    pub const ALL: [Tool; 11] = [
        Tool::Select, Tool::Hand, Tool::Rectangle, Tool::Ellipse, Tool::Diamond,
        Tool::Line, Tool::Arrow, Tool::Pen, Tool::Text, Tool::Sticky, Tool::Eraser,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Tool::Select => "select",
            Tool::Hand => "hand",
            Tool::Rectangle => "rectangle",
            Tool::Ellipse => "ellipse",
            Tool::Diamond => "diamond",
            Tool::Line => "line",
            Tool::Arrow => "arrow",
            Tool::Pen => "pen",
            Tool::Text => "text",
            Tool::Sticky => "sticky",
            Tool::Eraser => "eraser",
        }
    }
    pub fn from_name(s: &str) -> Option<Tool> {
        Tool::ALL.into_iter().find(|t| t.name() == s)
    }
}
