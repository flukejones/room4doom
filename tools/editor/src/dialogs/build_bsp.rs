//! BSP build replay settings and the Build command.

use std::ops::RangeInclusive;

use iced::Length;
use iced::widget::{self, Checkbox, Column, Container, Scrollable, Widget as _};
use ui_common::Element;
use ui_common::draft::{NumberField, number_field};
use ui_common::metrics::{CHECKBOX_SIZE, CHECKBOX_SPACING, GAP, SCROLLBAR_SPACING};
use ui_common::widgets::{Button, Field};

use super::form::{Cx, Form, Reply};
use super::{Control, DialogKind, Message as DialogMessage};
use crate::app::commands::AppCommand;
use crate::bsp_anim::{MAX_INTERVAL_MS, MIN_INTERVAL_MS};
use crate::level_editor::state::Damage;
use crate::tabs::map_editor::MapTab;

const INTERVAL: widget::Id = widget::Id::new("dialog-bsp-interval");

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

impl BuildBspDraft {
    /// Starts from the map's current replay settings.
    pub(super) fn open(map: &MapTab) -> Self {
        let interval = interval_bound(map.anim_interval_ms.clamp(MIN_INTERVAL_MS, MAX_INTERVAL_MS));
        Self {
            interval: NumberField::new(interval, intervals()),
            keep_all: map.anim_keep_all,
        }
    }
}

impl Form for BuildBspDraft {
    fn kind(&self) -> DialogKind {
        DialogKind::BuildBsp
    }

    fn title(&self) -> String {
        "Build BSP".to_owned()
    }

    fn view(&self) -> Element<'_, DialogMessage> {
        Scrollable::new(view(self))
            .spacing(SCROLLBAR_SPACING)
            .width(Length::Fill)
            .height(Length::Fill)
            .boxed()
    }

    fn update(&mut self, _: &mut Cx<'_>, control: Control) -> Reply {
        let Control::BuildBsp(message) = control else {
            return Reply::None;
        };
        match message {
            Message::Interval(text) => self.interval.input(text),
            Message::Step(delta) => {
                self.interval.step(delta);
            }
            Message::Submit => {
                self.interval.commit();
            }
            Message::KeepAll(keep) => self.keep_all = keep,
            Message::Build => {
                return Reply::Run(AppCommand::BuildBsp {
                    interval_ms: self.interval.commit(),
                    keep_all: self.keep_all,
                });
            }
        }
        Reply::None
    }

    fn commit(&mut self, _: &mut Cx<'_>) -> Damage {
        self.interval.commit();
        Damage::None
    }

    fn number_field(&mut self, id: &widget::Id) -> Option<&mut NumberField> {
        (*id == INTERVAL).then_some(&mut self.interval)
    }

    fn step(&mut self, _: &mut Cx<'_>, id: &widget::Id, delta: i32) -> Damage {
        if *id == INTERVAL {
            self.interval.step(delta);
        }
        Damage::None
    }
}

fn interval_bound(ms: u64) -> i32 {
    i32::try_from(ms).expect("replay interval bounds fit i32")
}

fn intervals() -> RangeInclusive<i32> {
    interval_bound(MIN_INTERVAL_MS)..=interval_bound(MAX_INTERVAL_MS)
}

fn view(draft: &BuildBspDraft) -> Element<'_, DialogMessage> {
    let interval = number_field(
        INTERVAL,
        &draft.interval,
        |text| DialogMessage::from(Message::Interval(text)),
        |delta| DialogMessage::from(Message::Step(delta)),
        DialogMessage::from(Message::Submit),
    );
    let keep = Checkbox::new(draft.keep_all)
        .label("Keep all split planes")
        .size(CHECKBOX_SIZE)
        .spacing(CHECKBOX_SPACING)
        .on_toggle(|keep| DialogMessage::from(Message::KeepAll(keep)));
    let build = Button::new("Build")
        .primary()
        .on_press(DialogMessage::from(Message::Build));
    Column::with_children([
        Field::new("Interval (ms)", interval).boxed(),
        keep.boxed(),
        Container::new(build).align_right(Length::Fill).boxed(),
    ])
    .spacing(GAP)
    .boxed()
}
