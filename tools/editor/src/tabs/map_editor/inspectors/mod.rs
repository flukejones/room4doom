//! Selection inspectors: one draft per field, keyed by the element it edits.

pub(super) mod actions;
mod drafts;
mod draw;
mod line;
mod sector;
mod thing;

use editor_core::{LineFlags, LineKey, SectorKey, SpecialDef, ThingFlags, ThingKey};
use iced::Length;
use iced::alignment::Vertical;
use iced::widget::{self, Column, Row, Widget as _, scrollable};
use ui_common::appearance::CanvasColors;
use ui_common::metrics::GAP;
use ui_common::widgets::{button, label, scrollbar, text_field};
use ui_common::{Element, form};

use super::overlays::TrimField;
use super::toolbar::POLYGON_FIELD;
use super::{INLINE_SPACING, MapTab};
use crate::app::action::Action;
use crate::app::session::Session;
use crate::dialogs::asset_picker::actions::TexBrowseTarget;
use crate::level_editor::state::Damage;
pub(crate) use drafts::Drafts;

pub(super) const WIDTH: f32 = 300.;
const MIN_WIDTH: f32 = 240.;
const MAX_WIDTH: f32 = 640.;
const SIDE_PARTS: [SideField; 5] = [
    SideField::Top,
    SideField::Middle,
    SideField::Bottom,
    SideField::X,
    SideField::Y,
];
const SECTOR_FIELDS: [SectorField; 7] = [
    SectorField::Floor,
    SectorField::Ceiling,
    SectorField::Light,
    SectorField::Special,
    SectorField::Tag,
    SectorField::FloorFlat,
    SectorField::CeilingFlat,
];
const DRAW_FIELDS: [DrawField; 5] = [
    DrawField::Floor,
    DrawField::Ceiling,
    DrawField::FloorFlat,
    DrawField::CeilingFlat,
    DrawField::Wall,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum SideField {
    Top,
    Middle,
    Bottom,
    X,
    Y,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum SectorField {
    Floor,
    Ceiling,
    Light,
    Special,
    Tag,
    FloorFlat,
    CeilingFlat,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum DrawField {
    Floor,
    Ceiling,
    FloorFlat,
    CeilingFlat,
    Wall,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum FieldKey {
    LineSpecial,
    LineTag,
    Side { back: bool, part: SideField },
    Sector(SectorField),
    ThingAngle,
    Draw(DrawField),
}

/// The element a draft edits: a draft never follows the selection to another element.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Owner {
    /// Sorted, so one set of lines is one owner whatever order it was selected in.
    Lines(Vec<LineKey>),
    Things(Vec<ThingKey>),
    /// The THING tool's placement template, edited while no thing is selected.
    Template,
    Sector(SectorKey),
    Brush,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Choice {
    pub(crate) value: i32,
    pub(crate) label: String,
}

/// Preset and thing-type choices from the open project's definitions.
#[derive(Default)]
pub(crate) struct Models {
    line_specials: Vec<Choice>,
    sector_specials: Vec<Choice>,
    thing_types: Vec<Choice>,
}

#[derive(Clone, Debug)]
pub(crate) enum Message {
    LineSpecial(String),
    LineTag(String),
    Side {
        back: bool,
        part: SideField,
        text: String,
    },
    Sector(SectorField, String),
    ThingAngle(String),
    Draw(DrawField, String),
    Submit,
    DraftUndo {
        id: widget::Id,
    },
    DraftRedo {
        id: widget::Id,
    },
    DraftStep {
        id: widget::Id,
        delta: i32,
    },
    LineFlag(LineFlags, bool),
    LinePreset(i32),
    FlipLine,
    SectorPreset(i32),
    NewSector,
    ThingType(i32),
    ThingOption(ThingFlags, bool),
    Browse(TexBrowseTarget),
    /// The inspector width a splitter drag asks for, in logical pixels.
    Resize(f32),
}

/// A draft key aimed at the focused field.
#[derive(Clone, Copy)]
enum Step {
    Undo,
    Redo,
    By(i32),
}

impl FieldKey {
    /// Every field the inspectors can show.
    fn all() -> impl Iterator<Item = Self> {
        let sides = [false, true].into_iter().flat_map(|back| {
            SIDE_PARTS.map(|part| Self::Side {
                back,
                part,
            })
        });
        [Self::LineSpecial, Self::LineTag, Self::ThingAngle]
            .into_iter()
            .chain(sides)
            .chain(SECTOR_FIELDS.map(Self::Sector))
            .chain(DRAW_FIELDS.map(Self::Draw))
    }

    /// The field whose text input has `id`.
    fn from_id(id: &widget::Id) -> Option<Self> {
        Self::all().find(|key| key.id() == *id)
    }

    pub(crate) fn id(self) -> widget::Id {
        widget::Id::new(match self {
            Self::LineSpecial => "inspector-line-special",
            Self::LineTag => "inspector-line-tag",
            Self::Side {
                back: false,
                part,
            } => match part {
                SideField::Top => "inspector-front-top",
                SideField::Middle => "inspector-front-middle",
                SideField::Bottom => "inspector-front-bottom",
                SideField::X => "inspector-front-x",
                SideField::Y => "inspector-front-y",
            },
            Self::Side {
                back: true,
                part,
            } => match part {
                SideField::Top => "inspector-back-top",
                SideField::Middle => "inspector-back-middle",
                SideField::Bottom => "inspector-back-bottom",
                SideField::X => "inspector-back-x",
                SideField::Y => "inspector-back-y",
            },
            Self::Sector(field) => match field {
                SectorField::Floor => "inspector-sector-floor",
                SectorField::Ceiling => "inspector-sector-ceiling",
                SectorField::Light => "inspector-sector-light",
                SectorField::Special => "inspector-sector-special",
                SectorField::Tag => "inspector-sector-tag",
                SectorField::FloorFlat => "inspector-sector-floor-flat",
                SectorField::CeilingFlat => "inspector-sector-ceiling-flat",
            },
            Self::ThingAngle => "inspector-thing-angle",
            Self::Draw(field) => match field {
                DrawField::Floor => "inspector-draw-floor",
                DrawField::Ceiling => "inspector-draw-ceiling",
                DrawField::FloorFlat => "inspector-draw-floor-flat",
                DrawField::CeilingFlat => "inspector-draw-ceiling-flat",
                DrawField::Wall => "inspector-draw-wall",
            },
        })
    }

    fn input(self, text: String) -> Message {
        match self {
            Self::LineSpecial => Message::LineSpecial(text),
            Self::LineTag => Message::LineTag(text),
            Self::Side {
                back,
                part,
            } => Message::Side {
                back,
                part,
                text,
            },
            Self::Sector(field) => Message::Sector(field, text),
            Self::ThingAngle => Message::ThingAngle(text),
            Self::Draw(field) => Message::Draw(field, text),
        }
    }
}

impl Models {
    pub(super) fn new(session: &mut Session) -> Self {
        let choices = |specials: &[SpecialDef]| {
            specials
                .iter()
                .map(|special| Choice {
                    value: special.value,
                    label: format!("{} {}", special.value, special.desc),
                })
                .collect()
        };
        let (line_specials, sector_specials) = match &session.project {
            Some(project) => (
                choices(&project.line_specials),
                choices(&project.sector_specials),
            ),
            None => (Vec::new(), Vec::new()),
        };
        let thing_types = session
            .thing_types()
            .into_iter()
            .map(|thing| Choice {
                value: thing.kind,
                label: thing.name.to_owned(),
            })
            .collect();
        Self {
            line_specials,
            sector_specials,
            thing_types,
        }
    }
}

pub(super) fn update(
    tab: &mut MapTab,
    session: &mut Session,
    colours: &CanvasColors,
    message: Message,
) -> Action {
    let damage = match message {
        Message::LineSpecial(text) => edit(tab, FieldKey::LineSpecial, text),
        Message::LineTag(text) => edit(tab, FieldKey::LineTag, text),
        Message::Side {
            back,
            part,
            text,
        } => edit(
            tab,
            FieldKey::Side {
                back,
                part,
            },
            text,
        ),
        Message::Sector(field, text) => edit(tab, FieldKey::Sector(field), text),
        Message::ThingAngle(text) => edit(tab, FieldKey::ThingAngle, text),
        Message::Draw(field, text) => edit(tab, FieldKey::Draw(field), text),
        Message::Submit => {
            tab.commit_draft(session, colours);
            return Action::Unfocus;
        }
        Message::DraftUndo {
            id,
        } => history(tab, &id, Step::Undo),
        Message::DraftRedo {
            id,
        } => history(tab, &id, Step::Redo),
        Message::DraftStep {
            id,
            delta,
        } => history(tab, &id, Step::By(delta)),
        Message::Resize(width) => {
            tab.inspector_width = width.clamp(MIN_WIDTH, MAX_WIDTH);
            Damage::None
        }
        Message::Browse(target) => {
            tab.commit_draft(session, colours);
            return Action::Dialog(actions::asset_request(tab, target));
        }
        // The panel's values seed the new sector; they never land on the old one.
        Message::NewSector => {
            let damage = actions::new_sector(tab);
            tab.commit_draft(session, colours);
            damage
        }
        Message::LineFlag(bit, on) => {
            tab.commit_draft(session, colours);
            actions::line_flag(tab, bit, on)
        }
        Message::LinePreset(value) => {
            tab.commit_draft(session, colours);
            edit(tab, FieldKey::LineSpecial, value.to_string());
            actions::commit(tab)
        }
        Message::FlipLine => {
            tab.commit_draft(session, colours);
            let keys = tab.editor.selected_lines();
            tab.editor.flip_selected_lines(&keys)
        }
        Message::SectorPreset(value) => {
            tab.commit_draft(session, colours);
            edit(
                tab,
                FieldKey::Sector(SectorField::Special),
                value.to_string(),
            );
            actions::commit(tab)
        }
        Message::ThingType(kind) => {
            tab.commit_draft(session, colours);
            actions::thing_type(tab, kind)
        }
        Message::ThingOption(bit, on) => {
            tab.commit_draft(session, colours);
            actions::thing_option(tab, bit, on)
        }
    };
    tab.apply(session, colours, damage);
    Action::None
}

/// Replace the shown `key` text as one undoable draft step.
fn edit(tab: &mut MapTab, key: FieldKey, text: String) -> Damage {
    tab.document.drafts.edit(&tab.editor, key, text);
    Damage::None
}

/// Apply a draft key to the focused field: an inspector draft, the polygon sides or a trim parameter.
fn history(tab: &mut MapTab, id: &widget::Id, step: Step) -> Damage {
    if *id == POLYGON_FIELD {
        match step {
            Step::Undo => {
                tab.document.polygon.undo();
            }
            Step::Redo => return Damage::None,
            Step::By(delta) => {
                tab.document.polygon.step(delta);
            }
        }
        tab.set_polygon();
    } else if let Some(which) = TrimField::from_id(id) {
        let field = tab.document.trim_fields.field(which);
        match step {
            Step::Undo => {
                field.undo();
            }
            Step::Redo => {}
            Step::By(delta) => {
                field.step(delta);
            }
        }
    } else if let Some(key) = FieldKey::from_id(id) {
        match step {
            Step::Undo => tab.document.drafts.undo(&tab.editor, key),
            Step::Redo => tab.document.drafts.redo(&tab.editor, key),
            Step::By(_) => {}
        }
    }
    Damage::None
}

pub(super) fn view<'a>(tab: &'a MapTab, session: &'a Session) -> Element<'a, Message> {
    let sections: Vec<Element<'a, Message>> = [
        line::view(tab),
        thing::view(tab),
        sector::view(tab),
        draw::view(tab),
        missing(tab, session),
    ]
    .into_iter()
    .flatten()
    .collect();
    let column = Column::with_children(sections)
        .spacing(GAP)
        .padding(GAP)
        .width(Length::Fill);
    scrollable(column)
        .direction(scrollbar())
        .width(Length::Fill)
        .height(Length::Fill)
        .boxed()
}

fn missing<'a>(tab: &'a MapTab, session: &'a Session) -> Option<Element<'a, Message>> {
    let missing = &session.missing_resources;
    if missing.is_empty() {
        return None;
    }
    let mut rows: Vec<Element<'a, Message>> = Vec::with_capacity(missing.len() + 2);
    rows.push(label(format!("{} missing", missing.len())).boxed());
    if let Some(map) = &tab.editor.map {
        rows.push(label(format!("Map expects: {}", map.required_wads.join(", "))).boxed());
    }
    rows.extend(missing.iter().map(|resource| {
        label(format!(
            "{} · {}",
            resource.name.to_dwd_field(),
            resource.kind.label()
        ))
        .boxed()
    }));
    Some(form::section("Missing resources", rows))
}

fn input<'a>(tab: &'a MapTab, owner: &Owner, key: FieldKey) -> Element<'a, Message> {
    text_field(key.id(), "", tab.document.drafts.text(owner, key))
        .on_input(move |text| key.input(text))
        .on_submit(Message::Submit)
        .boxed()
}

/// A texture or flat field with the button that opens the asset picker for it.
fn browsed<'a>(
    tab: &'a MapTab,
    owner: &Owner,
    key: FieldKey,
    target: TexBrowseTarget,
) -> Element<'a, Message> {
    let browse: Element<'a, Message> = button("…").on_press(Message::Browse(target)).boxed();
    Row::with_children([input(tab, owner, key), browse])
        .spacing(INLINE_SPACING)
        .align_y(Vertical::Center)
        .boxed()
}
