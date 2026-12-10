//! New map naming and creation.

use iced::widget::{self, Column, Widget as _};
use ui_common::draft::Draft;
use ui_common::metrics::GAP;
use ui_common::widgets::{primary_button, text_field};
use ui_common::{Element, form};

use super::{Control, Message as DialogMessage};
use crate::app::commands::AppCommand;

pub(super) const NAME: widget::Id = widget::Id::new("dialog-new-map-name");
const INITIAL_NAME: &str = "MAP01";

#[derive(Clone, Debug)]
pub(crate) enum Message {
    Name(String),
    Create,
}

pub(crate) struct NewMapDraft {
    pub(crate) name: Draft,
}

impl From<Message> for DialogMessage {
    fn from(message: Message) -> Self {
        Self::Control(Control::NewMap(message))
    }
}

impl Default for NewMapDraft {
    fn default() -> Self {
        Self {
            name: Draft::new(INITIAL_NAME.to_owned()),
        }
    }
}

pub(super) fn update(draft: &mut NewMapDraft, message: Message) -> Option<AppCommand> {
    match message {
        Message::Name(text) => {
            draft.name.edit(text);
            None
        }
        Message::Create => Some(AppCommand::NewMap(draft.name.text().to_owned())),
    }
}

pub(super) fn view(draft: &NewMapDraft) -> Element<'_, DialogMessage> {
    let name = text_field(NAME, "", draft.name.text())
        .on_input(|text| DialogMessage::from(Message::Name(text)))
        .on_submit(DialogMessage::from(Message::Create));
    let create = primary_button("Create map").on_press(DialogMessage::from(Message::Create));
    Column::with_children([
        form::field("Name", name.boxed()),
        form::actions([create.boxed()]),
    ])
    .spacing(GAP)
    .boxed()
}
