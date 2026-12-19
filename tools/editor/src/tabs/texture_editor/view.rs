//! Layout of the texture editor tab.

use editor_core::{PatchPlacement, TextureDef};
use iced::Length;
use iced::alignment::Vertical;
use iced::widget::{
    Column, Container, PickList, Row, Scrollable, Text, TextInput, Tooltip, Widget as _, container,
    space, text,
};
use ui_common::Element;
use ui_common::draft::number_field;
use ui_common::metrics::{
    CONTROL_PADDING, FIELD_PADDING, GAP, LABEL_WIDTH, NUMBER_FIELD_WIDTH, SCROLLBAR_SPACING,
    TIGHT_GAP, TOOLTIP_PADDING,
};
use ui_common::widgets::{self, Button, Icon, List, ListRow, Panel, Section};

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
            Text::new("Texture editor").boxed(),
            Button::new("Undo")
                .on_press(Message::Edit(EditAction::Undo))
                .boxed(),
            Button::new("Redo")
                .on_press(Message::Edit(EditAction::Redo))
                .boxed(),
            Button::new("Save project").on_press(Message::Save).boxed(),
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
            Button::new("New").on_press(Message::NewTexture).boxed(),
            Button::new("Duplicate")
                .on_press(Message::DuplicateTexture)
                .boxed(),
            Button::new("Delete")
                .on_press(Message::DeleteTexture)
                .boxed(),
        ])
        .spacing(GAP);
        let list = List::new(textures.len(), move |index| {
            ListRow::new(textures[index].name.as_str())
                .selected(self.current == Some(index))
                .on_press(Message::Select(index))
                .boxed()
        })
        .id(TEXTURE_LIST)
        .reveal(self.current);
        let content = Column::with_children([
            Text::new(title).boxed(),
            actions.boxed(),
            Button::new("Animations…")
                .on_press(Message::Animations)
                .boxed(),
            list.boxed(),
        ])
        .spacing(GAP);
        Panel::new(content.boxed())
            .width(LIST_WIDTH)
            .height(Length::Fill)
            .boxed()
    }

    fn preview_panel(&self) -> Element<'_, Message> {
        let canvas = self.preview.as_ref().map_or_else(
            || space().boxed(),
            |shown| preview(&shown.image, shown.size),
        );
        Panel::new(Section::new("Texture preview", [canvas]).boxed())
            .width(Length::Fill)
            .height(PREVIEW_HEIGHT)
            .boxed()
    }

    fn properties(&self) -> Element<'_, Message> {
        let colormap = PickList::new(Some(self.colormap), COLORMAPS, |level| {
            colormap_label(*level)
        })
        .on_select(Message::Colormap)
        .padding(CONTROL_PADDING);
        let mut rows = vec![widgets::Field::new("Colormap", colormap.boxed()).boxed()];
        for (name, key) in [("Width", Field::Width), ("Height", Field::Height)] {
            rows.extend(
                self.number(key)
                    .map(|control| widgets::Field::new(name, control).boxed()),
            );
        }
        rows.push(
            Text::new(self.status.as_str())
                .style(text::secondary)
                .boxed(),
        );
        Panel::new(Section::new("Texture properties", rows).boxed())
            .width(PROPERTIES_WIDTH)
            .height(Length::Fill)
            .boxed()
    }

    fn patches<'a>(&'a self, def: Option<&'a TextureDef>) -> Element<'a, Message> {
        let name = TextInput::new("Patch name", self.patch_name.text())
            .id(PATCH_NAME_FIELD)
            .padding(FIELD_PADDING)
            .on_input(Message::PatchNameInput)
            .on_submit(Message::PatchNameSubmit);
        let actions = Row::with_children([
            Button::new("Add patch").on_press(Message::AddPatch).boxed(),
            Button::new("Browse…")
                .on_press(Message::BrowsePatches)
                .boxed(),
            Button::new("Import PNG…")
                .on_press(Message::ImportPng)
                .boxed(),
        ])
        .spacing(GAP);
        let patches = def.map_or(&[][..], |def| def.patches.as_slice());
        let rows = Column::with_children(
            patches
                .iter()
                .enumerate()
                .map(|(index, patch)| self.patch_row(index, patch)),
        )
        .spacing(TIGHT_GAP)
        .width(Length::Fill);
        let list = Scrollable::new(rows)
            .spacing(SCROLLBAR_SPACING)
            .width(Length::Fill)
            .height(Length::Fill);
        Panel::new(
            Section::new(
                "Patches",
                [
                    widgets::Field::new("Patch", name.boxed()).boxed(),
                    actions.boxed(),
                    list.boxed(),
                ],
            )
            .boxed(),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .boxed()
    }

    fn patch_row<'a>(&'a self, index: usize, patch: &'a PatchPlacement) -> Element<'a, Message> {
        let mut row = vec![
            ListRow::new(patch.patch.as_str())
                .selected(self.selected_patch == Some(index))
                .on_press(Message::SelectPatch(index))
                .boxed(),
        ];
        for (name, origin) in [("X", Field::PatchX(index)), ("Y", Field::PatchY(index))] {
            if let Some(control) = self.number(origin) {
                row.push(Text::new(name).boxed());
                row.push(control);
            }
        }
        row.push(
            Tooltip::new(
                Button::glyph(Icon::Trash).on_press(Message::DeletePatch(index)),
                Container::new(Text::new("Remove patch"))
                    .padding(TOOLTIP_PADDING)
                    .style(container::rounded_box),
            )
            .boxed(),
        );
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
