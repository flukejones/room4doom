//! Typed map commands share one domain path for canvas input, keys, menus and headless tests.
use editor_core::{ArenaKey as _, Axis};

use super::{LineDrag, MapTab, preview};
use crate::app::action::Action;
use crate::app::commands::AppCommand;
use crate::app::project::save_prefs_now;
use crate::app::session::Session;
use crate::boundary::{SelectMode, Tool};
use crate::bsp_anim;
use crate::components::types::{SectorFill as UiSectorFill, SkillFilter, ToolKind};
use crate::dialogs::DialogRequest;
use crate::level_editor::pick3d::PickKind;
use crate::level_editor::state::{Damage, SectorFill};
use crate::render::camera3d::Projection;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum MapCommand {
    ToolClick(f32, f32, bool),
    ContextMenuOpening(f32, f32),
    ToolDragStart(f32, f32, bool),
    ToolDrag(f32, f32),
    ToolDragEnd(f32, f32),
    LineDragMove,
    LineDragExtrude,
    LineDragCancel,
    Fillet(i32, i32),
    Chamfer(i32),
    Hover(f32, f32),
    DoubleClicked(f32, f32),
    Pan(f32, f32),
    ZoomAt(f32, f32, f32),
    Orbit(f32, f32),
    OrbitStart(f32, f32),
    PickBrush,
    ProjectionSelected(bool),
    SplitLineHere,
    PasteSectorToSelected,
    Weld,
    MergeLines,
    Dissolve,
    AlignX,
    AlignY,
    DistributeX,
    DistributeY,
    Straighten,
    RotateCw,
    RotateCcw,
    MirrorH,
    MirrorV,
    AddSector,
    MergeSectors,
    UnmergeSector,
    Undo,
    Redo,
    Copy,
    Cut,
    Paste,
    Delete,
    HeightStep { raise: bool, opposite: bool },
    CycleGrid,
    ToggleOverlays,
    FlipLines,
    SplitIntersections,
    ZoomIn,
    ZoomOut,
    CancelOrClear,
    CommitOrClear,
    ResetView,
    ToolChanged(ToolKind),
    FillChanged(UiSectorFill),
    ZoomSelected(f32),
    GridSelected(i32),
    SnapToggled,
    SnapVertexToggled,
    SnapLineToggled,
    AngleSnapToggled,
    HighlightUnenclosedToggled,
    ThingsSelected(SkillFilter),
}

impl MapTab {
    /// Mutate the document for `command`; the caller applies the returned damage.
    #[expect(
        clippy::too_many_lines,
        reason = "one exhaustive mapping keeps map command behavior visible and shared with headless callers"
    )]
    #[expect(
        clippy::cast_precision_loss,
        reason = "geometry operations use floating point Doom units"
    )]
    pub(super) fn run(&mut self, session: &mut Session, command: MapCommand) -> (Damage, Action) {
        let mut action = Action::None;
        let damage = match command {
            MapCommand::ToolClick(x, y, toggle) => {
                if self.bsp_anim.is_some() {
                    bsp_anim::clear(&mut self.bsp_anim, &mut self.render);
                    Damage::Repaint
                } else {
                    let damage = self.editor.tool_click([x, y], toggle);
                    if self.editor.tool == Tool::Launch {
                        action = Action::Command(AppCommand::Launch);
                    }
                    preview::handle_pick(self, session, [x, y]);
                    damage
                }
            }
            MapCommand::ContextMenuOpening(x, y) => {
                self.editor.cursor_world = self.editor.screen_to_world([x, y]);
                Damage::None
            }
            MapCommand::ToolDragStart(x, y, toggle) => self.editor.begin_tool_drag([x, y], toggle),
            MapCommand::ToolDrag(x, y) => self.editor.drag_to([x, y]),
            MapCommand::ToolDragEnd(x, y) => {
                let damage = self.editor.end_drag([x, y]);
                if self.editor.line_drag_pending().is_some() {
                    self.line_drag = Some(LineDrag {
                        at: [x, y],
                        extrude: false,
                    });
                }
                damage
            }
            MapCommand::LineDragMove => {
                self.line_drag = None;
                self.editor.commit_pending_move()
            }
            MapCommand::LineDragExtrude => {
                self.line_drag = None;
                self.editor.commit_pending_extrude()
            }
            MapCommand::LineDragCancel => {
                self.line_drag = None;
                self.editor.cancel_pending_drag()
            }
            MapCommand::Fillet(radius, segments) => self
                .editor
                .fillet_selected(radius as f32, segments.max(1).unsigned_abs()),
            MapCommand::Chamfer(distance) => self.editor.chamfer_selected(distance as f32),
            MapCommand::Hover(x, y) => {
                let shape = self.editor.shape_hover([x, y]);
                let damage = if shape == Damage::None {
                    self.editor.hover_poly([x, y])
                } else {
                    shape
                };
                preview::handle_hover(self, session, [x, y]);
                damage
            }
            MapCommand::DoubleClicked(x, y) => {
                if matches!(self.editor.tool, Tool::Select(_)) && self.editor.map.is_some() {
                    let slot = |slot: u32| i32::try_from(slot).unwrap_or(-1);
                    if let Some(PickKind::Linedef(key)) = self
                        .editor
                        .pick_3d_select([x, y], SelectMode::Line)
                        .map(|hit| hit.kind)
                    {
                        action = Action::Dialog(DialogRequest::Wall(slot(key.slot())));
                    } else if let Some(PickKind::Sector(key)) = self
                        .editor
                        .pick_3d_select([x, y], SelectMode::Sector)
                        .map(|hit| hit.kind)
                    {
                        action = Action::Dialog(DialogRequest::Sector(slot(key.slot())));
                    }
                }
                Damage::None
            }
            MapCommand::Pan(x, y) => self.editor.pan(x, y),
            MapCommand::ZoomAt(delta, x, y) => self.editor.scroll_zoom(delta, [x, y]),
            MapCommand::Orbit(x, y) => self.editor.orbit(x, y),
            MapCommand::OrbitStart(x, y) => {
                self.editor.orbit_start([x, y]);
                Damage::None
            }
            MapCommand::PickBrush => {
                self.editor.pick_brush_from_selection();
                Damage::None
            }
            MapCommand::ProjectionSelected(perspective) => {
                self.editor.set_projection(if perspective {
                    Projection::Perspective
                } else {
                    Projection::Ortho
                })
            }
            MapCommand::SplitLineHere => {
                let at = self.editor.cursor_world;
                self.editor.split_selected_line_at(at)
            }
            MapCommand::PasteSectorToSelected | MapCommand::Paste => self.editor.paste(),
            MapCommand::Weld => self.editor.weld_selected(),
            MapCommand::MergeLines => self.editor.merge_selected_lines(),
            MapCommand::Dissolve => self.editor.dissolve_selected(),
            MapCommand::AlignX => self.editor.align_selected(Axis::X),
            MapCommand::AlignY => self.editor.align_selected(Axis::Y),
            MapCommand::DistributeX => self.editor.distribute_selected(Axis::X),
            MapCommand::DistributeY => self.editor.distribute_selected(Axis::Y),
            MapCommand::Straighten => self.editor.straighten_selected(),
            MapCommand::RotateCw => self.editor.rotate_selected_90(true),
            MapCommand::RotateCcw => self.editor.rotate_selected_90(false),
            MapCommand::MirrorH => self.editor.mirror_selected(Axis::X),
            MapCommand::MirrorV => self.editor.mirror_selected(Axis::Y),
            MapCommand::AddSector => {
                let at = self.editor.cursor_world;
                self.editor.add_sector_at(at)
            }
            MapCommand::MergeSectors => self.editor.merge_selected_sectors(),
            MapCommand::UnmergeSector => {
                let at = self.editor.cursor_world;
                self.editor.unmerge_sector(at)
            }
            MapCommand::Undo => self.editor.undo(),
            MapCommand::Redo => self.editor.redo(),
            MapCommand::Copy => self.editor.copy_selection(),
            MapCommand::Cut => self.editor.cut_selection(),
            MapCommand::Delete => self.editor.delete_selection(),
            MapCommand::HeightStep {
                raise,
                opposite,
            } => self.editor.nudge_selected_height(raise, opposite),
            MapCommand::CycleGrid => self.editor.cycle_grid(),
            MapCommand::ToggleOverlays => self.editor.toggle_overlays(),
            MapCommand::FlipLines => {
                let selected = self.editor.selected_lines();
                self.editor.flip_selected_lines(&selected)
            }
            MapCommand::SplitIntersections => self.editor.split_selected_at_intersections(),
            MapCommand::ZoomIn => self.editor.zoom_in(),
            MapCommand::ZoomOut => self.editor.zoom_out(),
            MapCommand::CancelOrClear | MapCommand::CommitOrClear => {
                let dismissed_bsp = self.bsp_anim.is_some();
                bsp_anim::clear(&mut self.bsp_anim, &mut self.render);
                let damage = if command == MapCommand::CancelOrClear {
                    if self.editor.drawing_active() {
                        self.editor.discard_gesture()
                    } else {
                        self.editor.clear_selection()
                    }
                } else {
                    self.editor
                        .cancel_gesture()
                        .combine(self.editor.clear_selection())
                };
                if dismissed_bsp {
                    damage.combine(Damage::Repaint)
                } else {
                    damage
                }
            }
            MapCommand::ResetView => self.editor.reset_view_top_down(),
            MapCommand::ToolChanged(tool) => {
                self.editor.set_tool(tool.into());
                match tool {
                    ToolKind::Select
                    | ToolKind::SelectVertex
                    | ToolKind::SelectLine
                    | ToolKind::SelectThing
                    | ToolKind::SelectSector => self.last_select = tool,
                    ToolKind::Line | ToolKind::Rect | ToolKind::Triangle | ToolKind::Ngon => {
                        self.last_shape = tool;
                    }
                    ToolKind::Thing | ToolKind::Sector | ToolKind::Launch => {}
                }
                Damage::Repaint
            }
            MapCommand::FillChanged(fill) => {
                self.editor.sector_fill = SectorFill::from(fill);
                Damage::Edited
            }
            MapCommand::ZoomSelected(level) => {
                if level <= 0. {
                    self.editor.zoom_fit()
                } else {
                    self.editor.zoom_to(level)
                }
            }
            MapCommand::GridSelected(grid) => self.editor.set_grid(grid),
            MapCommand::SnapToggled => self.editor.set_snap(!self.editor.snap),
            MapCommand::SnapVertexToggled => {
                self.editor.set_snap_to_vertex(!self.editor.snap_to_vertex);
                Damage::None
            }
            MapCommand::SnapLineToggled => {
                self.editor.set_snap_to_line(!self.editor.snap_to_line);
                Damage::None
            }
            MapCommand::AngleSnapToggled => {
                self.editor.set_angle_snap(!self.editor.angle_snap);
                Damage::None
            }
            MapCommand::HighlightUnenclosedToggled => self
                .editor
                .set_highlight_unenclosed(!self.editor.highlight_unenclosed),
            MapCommand::ThingsSelected(filter) => self.editor.set_skill_filter(filter.into()),
        };
        if matches!(
            command,
            MapCommand::SnapVertexToggled
                | MapCommand::SnapLineToggled
                | MapCommand::AngleSnapToggled
        ) {
            save_prefs_now(session, &self.editor);
        }
        (damage, action)
    }
}
