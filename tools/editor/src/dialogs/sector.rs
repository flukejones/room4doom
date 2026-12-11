//! The sector editor: floor and ceiling previews, heights and a flat grid.

pub(crate) mod actions;

use iced::widget::image::{FilterMethod, Handle};
use iced::widget::{self, Column, Image, Row, Widget as _, space};
use iced::{ContentFit, Length};
use ui_common::draft::{NumberField, number_field};
use ui_common::metrics::{GAP, LABEL_WIDTH, NUMBER_FIELD_WIDTH};
use ui_common::virtual_list::ListScroll;
use ui_common::widgets::{label, scrollbar, tool_button};
use ui_common::{Element, form};

use editor_core::ArenaKey as _;

use super::form::{Cx, Form, Reply};
use super::{Control, DialogKind, Message as DialogMessage, asset_picker};
use crate::app::action::Action;
use crate::app::session::Session;
use crate::level_editor::LevelEditorState;
use crate::level_editor::state::{Damage, FlatSlot};
use actions::SectorEditDraft;
use asset_picker::GfxEntry;

const SLOTS: [FlatSlot; 2] = [FlatSlot::Ceil, FlatSlot::Floor];
/// Wide enough for a height field beside its label.
const PREVIEWS_WIDTH: f32 = LABEL_WIDTH + GAP + NUMBER_FIELD_WIDTH;
const PREVIEW: f32 = 128.;

#[derive(Clone, Debug)]
pub(crate) enum Message {
    Slot(FlatSlot),
    Input(FlatSlot, String),
    Step(FlatSlot, i32),
    Submit,
    Pick(usize),
}

pub(crate) struct SectorDraft {
    pub(crate) ceil_img: Option<Handle>,
    pub(crate) floor_img: Option<Handle>,
    /// Display scale the previews were rendered for.
    pub(crate) ratio: f32,
    pub(crate) selected_slot: FlatSlot,
    pub(crate) entries: Vec<GfxEntry>,
    pub(crate) active_index: Option<usize>,
    pub(crate) floor_h: NumberField,
    pub(crate) ceil_h: NumberField,
    pub(crate) edit: SectorEditDraft,
}

impl From<Message> for DialogMessage {
    fn from(message: Message) -> Self {
        Self::Control(Control::Sector(message))
    }
}

impl SectorDraft {
    pub(super) fn open(cx: &mut Cx<'_>, index: i32) -> Option<Self> {
        actions::open(cx, index)
    }

    fn height(&mut self, slot: FlatSlot) -> &mut NumberField {
        match slot {
            FlatSlot::Floor => &mut self.floor_h,
            FlatSlot::Ceil => &mut self.ceil_h,
        }
    }
}

impl Form for SectorDraft {
    fn kind(&self) -> DialogKind {
        DialogKind::SectorEdit
    }

    fn title(&self) -> String {
        format!("Sector editor · Sector {}", self.edit.sector_key.slot())
    }

    fn view<'a>(&'a self, list: &'a ListScroll) -> Element<'a, DialogMessage> {
        view(self, list)
    }

    fn update(&mut self, cx: &mut Cx<'_>, control: Control) -> Reply {
        let Control::Sector(message) = control else {
            return Reply::None;
        };
        let (damage, action) = update(self, cx.session, &mut cx.map.editor, message);
        Reply::Edited(damage, action)
    }

    fn has_apply(&self) -> bool {
        true
    }

    fn active_entry(&self) -> Option<usize> {
        self.active_index
    }

    fn commit(&mut self, cx: &mut Cx<'_>) -> Damage {
        actions::commit(self, cx.session, &mut cx.map.editor)
    }

    fn follow_map(&mut self, cx: &mut Cx<'_>) -> bool {
        actions::reread(self, cx.session, &cx.map.editor)
    }

    fn close(&mut self, cx: &mut Cx<'_>, keep: bool) -> Damage {
        actions::close(self, cx.session, &mut cx.map.editor, keep)
    }

    fn number_field(&mut self, id: &widget::Id) -> Option<&mut NumberField> {
        slot_of(id).map(|slot| self.height(slot))
    }

    fn step(&mut self, cx: &mut Cx<'_>, id: &widget::Id, delta: i32) -> Damage {
        slot_of(id).map_or(Damage::None, |slot| {
            actions::step(self, cx.session, &mut cx.map.editor, slot, delta)
        })
    }

    fn rescale(&mut self, cx: &mut Cx<'_>) {
        actions::rescale(self, cx.session, cx.ratio);
    }
}

fn height_id(slot: FlatSlot) -> widget::Id {
    widget::Id::new(match slot {
        FlatSlot::Floor => "dialog-sector-floor",
        FlatSlot::Ceil => "dialog-sector-ceiling",
    })
}

fn update(
    draft: &mut SectorDraft,
    session: &Session,
    editor: &mut LevelEditorState,
    message: Message,
) -> (Damage, Action) {
    match message {
        Message::Slot(slot) => {
            actions::select_flat(draft, slot);
            (Damage::None, Action::None)
        }
        Message::Input(slot, text) => {
            draft.height(slot).input(text);
            (Damage::None, Action::None)
        }
        Message::Step(slot, delta) => (
            actions::step(draft, session, editor, slot, delta),
            Action::None,
        ),
        Message::Submit => (actions::commit(draft, session, editor), Action::Unfocus),
        Message::Pick(index) => (
            actions::pick_flat(draft, session, editor, index),
            Action::None,
        ),
    }
}

fn slot_of(id: &widget::Id) -> Option<FlatSlot> {
    SLOTS.into_iter().find(|slot| height_id(*slot) == *id)
}

fn view<'a>(sector: &'a SectorDraft, scroll: &'a ListScroll) -> Element<'a, DialogMessage> {
    let previews = Column::with_children(SLOTS.map(|slot| preview(sector, slot)))
        .spacing(GAP)
        .width(Length::Fill);
    let previews = widget::scrollable(previews)
        .direction(scrollbar())
        .width(PREVIEWS_WIDTH)
        .height(Length::Fill);
    let flats = asset_picker::grid(scroll, &sector.entries, sector.active_index, |index| {
        DialogMessage::from(Message::Pick(index))
    });
    Row::with_children([previews.boxed(), flats])
        .spacing(GAP)
        .height(Length::Fill)
        .boxed()
}

fn preview(sector: &SectorDraft, slot: FlatSlot) -> Element<'_, DialogMessage> {
    let (name, image, height) = match slot {
        FlatSlot::Ceil => ("Ceiling", &sector.ceil_img, &sector.ceil_h),
        FlatSlot::Floor => ("Floor", &sector.floor_img, &sector.floor_h),
    };
    let image: Element<'_, DialogMessage> = match image {
        Some(handle) => Image::new(handle.clone())
            .width(PREVIEW)
            .height(PREVIEW)
            .content_fit(ContentFit::Contain)
            .filter_method(FilterMethod::Nearest)
            .boxed(),
        None => space().width(PREVIEW).height(PREVIEW).boxed(),
    };
    let flat = tool_button(
        Column::with_children([image, label(name).boxed()]).boxed(),
        sector.selected_slot == slot,
    )
    .width(Length::Fill)
    .on_press(DialogMessage::from(Message::Slot(slot)));
    let control = number_field(
        height_id(slot),
        height,
        move |text| DialogMessage::from(Message::Input(slot, text)),
        move |delta| DialogMessage::from(Message::Step(slot, delta)),
        DialogMessage::from(Message::Submit),
    );
    Column::with_children([flat.boxed(), form::field("Height", control)])
        .spacing(GAP)
        .boxed()
}
