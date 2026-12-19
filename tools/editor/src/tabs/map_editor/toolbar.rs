//! The tool strip: select and draw tool lists, placement tools, render type and view controls.

use iced::alignment::Vertical;
use iced::widget::{self, Column, PickList, Row, Scrollable, Text, Widget as _, pick_list, text};
use iced::{Border, Length, Theme};
use ui_common::Element;
use ui_common::appearance::CanvasColors;
use ui_common::draft::number_field;
use ui_common::metrics::{ACTIVE_TOOL_BORDER, CONTROL_PADDING, GAP, SCROLLBAR_SPACING};
use ui_common::widgets::{Button, Icon, Panel};

use super::{MapCommand, MapTab, Message as MapMessage};
use crate::app::action::Action;
use crate::app::preferences::ToolbarPositionPref;
use crate::app::session::Session;
use crate::dialogs::DialogRequest;
use crate::level_editor::state::SectorFill;
use crate::level_editor::tool::{DrawShape, SelectMode, Tool};
use crate::render::camera3d::Projection;

pub(super) const POLYGON_FIELD: widget::Id = widget::Id::new("map-polygon-sides");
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

fn active_group(theme: &Theme, status: pick_list::Status) -> pick_list::Style {
    let style = pick_list::default(theme, status);
    pick_list::Style {
        border: Border {
            color: theme.palette().primary.strong.color,
            width: ACTIVE_TOOL_BORDER,
            ..style.border
        },
        ..style
    }
}

/// The tools of `group`, showing the active tool when it is one of them, else `last`; bordered while it holds the active tool.
fn tool_group(
    group: &'static [(&'static str, Tool)],
    last: Tool,
    current: Tool,
) -> Element<'static, MapMessage> {
    let active = group.iter().any(|&(_, kind)| kind == current);
    let shown = if active { current } else { last };
    let list = PickList::new(
        group.iter().find(|&&(_, kind)| kind == shown),
        group,
        |&(name, _): &(&str, Tool)| name.to_owned(),
    )
    .on_select(|(_, kind)| MapMessage::Command(MapCommand::ToolChanged(kind)))
    .padding(CONTROL_PADDING);
    if active {
        list.style(active_group).boxed()
    } else {
        list.boxed()
    }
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
        Text::new("Edit").style(text::secondary).boxed(),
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
    edit.extend(PLACE_TOOLS.iter().map(|&(name, kind, glyph)| {
        Button::tool(name, kind == current)
            .icon(glyph)
            .on_press(MapMessage::Command(MapCommand::ToolChanged(kind)))
            .boxed()
    }));
    let fill = PickList::new(Some(tab.editor.sector_fill), FILLS, |fill: &SectorFill| {
        fill_label(*fill).to_owned()
    })
    .on_select(|fill| MapMessage::Command(MapCommand::FillChanged(fill)))
    .padding(CONTROL_PADDING);
    let render = strip(
        vec![Text::new("Render type").boxed(), fill.boxed()],
        vertical,
    );
    let perspective = tab.editor.camera.projection() == Projection::Perspective;
    let items = vec![
        tool_group(SELECT_TOOLS, Tool::Select(tab.last_select), current),
        Panel::group(strip(edit, vertical)).boxed(),
        Button::tool("Test Map", current == Tool::Launch)
            .icon(Icon::PlayFilled)
            .on_press(MapMessage::Command(MapCommand::ToolChanged(Tool::Launch)))
            .boxed(),
        render,
        Button::tool("Perspective", perspective)
            .on_press(MapMessage::Command(MapCommand::ProjectionSelected(
                !perspective,
            )))
            .boxed(),
        Button::new("Reset View")
            .on_press(MapMessage::Command(MapCommand::ResetView))
            .boxed(),
        Button::new("Test BSP")
            .on_press(MapMessage::Toolbar(Message::TestBsp))
            .boxed(),
    ];
    let strip = strip(items, vertical);
    if vertical {
        Scrollable::new(strip)
            .spacing(SCROLLBAR_SPACING)
            .width(VERTICAL_WIDTH)
            .height(Length::Fill)
            .boxed()
    } else {
        strip
    }
}
