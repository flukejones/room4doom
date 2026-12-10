//! BSP build replay settings and the Build command.

use std::ops::RangeInclusive;

use iced::widget::{self, Column, Widget as _};
use ui_common::draft::{NumberField, number_field};
use ui_common::metrics::GAP;
use ui_common::widgets::{checkbox, primary_button};
use ui_common::{Element, form};

use super::{Control, Message as DialogMessage};
use crate::app::commands::AppCommand;
use crate::bsp_anim::{MAX_INTERVAL_MS, MIN_INTERVAL_MS};

pub(super) const INTERVAL: widget::Id = widget::Id::new("dialog-bsp-interval");
const INITIAL_INTERVAL_MS: i32 = 250;

#[derive(Clone, Debug)]
pub(crate) enum Message {
    Interval(String),
    Step(i32),
    Submit,
    KeepAll(bool),
    Build,
}

pub(crate) struct BuildBspDraft {
    pub(crate) interval: NumberField,
    pub(crate) keep_all: bool,
}

impl From<Message> for DialogMessage {
    fn from(message: Message) -> Self {
        Self::Control(Control::BuildBsp(message))
    }
}

impl Default for BuildBspDraft {
    fn default() -> Self {
        Self {
            interval: NumberField::new(INITIAL_INTERVAL_MS, intervals()),
            keep_all: true,
        }
    }
}

fn intervals() -> RangeInclusive<i32> {
    let bound = |ms: u64| i32::try_from(ms).expect("replay interval bounds fit i32");
    bound(MIN_INTERVAL_MS)..=bound(MAX_INTERVAL_MS)
}

pub(super) fn update(draft: &mut BuildBspDraft, message: Message) -> Option<AppCommand> {
    match message {
        Message::Interval(text) => draft.interval.input(text),
        Message::Step(delta) => {
            draft.interval.step(delta);
        }
        Message::Submit => {
            draft.interval.commit();
        }
        Message::KeepAll(keep) => draft.keep_all = keep,
        Message::Build => {
            return Some(AppCommand::BuildBsp {
                interval_ms: draft.interval.commit(),
                keep_all: draft.keep_all,
            });
        }
    }
    None
}

pub(super) fn view(draft: &BuildBspDraft) -> Element<'_, DialogMessage> {
    let interval = number_field(
        INTERVAL,
        &draft.interval,
        |text| DialogMessage::from(Message::Interval(text)),
        |delta| DialogMessage::from(Message::Step(delta)),
        DialogMessage::from(Message::Submit),
    );
    let keep = checkbox("Keep all split planes", draft.keep_all)
        .on_toggle(|keep| DialogMessage::from(Message::KeepAll(keep)));
    let build = primary_button("Build").on_press(DialogMessage::from(Message::Build));
    Column::with_children([
        form::field("Interval (ms)", interval),
        keep.boxed(),
        form::actions([build.boxed()]),
    ])
    .spacing(GAP)
    .boxed()
}
