use iced::alignment::{Horizontal, Vertical};
use iced::widget::{Column, Container, Row, Rule, Widget as _, rule};
use iced::{Element, Length};

use crate::metrics::{GAP, LABEL_WIDTH, PROMPT_MAX_WIDTH, ROW_MIN, SEPARATOR_THICKNESS};
use crate::widgets::label;

pub fn section<'a, M: 'a>(
    title: &'a str,
    rows: impl IntoIterator<Item = Element<'a, M>>,
) -> Element<'a, M> {
    let title: Element<'a, M> = label(title).boxed();
    let separator: Rule<'a> = rule::horizontal(SEPARATOR_THICKNESS);
    let separator: Element<'a, M> = separator.boxed();
    Column::with_children([title, separator])
        .extend(rows)
        .spacing(GAP)
        .width(Length::Fill)
        .boxed()
}

pub fn field<'a, M: 'a>(name: &'a str, control: impl Into<Element<'a, M>>) -> Element<'a, M> {
    let name: Element<'a, M> = label(name).width(LABEL_WIDTH).boxed();
    let control: Element<'a, M> = Container::new(control.into()).width(Length::Fill).boxed();
    Row::with_children([name, control])
        .spacing(GAP)
        .align_y(Vertical::Center)
        .width(Length::Fill)
        .height(Length::Fit.min(ROW_MIN))
        .boxed()
}

pub fn actions<'a, M: 'a>(buttons: impl IntoIterator<Item = Element<'a, M>>) -> Element<'a, M> {
    Container::new(Row::with_children(buttons).spacing(GAP))
        .width(Length::Fill)
        .align_x(Horizontal::Right)
        .boxed()
}

pub fn prompt<'a, M: 'a>(
    message: &'a str,
    buttons: impl IntoIterator<Item = Element<'a, M>>,
) -> Element<'a, M> {
    let message: Element<'a, M> = label(message).boxed();
    Column::with_children([message, actions(buttons)])
        .spacing(GAP)
        .width(Length::Fit.max(PROMPT_MAX_WIDTH))
        .boxed()
}
