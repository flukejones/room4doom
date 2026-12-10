//! The thing inspector: type, angle and options for the selection or the placement template.

use editor_core::ThingFlags;
use iced::Length;
use iced::widget::Widget as _;
use ui_common::widgets::{checkbox, pick_list};
use ui_common::{Element, form};

use super::actions::{fold_common, things};
use super::{Choice, FieldKey, Message, Owner, input};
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
    let picker = pick_list(
        types,
        selected,
        |choice: &Choice| choice.label.clone(),
        |choice: Choice| Message::ThingType(choice.value),
    )
    .width(Length::Fill);
    let mut rows: Vec<Element<'_, Message>> = vec![
        form::field("Type", picker.boxed()),
        form::field("Angle", input(tab, &owner, FieldKey::ThingAngle)),
    ];
    rows.extend(OPTIONS.iter().map(|&(name, bit)| {
        checkbox(name, option(bit))
            .on_toggle(move |on| Message::ThingOption(bit, on))
            .boxed()
    }));
    Some(form::section("Thing", rows))
}
