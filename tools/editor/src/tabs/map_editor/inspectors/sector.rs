//! The sector inspector: heights, lighting, special, tag and flats.

use editor_core::ArenaKey as _;
use iced::Length;
use iced::alignment::Vertical;
use iced::widget::{PickList, Row, Text, TextInput, Widget as _};
use ui_common::Element;
use ui_common::metrics::{CONTROL_PADDING, FIELD_PADDING};
use ui_common::widgets::{Button, Field, Section};

use super::actions::sector;
use super::{FieldKey, Message, SectorField};
use crate::defaults::Choice;
use crate::dialogs::asset_picker::actions::TexBrowseTarget;
use crate::level_editor::state::FlatSlot;
use crate::tabs::map_editor::{INLINE_SPACING, MapTab};

const NUMBERS: [(&str, SectorField); 5] = [
    ("Floor", SectorField::Floor),
    ("Ceiling", SectorField::Ceiling),
    ("Light", SectorField::Light),
    ("Special", SectorField::Special),
    ("Tag", SectorField::Tag),
];
const FLATS: [(&str, SectorField, FlatSlot); 2] = [
    ("Floor flat", SectorField::FloorFlat, FlatSlot::Floor),
    ("Ceiling flat", SectorField::CeilingFlat, FlatSlot::Ceil),
];

pub(super) fn view(tab: &MapTab) -> Option<Element<'_, Message>> {
    let key = tab.editor.current_sector?;
    let (owner, _) = sector(&tab.editor)?;
    let field = |part: SectorField| {
        let key = FieldKey::Sector(part);
        TextInput::new("", tab.document.drafts.text(&owner, key))
            .id(key.id())
            .padding(FIELD_PADDING)
            .on_input(move |text| Message::Field(key, text))
            .on_submit(Message::Submit)
            .boxed()
    };
    let mut rows: Vec<Element<'_, Message>> = Vec::with_capacity(10);
    rows.push(Field::new("Index", Text::new(key.slot().to_string()).boxed()).boxed());
    rows.extend(
        NUMBERS
            .iter()
            .map(|&(name, number)| Field::new(name, field(number)).boxed()),
    );
    let specials = tab.models.sector_specials.as_slice();
    let special = tab
        .document
        .drafts
        .number(&owner, FieldKey::Sector(SectorField::Special));
    let selected = special.and_then(|value| specials.iter().find(|c| c.value == value));
    let preset = PickList::new(selected, specials, Choice::to_string)
        .on_select(|choice: Choice| Message::SectorPreset(choice.value))
        .padding(CONTROL_PADDING)
        .width(Length::Fill);
    rows.push(Field::new("Special preset", preset.boxed()).boxed());
    rows.extend(FLATS.iter().map(|&(name, flat, slot)| {
        let browse = Button::new("…")
            .on_press(Message::Browse(TexBrowseTarget::SectorSlot(slot)))
            .boxed();
        let control = Row::with_children([field(flat), browse])
            .spacing(INLINE_SPACING)
            .align_y(Vertical::Center)
            .boxed();
        Field::new(name, control).boxed()
    }));
    rows.push(
        Button::new("New sector")
            .on_press(Message::NewSector)
            .boxed(),
    );
    Some(Section::new("Sector", rows).boxed())
}
