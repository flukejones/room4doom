//! Batch remapping of things, textures, flats and specials.

pub(crate) mod actions;

use iced::Length;
use iced::widget::{self, Column, Widget as _};
use ui_common::draft::Draft;
use ui_common::metrics::GAP;
use ui_common::widgets::{label, pick_list, primary_button, text_field};
use ui_common::{Element, form};

use super::{Control, Message as DialogMessage};
use crate::app::session::Session;
use crate::level_editor::LevelEditorState;
use crate::level_editor::remap::RemapKind;
use crate::level_editor::state::Damage;

const KINDS: [(RemapKind, &str); 5] = [
    (RemapKind::Thing, "Things"),
    (RemapKind::Texture, "Textures"),
    (RemapKind::Flat, "Flats"),
    (RemapKind::LineSpecial, "Line specials"),
    (RemapKind::SectorSpecial, "Sector specials"),
];

#[derive(Clone, Debug)]
pub(crate) enum Message {
    Kind(RemapKind),
    To(usize, String),
    Apply,
}

/// One value the map uses, shown by `label`, and the replacement typed for it.
pub(crate) struct RemapRow {
    pub(crate) from: String,
    pub(crate) label: String,
    pub(crate) to: Draft,
}

pub(crate) struct RemapDraft {
    pub(crate) kind: RemapKind,
    pub(crate) rows: Vec<RemapRow>,
    pub(crate) status: String,
}

impl From<Message> for DialogMessage {
    fn from(message: Message) -> Self {
        Self::Control(Control::Remap(message))
    }
}

impl Default for RemapDraft {
    fn default() -> Self {
        Self {
            kind: RemapKind::Thing,
            rows: Vec::new(),
            status: String::new(),
        }
    }
}

pub(super) fn update(
    remap: &mut RemapDraft,
    session: &mut Session,
    editor: &mut LevelEditorState,
    message: Message,
) -> Damage {
    match message {
        Message::Kind(kind) => actions::kind_changed(remap, session, editor, kind),
        Message::To(row, text) => {
            if let Some(row) = remap.rows.get_mut(row) {
                row.to.edit(text);
            }
        }
        Message::Apply => return actions::apply(remap, session, editor),
    }
    Damage::None
}

fn row_id(index: usize) -> widget::Id {
    widget::Id::from(format!("dialog-remap-{index}"))
}

pub(super) fn row_of(remap: &RemapDraft, id: &widget::Id) -> Option<usize> {
    (0..remap.rows.len()).find(|index| row_id(*index) == *id)
}

pub(super) fn view(remap: &RemapDraft) -> Element<'_, DialogMessage> {
    let selected = KINDS.iter().find(|(kind, _)| *kind == remap.kind).copied();
    let kind = pick_list(
        KINDS,
        selected,
        |(_, name): &(RemapKind, &str)| (*name).to_owned(),
        |(kind, _)| DialogMessage::from(Message::Kind(kind)),
    )
    .width(Length::Fill);
    let mut rows = Vec::with_capacity(remap.rows.len() + 3);
    rows.push(form::field("Kind", kind.boxed()));
    rows.extend(remap.rows.iter().enumerate().map(|(index, row)| {
        let to = text_field(row_id(index), "", row.to.text())
            .on_input(move |text| DialogMessage::from(Message::To(index, text)));
        form::field(row.label.as_str(), to.boxed())
    }));
    rows.push(label(remap.status.as_str()).boxed());
    let apply = primary_button("Apply").on_press(DialogMessage::from(Message::Apply));
    rows.push(form::actions([apply.boxed()]));
    Column::with_children(rows).spacing(GAP).boxed()
}

#[cfg(test)]
mod tests {
    use editor_core::Name8;

    use super::*;
    use crate::dialogs::DialogRequest;
    use crate::dialogs::tests::Fixture;

    fn texture(text: &str) -> Name8 {
        Name8::from_dwd_field(text).expect("an eight-character texture name")
    }

    #[test]
    fn texture_remap_by_name_applies_through_the_dialog() {
        let mut fixture = Fixture::doom1();
        let map = fixture.map.editor.map.as_mut().expect("E1M1 is open");
        let line = map.lines.keys().next().expect("E1M1 has lines");
        map.lines[line].front.middle_tex = texture("NOTATEX1");
        fixture.open(DialogRequest::Remap);
        fixture.send(DialogMessage::from(Message::Kind(RemapKind::Texture)));
        let row = fixture
            .dialogs
            .drafts
            .remap
            .rows
            .iter()
            .position(|row| row.from == "NOTATEX1")
            .expect("a texture the WADs lack is listed");

        fixture.send(DialogMessage::from(Message::To(row, "STARG3".to_owned())));
        fixture.send(DialogMessage::from(Message::Apply));

        let map = fixture.map.editor.map.as_ref().expect("E1M1 is open");
        assert_eq!(map.lines[line].front.middle_tex, texture("STARG3"));
        assert_eq!(fixture.dialogs.drafts.remap.status, "changed 1 fields");
    }
}
