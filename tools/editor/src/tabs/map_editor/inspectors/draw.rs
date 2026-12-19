//! Draw settings: heights and textures the DRAW tool gives new geometry.

use iced::alignment::Vertical;
use iced::widget::{Row, TextInput, Widget as _};
use ui_common::Element;
use ui_common::metrics::FIELD_PADDING;
use ui_common::widgets::{Button, Field, Section};

use super::{DrawField, FieldKey, Message, Owner};
use crate::dialogs::asset_picker::actions::TexBrowseTarget;
use crate::level_editor::tool::Tool;
use crate::tabs::map_editor::{INLINE_SPACING, MapTab};

/// Label, field and, for a texture, the browse button's label and picker target.
const FIELDS: [(&str, DrawField, Option<Browse>); 5] = [
    ("Floor", DrawField::Floor, None),
    ("Ceiling", DrawField::Ceiling, None),
    (
        "Floor flat",
        DrawField::FloorFlat,
        Some(("Browse floor…", TexBrowseTarget::DrawFloor)),
    ),
    (
        "Ceiling flat",
        DrawField::CeilingFlat,
        Some(("Browse ceiling…", TexBrowseTarget::DrawCeil)),
    ),
    (
        "Wall",
        DrawField::Wall,
        Some(("Browse wall…", TexBrowseTarget::Brush)),
    ),
];

type Browse = (&'static str, TexBrowseTarget);

pub(super) fn view(tab: &MapTab) -> Option<Element<'_, Message>> {
    if !matches!(tab.editor.tool, Tool::Draw(_)) {
        return None;
    }
    let rows = FIELDS.iter().map(|&(name, field, browse)| {
        let key = FieldKey::Draw(field);
        let control = TextInput::new("", tab.document.drafts.text(&Owner::Brush, key))
            .id(key.id())
            .padding(FIELD_PADDING)
            .on_input(move |text| Message::Field(key, text))
            .on_submit(Message::Submit)
            .boxed();
        let control = match browse {
            Some((caption, target)) => {
                let browse = Button::new(caption)
                    .on_press(Message::Browse(target))
                    .boxed();
                Row::with_children([control, browse])
                    .spacing(INLINE_SPACING)
                    .align_y(Vertical::Center)
                    .boxed()
            }
            None => control,
        };
        Field::new(name, control).boxed()
    });
    Some(Section::new("Draw settings", rows).boxed())
}
