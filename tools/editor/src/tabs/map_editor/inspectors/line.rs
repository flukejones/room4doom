//! The line inspector: flags, special and tag, and both sides' textures and offsets.

use editor_core::LineFlags;
use iced::Length;
use iced::alignment::Vertical;
use iced::widget::{Checkbox, PickList, Row, Text, TextInput, Widget as _};
use ui_common::Element;
use ui_common::metrics::{CHECKBOX_SIZE, CHECKBOX_SPACING, CONTROL_PADDING, FIELD_PADDING, GAP};
use ui_common::widgets::{Button, Field, Section};

use super::actions::{common_flag, lines};
use super::{Choice, FieldKey, Message, Owner, SideField};
use crate::dialogs::asset_picker::actions::TexBrowseTarget;
use crate::level_editor::state::TexSlot;
use crate::tabs::map_editor::{INLINE_SPACING, MapTab};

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
        Checkbox::new(common_flag(&lines, bit))
            .label(name)
            .size(CHECKBOX_SIZE)
            .spacing(CHECKBOX_SPACING)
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
    let preset = PickList::new(selected, specials, |choice: &Choice| choice.label.clone())
        .on_select(|choice: Choice| Message::LinePreset(choice.value))
        .padding(CONTROL_PADDING)
        .width(Length::Fill);
    let field = |key: FieldKey| {
        TextInput::new("", tab.document.drafts.text(&owner, key))
            .id(key.id())
            .padding(FIELD_PADDING)
            .on_input(move |text| key.input(text))
            .on_submit(Message::Submit)
            .boxed()
    };
    let mut rows: Vec<Element<'_, Message>> = vec![
        flags.boxed(),
        Field::new("Special", field(FieldKey::LineSpecial)).boxed(),
        Field::new("Preset", preset.boxed()).boxed(),
        Field::new("Tag", field(FieldKey::LineTag)).boxed(),
        side(tab, &owner, false),
    ];
    if lines.iter().any(|line| line.back.is_some()) {
        rows.push(side(tab, &owner, true));
    }
    rows.push(Button::new("Flip line").on_press(Message::FlipLine).boxed());
    Some(Section::new("Line", rows).boxed())
}

fn side<'a>(tab: &'a MapTab, owner: &Owner, back: bool) -> Element<'a, Message> {
    let field = |part| {
        let key = FieldKey::Side {
            back,
            part,
        };
        TextInput::new("", tab.document.drafts.text(owner, key))
            .id(key.id())
            .padding(FIELD_PADDING)
            .on_input(move |text| key.input(text))
            .on_submit(Message::Submit)
            .boxed()
    };
    let mut rows: Vec<Element<'a, Message>> = TEXTURES
        .iter()
        .map(|&(name, part, front_slot, back_slot)| {
            let slot = if back { back_slot } else { front_slot };
            let browse = Button::new("…")
                .on_press(Message::Browse(TexBrowseTarget::LineSlot(slot)))
                .boxed();
            let control = Row::with_children([field(part), browse])
                .spacing(INLINE_SPACING)
                .align_y(Vertical::Center)
                .boxed();
            Field::new(name, control).boxed()
        })
        .collect();
    let offsets = Row::with_children([
        Text::new("X").boxed(),
        field(SideField::X),
        Text::new("Y").boxed(),
        field(SideField::Y),
    ])
    .spacing(GAP)
    .align_y(Vertical::Center);
    rows.push(Field::new("Offsets", offsets.boxed()).boxed());
    Section::new(if back { "Back" } else { "Front" }, rows).boxed()
}
