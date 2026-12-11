//! The asset picker, and the texture, flat and patch grid it shares with the wall and sector editors.

pub(crate) mod actions;

use iced::widget::image::{FilterMethod, Handle};
use iced::widget::{self, Column, Image, Row, Widget as _, responsive, space, text};
use iced::{ContentFit, Length};
use ui_common::draft::Draft;
use ui_common::metrics::{GAP, SCROLLBAR_SPACING, SCROLLBAR_WIDTH};
use ui_common::virtual_list::{ListScroll, virtual_list};
use ui_common::widgets::{label, row_label, text_field, tool_button};
use ui_common::{Element, form};

use super::form::{Cx, Form, Reply};
use super::{Control, DialogKind, Message as DialogMessage};
use crate::app::session::Session;
use actions::TexBrowseTarget;

const FILTER: widget::Id = widget::Id::new("dialog-asset-filter");
pub(super) const GRID: widget::Id = widget::Id::new("dialog-asset-grid");
const THUMB: f32 = 128.;
const TILE_HEIGHT: f32 = 168.;
pub(super) const TILE_ROW: f32 = TILE_HEIGHT + GAP;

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

    fn view<'a>(&'a self, list: &'a ListScroll) -> Element<'a, DialogMessage> {
        view(self, list)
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

    fn active_entry(&self) -> Option<usize> {
        self.active_index
    }

    fn text_draft(&mut self, id: &widget::Id) -> Option<&mut Draft> {
        (*id == FILTER).then_some(&mut self.filter)
    }

    fn refilter(&mut self, session: &mut Session) {
        actions::rebuild_entries(self, session);
    }
}

fn view<'a>(picker: &'a AssetPickerDraft, scroll: &'a ListScroll) -> Element<'a, DialogMessage> {
    let filter = text_field(FILTER, "Filter", picker.filter.text())
        .on_input(|text| DialogMessage::from(Message::Filter(text)));
    let assets = grid(scroll, &picker.entries, picker.active_index, |index| {
        DialogMessage::from(Message::Pick(index))
    });
    Column::with_children([form::field("Filter", filter.boxed()), assets])
        .spacing(GAP)
        .height(Length::Fill)
        .boxed()
}

pub(super) fn grid<'a>(
    scroll: &'a ListScroll,
    entries: &'a [GfxEntry],
    active: Option<usize>,
    pick: fn(usize) -> DialogMessage,
) -> Element<'a, DialogMessage> {
    responsive(move |size| {
        let columns = columns(size.width);
        virtual_list(
            GRID,
            scroll,
            entries.len().div_ceil(columns),
            TILE_ROW,
            move |row| tiles(entries, row, columns, active, pick),
            DialogMessage::Scrolled,
        )
    })
    .boxed()
}

/// Tile columns that fit `width` beside the scrollbar's gutter.
#[expect(
    clippy::cast_possible_truncation,
    reason = "a window holds at most a few dozen tile columns"
)]
pub(super) fn columns(width: f32) -> usize {
    let usable = (width - SCROLLBAR_WIDTH - SCROLLBAR_SPACING + GAP).max(0.);
    ((usable / (THUMB + GAP)).floor() as usize).max(1)
}

fn tiles(
    entries: &[GfxEntry],
    row: usize,
    columns: usize,
    active: Option<usize>,
    pick: fn(usize) -> DialogMessage,
) -> Element<'_, DialogMessage> {
    let first = row * columns;
    let last = (first + columns).min(entries.len());
    Row::with_children(
        (first..last).map(|index| tile(&entries[index], active == Some(index), pick(index))),
    )
    .spacing(GAP)
    .boxed()
}

fn tile(entry: &GfxEntry, selected: bool, press: DialogMessage) -> Element<'_, DialogMessage> {
    let thumb: Element<'_, DialogMessage> = match &entry.thumb {
        Some(handle) => Image::new(handle.clone())
            .width(THUMB)
            .height(THUMB)
            .content_fit(ContentFit::Contain)
            .filter_method(FilterMethod::Nearest)
            .boxed(),
        None => space().width(THUMB).height(THUMB).boxed(),
    };
    let size = label(format!("{}×{}", entry.tex_w, entry.tex_h)).style(text::secondary);
    let content =
        Column::with_children([thumb, row_label(entry.name.as_str()).boxed(), size.boxed()]);
    tool_button(content.boxed(), selected)
        .padding(0.)
        .width(THUMB)
        .height(TILE_HEIGHT)
        .on_press(press)
        .boxed()
}

#[cfg(test)]
mod tests {
    use iced::Size;
    use ui_common::metrics::PADDING;

    use super::*;
    use crate::app::action::Action;
    use crate::dialogs::DialogRequest;
    use crate::dialogs::tests::{Fixture, operations};
    use crate::level_editor::state::TexSlot;

    #[test]
    fn native_asset_dialogs_fill_height_and_keep_wall_selection_visible() {
        let mut fixture = Fixture::doom1();
        assert!(
            fixture.session.ensure_assets(),
            "doom1.wad loads its textures"
        );
        let assets = fixture.session.assets.as_ref().expect("ensured above");
        let last = assets
            .textures()
            .last()
            .expect("doom1.wad has textures")
            .name
            .as_str()
            .to_owned();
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
        let revealed = fixture.settle(size, Vec::new());
        let width = fixture
            .dialogs
            .open
            .as_ref()
            .expect("the picker is open")
            .list_width;
        // The grid lists "-" first, then every texture in order.
        let second_row = fixture
            .session
            .assets
            .as_ref()
            .expect("ensured above")
            .textures()[columns(width) - 1]
            .name
            .as_str()
            .to_owned();
        assert!(
            fixture.laid_out(size, &second_row),
            "the grid reported its viewport"
        );
        assert!(
            !fixture.laid_out(size, &last),
            "the wall's texture starts below the first rows"
        );
        fixture.settle(size, operations(revealed));
        assert!(
            fixture.laid_out(size, &last),
            "opening scrolls the wall's texture into view"
        );

        let narrow = Size::new(560., 520.);
        let revealed = fixture.settle(narrow, Vec::new());
        fixture.settle(narrow, operations(revealed));
        assert!(
            fixture.laid_out(narrow, &last),
            "a new column count scrolls the texture back into view"
        );
        let rescrolled = fixture.settle(narrow, Vec::new());
        assert!(
            rescrolled
                .iter()
                .all(|action| matches!(action, Action::None)),
            "a scroll at the same column count stays where the user put it"
        );

        let grown = grid_bounds(&fixture, Size::new(1000., 800.));
        assert!(
            grown.height > bounds.height + 100.,
            "the grid grows with the window: {grown:?}"
        );
    }
}
