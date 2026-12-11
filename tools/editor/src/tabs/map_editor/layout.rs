//! Map tab composition: tool strip, canvas with its overlays and context menu, inspector and status bar.

use std::iter;

use iced::widget::{Column, Container, Row, Shader, Stack, Widget as _, sensor};
use iced::{Length, Size};
use ui_common::Element;
use ui_common::appearance::CanvasColors;
use ui_common::overlay::{Anchor, anchored, context_menu};
use ui_common::splitter::{Pane, splitter};

use super::{MapCanvas, MapTab, Message, inspectors, overlays, status, toolbar};
use crate::app::preferences::ToolbarPositionPref;
use crate::app::session::Session;

fn canvas<'a>(
    tab: &'a MapTab,
    session: &'a Session,
    colours: &CanvasColors,
) -> Element<'a, Message> {
    let shader = Shader::new(MapCanvas {
        tab,
        colours: *colours,
    })
    .width(Length::Fill)
    .height(Length::Fill);
    let surface: Element<'a, Message> = sensor(shader)
        .on_resize(|size: Size| Message::Viewport([size.width, size.height]))
        .boxed();
    let layers = iter::once(surface).chain(overlays::view(tab, session));
    let stack = Stack::with_children(layers)
        .width(Length::Fill)
        .height(Length::Fill)
        .boxed();
    let trimmed = anchored(
        stack,
        overlays::trim_panel(tab),
        Anchor::TopRight(overlays::TRIM_INSET),
        Message::HoverCard(overlays::Message::TrimCancel),
    );
    let (at, entries) = match &tab.document.context {
        Some((at, entries)) => (Some(*at), entries.as_slice()),
        None => (None, &[][..]),
    };
    context_menu(
        trimmed,
        at,
        entries,
        Message::ContextAction,
        Message::DismissContext,
    )
}

pub(super) fn view<'a>(
    tab: &'a MapTab,
    session: &'a Session,
    colours: &CanvasColors,
) -> Element<'a, Message> {
    let splitter = splitter(
        tab.inspector_width,
        Pane::After,
        |width| Message::Inspector(inspectors::Message::Resize(width)),
        None,
    );
    let inspector = Container::new(
        inspectors::view(tab, session)
            .map(Message::Inspector)
            .boxed(),
    )
    .width(tab.inspector_width)
    .height(Length::Fill)
    .boxed();
    let content = Row::with_children([canvas(tab, session, colours), splitter, inspector])
        .width(Length::Fill)
        .height(Length::Fill)
        .boxed();
    let tools = toolbar::view(tab, session);
    let body = match session.prefs.toolbar_position {
        ToolbarPositionPref::Top => Column::with_children([tools, content])
            .width(Length::Fill)
            .height(Length::Fill)
            .boxed(),
        ToolbarPositionPref::Left => Row::with_children([tools, content])
            .width(Length::Fill)
            .height(Length::Fill)
            .boxed(),
    };
    Column::with_children([body, status::view(tab)])
        .width(Length::Fill)
        .height(Length::Fill)
        .boxed()
}
