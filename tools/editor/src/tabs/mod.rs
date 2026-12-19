//! The editor's three workspaces and the bar that switches between them.

pub(crate) mod map_editor;
pub(crate) mod texture_editor;
pub(crate) mod wad_browser;

use iced::widget::text::IntoFragment as _;
use iced::widget::{Row, Widget as _};
use ui_common::Element;
use ui_common::metrics::{BAR_PADDING, GAP};
use ui_common::widgets::Button;

use crate::app::Message;

const TABS: [Tab; 3] = [Tab::Project, Tab::Map, Tab::Textures];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tab {
    Project,
    Map,
    Textures,
}

/// The tab buttons; the Map tab names the open `map`.
pub(crate) fn tab_bar<'a>(selected: Tab, map: Option<&str>) -> Element<'a, Message> {
    let tabs = TABS.map(|tab| {
        let name = match (tab, map) {
            (Tab::Project, _) => "Project".into_fragment(),
            (Tab::Map, Some(map)) => format!("Map - {map}").into_fragment(),
            (Tab::Map, None) => "Map".into_fragment(),
            (Tab::Textures, _) => "Texture Editor".into_fragment(),
        };
        Button::tool(name, tab == selected)
            .on_press(Message::SelectTab(tab))
            .boxed()
    });
    Row::with_children(tabs)
        .spacing(GAP)
        .padding(BAR_PADDING)
        .boxed()
}
