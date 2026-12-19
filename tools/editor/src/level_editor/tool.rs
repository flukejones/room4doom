//! The active canvas tool and its select filter and draw shape.

use std::fmt;

/// Draw-tool shape. `Line` = freeform chain; others = two-click. N-gon sides in `ngon_sides`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DrawShape {
    #[default]
    Line,
    Rect,
    Triangle,
    Ngon,
}

/// Select-tool filter. `All` = full priority order; others restrict to one kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SelectMode {
    #[default]
    All,
    Vertex,
    Line,
    Thing,
    Sector,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    Select(SelectMode),
    /// Line/shape draw; closed shape or chain derives a sector.
    Draw(DrawShape),
    Thing,
    Sector,
    Launch,
}

impl Tool {
    pub const SELECT: [Self; 5] = [
        Self::Select(SelectMode::All),
        Self::Select(SelectMode::Vertex),
        Self::Select(SelectMode::Line),
        Self::Select(SelectMode::Thing),
        Self::Select(SelectMode::Sector),
    ];
    pub const DRAW: [Self; 4] = [
        Self::Draw(DrawShape::Line),
        Self::Draw(DrawShape::Rect),
        Self::Draw(DrawShape::Triangle),
        Self::Draw(DrawShape::Ngon),
    ];
}

impl Default for Tool {
    fn default() -> Self {
        Self::Select(SelectMode::All)
    }
}

impl fmt::Display for Tool {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Select(SelectMode::All) => "Select",
            Self::Select(SelectMode::Vertex) => "Select Vertex",
            Self::Select(SelectMode::Line) => "Select Line",
            Self::Select(SelectMode::Thing) => "Select Thing",
            Self::Select(SelectMode::Sector) => "Select Sector",
            Self::Draw(DrawShape::Line) => "Line",
            Self::Draw(DrawShape::Rect) => "Rectangle",
            Self::Draw(DrawShape::Triangle) => "Triangle",
            Self::Draw(DrawShape::Ngon) => "Polygon",
            Self::Thing => "Thing",
            Self::Sector => "Sector",
            Self::Launch => "Test Map",
        })
    }
}
