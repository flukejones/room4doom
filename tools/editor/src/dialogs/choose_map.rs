//! Map selection from the loaded WADs.

use iced::widget::{self, Column, Widget as _, scrollable};
use iced::{Length, Size};
use ui_common::Element;
use ui_common::metrics::ROW_MIN;
use ui_common::widgets::{row_label, scrollbar, tool_button};

use ui_common::virtual_list::ListScroll;

use super::form::{Cx, Form, Reply};
use super::{Control, DialogKind, FRAME_HEIGHT, Message};
use crate::app::commands::AppCommand;
use crate::app::session::Session;

const MAP_LIST: widget::Id = widget::Id::new("dialog-map-list");
/// Fits the dialog title and any 8-character map lump name.
const WIDTH: f32 = 320.;

pub(crate) struct MapsDraft {
    pub(crate) maps: Vec<String>,
}

impl MapsDraft {
    pub(super) fn open(session: &Session) -> Self {
        Self {
            maps: session.wad_maps.clone(),
        }
    }
}

impl Form for MapsDraft {
    fn kind(&self) -> DialogKind {
        DialogKind::MapList
    }

    fn title(&self) -> String {
        "Choose map".to_owned()
    }

    fn view<'a>(&'a self, _: &'a ListScroll) -> Element<'a, Message> {
        view(self)
    }

    fn update(&mut self, _: &mut Cx<'_>, control: Control) -> Reply {
        let Control::ChooseMap(index) = control else {
            return Reply::None;
        };
        self.maps.get(index).map_or(Reply::None, |map| {
            Reply::Run(AppCommand::ChooseMap(map.clone()))
        })
    }

    fn fitted_size(&self) -> Option<Size> {
        Some(window_size(self.maps.len()))
    }
}

/// Window size that lists `rows` maps without scrolling.
#[expect(
    clippy::cast_precision_loss,
    reason = "a WAD holds far fewer than 2^24 maps"
)]
pub(super) fn window_size(rows: usize) -> Size {
    Size::new(WIDTH, FRAME_HEIGHT + rows as f32 * ROW_MIN)
}

fn view(draft: &MapsDraft) -> Element<'_, Message> {
    let rows = draft.maps.iter().enumerate().map(|(index, map)| {
        tool_button(row_label(map.as_str()).boxed(), false)
            .width(Length::Fill)
            .height(ROW_MIN)
            .on_press(Message::Control(Control::ChooseMap(index)))
            .boxed()
    });
    scrollable(Column::with_children(rows).width(Length::Fill))
        .direction(scrollbar())
        .id(MAP_LIST)
        .width(Length::Fill)
        .height(Length::Fill)
        .boxed()
}

#[cfg(test)]
mod tests {
    use iced::Theme;
    use iced_test::Simulator;
    use iced_test::core::widget::operation::Animation;
    use iced_test::core::widget::operation::scrollable::{RelativeOffset, snap_to};

    use super::*;
    use crate::dialogs::DialogRequest;
    use crate::dialogs::tests::Fixture;

    fn in_view(ui: &mut Simulator<'_, Message>, map: &str) -> bool {
        ui.find(map)
            .expect("the row is listed")
            .visible_bounds()
            .is_some()
    }

    fn listing(count: usize) -> Fixture {
        let mut fixture = Fixture::blank();
        fixture.session.wad_maps = (1..=count).map(|index| format!("MAP{index:02}")).collect();
        fixture.open(DialogRequest::ChooseMap);
        fixture
    }

    #[test]
    fn map_chooser_lists_every_map_and_scrolls_to_the_last() {
        let fixture = listing(300);
        let maps = &fixture.session.wad_maps;
        fixture.simulate(Size::new(460., 520.), |mut ui| {
            for map in maps {
                assert!(ui.find(map.as_str()).is_ok(), "{map} is listed");
            }
            assert!(in_view(&mut ui, "MAP01"), "the list opens at its first row");
            assert!(
                !in_view(&mut ui, "MAP300"),
                "the last row starts out of view"
            );

            let mut end = snap_to::<()>(MAP_LIST, RelativeOffset::END.into(), Animation::Instant);
            ui.operate(&mut end);
            ui.draw(&Theme::Light);
            assert!(
                in_view(&mut ui, "MAP300"),
                "scrolling to the end reveals the last row"
            );
        });
    }

    #[test]
    fn map_chooser_window_is_as_tall_as_its_rows() {
        let fixture = listing(10);
        fixture.simulate(window_size(9), |mut ui| {
            let ninth = ui.find("MAP09").expect("the row is listed");
            assert_eq!(
                ninth.visible_bounds(),
                Some(ninth.bounds()),
                "the ninth row shows whole"
            );
            assert!(
                !in_view(&mut ui, "MAP10"),
                "a tenth row would need a taller window"
            );
        });
    }
}
