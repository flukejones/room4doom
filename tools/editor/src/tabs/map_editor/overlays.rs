//! Layers over the canvas: the texture preview card, the line-drag choice, the trim panel and cursor coordinates.

use iced::alignment::{Horizontal, Vertical};
use iced::widget::image::Handle;
use iced::widget::{self, Column, Container, Image, Row, Text, Widget as _, opaque, pin};
use iced::{Length, Point};
use ui_common::Element;
use ui_common::appearance::CanvasColors;
use ui_common::draft::{NumberField, number_field};
use ui_common::metrics::GAP;
use ui_common::widgets::{Button, Field, Panel};

use super::preview::{Card, WallSide};
use super::{MapCommand, MapTab, Message as MapMessage, Trim};
use crate::app::action::Action;
use crate::app::preferences::PreviewMode;
use crate::app::session::Session;

pub(super) const RADIUS_FIELD: widget::Id = widget::Id::new("map-fillet-radius");
pub(super) const SEGMENTS_FIELD: widget::Id = widget::Id::new("map-fillet-segments");
pub(super) const DISTANCE_FIELD: widget::Id = widget::Id::new("map-chamfer-distance");
const DEFAULT_RADIUS: i32 = 32;
const DEFAULT_SEGMENTS: i32 = 4;
const DEFAULT_DISTANCE: i32 = 16;
const MAX_LENGTH: i32 = 32767;
const MAX_SEGMENTS: i32 = 64;
/// Room kept for a following card before it is pushed back inside the canvas.
const CARD_EXTENT: f32 = 160.;
const CHOICE_WIDTH: f32 = 120.;
const CHOICE_EXTENT: [f32; 2] = [124., 100.];
const TRIM_WIDTH: f32 = 240.;
pub(super) const TRIM_INSET: f32 = 16.;
const COORDS_OFFSET: [f32; 2] = [12., -16.];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TrimField {
    Radius,
    Segments,
    Distance,
}

/// Fillet and chamfer parameters; they persist between trims of one document.
pub(crate) struct TrimFields {
    radius: NumberField,
    segments: NumberField,
    distance: NumberField,
}

#[derive(Clone, Debug)]
pub(crate) enum Message {
    LineChoice { extrude: bool },
    TrimInput(TrimField, String),
    TrimStep(TrimField, i32),
    TrimSubmit(TrimField),
    TrimApply,
    TrimCancel,
}

impl TrimField {
    pub(super) fn from_id(id: &widget::Id) -> Option<Self> {
        [
            (RADIUS_FIELD, Self::Radius),
            (SEGMENTS_FIELD, Self::Segments),
            (DISTANCE_FIELD, Self::Distance),
        ]
        .into_iter()
        .find_map(|(field, which)| (field == *id).then_some(which))
    }
}

impl Default for TrimFields {
    fn default() -> Self {
        Self {
            radius: NumberField::new(DEFAULT_RADIUS, 1..=MAX_LENGTH),
            segments: NumberField::new(DEFAULT_SEGMENTS, 1..=MAX_SEGMENTS),
            distance: NumberField::new(DEFAULT_DISTANCE, 1..=MAX_LENGTH),
        }
    }
}

impl TrimFields {
    pub(super) fn field(&mut self, which: TrimField) -> &mut NumberField {
        match which {
            TrimField::Radius => &mut self.radius,
            TrimField::Segments => &mut self.segments,
            TrimField::Distance => &mut self.distance,
        }
    }

    fn command(&mut self, trim: Trim) -> MapCommand {
        match trim {
            Trim::Fillet => MapCommand::Fillet(self.radius.commit(), self.segments.commit()),
            Trim::Chamfer => MapCommand::Chamfer(self.distance.commit()),
        }
    }
}

pub(super) fn update(
    tab: &mut MapTab,
    session: &mut Session,
    colours: &CanvasColors,
    message: Message,
) -> Action {
    match message {
        Message::LineChoice {
            extrude,
        } => {
            let command = if extrude {
                MapCommand::LineDragExtrude
            } else {
                MapCommand::LineDragMove
            };
            return tab.dispatch(session, colours, &[command]);
        }
        Message::TrimInput(which, text) => {
            tab.document.trim_fields.field(which).input(text);
        }
        Message::TrimStep(which, delta) => {
            tab.document.trim_fields.field(which).step(delta);
        }
        Message::TrimSubmit(which) => {
            tab.document.trim_fields.field(which).commit();
        }
        Message::TrimApply => {
            if let Some(trim) = tab.document.trim.take() {
                let command = tab.document.trim_fields.command(trim);
                return tab.dispatch(session, colours, &[command]);
            }
        }
        Message::TrimCancel => tab.document.trim = None,
    }
    Action::None
}

/// Every layer to stack over the canvas, bottom first; the trim panel floats above them.
pub(super) fn view<'a>(tab: &'a MapTab, session: &Session) -> Vec<Element<'a, MapMessage>> {
    [hover_card(tab, session), coordinates(tab), line_choice(tab)]
        .into_iter()
        .flatten()
        .collect()
}

fn image(handle: &Handle, size: [f32; 2]) -> Element<'static, MapMessage> {
    Image::new(handle.clone())
        .width(size[0])
        .height(size[1])
        .boxed()
}

fn card(card: &Card) -> Element<'static, MapMessage> {
    let content = match card {
        Card::Wall {
            front,
            back,
        } => Row::with_children(
            [front, back]
                .into_iter()
                .flatten()
                .map(|side: &WallSide| image(&side.image, side.size)),
        )
        .spacing(GAP)
        .boxed(),
        Card::Sector {
            ceiling,
            floor,
            side,
        } => Column::with_children([image(ceiling, [*side, *side]), image(floor, [*side, *side])])
            .spacing(GAP)
            .boxed(),
    };
    Panel::card(content).boxed()
}

/// `at` pulled back so a panel of `extent` stays inside the canvas.
fn clamp(at: [f32; 2], extent: [f32; 2], viewport: [f32; 2]) -> Point {
    Point::new(
        at[0].min(viewport[0] - extent[0]).max(0.),
        at[1].min(viewport[1] - extent[1]).max(0.),
    )
}

fn hover_card<'a>(tab: &'a MapTab, session: &Session) -> Option<Element<'a, MapMessage>> {
    let shown = card(tab.document.hover.card.as_ref()?);
    if session.prefs.preview_mode == PreviewMode::PinnedCorner {
        return Some(
            Container::new(shown)
                .padding(GAP)
                .width(Length::Fill)
                .height(Length::Fill)
                .align_x(Horizontal::Left)
                .align_y(Vertical::Bottom)
                .boxed(),
        );
    }
    let viewport = tab.editor.camera.viewport();
    let at = clamp(tab.document.hover.at, [CARD_EXTENT, CARD_EXTENT], viewport);
    Some(pin(shown).position(at).boxed())
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "display coordinates round floating point Doom units"
)]
fn coordinates(tab: &MapTab) -> Option<Element<'_, MapMessage>> {
    let document = &tab.document;
    if document.trim.is_some() || document.line_drag.is_some() || document.context.is_some() {
        return None;
    }
    let [x, y] = document.gestures.hover_at?;
    let [wx, wy] = tab.editor.cursor_world;
    let text = format!("({}, {})", wx.round() as i32, wy.round() as i32);
    let at = Point::new(
        (x + COORDS_OFFSET[0]).max(0.),
        (y + COORDS_OFFSET[1]).max(0.),
    );
    Some(pin(Text::new(text)).position(at).boxed())
}

fn line_choice(tab: &MapTab) -> Option<Element<'_, MapMessage>> {
    let drag = tab.document.line_drag?;
    let buttons =
        Column::with_children([("Move", false), ("Extrude", true)].map(|(name, extrude)| {
            Button::tool(name, drag.extrude == extrude)
                .width(Length::Fill)
                .on_press(MapMessage::HoverCard(Message::LineChoice {
                    extrude,
                }))
                .boxed()
        }))
        .spacing(GAP)
        .width(Length::Fill)
        .boxed();
    let at = clamp(drag.at, CHOICE_EXTENT, tab.editor.camera.viewport());
    let shown = Panel::card(buttons).width(CHOICE_WIDTH).boxed();
    Some(pin(opaque(shown)).position(at).boxed())
}

/// The open fillet or chamfer panel, floated modally over the canvas by `layout`.
pub(super) fn trim_panel(tab: &MapTab) -> Option<Element<'_, MapMessage>> {
    let fields = &tab.document.trim_fields;
    let shown = match tab.document.trim? {
        Trim::Fillet => vec![
            ("Radius", RADIUS_FIELD, TrimField::Radius, &fields.radius),
            (
                "Segments",
                SEGMENTS_FIELD,
                TrimField::Segments,
                &fields.segments,
            ),
        ],
        Trim::Chamfer => vec![(
            "Distance",
            DISTANCE_FIELD,
            TrimField::Distance,
            &fields.distance,
        )],
    };
    let mut rows: Vec<Element<'_, MapMessage>> = shown
        .into_iter()
        .map(|(name, id, which, field)| {
            let control = number_field(
                id,
                field,
                move |text| MapMessage::HoverCard(Message::TrimInput(which, text)),
                move |delta| MapMessage::HoverCard(Message::TrimStep(which, delta)),
                MapMessage::HoverCard(Message::TrimSubmit(which)),
            );
            Field::new(name, control).boxed()
        })
        .collect();
    let buttons = Row::with_children([
        Button::new("Cancel")
            .on_press(MapMessage::HoverCard(Message::TrimCancel))
            .boxed(),
        Button::new("Apply")
            .primary()
            .on_press(MapMessage::HoverCard(Message::TrimApply))
            .boxed(),
    ])
    .spacing(GAP);
    rows.push(
        Container::new(buttons)
            .width(Length::Fill)
            .align_x(Horizontal::Right)
            .boxed(),
    );
    let content = Column::with_children(rows).spacing(GAP).boxed();
    Some(Panel::card(content).width(TRIM_WIDTH).boxed())
}
