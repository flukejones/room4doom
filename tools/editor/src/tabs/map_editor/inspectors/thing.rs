//! The thing inspector: type, angle and options for the selection or the placement template.

use editor_core::ThingFlags;
use iced::Length;
use iced::widget::{Checkbox, PickList, TextInput, Widget as _};
use ui_common::Element;
use ui_common::metrics::{CHECKBOX_SIZE, CHECKBOX_SPACING, CONTROL_PADDING, FIELD_PADDING};
use ui_common::widgets::{Field, Section};

use super::actions::{fold_common, things};
use super::{FieldKey, Message, Owner};
use crate::defaults::Choice;
use crate::tabs::map_editor::MapTab;

const OPTIONS: [(&str, ThingFlags); 5] = [
    ("Easy", ThingFlags::EASY),
    ("Normal", ThingFlags::NORMAL),
    ("Hard", ThingFlags::HARD),
    ("Ambush", ThingFlags::AMBUSH),
    ("Multiplayer only", ThingFlags::MULTIPLAYER),
];

pub(super) fn view(tab: &MapTab) -> Option<Element<'_, Message>> {
    let (owner, things) = things(&tab.editor)?;
    let template = &tab.editor.thing_template;
    let kind = match owner {
        Owner::Template => Some(template.kind),
        _ => fold_common(&things, |thing| thing.kind),
    };
    let option = |bit: ThingFlags| match owner {
        Owner::Template => template.options.contains(bit),
        _ => fold_common(&things, |thing| thing.options.contains(bit)).unwrap_or(false),
    };
    let types = tab.models.thing_types.as_slice();
    let selected = kind.and_then(|kind| types.iter().find(|choice| choice.value == kind));
    let picker = PickList::new(selected, types, Choice::to_string)
        .on_select(|choice: Choice| Message::ThingType(choice.value))
        .padding(CONTROL_PADDING)
        .width(Length::Fill);
    let angle = TextInput::new("", tab.document.drafts.text(&owner, FieldKey::ThingAngle))
        .id(FieldKey::ThingAngle.id())
        .padding(FIELD_PADDING)
        .on_input(|text| Message::Field(FieldKey::ThingAngle, text))
        .on_submit(Message::Submit);
    let mut rows: Vec<Element<'_, Message>> = vec![
        Field::new("Type", picker.boxed()).boxed(),
        Field::new("Angle", angle.boxed()).boxed(),
    ];
    rows.extend(OPTIONS.iter().map(|&(name, bit)| {
        Checkbox::new(option(bit))
            .label(name)
            .size(CHECKBOX_SIZE)
            .spacing(CHECKBOX_SPACING)
            .on_toggle(move |on| Message::ThingOption(bit, on))
            .boxed()
    }));
    Some(Section::new("Thing", rows).boxed())
}
