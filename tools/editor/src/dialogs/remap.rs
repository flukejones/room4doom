//! Batch remapping of things, textures, flats and specials.

pub(crate) mod actions;

use iced::Length;
use iced::widget::{self, Column, Container, PickList, Scrollable, Text, TextInput, Widget as _};
use ui_common::Element;
use ui_common::draft::Draft;
use ui_common::metrics::{CONTROL_PADDING, FIELD_PADDING, GAP, SCROLLBAR_SPACING};
use ui_common::widgets::{Button, Field};

use super::form::{Cx, Form, Reply};
use super::{Control, DialogKind, Message as DialogMessage};
use crate::app::action::Action;
use crate::app::session::Session;
use crate::level_editor::LevelEditorState;
use crate::level_editor::remap::RemapKind;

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

impl RemapDraft {
    pub(super) fn open(session: &mut Session, editor: &LevelEditorState) -> Self {
        let mut remap = Self {
            kind: RemapKind::Thing,
            rows: Vec::new(),
            status: String::new(),
        };
        actions::kind_changed(&mut remap, session, editor, RemapKind::Thing);
        remap
    }
}

impl Form for RemapDraft {
    fn kind(&self) -> DialogKind {
        DialogKind::Remap
    }

    fn title(&self) -> String {
        "Remap".to_owned()
    }

    fn view(&self) -> Element<'_, DialogMessage> {
        Scrollable::new(view(self))
            .spacing(SCROLLBAR_SPACING)
            .width(Length::Fill)
            .height(Length::Fill)
            .boxed()
    }

    fn update(&mut self, cx: &mut Cx<'_>, control: Control) -> Reply {
        let Control::Remap(message) = control else {
            return Reply::None;
        };
        let editor = &mut cx.map.editor;
        match message {
            Message::Kind(kind) => actions::kind_changed(self, cx.session, editor, kind),
            Message::To(row, text) => {
                if let Some(row) = self.rows.get_mut(row) {
                    row.to.edit(text);
                }
            }
            Message::Apply => {
                return Reply::Edited(actions::apply(self, cx.session, editor), Action::None);
            }
        }
        Reply::None
    }

    fn text_draft(&mut self, id: &widget::Id) -> Option<&mut Draft> {
        let row = (0..self.rows.len()).find(|index| row_id(*index) == *id)?;
        Some(&mut self.rows[row].to)
    }
}

fn row_id(index: usize) -> widget::Id {
    widget::Id::from(format!("dialog-remap-{index}"))
}

fn view(remap: &RemapDraft) -> Element<'_, DialogMessage> {
    let selected = KINDS.iter().find(|(kind, _)| *kind == remap.kind).copied();
    let kind = PickList::new(selected, KINDS, |(_, name): &(RemapKind, &str)| {
        (*name).to_owned()
    })
    .on_select(|(kind, _)| DialogMessage::from(Message::Kind(kind)))
    .padding(CONTROL_PADDING)
    .width(Length::Fill);
    let mut rows = Vec::with_capacity(remap.rows.len() + 3);
    rows.push(Field::new("Kind", kind.boxed()).boxed());
    rows.extend(remap.rows.iter().enumerate().map(|(index, row)| {
        let to = TextInput::new("", row.to.text())
            .id(row_id(index))
            .padding(FIELD_PADDING)
            .on_input(move |text| DialogMessage::from(Message::To(index, text)));
        Field::new(row.label.as_str(), to.boxed()).boxed()
    }));
    rows.push(Text::new(remap.status.as_str()).boxed());
    let apply = Button::new("Apply")
        .primary()
        .on_press(DialogMessage::from(Message::Apply));
    rows.push(Container::new(apply).align_right(Length::Fill).boxed());
    Column::with_children(rows).spacing(GAP).boxed()
}

#[cfg(test)]
mod tests {
    use editor_core::Name8;
    use iced::Size;

    use super::*;
    use crate::dialogs::DialogRequest;
    use crate::dialogs::tests::Fixture;

    const SIZE: Size = Size::new(520., 520.);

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
        let (listed, rows) = fixture.simulate(SIZE, |mut ui| {
            (
                ui.find("NOTATEX1").is_ok(),
                [row_id(0), row_id(1)].map(|id| ui.find(id).is_ok()),
            )
        });
        assert!(listed, "a texture the WADs lack is listed");
        assert_eq!(rows, [true, false], "it is the only row");

        fixture.send(DialogMessage::from(Message::To(0, "STARG3".to_owned())));
        fixture.send(DialogMessage::from(Message::Apply));

        let map = fixture.map.editor.map.as_ref().expect("E1M1 is open");
        assert_eq!(map.lines[line].front.middle_tex, texture("STARG3"));
        assert!(
            fixture.laid_out(SIZE, "changed 1 fields"),
            "the dialog reports the change"
        );
    }
}
