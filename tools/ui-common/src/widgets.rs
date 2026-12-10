use std::borrow::Borrow;

use iced::alignment::Horizontal;
use iced::widget::scrollable::{Direction, Scrollbar};
use iced::widget::text::{Ellipsis, IntoFragment, Wrapping};
// Iced's same-named helper fns would clash with this file's `button` and `pick_list`.
use iced::widget::button as button_style;
use iced::widget::pick_list as pick_list_style;
use iced::widget::{
    self, Button, Checkbox, Container, PickList, Text, TextInput, Tooltip, Widget as _, container,
};
use iced::{Border, Element, Length, Pixels, Theme};

use crate::metrics::{
    ACTIVE_TOOL_BORDER, CHECKBOX_SIZE, CHECKBOX_SPACING, CONTROL_HEIGHT, CONTROL_PADDING,
    FIELD_PADDING, FRAMED_INSET, LINE_HEIGHT, SCROLLBAR_SPACING, SCROLLBAR_WIDTH, SCROLLER_WIDTH,
    TEXT_SIZE, TOOLTIP_PADDING,
};

pub fn label<'a>(content: impl IntoFragment<'a>) -> Text<'a> {
    widget::text(content)
        .size(TEXT_SIZE)
        .line_height(Pixels(LINE_HEIGHT))
}

/// A list row's text, cut short with an ellipsis instead of wrapping.
pub fn row_label<'a>(content: impl IntoFragment<'a>) -> Text<'a> {
    label(content)
        .wrapping(Wrapping::None)
        .ellipsis(Ellipsis::End)
        .width(Length::Fill)
}

pub fn centered_label<'a>(content: impl IntoFragment<'a>) -> Text<'a> {
    label(content)
        .width(Length::Fill)
        .align_x(Horizontal::Center)
}

/// Control sizing only; the caller picks the button style.
pub fn control<'a, M, W>(content: W) -> Button<'a, M, W> {
    Button::new(content)
        .padding(CONTROL_PADDING)
        .height(CONTROL_HEIGHT)
}

pub fn button<'a, M>(content: impl IntoFragment<'a>) -> Button<'a, M, Text<'a>> {
    control(label(content)).style(button_style::secondary)
}

pub fn primary_button<'a, M>(content: impl IntoFragment<'a>) -> Button<'a, M, Text<'a>> {
    control(label(content)).style(button_style::primary)
}

pub fn tool_button<'a, M>(content: impl Into<Element<'a, M>>, selected: bool) -> Button<'a, M> {
    let style: fn(&Theme, button_style::Status) -> button_style::Style = if selected {
        button_style::primary
    } else {
        button_style::text
    };
    Button::new(content.into())
        .padding(CONTROL_PADDING)
        .style(style)
}

/// Vertical scrollbar that takes its own gutter while shown, so it never covers the content.
pub fn scrollbar() -> Direction {
    Direction::Vertical(
        Scrollbar::new()
            .width(SCROLLBAR_WIDTH)
            .scroller_width(SCROLLER_WIDTH)
            .spacing(SCROLLBAR_SPACING),
    )
}

pub fn text_field<'a, M: Clone>(
    id: widget::Id,
    placeholder: &'a str,
    value: &'a str,
) -> TextInput<'a, M> {
    TextInput::new(placeholder, value)
        .id(id)
        .size(TEXT_SIZE)
        .line_height(Pixels(LINE_HEIGHT))
        .padding(FIELD_PADDING)
}

pub fn pick_list<'a, T, L, V, M>(
    options: L,
    selected: Option<V>,
    to_string: impl Fn(&T) -> String + 'a,
    on_select: impl Fn(T) -> M + 'a,
) -> PickList<'a, T, L, V, M>
where
    T: PartialEq + Clone + 'a,
    L: Borrow<[T]> + 'a,
    V: Borrow<T> + 'a,
    M: Clone,
{
    PickList::new(selected, options, to_string)
        .on_select(on_select)
        .padding(CONTROL_PADDING)
        .text_size(TEXT_SIZE)
        .line_height(Pixels(LINE_HEIGHT))
}

/// A tool group's pick list, bordered in the primary colour while it holds the active tool.
pub fn tool_pick_list<'a, T, L, V, M>(
    options: L,
    selected: Option<V>,
    to_string: impl Fn(&T) -> String + 'a,
    on_select: impl Fn(T) -> M + 'a,
    active: bool,
) -> PickList<'a, T, L, V, M>
where
    T: PartialEq + Clone + 'a,
    L: Borrow<[T]> + 'a,
    V: Borrow<T> + 'a,
    M: Clone,
{
    let list = pick_list(options, selected, to_string, on_select);
    if !active {
        return list;
    }
    list.style(|theme: &Theme, status| {
        let style = pick_list_style::default(theme, status);
        pick_list_style::Style {
            border: Border {
                color: theme.palette().primary.strong.color,
                width: ACTIVE_TOOL_BORDER,
                ..style.border
            },
            ..style
        }
    })
}

pub fn checkbox<'a, M>(content: impl IntoFragment<'a>, checked: bool) -> Checkbox<'a, M> {
    Checkbox::new(checked)
        .label(content)
        .size(CHECKBOX_SIZE)
        .spacing(CHECKBOX_SPACING)
        .text_size(TEXT_SIZE)
        .line_height(Pixels(LINE_HEIGHT))
}

pub fn framed<'a, M>(content: impl Into<Element<'a, M>>) -> Container<'a, Element<'a, M>> {
    Container::new(content.into())
        .padding(FRAMED_INSET)
        .style(container::bordered_box)
}

pub fn surface<'a, M>(content: impl Into<Element<'a, M>>) -> Container<'a, Element<'a, M>> {
    Container::new(content.into())
        .padding(FRAMED_INSET)
        .style(container::rounded_box)
}

pub fn tooltip<'a, M: 'a>(
    content: impl Into<Element<'a, M>>,
    text: impl IntoFragment<'a>,
) -> Element<'a, M> {
    let text: Element<'a, M> = label(text).boxed();
    let bubble = surface(text).padding(TOOLTIP_PADDING);
    Tooltip::new(content.into(), bubble).boxed()
}
