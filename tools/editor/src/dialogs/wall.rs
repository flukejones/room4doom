//! The wall editor: elevation preview with selectable texture bands, offsets, heights and a texture grid.

pub(crate) mod actions;

use std::iter;

use iced::widget::image::{FilterMethod, Handle};
use iced::widget::{
    self, Column, Container, Image, Row, Stack, Widget as _, container, mouse_area, pin,
    responsive, space,
};
use iced::{Border, ContentFit, Length, Point, Size, Theme};
use ui_common::draft::{NumberField, number_field};
use ui_common::metrics::GAP;
use ui_common::virtual_list::ListScroll;
use ui_common::widgets::{label, tool_button};
use ui_common::{Element, form};

use super::{Control, MAP_VALUES, Message as DialogMessage, asset_picker};
use crate::app::action::Action;
use crate::app::session::Session;
use crate::boundary::TexSlot;
use crate::components::types::GfxEntry;
use crate::level_editor::LevelEditorState;
use crate::level_editor::state::Damage;
use actions::WallEditDraft;

const FIELDS: [WallField; 4] = [
    WallField::OffsetX,
    WallField::OffsetY,
    WallField::Floor,
    WallField::Ceiling,
];
const SELECTED_STROKE: f32 = 2.;
/// A band boundary: a text-coloured bar with a background-coloured core.
const BOUNDARY_STROKE: f32 = 3.;
const BOUNDARY_CORE: f32 = 1.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WallField {
    OffsetX,
    OffsetY,
    Floor,
    Ceiling,
}

#[derive(Clone, Debug)]
pub(crate) enum Message {
    Side { back: bool },
    Band(TexSlot),
    Input(WallField, String),
    Step(WallField, i32),
    Submit,
    Pick(usize),
}

/// A texture band of the elevation, in logical px from its top at full scale.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct BandRect {
    pub(crate) y: f32,
    pub(crate) h: f32,
    pub(crate) slot: TexSlot,
}

pub(crate) struct WallFields {
    offset_x: NumberField,
    offset_y: NumberField,
    floor: NumberField,
    ceiling: NumberField,
}

pub(crate) struct WallDraft {
    /// The Back tab is showing.
    pub(crate) back: bool,
    pub(crate) has_back: bool,
    pub(crate) image: Option<Handle>,
    /// Logical size of the elevation at full scale.
    pub(crate) size: Size,
    /// Display scale `image` was rendered for.
    pub(crate) ratio: f32,
    pub(crate) bands: Vec<BandRect>,
    pub(crate) selected_slot: TexSlot,
    pub(crate) textures: Vec<GfxEntry>,
    pub(crate) active_index: Option<usize>,
    pub(crate) fields: WallFields,
    pub(crate) edit: Option<WallEditDraft>,
}

impl From<Message> for DialogMessage {
    fn from(message: Message) -> Self {
        Self::Control(Control::Wall(message))
    }
}

impl WallField {
    pub(crate) fn id(self) -> widget::Id {
        widget::Id::new(match self {
            Self::OffsetX => "dialog-wall-offset-x",
            Self::OffsetY => "dialog-wall-offset-y",
            Self::Floor => "dialog-wall-floor",
            Self::Ceiling => "dialog-wall-ceiling",
        })
    }

    pub(super) fn from_id(id: &widget::Id) -> Option<Self> {
        FIELDS.into_iter().find(|field| field.id() == *id)
    }

    fn label(self) -> &'static str {
        match self {
            Self::OffsetX => "Offset X",
            Self::OffsetY => "Offset Y",
            Self::Floor => "Floor height",
            Self::Ceiling => "Ceiling height",
        }
    }
}

impl Default for WallFields {
    fn default() -> Self {
        Self {
            offset_x: NumberField::new(0, MAP_VALUES),
            offset_y: NumberField::new(0, MAP_VALUES),
            floor: NumberField::new(0, MAP_VALUES),
            ceiling: NumberField::new(0, MAP_VALUES),
        }
    }
}

impl WallFields {
    fn get(&self, field: WallField) -> &NumberField {
        match field {
            WallField::OffsetX => &self.offset_x,
            WallField::OffsetY => &self.offset_y,
            WallField::Floor => &self.floor,
            WallField::Ceiling => &self.ceiling,
        }
    }

    pub(super) fn get_mut(&mut self, field: WallField) -> &mut NumberField {
        match field {
            WallField::OffsetX => &mut self.offset_x,
            WallField::OffsetY => &mut self.offset_y,
            WallField::Floor => &mut self.floor,
            WallField::Ceiling => &mut self.ceiling,
        }
    }
}

impl Default for WallDraft {
    fn default() -> Self {
        Self {
            back: false,
            has_back: false,
            image: None,
            size: Size::ZERO,
            ratio: 1.,
            bands: Vec::new(),
            selected_slot: TexSlot::FrontMid,
            textures: Vec::new(),
            active_index: None,
            fields: WallFields::default(),
            edit: None,
        }
    }
}

pub(super) fn view<'a>(wall: &'a WallDraft, scroll: &'a ListScroll) -> Element<'a, DialogMessage> {
    let side = |back: bool, name: &'a str| {
        tool_button(label(name).boxed(), wall.back == back)
            .on_press(DialogMessage::from(Message::Side {
                back,
            }))
            .boxed()
    };
    let mut sides = vec![side(false, "Front")];
    if wall.has_back {
        sides.push(side(true, "Back"));
    }
    let preview = responsive(move |bounds| elevation(wall, bounds)).boxed();
    let fields = FIELDS.map(|field| {
        let control = number_field(
            field.id(),
            wall.fields.get(field),
            move |text| DialogMessage::from(Message::Input(field, text)),
            move |delta| DialogMessage::from(Message::Step(field, delta)),
            DialogMessage::from(Message::Submit),
        );
        form::field(field.label(), control)
    });
    let editing = Column::with_children(iter::once(preview).chain(fields))
        .spacing(GAP)
        .width(Length::FillPortion(9))
        .height(Length::Fill);
    let textures = asset_picker::grid(scroll, &wall.textures, wall.active_index, |index| {
        DialogMessage::from(Message::Pick(index))
    });
    let textures = Container::new(textures)
        .width(Length::FillPortion(11))
        .height(Length::Fill);
    let body = Row::with_children([editing.boxed(), textures.boxed()])
        .spacing(GAP)
        .height(Length::Fill);
    Column::with_children([Row::with_children(sides).spacing(GAP).boxed(), body.boxed()])
        .spacing(GAP)
        .height(Length::Fill)
        .boxed()
}

/// Leaving a field for another side or band first writes what it holds.
pub(super) fn update(
    draft: &mut WallDraft,
    session: &mut Session,
    editor: &mut LevelEditorState,
    message: Message,
) -> (Damage, Action) {
    match message {
        Message::Side {
            back,
        } => {
            let committed = actions::commit(draft, session, editor);
            actions::side_changed(draft, session, editor, back);
            (committed, Action::None)
        }
        Message::Band(slot) => {
            let committed = actions::commit(draft, session, editor);
            actions::select_band(draft, slot);
            (committed, Action::None)
        }
        Message::Input(field, text) => {
            draft.fields.get_mut(field).input(text);
            (Damage::None, Action::None)
        }
        Message::Step(field, delta) => (
            actions::step(draft, session, editor, field, delta),
            Action::None,
        ),
        Message::Submit => (actions::commit(draft, session, editor), Action::Unfocus),
        Message::Pick(index) => (
            actions::pick_texture(draft, session, editor, index),
            Action::None,
        ),
    }
}

/// The elevation fitted to `bounds`, centred across and never enlarged; a press selects the band under it.
fn elevation(wall: &WallDraft, bounds: Size) -> Element<'_, DialogMessage> {
    let Some(image) = &wall.image else {
        return space().boxed();
    };
    let scale = (bounds.width / wall.size.width.max(1.))
        .min(bounds.height / wall.size.height.max(1.))
        .clamp(0., 1.);
    let size = wall.size * scale;
    let origin = Point::new((bounds.width - size.width) / 2., 0.);
    let picture = Image::new(image.clone())
        .width(size.width)
        .height(size.height)
        .content_fit(ContentFit::Fill)
        .filter_method(FilterMethod::Nearest);
    let bands = Column::with_children(wall.bands.iter().map(|band| {
        let cell = Container::new(space())
            .width(size.width)
            .height(band.h * scale);
        let cell = if band.slot == wall.selected_slot {
            cell.style(selected_band)
        } else {
            cell
        };
        mouse_area(cell)
            .on_press(DialogMessage::from(Message::Band(band.slot)))
            .boxed()
    }));
    let mut layers: Vec<Element<'_, DialogMessage>> = vec![
        pin(picture).position(origin).boxed(),
        pin(bands).position(origin).boxed(),
    ];
    layers.extend(wall.bands.iter().skip(1).map(|band| {
        let core = Container::new(space())
            .width(Length::Fill)
            .height(BOUNDARY_CORE)
            .style(boundary_core);
        let bar = Container::new(core)
            .width(size.width)
            .center_y(BOUNDARY_STROKE)
            .style(boundary_bar);
        let y = origin.y + band.y * scale - BOUNDARY_STROKE / 2.;
        pin(bar).position(Point::new(origin.x, y)).boxed()
    }));
    Stack::with_children(layers)
        .width(Length::Fill)
        .height(Length::Fill)
        .boxed()
}

fn selected_band(theme: &Theme) -> container::Style {
    container::Style::default().border(Border {
        color: theme.palette().primary.base.color,
        width: SELECTED_STROKE,
        ..Border::default()
    })
}

fn boundary_bar(theme: &Theme) -> container::Style {
    container::background(theme.palette().background.base.text)
}

fn boundary_core(theme: &Theme) -> container::Style {
    container::background(theme.palette().background.base.color)
}
