//! Layout of the texture editor tab.

use editor_core::{PatchPlacement, TextureDef};
use iced::Length;
use iced::alignment::Vertical;
use iced::widget::{Column, Row, Scrollable, Widget as _, space, text};
use ui_common::Element;
use ui_common::draft::number_field;
use ui_common::form::{field, section};
use ui_common::icons::{Icon, icon};
use ui_common::metrics::{GAP, LABEL_WIDTH, NUMBER_FIELD_WIDTH, ROW_MIN, TEXT_SIZE};
use ui_common::virtual_list::virtual_list;
use ui_common::widgets::{
    button, framed, label, pick_list, row_label, text_field, tool_button, tooltip,
};

use super::preview::preview;
use super::{EditAction, Field, Message, PATCH_NAME_FIELD, TEXTURE_LIST, TextureTab};
use crate::app::session::Session;
use crate::assets::EditorAssets;
use crate::assets::palette::COLORMAP_LEVELS;

const LIST_WIDTH: f32 = 240.;
const PREVIEW_HEIGHT: f32 = 320.;
const PROPERTIES_WIDTH: f32 = LABEL_WIDTH + NUMBER_FIELD_WIDTH + 3. * GAP;
/// Full bright, then each COLORMAP light level.
const COLORMAPS: [Option<usize>; COLORMAP_LEVELS + 1] = {
    let mut levels = [None; COLORMAP_LEVELS + 1];
    let mut level = 0;
    while level < COLORMAP_LEVELS {
        levels[level + 1] = Some(level);
        level += 1;
    }
    levels
};

impl TextureTab {
    pub(crate) fn view<'a>(&'a self, session: &'a Session) -> Element<'a, Message> {
        let assets = session.assets.as_ref();
        let def = self.current.and_then(|index| assets?.textures().get(index));
        let header = Row::with_children([
            label("Texture editor").boxed(),
            button("Undo")
                .on_press(Message::Edit(EditAction::Undo))
                .boxed(),
            button("Redo")
                .on_press(Message::Edit(EditAction::Redo))
                .boxed(),
            button("Save project").on_press(Message::Save).boxed(),
        ])
        .spacing(GAP)
        .align_y(Vertical::Center);
        let details = Row::with_children([self.properties(), self.patches(def)])
            .spacing(GAP)
            .height(Length::Fill);
        let editor = Column::with_children([self.preview_panel(), details.boxed()])
            .spacing(GAP)
            .width(Length::Fill)
            .height(Length::Fill);
        let body = Row::with_children([self.texture_list(assets), editor.boxed()])
            .spacing(GAP)
            .height(Length::Fill);
        Column::with_children([header.boxed(), body.boxed()])
            .spacing(GAP)
            .padding(GAP)
            .width(Length::Fill)
            .height(Length::Fill)
            .boxed()
    }

    fn texture_list<'a>(&'a self, assets: Option<&'a EditorAssets>) -> Element<'a, Message> {
        let title = assets.map_or_else(
            || "No WAD loaded".to_owned(),
            |assets| {
                assets
                    .group_label(assets.active_group())
                    .unwrap_or_default()
            },
        );
        let textures = assets.map_or(&[][..], EditorAssets::textures);
        let actions = Row::with_children([
            button("New").on_press(Message::NewTexture).boxed(),
            button("Duplicate")
                .on_press(Message::DuplicateTexture)
                .boxed(),
            button("Delete").on_press(Message::DeleteTexture).boxed(),
        ])
        .spacing(GAP);
        let list = virtual_list(
            TEXTURE_LIST,
            &self.texture_scroll,
            textures.len(),
            ROW_MIN,
            move |index| {
                tool_button(
                    row_label(textures[index].name.as_str()).boxed(),
                    self.current == Some(index),
                )
                .width(Length::Fill)
                .height(Length::Fill)
                .on_press(Message::Select(index))
                .boxed()
            },
            Message::TexturesScrolled,
        );
        let content = Column::with_children([
            label(title).boxed(),
            actions.boxed(),
            button("Animations…").on_press(Message::Animations).boxed(),
            list,
        ])
        .spacing(GAP);
        framed(content.boxed())
            .padding(GAP)
            .width(LIST_WIDTH)
            .height(Length::Fill)
            .boxed()
    }

    fn preview_panel(&self) -> Element<'_, Message> {
        let canvas = self.preview.as_ref().map_or_else(
            || space().boxed(),
            |shown| preview(&shown.image, shown.size),
        );
        framed(section("Texture preview", [canvas]))
            .padding(GAP)
            .width(Length::Fill)
            .height(PREVIEW_HEIGHT)
            .boxed()
    }

    fn properties(&self) -> Element<'_, Message> {
        let colormap = pick_list(
            COLORMAPS,
            Some(self.colormap),
            |level| colormap_label(*level),
            Message::Colormap,
        );
        let mut rows = vec![field("Colormap", colormap.boxed())];
        for (name, key) in [("Width", Field::Width), ("Height", Field::Height)] {
            rows.extend(self.number(key).map(|control| field(name, control)));
        }
        rows.push(label(self.status.as_str()).style(text::secondary).boxed());
        framed(section("Texture properties", rows))
            .padding(GAP)
            .width(PROPERTIES_WIDTH)
            .height(Length::Fill)
            .boxed()
    }

    fn patches<'a>(&'a self, def: Option<&'a TextureDef>) -> Element<'a, Message> {
        let name = text_field(PATCH_NAME_FIELD, "Patch name", self.patch_name.text())
            .on_input(Message::PatchNameInput)
            .on_submit(Message::PatchNameSubmit);
        let actions = Row::with_children([
            button("Add patch").on_press(Message::AddPatch).boxed(),
            button("Browse…").on_press(Message::BrowsePatches).boxed(),
            button("Import PNG…").on_press(Message::ImportPng).boxed(),
        ])
        .spacing(GAP);
        let patches = def.map_or(&[][..], |def| def.patches.as_slice());
        let rows = Column::with_children(
            patches
                .iter()
                .enumerate()
                .map(|(index, patch)| self.patch_row(index, patch)),
        )
        .spacing(GAP / 2.)
        .width(Length::Fill);
        let list: Scrollable<'a, Message, Column<Element<'a, Message>>> = Scrollable::new(rows)
            .width(Length::Fill)
            .height(Length::Fill);
        framed(section(
            "Patches",
            [field("Patch", name.boxed()), actions.boxed(), list.boxed()],
        ))
        .padding(GAP)
        .width(Length::Fill)
        .height(Length::Fill)
        .boxed()
    }

    fn patch_row<'a>(&'a self, index: usize, patch: &'a PatchPlacement) -> Element<'a, Message> {
        let mut row = vec![
            tool_button(
                row_label(patch.patch.as_str()).boxed(),
                self.selected_patch == Some(index),
            )
            .width(Length::Fill)
            .on_press(Message::SelectPatch(index))
            .boxed(),
        ];
        for (name, origin) in [("X", Field::PatchX(index)), ("Y", Field::PatchY(index))] {
            if let Some(control) = self.number(origin) {
                row.push(label(name).boxed());
                row.push(control);
            }
        }
        let delete = tool_button(icon(Icon::Trash, TEXT_SIZE, text::secondary), false)
            .on_press(Message::DeletePatch(index));
        row.push(tooltip(delete.boxed(), "Remove patch"));
        Row::with_children(row)
            .spacing(GAP)
            .width(Length::Fill)
            .align_y(Vertical::Center)
            .boxed()
    }

    /// The stepper for `key`, once the field has a draft.
    fn number(&self, key: Field) -> Option<Element<'_, Message>> {
        let draft = self.numbers.get(&key)?;
        Some(number_field(
            key.id(),
            &draft.field,
            move |text| Message::Number(key, text),
            move |delta| Message::Step(key, delta),
            Message::Submit(key),
        ))
    }
}

fn colormap_label(level: Option<usize>) -> String {
    level.map_or_else(
        || "Full bright".to_owned(),
        |level| format!("Light level {level}"),
    )
}
