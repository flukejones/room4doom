//! Animation sequence drafts: the project's sequences, a new one to add, and the built-in ones.

use std::iter;
use std::mem;

use editor_core::{AnimDef, Name8};
use iced::Length;
use iced::alignment::Vertical;
use iced::widget::{self, Column, Row, Rule, Widget as _, rule, text};
use ui_common::draft::Draft;
use ui_common::metrics::{GAP, LABEL_WIDTH, SEPARATOR_THICKNESS};
use ui_common::widgets::{button, framed, label, pick_list, text_field};
use ui_common::{Element, form};
use wad::animations::AnimationDef;

use ui_common::virtual_list::ListScroll;

use super::form::{Cx, Form, Reply};
use super::{Control, DialogKind, Message as DialogMessage, scrolling};
use crate::app::action::Action;
use crate::app::session::Session;
use crate::assets::EditorAssets;
use crate::level_editor::state::Damage;
use crate::tabs::texture_editor;

const FIELDS: [AnimField; 3] = [AnimField::Start, AnimField::End, AnimField::Speed];
const KINDS: [(bool, &str); 2] = [(true, "Wall texture"), (false, "Flat")];
const INITIAL_SPEED: &str = "8";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AnimField {
    Start,
    End,
    Speed,
}

#[derive(Clone, Debug)]
pub(crate) enum Message {
    Kind(usize, bool),
    Input(usize, AnimField, String),
    Add,
    Remove(usize),
}

pub(crate) struct AnimationsDraft {
    rows: Vec<SequenceDraft>,
    builtins: Vec<&'static AnimationDef>,
    new: SequenceDraft,
    next_id: usize,
    error: &'static str,
}

struct SequenceDraft {
    id: usize,
    is_texture: bool,
    start: Draft,
    end: Draft,
    speed: Draft,
}

impl From<Message> for DialogMessage {
    fn from(message: Message) -> Self {
        Self::Control(Control::Animations(message))
    }
}

impl AnimField {
    fn label(self) -> &'static str {
        match self {
            Self::Start => "Start",
            Self::End => "End",
            Self::Speed => "Speed",
        }
    }
}

fn field_id(row: usize, field: AnimField) -> widget::Id {
    widget::Id::from(format!("dialog-animation-{row}-{}", field.label()))
}

impl Default for SequenceDraft {
    fn default() -> Self {
        Self {
            id: 0,
            is_texture: true,
            start: Draft::new(String::new()),
            end: Draft::new(String::new()),
            speed: Draft::new(INITIAL_SPEED.to_owned()),
        }
    }
}

impl SequenceDraft {
    fn parse(&self) -> Result<AnimDef, &'static str> {
        let start =
            Name8::from_dwd_field(self.start.text().trim()).map_err(|_| "Invalid start name")?;
        let end = Name8::from_dwd_field(self.end.text().trim()).map_err(|_| "Invalid end name")?;
        if start.is_empty() || end.is_empty() {
            return Err("Start and end names are required");
        }
        Ok(AnimDef {
            is_texture: self.is_texture,
            start,
            end,
            speed: self
                .speed
                .text()
                .trim()
                .parse::<i32>()
                .ok()
                .filter(|&speed| speed > 0)
                .ok_or("Speed must be positive")?,
        })
    }

    fn field(&mut self, field: AnimField) -> &mut Draft {
        match field {
            AnimField::Start => &mut self.start,
            AnimField::End => &mut self.end,
            AnimField::Speed => &mut self.speed,
        }
    }

    fn text(&self, field: AnimField) -> &str {
        match field {
            AnimField::Start => self.start.text(),
            AnimField::End => self.end.text(),
            AnimField::Speed => self.speed.text(),
        }
    }
}

impl AnimationsDraft {
    /// `None` when the assets cannot load.
    pub(super) fn open(session: &mut Session) -> Option<Self> {
        if !session.ensure_assets() {
            return None;
        }
        Some(Self::from_assets(
            session.assets.as_ref().expect("ensured above"),
        ))
    }

    fn from_assets(assets: &EditorAssets) -> Self {
        let rows: Vec<SequenceDraft> = assets
            .animations()
            .iter()
            .enumerate()
            .map(|(id, animation)| SequenceDraft {
                id,
                is_texture: animation.is_texture,
                start: Draft::new(animation.start.as_str().into()),
                end: Draft::new(animation.end.as_str().into()),
                speed: Draft::new(animation.speed.to_string()),
            })
            .collect();
        Self {
            builtins: assets.vanilla_animations().to_vec(),
            next_id: rows.len() + 1,
            new: SequenceDraft {
                id: rows.len(),
                ..Default::default()
            },
            rows,
            error: "",
        }
    }

    fn parse(&self) -> Result<Vec<AnimDef>, &'static str> {
        self.rows.iter().map(SequenceDraft::parse).collect()
    }

    fn edit(&mut self, message: Message) {
        match message {
            Message::Kind(id, is_texture) => {
                if let Some(row) = self.row_mut(id) {
                    row.is_texture = is_texture;
                }
            }
            Message::Input(id, field, text) => {
                if let Some(row) = self.row_mut(id) {
                    row.field(field).edit(text);
                }
            }
            Message::Add => self.add(),
            Message::Remove(id) => self.rows.retain(|row| row.id != id),
        }
    }

    fn draft(&mut self, id: &widget::Id) -> Option<&mut Draft> {
        let (row, field) = self
            .sequences()
            .flat_map(|row| FIELDS.map(|field| (row.id, field)))
            .find(|(row, field)| field_id(*row, *field) == *id)?;
        Some(self.row_mut(row)?.field(field))
    }

    fn sequences(&self) -> impl Iterator<Item = &SequenceDraft> {
        iter::once(&self.new).chain(&self.rows)
    }

    fn row_mut(&mut self, id: usize) -> Option<&mut SequenceDraft> {
        if self.new.id == id {
            Some(&mut self.new)
        } else {
            self.rows.iter_mut().find(|row| row.id == id)
        }
    }

    fn add(&mut self) {
        if let Err(error) = self.new.parse() {
            self.error = error;
            return;
        }
        let new = SequenceDraft {
            id: self.next_id,
            ..Default::default()
        };
        self.next_id = self
            .next_id
            .checked_add(1)
            .expect("animation draft IDs exhausted");
        self.rows.push(mem::replace(&mut self.new, new));
        self.error = "";
    }
}

impl Form for AnimationsDraft {
    fn kind(&self) -> DialogKind {
        DialogKind::Animations
    }

    fn title(&self) -> String {
        "Animations".to_owned()
    }

    fn view<'a>(&'a self, _: &'a ListScroll) -> Element<'a, DialogMessage> {
        scrolling(view(self))
    }

    fn update(&mut self, _: &mut Cx<'_>, control: Control) -> Reply {
        if let Control::Animations(message) = control {
            self.edit(message);
        }
        Reply::None
    }

    fn has_apply(&self) -> bool {
        true
    }

    fn apply(&mut self, _: &mut Cx<'_>) -> Option<(Damage, Action)> {
        match self.parse() {
            Ok(definitions) => Some((
                Damage::None,
                Action::Textures(texture_editor::Message::ApplyAnimations(definitions)),
            )),
            Err(error) => {
                self.error = error;
                None
            }
        }
    }

    fn text_draft(&mut self, id: &widget::Id) -> Option<&mut Draft> {
        self.draft(id)
    }
}

fn view(draft: &AnimationsDraft) -> Element<'_, DialogMessage> {
    let add = button("Add sequence").on_press(DialogMessage::from(Message::Add));
    let separator: Rule<'_> = rule::horizontal(SEPARATOR_THICKNESS);
    let mut controls = vec![fields(&draft.new), add.boxed(), separator.boxed()];
    controls.extend(draft.rows.iter().map(|row| {
        let remove =
            button("Remove sequence").on_press(DialogMessage::from(Message::Remove(row.id)));
        framed(
            Column::with_children([fields(row), remove.boxed()])
                .spacing(GAP)
                .boxed(),
        )
        .padding(GAP)
        .width(Length::Fill)
        .boxed()
    }));
    controls.extend(draft.builtins.iter().map(|animation| builtin(animation)));
    if !draft.error.is_empty() {
        controls.push(label(draft.error).style(text::danger).boxed());
    }
    Column::with_children(controls).spacing(GAP).boxed()
}

fn fields(row: &SequenceDraft) -> Element<'_, DialogMessage> {
    let id = row.id;
    let kind = pick_list(
        KINDS,
        KINDS
            .iter()
            .find(|(is_texture, _)| *is_texture == row.is_texture)
            .copied(),
        |(_, name): &(bool, &str)| (*name).to_owned(),
        move |(is_texture, _)| DialogMessage::from(Message::Kind(id, is_texture)),
    )
    .width(Length::Fill);
    let mut rows = vec![form::field("Type", kind.boxed())];
    rows.extend(FIELDS.map(|field| {
        let input = text_field(field_id(id, field), "", row.text(field))
            .on_input(move |text| DialogMessage::from(Message::Input(id, field, text)));
        form::field(field.label(), input.boxed())
    }));
    Column::with_children(rows).spacing(GAP).boxed()
}

fn builtin(animation: &AnimationDef) -> Element<'_, DialogMessage> {
    let kind = if animation.is_texture {
        "Wall texture"
    } else {
        "Flat"
    };
    let row = |name: &'static str, value: Element<'static, DialogMessage>| {
        Row::with_children([label(name).width(LABEL_WIDTH).boxed(), value])
            .spacing(GAP)
            .align_y(Vertical::Center)
            .boxed()
    };
    let rows = [
        label("Built-in").style(text::secondary).boxed(),
        row("Type", label(kind).boxed()),
        row("Start", label(animation.start_name).boxed()),
        row("End", label(animation.end_name).boxed()),
        row("Speed", label(animation.speed.to_string()).boxed()),
    ];
    framed(Column::with_children(rows).spacing(GAP).boxed())
        .padding(GAP)
        .width(Length::Fill)
        .boxed()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_frame_names_cannot_be_added_or_applied() {
        let mut draft = AnimationsDraft {
            rows: Vec::new(),
            builtins: Vec::new(),
            new: SequenceDraft::default(),
            next_id: 1,
            error: "",
        };
        for (start, end) in [("", "FRAME3"), ("FRAME1", " "), ("-", "FRAME3")] {
            draft.new = SequenceDraft {
                start: Draft::new(start.into()),
                end: Draft::new(end.into()),
                ..Default::default()
            };
            draft.add();
            assert!(
                draft.rows.is_empty(),
                "invalid ranges must not enter the list"
            );
            draft.rows.push(mem::take(&mut draft.new));
            assert!(
                draft.parse().is_err(),
                "invalid existing ranges must block Apply"
            );
            draft.rows.clear();
        }
    }
}
