//! Project resource, node and launch settings.

use std::path::PathBuf;
use std::rc::Rc;

use editor_core::NodesFormat;
use iced::Length;
use iced::alignment::Vertical;
use iced::widget::{self, Column, Row, Widget as _};
use ui_common::draft::Draft;
use ui_common::metrics::GAP;
use ui_common::widgets::{button, label, pick_list, text_field};
use ui_common::{Element, form};

use ui_common::virtual_list::ListScroll;

use super::form::{Cx, Form, Reply};
use super::{Control, DialogKind, Message as DialogMessage, NODES_FORMATS, PathField, scrolling};
use crate::app::action::Action;
use crate::app::session::Session;
use crate::defaults::launch_type_choices;
use crate::level_editor::state::Damage;

const IWAD: widget::Id = widget::Id::new("dialog-project-iwad");

#[derive(Clone, Debug)]
pub(crate) enum Message {
    Iwad(String),
    Nodes(NodesFormat),
    LaunchType(i32),
}

pub(crate) struct ProjectSettingsDraft {
    /// A project is open; without one there is nothing to edit.
    pub(crate) active: bool,
    pub(crate) iwad_path: Draft,
    pub(crate) nodes_format: NodesFormat,
    pub(crate) launch_type: i32,
    pub(crate) launch_choices: Rc<[(i32, String)]>,
    pub(crate) last_map: String,
}

impl From<Message> for DialogMessage {
    fn from(message: Message) -> Self {
        Self::Control(Control::Project(message))
    }
}

impl ProjectSettingsDraft {
    pub(super) fn open(session: &Session) -> Self {
        let Some(project) = &session.project else {
            return Self {
                active: false,
                iwad_path: Draft::new(String::new()),
                nodes_format: NodesFormat::Room4Doom,
                launch_type: 1,
                launch_choices: Rc::default(),
                last_map: String::new(),
            };
        };
        let settings = &project.settings;
        Self {
            active: true,
            iwad_path: Draft::new(settings.iwad.display().to_string()),
            nodes_format: settings.nodes_format,
            launch_type: settings.launch_type,
            launch_choices: launch_type_choices(settings.launch_type),
            last_map: settings.last_map.clone().unwrap_or_default(),
        }
    }
}

impl Form for ProjectSettingsDraft {
    fn kind(&self) -> DialogKind {
        DialogKind::ProjectSettings
    }

    fn title(&self) -> String {
        "Project settings".to_owned()
    }

    fn view<'a>(&'a self, _: &'a ListScroll) -> Element<'a, DialogMessage> {
        scrolling(view(self))
    }

    fn update(&mut self, _: &mut Cx<'_>, control: Control) -> Reply {
        match control {
            Control::Project(message) => {
                match message {
                    Message::Iwad(text) => self.iwad_path.edit(text),
                    Message::Nodes(format) => self.nodes_format = format,
                    Message::LaunchType(kind) => self.launch_type = kind,
                }
                Reply::None
            }
            Control::Browse(PathField::ProjectIwad) => Reply::Browse(PathField::ProjectIwad),
            _ => Reply::None,
        }
    }

    fn has_apply(&self) -> bool {
        self.active
    }

    fn apply(&mut self, cx: &mut Cx<'_>) -> Option<(Damage, Action)> {
        apply(self, cx.session);
        Some((Damage::Edited, Action::None))
    }

    fn text_draft(&mut self, id: &widget::Id) -> Option<&mut Draft> {
        (*id == IWAD).then_some(&mut self.iwad_path)
    }

    fn picked(&mut self, field: PathField, path: String) {
        if field == PathField::ProjectIwad {
            self.iwad_path.edit(path);
        }
    }
}

fn apply(draft: &ProjectSettingsDraft, session: &mut Session) {
    let iwad = PathBuf::from(draft.iwad_path.text());
    let iwad_changed = session.iwad.as_deref() != Some(iwad.as_path());
    let Some(project) = session.project.as_mut() else {
        return;
    };
    project.settings.iwad = iwad.clone();
    project.settings.nodes_format = draft.nodes_format;
    project.settings.launch_type = draft.launch_type;
    if let Err(e) = project.save() {
        log::error!("save project settings: {e}");
    }
    if iwad_changed {
        session.set_iwad(iwad);
    }
    session.save_prefs();
}

fn view(draft: &ProjectSettingsDraft) -> Element<'_, DialogMessage> {
    if !draft.active {
        return label("Open a project to edit its settings.").boxed();
    }
    let path = text_field(IWAD, "", draft.iwad_path.text())
        .on_input(|text| DialogMessage::from(Message::Iwad(text)));
    let browse = button("Browse IWAD…").on_press(DialogMessage::Control(Control::Browse(
        PathField::ProjectIwad,
    )));
    let iwad = Row::with_children([path.boxed(), browse.boxed()])
        .spacing(GAP)
        .align_y(Vertical::Center);
    let nodes = pick_list(
        NODES_FORMATS,
        NODES_FORMATS
            .iter()
            .find(|(format, _)| *format == draft.nodes_format)
            .copied(),
        |(_, name): &(NodesFormat, &str)| (*name).to_owned(),
        |(format, _)| DialogMessage::from(Message::Nodes(format)),
    )
    .width(Length::Fill);
    let choices = &draft.launch_choices[..];
    let launch = pick_list(
        choices,
        choices.iter().find(|(kind, _)| *kind == draft.launch_type),
        |(_, name): &(i32, String)| name.clone(),
        |(kind, _)| DialogMessage::from(Message::LaunchType(kind)),
    )
    .width(Length::Fill);
    Column::with_children([
        form::field("IWAD", iwad.boxed()),
        form::field("Nodes", nodes.boxed()),
        form::field("Launch type", launch.boxed()),
        label(format!("Last map: {}", draft.last_map)).boxed(),
    ])
    .spacing(GAP)
    .boxed()
}
