//! The status bar: zoom and grid lists, snapping, display toggles, skill filter and the wall brush.

use iced::alignment::Vertical;
use iced::widget::{PickList, Row, Text, Widget as _, text};
use ui_common::Element;
use ui_common::metrics::{BAR_PADDING, CONTROL_PADDING, GAP};
use ui_common::widgets::{Button, Panel};

use super::{MapCommand, MapTab, Message, inspectors};
use crate::dialogs::asset_picker::actions::TexBrowseTarget;
use crate::level_editor::GRID_STEPS;
use crate::level_editor::state::SkillFilter;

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

pub(super) fn view(tab: &MapTab) -> Element<'_, Message> {
    let editor = &tab.editor;
    let zoom = PickList::new(
        None::<(&str, f32)>,
        ZOOM_LEVELS,
        |&(name, _): &(&str, f32)| name.to_owned(),
    )
    .on_select(|(_, level)| Message::Command(MapCommand::ZoomSelected(level)))
    .padding(CONTROL_PADDING)
    .placeholder(format!("zoom {:.2}x", editor.camera.zoom_level()));
    let grid = PickList::new(Some(editor.grid), GRID_STEPS, |grid: &i32| {
        format!("grid {grid}")
    })
    .on_select(|grid| Message::Command(MapCommand::GridSelected(grid)))
    .padding(CONTROL_PADDING);
    let snap = Row::with_children([
        Text::new("Snap").style(text::secondary).boxed(),
        Button::tool("Grid", editor.snap)
            .on_press(Message::Command(MapCommand::SnapToggled))
            .boxed(),
        Button::tool("Vertex", editor.snap_to_vertex)
            .on_press(Message::Command(MapCommand::SnapVertexToggled))
            .boxed(),
        Button::tool("Line", editor.snap_to_line)
            .on_press(Message::Command(MapCommand::SnapLineToggled))
            .boxed(),
        Button::tool("Angle", editor.angle_snap)
            .on_press(Message::Command(MapCommand::AngleSnapToggled))
            .boxed(),
    ])
    .spacing(GAP)
    .align_y(Vertical::Center);
    let skills = PickList::new(Some(editor.skill_filter), SKILLS, |filter: &SkillFilter| {
        skill_label(*filter).to_owned()
    })
    .on_select(|filter| Message::Command(MapCommand::ThingsSelected(filter)))
    .padding(CONTROL_PADDING);
    let brush = Button::new(format!(
        "brush: {}",
        editor.draw_brush.wall_tex.to_dwd_field()
    ))
    .on_press(Message::Inspector(inspectors::Message::Browse(
        TexBrowseTarget::Brush,
    )));
    Row::with_children([
        zoom.boxed(),
        grid.boxed(),
        Panel::group(snap.boxed()).boxed(),
        Button::tool("Void", editor.highlight_unenclosed)
            .on_press(Message::Command(MapCommand::HighlightUnenclosedToggled))
            .boxed(),
        Button::tool("Overlays", editor.overlays_visible)
            .on_press(Message::Command(MapCommand::ToggleOverlays))
            .boxed(),
        skills.boxed(),
        brush.boxed(),
    ])
    .spacing(GAP)
    .padding(BAR_PADDING)
    .align_y(Vertical::Center)
    .wrap()
    .boxed()
}
