//! New map naming and creation.

use iced::Length;
use iced::widget::{self, Column, Container, Scrollable, TextInput, Widget as _};
use ui_common::Element;
use ui_common::draft::Draft;
use ui_common::metrics::{FIELD_PADDING, GAP, SCROLLBAR_SPACING};
use ui_common::widgets::{Button, Field};

use super::form::{Cx, Form, Reply};
use super::{Control, DialogKind, Message as DialogMessage};
use crate::app::commands::AppCommand;

const NAME: widget::Id = widget::Id::new("dialog-new-map-name");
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

impl NewMapDraft {
    pub(super) fn open() -> Self {
        Self {
            name: Draft::new(INITIAL_NAME.to_owned()),
        }
    }
}

impl Form for NewMapDraft {
    fn kind(&self) -> DialogKind {
        DialogKind::NewMap
    }

    fn title(&self) -> String {
        "New map".to_owned()
    }

    fn view(&self) -> Element<'_, DialogMessage> {
        Scrollable::new(view(self))
            .spacing(SCROLLBAR_SPACING)
            .width(Length::Fill)
            .height(Length::Fill)
            .boxed()
    }

    fn update(&mut self, _: &mut Cx<'_>, control: Control) -> Reply {
        let Control::NewMap(message) = control else {
            return Reply::None;
        };
        match message {
            Message::Name(text) => {
                self.name.edit(text);
                Reply::None
            }
            Message::Create => Reply::Run(AppCommand::NewMap(self.name.text().to_owned())),
        }
    }

    fn text_draft(&mut self, id: &widget::Id) -> Option<&mut Draft> {
        (*id == NAME).then_some(&mut self.name)
    }
}

fn view(draft: &NewMapDraft) -> Element<'_, DialogMessage> {
    let name = TextInput::new("", draft.name.text())
        .id(NAME)
        .padding(FIELD_PADDING)
        .on_input(|text| DialogMessage::from(Message::Name(text)))
        .on_submit(DialogMessage::from(Message::Create));
    let create = Button::new("Create map")
        .primary()
        .on_press(DialogMessage::from(Message::Create));
    Column::with_children([
        Field::new("Name", name.boxed()).boxed(),
        Container::new(create).align_right(Length::Fill).boxed(),
    ])
    .spacing(GAP)
    .boxed()
}
