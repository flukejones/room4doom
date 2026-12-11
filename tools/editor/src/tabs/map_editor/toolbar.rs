//! The tool strip: select and draw tool lists, placement tools, render type and view controls.

use iced::Length;
use iced::alignment::Vertical;
use iced::widget::{self, Column, Row, Widget as _, scrollable, text};
use ui_common::Element;
use ui_common::appearance::CanvasColors;
use ui_common::draft::number_field;
use ui_common::icons::{Icon, icon};
use ui_common::metrics::GAP;
use ui_common::widgets::{
    button, framed, label, pick_list, scrollbar, tool_button, tool_pick_list,
};

use super::{INLINE_SPACING, MapCommand, MapTab, Message as MapMessage};
use crate::app::action::Action;
use crate::app::preferences::ToolbarPositionPref;
use crate::app::session::Session;
use crate::dialogs::DialogRequest;
use crate::level_editor::state::SectorFill;
use crate::level_editor::tool::{DrawShape, SelectMode, Tool};
use crate::render::camera3d::Projection;

pub(super) const POLYGON_FIELD: widget::Id = widget::Id::new("map-polygon-sides");
const ICON_SIZE: f32 = 14.;
const VERTICAL_WIDTH: f32 = 176.;
const SELECT_TOOLS: &[(&str, Tool)] = &[
    ("Select", Tool::Select(SelectMode::All)),
    ("Select Vertex", Tool::Select(SelectMode::Vertex)),
    ("Select Line", Tool::Select(SelectMode::Line)),
    ("Select Thing", Tool::Select(SelectMode::Thing)),
    ("Select Sector", Tool::Select(SelectMode::Sector)),
];
const DRAW_TOOLS: &[(&str, Tool)] = &[
    ("Line", Tool::Draw(DrawShape::Line)),
    ("Rectangle", Tool::Draw(DrawShape::Rect)),
    ("Triangle", Tool::Draw(DrawShape::Triangle)),
    ("Polygon", Tool::Draw(DrawShape::Ngon)),
];
const PLACE_TOOLS: [(&str, Tool, Icon); 2] = [
    ("Thing", Tool::Thing, Icon::Plus),
    ("Sector", Tool::Sector, Icon::Box),
];
const FILLS: &[SectorFill] = &[SectorFill::None, SectorFill::Colour, SectorFill::Texture];

#[derive(Clone, Debug)]
pub(crate) enum Message {
    Polygon(String),
    PolygonStep(i32),
    PolygonSubmit,
    TestBsp,
}

pub(super) fn update(
    tab: &mut MapTab,
    session: &mut Session,
    colours: &CanvasColors,
    message: Message,
) -> Action {
    match message {
        Message::Polygon(text) => {
            tab.document.polygon.input(text);
            tab.set_polygon();
            Action::None
        }
        Message::PolygonStep(delta) => {
            tab.document.polygon.step(delta);
            tab.set_polygon();
            Action::None
        }
        Message::PolygonSubmit => {
            tab.document.polygon.commit();
            tab.set_polygon();
            Action::None
        }
        Message::TestBsp => {
            tab.dismiss();
            tab.commit_draft(session, colours);
            Action::Dialog(DialogRequest::BuildBsp)
        }
    }
}

fn caption(name: &str, glyph: Icon) -> Element<'_, MapMessage> {
    Row::with_children([icon(glyph, ICON_SIZE, text::default), label(name).boxed()])
        .spacing(INLINE_SPACING)
        .align_y(Vertical::Center)
        .boxed()
}

fn tool(name: &str, kind: Tool, glyph: Icon, current: Tool) -> Element<'_, MapMessage> {
    tool_button(caption(name, glyph), kind == current)
        .on_press(MapMessage::Command(MapCommand::ToolChanged(kind)))
        .boxed()
}

/// The tools of `group`, showing the active tool when it is one of them, else `last`.
fn tool_group(
    group: &'static [(&'static str, Tool)],
    last: Tool,
    current: Tool,
) -> Element<'static, MapMessage> {
    let active = group.iter().any(|&(_, kind)| kind == current);
    let shown = if active { current } else { last };
    tool_pick_list(
        group,
        group.iter().find(|&&(_, kind)| kind == shown),
        |&(name, _): &(&str, Tool)| name.to_owned(),
        |(_, kind)| MapMessage::Command(MapCommand::ToolChanged(kind)),
        active,
    )
    .boxed()
}

fn fill_label(fill: SectorFill) -> &'static str {
    match fill {
        SectorFill::None => "None",
        SectorFill::Colour => "Colour",
        SectorFill::Texture => "Texture",
    }
}

fn strip(items: Vec<Element<'_, MapMessage>>, vertical: bool) -> Element<'_, MapMessage> {
    if vertical {
        Column::with_children(items)
            .spacing(GAP)
            .width(Length::Fill)
            .boxed()
    } else {
        Row::with_children(items)
            .spacing(GAP)
            .align_y(Vertical::Center)
            .wrap()
            .boxed()
    }
}

pub(super) fn view<'a>(tab: &'a MapTab, session: &Session) -> Element<'a, MapMessage> {
    let vertical = session.prefs.toolbar_position == ToolbarPositionPref::Left;
    let current = tab.editor.tool;
    let mut edit = vec![
        label("Edit").style(text::secondary).boxed(),
        tool_group(DRAW_TOOLS, Tool::Draw(tab.last_shape), current),
    ];
    if current == Tool::Draw(DrawShape::Ngon) {
        edit.push(number_field(
            POLYGON_FIELD,
            &tab.document.polygon,
            |text| MapMessage::Toolbar(Message::Polygon(text)),
            |delta| MapMessage::Toolbar(Message::PolygonStep(delta)),
            MapMessage::Toolbar(Message::PolygonSubmit),
        ));
    }
    edit.extend(
        PLACE_TOOLS
            .iter()
            .map(|&(name, kind, glyph)| tool(name, kind, glyph, current)),
    );
    let fill = pick_list(
        FILLS,
        Some(tab.editor.sector_fill),
        |fill: &SectorFill| fill_label(*fill).to_owned(),
        |fill| MapMessage::Command(MapCommand::FillChanged(fill)),
    );
    let render = strip(vec![label("Render type").boxed(), fill.boxed()], vertical);
    let perspective = tab.editor.camera.projection() == Projection::Perspective;
    let items = vec![
        tool_group(SELECT_TOOLS, Tool::Select(tab.last_select), current),
        framed(strip(edit, vertical)).boxed(),
        tool("Test Map", Tool::Launch, Icon::PlayFilled, current),
        render,
        tool_button(label("Perspective").boxed(), perspective)
            .on_press(MapMessage::Command(MapCommand::ProjectionSelected(
                !perspective,
            )))
            .boxed(),
        button("Reset View")
            .on_press(MapMessage::Command(MapCommand::ResetView))
            .boxed(),
        button("Test BSP")
            .on_press(MapMessage::Toolbar(Message::TestBsp))
            .boxed(),
    ];
    let strip = strip(items, vertical);
    if vertical {
        scrollable(strip)
            .direction(scrollbar())
            .width(VERTICAL_WIDTH)
            .height(Length::Fill)
            .boxed()
    } else {
        strip
    }
}
