//! Draw settings: heights and textures the DRAW tool gives new geometry.

use iced::alignment::Vertical;
use iced::widget::{Row, Widget as _};
use ui_common::widgets::button;
use ui_common::{Element, form};

use super::{DrawField, FieldKey, INLINE_SPACING, Message, Owner, input};
use crate::dialogs::asset_picker::actions::TexBrowseTarget;
use crate::level_editor::tool::Tool;
use crate::tabs::map_editor::MapTab;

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
        let control = input(tab, &Owner::Brush, FieldKey::Draw(field));
        let control = match browse {
            Some((caption, target)) => {
                let browse: Element<'_, Message> =
                    button(caption).on_press(Message::Browse(target)).boxed();
                Row::with_children([control, browse])
                    .spacing(INLINE_SPACING)
                    .align_y(Vertical::Center)
                    .boxed()
            }
            None => control,
        };
        form::field(name, control)
    });
    Some(form::section("Draw settings", rows))
}
