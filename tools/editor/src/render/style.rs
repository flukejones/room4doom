//! Canvas drawing metrics.

/// Vertex marker edge in screen pixels (DoomEd CPOINTDRAW).
pub const VERTEX_DRAW_PX: f32 = 8.0;
/// Length of the line-normal tick at line midpoints, in screen pixels.
pub const NORMAL_TICK_PX: f32 = 8.0;
/// Strong grid spacing in world units (flat alignment grid).
pub const TILE_GRID: i32 = 64;
/// Grid lines are skipped below this on-screen spacing.
pub const MIN_GRID_SPACING_PX: f32 = 4.0;
