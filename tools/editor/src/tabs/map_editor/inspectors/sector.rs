//! The sector inspector: heights, lighting, special, tag and flats.

use editor_core::ArenaKey as _;
use iced::Length;
use iced::widget::Widget as _;
use ui_common::widgets::{button, label, pick_list};
use ui_common::{Element, form};

use super::actions::sector;
use super::{Choice, FieldKey, Message, SectorField, browsed, input};
use crate::dialogs::asset_picker::actions::TexBrowseTarget;
use crate::level_editor::state::FlatSlot;
use crate::tabs::map_editor::MapTab;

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
    let mut rows: Vec<Element<'_, Message>> = Vec::with_capacity(10);
    rows.push(form::field("Index", label(key.slot().to_string()).boxed()));
    rows.extend(
        NUMBERS
            .iter()
            .map(|&(name, field)| form::field(name, input(tab, &owner, FieldKey::Sector(field)))),
    );
    let specials = tab.models.sector_specials.as_slice();
    let special = tab
        .document
        .drafts
        .text(&owner, FieldKey::Sector(SectorField::Special))
        .trim()
        .parse::<i32>()
        .ok();
    let selected = special.and_then(|value| specials.iter().find(|c| c.value == value));
    let preset = pick_list(
        specials,
        selected,
        |choice: &Choice| choice.label.clone(),
        |choice: Choice| Message::SectorPreset(choice.value),
    )
    .width(Length::Fill);
    rows.push(form::field("Special preset", preset.boxed()));
    rows.extend(FLATS.iter().map(|&(name, field, slot)| {
        form::field(
            name,
            browsed(
                tab,
                &owner,
                FieldKey::Sector(field),
                TexBrowseTarget::SectorSlot(slot),
            ),
        )
    }));
    rows.push(button("New sector").on_press(Message::NewSector).boxed());
    Some(form::section("Sector", rows))
}
