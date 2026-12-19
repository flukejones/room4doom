//! The asset picker, and the texture, flat and patch grid it shares with the wall and sector editors.

pub(crate) mod actions;

use iced::Length;
use iced::widget::image::Handle;
use iced::widget::{self, Column, TextInput, Widget as _};
use ui_common::Element;
use ui_common::draft::Draft;
use ui_common::metrics::{FIELD_PADDING, GAP};
use ui_common::widgets::{Field, List, TILE_SIZE, Tile};

use super::form::{Cx, Form, Reply};
use super::{Control, DialogKind, Message as DialogMessage};
use crate::app::session::Session;
use actions::TexBrowseTarget;

const FILTER: widget::Id = widget::Id::new("dialog-asset-filter");
const GRID: widget::Id = widget::Id::new("dialog-asset-grid");

#[derive(Clone, Debug)]
pub(crate) enum Message {
    Filter(String),
    Pick(usize),
}

/// One tile of an asset grid.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct GfxEntry {
    pub(crate) name: String,
    /// `None` for the "-" entry and for an asset that will not decode.
    pub(crate) thumb: Option<Handle>,
    pub(crate) tex_w: i32,
    pub(crate) tex_h: i32,
}

pub(crate) struct AssetPickerDraft {
    pub(crate) entries: Vec<GfxEntry>,
    pub(crate) active_index: Option<usize>,
    pub(crate) filter: Draft,
    pub(crate) target: TexBrowseTarget,
    /// The name the picker was opened on, re-found after each filter change.
    pub(crate) current: Option<String>,
}

impl From<Message> for DialogMessage {
    fn from(message: Message) -> Self {
        Self::Control(Control::Picker(message))
    }
}

impl AssetPickerDraft {
    /// `None` when the graphics cannot load.
    pub(super) fn open(
        session: &mut Session,
        target: TexBrowseTarget,
        current: Option<String>,
    ) -> Option<Self> {
        if !session.ensure_gfx() {
            return None;
        }
        let mut picker = Self {
            entries: Vec::new(),
            active_index: None,
            filter: Draft::new(String::new()),
            target,
            current,
        };
        actions::rebuild_entries(&mut picker, session);
        Some(picker)
    }
}

impl Form for AssetPickerDraft {
    fn kind(&self) -> DialogKind {
        DialogKind::Browser
    }

    fn title(&self) -> String {
        actions::title(self.target).to_owned()
    }

    fn view(&self) -> Element<'_, DialogMessage> {
        view(self)
    }

    fn update(&mut self, cx: &mut Cx<'_>, control: Control) -> Reply {
        let Control::Picker(message) = control else {
            return Reply::None;
        };
        match message {
            Message::Filter(text) => {
                self.filter.edit(text);
                actions::rebuild_entries(self, cx.session);
                Reply::None
            }
            Message::Pick(index) => self.entries.get(index).map_or(Reply::None, |entry| {
                Reply::Pick(self.target, entry.name.clone())
            }),
        }
    }

    fn text_draft(&mut self, id: &widget::Id) -> Option<&mut Draft> {
        (*id == FILTER).then_some(&mut self.filter)
    }

    fn refilter(&mut self, session: &mut Session) {
        actions::rebuild_entries(self, session);
    }
}

fn view(picker: &AssetPickerDraft) -> Element<'_, DialogMessage> {
    let filter = TextInput::new("Filter", picker.filter.text())
        .id(FILTER)
        .padding(FIELD_PADDING)
        .on_input(|text| DialogMessage::from(Message::Filter(text)));
    let entries = picker.entries.as_slice();
    let active = picker.active_index;
    let assets = List::grid(entries.len(), TILE_SIZE, move |index| {
        let entry = &entries[index];
        Tile::new(entry.thumb.as_ref(), entry.name.as_str())
            .caption(format!("{}×{}", entry.tex_w, entry.tex_h))
            .selected(active == Some(index))
            .on_press(DialogMessage::from(Message::Pick(index)))
            .boxed()
    })
    .id(GRID)
    .reveal(active);
    Column::with_children([Field::new("Filter", filter.boxed()).boxed(), assets.boxed()])
        .spacing(GAP)
        .height(Length::Fill)
        .boxed()
}

#[cfg(test)]
mod tests {
    use iced::Size;
    use ui_common::metrics::PADDING;

    use super::*;
    use crate::dialogs::DialogRequest;
    use crate::dialogs::tests::Fixture;
    use crate::level_editor::state::TexSlot;

    #[test]
    fn native_asset_dialogs_fill_height_and_keep_wall_selection_visible() {
        let mut fixture = Fixture::doom1();
        assert!(
            fixture.session.ensure_assets(),
            "doom1.wad loads its textures"
        );
        let textures = fixture
            .session
            .assets
            .as_ref()
            .expect("ensured above")
            .textures();
        let [first, last] = [textures.first(), textures.last()].map(|texture| {
            texture
                .expect("doom1.wad has textures")
                .name
                .as_str()
                .to_owned()
        });
        fixture.open(DialogRequest::AssetPicker {
            target: TexBrowseTarget::LineSlot(TexSlot::FrontMid),
            current: Some(last.clone()),
        });
        let size = Size::new(840., 520.);
        let grid_bounds = |fixture: &Fixture, size| {
            fixture.simulate(size, |mut ui| {
                ui.find(GRID).expect("the grid lays out").bounds()
            })
        };

        let bounds = grid_bounds(&fixture, size);
        assert!(
            (size.height - bounds.y - bounds.height - PADDING).abs() < 1.,
            "the grid reaches the dialog's bottom padding: {bounds:?}"
        );
        let (opened, top, narrowed) = fixture.simulate(size, |mut ui| {
            let opened = ui.find(last.as_str()).is_ok();
            let top = ui.find(first.as_str()).is_ok();
            let mut ui = ui.resize(Size::new(560., 520.));
            (opened, top, ui.find(last.as_str()).is_ok())
        });
        assert!(opened, "opening scrolls the wall's texture into view");
        assert!(!top, "the grid's first rows are left unbuilt above it");
        assert!(
            narrowed,
            "a new column count scrolls the texture back into view"
        );

        let grown = grid_bounds(&fixture, Size::new(1000., 800.));
        assert!(
            grown.height > bounds.height + 100.,
            "the grid grows with the window: {grown:?}"
        );
    }
}
