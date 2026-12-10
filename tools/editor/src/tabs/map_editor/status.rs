//! The status bar: zoom and grid lists, snapping, display toggles, skill filter and the wall brush.

use iced::alignment::Vertical;
use iced::widget::{Row, Widget as _, text};
use ui_common::Element;
use ui_common::metrics::GAP;
use ui_common::widgets::{button, framed, label, pick_list, tool_button};

use super::{MapCommand, MapTab, Message, inspectors};
use crate::components::types::SkillFilter;
use crate::dialogs::asset_picker::actions::TexBrowseTarget;
use crate::level_editor::GRID_STEPS;

/// Zoom presets; zero frames the whole map.
const ZOOM_LEVELS: [(&str, f32); 7] = [
    ("Fit map", 0.),
    ("25%", 0.25),
    ("50%", 0.5),
    ("100%", 1.),
    ("200%", 2.),
    ("400%", 4.),
    ("800%", 8.),
];
const SKILLS: &[SkillFilter] = &[
    SkillFilter::All,
    SkillFilter::Easy,
    SkillFilter::Normal,
    SkillFilter::Hard,
];

fn skill_label(filter: SkillFilter) -> &'static str {
    match filter {
        SkillFilter::All => "All skills",
        SkillFilter::Easy => "Easy",
        SkillFilter::Normal => "Normal",
        SkillFilter::Hard => "Hard",
    }
}

fn toggle(name: &str, on: bool, command: MapCommand) -> Element<'_, Message> {
    tool_button(label(name).boxed(), on)
        .on_press(Message::Command(command))
        .boxed()
}

pub(super) fn view(tab: &MapTab) -> Element<'_, Message> {
    let editor = &tab.editor;
    let zoom = pick_list(
        ZOOM_LEVELS,
        None::<(&str, f32)>,
        |&(name, _): &(&str, f32)| name.to_owned(),
        |(_, level)| Message::Command(MapCommand::ZoomSelected(level)),
    )
    .placeholder(format!("zoom {:.2}x", editor.camera.zoom_level()));
    let grid = pick_list(
        GRID_STEPS,
        Some(editor.grid),
        |grid: &i32| format!("grid {grid}"),
        |grid| Message::Command(MapCommand::GridSelected(grid)),
    );
    let snap = Row::with_children([
        label("Snap").style(text::secondary).boxed(),
        toggle("Grid", editor.snap, MapCommand::SnapToggled),
        toggle(
            "Vertex",
            editor.snap_to_vertex,
            MapCommand::SnapVertexToggled,
        ),
        toggle("Line", editor.snap_to_line, MapCommand::SnapLineToggled),
        toggle("Angle", editor.angle_snap, MapCommand::AngleSnapToggled),
    ])
    .spacing(GAP)
    .align_y(Vertical::Center);
    let skills = pick_list(
        SKILLS,
        Some(SkillFilter::from(editor.skill_filter)),
        |filter: &SkillFilter| skill_label(*filter).to_owned(),
        |filter| Message::Command(MapCommand::ThingsSelected(filter)),
    );
    let brush = button(format!(
        "brush: {}",
        editor.draw_brush.wall_tex.to_dwd_field()
    ))
    .on_press(Message::Inspector(inspectors::Message::Browse(
        TexBrowseTarget::Brush,
    )));
    Row::with_children([
        zoom.boxed(),
        grid.boxed(),
        framed(snap.boxed()).boxed(),
        toggle(
            "Void",
            editor.highlight_unenclosed,
            MapCommand::HighlightUnenclosedToggled,
        ),
        toggle(
            "Overlays",
            editor.overlays_visible,
            MapCommand::ToggleOverlays,
        ),
        skills.boxed(),
        brush.boxed(),
    ])
    .spacing(GAP)
    .padding([GAP / 2., GAP])
    .align_y(Vertical::Center)
    .wrap()
    .boxed()
}
