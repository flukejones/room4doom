//! The active canvas tool and its select filter and draw shape.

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

impl Default for Tool {
    fn default() -> Self {
        Self::Select(SelectMode::All)
    }
}
