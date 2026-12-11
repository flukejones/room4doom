//! The line inspector: flags, special and tag, and both sides' textures and offsets.

use editor_core::LineFlags;
use iced::Length;
use iced::alignment::Vertical;
use iced::widget::{Row, Widget as _};
use ui_common::metrics::GAP;
use ui_common::widgets::{button, checkbox, label, pick_list};
use ui_common::{Element, form};

use super::actions::{common_flag, lines};
use super::{Choice, FieldKey, INLINE_SPACING, Message, Owner, SideField, browsed, input};
use crate::dialogs::asset_picker::actions::TexBrowseTarget;
use crate::level_editor::state::TexSlot;
use crate::tabs::map_editor::MapTab;

const FLAGS: [(&str, LineFlags); 8] = [
    ("Impassable", LineFlags::BLOCKING),
    ("Block monsters", LineFlags::BLOCK_MONSTERS),
    ("Two sided", LineFlags::TWO_SIDED),
    ("Upper unpegged", LineFlags::UNPEG_TOP),
    ("Lower unpegged", LineFlags::UNPEG_BOTTOM),
    ("Secret", LineFlags::SECRET),
    ("Block sound", LineFlags::BLOCK_SOUND),
    ("Hidden", LineFlags::UNMAPPED),
];
/// Texture rows: label, field, then the front and back picker slots.
const TEXTURES: [(&str, SideField, TexSlot, TexSlot); 3] = [
    ("Upper", SideField::Top, TexSlot::FrontTop, TexSlot::BackTop),
    (
        "Middle",
        SideField::Middle,
        TexSlot::FrontMid,
        TexSlot::BackMid,
    ),
    (
        "Lower",
        SideField::Bottom,
        TexSlot::FrontBottom,
        TexSlot::BackBottom,
    ),
];

pub(super) fn view(tab: &MapTab) -> Option<Element<'_, Message>> {
    let (owner, lines) = lines(&tab.editor)?;
    let flags = Row::with_children(FLAGS.map(|(name, bit)| {
        checkbox(name, common_flag(&lines, bit))
            .on_toggle(move |on| Message::LineFlag(bit, on))
            .boxed()
    }))
    .spacing(GAP)
    .wrap()
    .vertical_spacing(INLINE_SPACING);
    let specials = tab.models.line_specials.as_slice();
    let special = tab
        .document
        .drafts
        .text(&owner, FieldKey::LineSpecial)
        .trim()
        .parse::<i32>()
        .ok();
    let selected = special.and_then(|value| specials.iter().find(|c| c.value == value));
    let preset = pick_list(
        specials,
        selected,
        |choice: &Choice| choice.label.clone(),
        |choice: Choice| Message::LinePreset(choice.value),
    )
    .width(Length::Fill);
    let mut rows: Vec<Element<'_, Message>> = vec![
        flags.boxed(),
        form::field("Special", input(tab, &owner, FieldKey::LineSpecial)),
        form::field("Preset", preset.boxed()),
        form::field("Tag", input(tab, &owner, FieldKey::LineTag)),
        side(tab, &owner, false),
    ];
    if lines.iter().any(|line| line.back.is_some()) {
        rows.push(side(tab, &owner, true));
    }
    rows.push(button("Flip line").on_press(Message::FlipLine).boxed());
    Some(form::section("Line", rows))
}

fn side<'a>(tab: &'a MapTab, owner: &Owner, back: bool) -> Element<'a, Message> {
    let key = |part| FieldKey::Side {
        back,
        part,
    };
    let mut rows: Vec<Element<'a, Message>> = TEXTURES
        .iter()
        .map(|&(name, part, front_slot, back_slot)| {
            let slot = if back { back_slot } else { front_slot };
            form::field(
                name,
                browsed(tab, owner, key(part), TexBrowseTarget::LineSlot(slot)),
            )
        })
        .collect();
    let offsets = Row::with_children([
        label("X").boxed(),
        input(tab, owner, key(SideField::X)),
        label("Y").boxed(),
        input(tab, owner, key(SideField::Y)),
    ])
    .spacing(GAP)
    .align_y(Vertical::Center);
    rows.push(form::field("Offsets", offsets.boxed()));
    form::section(if back { "Back" } else { "Front" }, rows)
}
