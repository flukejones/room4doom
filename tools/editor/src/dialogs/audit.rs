//! Geometry audit results and navigation.

pub(crate) mod actions;

use iced::Length;
use iced::widget::{self, Column, Widget as _};
use ui_common::Element;
use ui_common::metrics::{GAP, ROW_MIN};
use ui_common::virtual_list::{ListScroll, virtual_list};
use ui_common::widgets::{button, row_label, tool_button};

use super::form::{Cx, Form, Reply};
use super::{Control, DialogKind, Message as DialogMessage};
use crate::app::action::Action;
use crate::level_editor::LevelEditorState;
use actions::AuditTarget;

const ISSUES: widget::Id = widget::Id::new("dialog-audit-issues");

#[derive(Clone, Copy, Debug)]
pub(crate) enum Message {
    Rescan,
    Jump(usize),
}

/// Issue rows and the map element each points at, index-parallel.
pub(crate) struct AuditDraft {
    pub(crate) issues: Vec<String>,
    pub(crate) targets: Vec<AuditTarget>,
}

impl From<Message> for DialogMessage {
    fn from(message: Message) -> Self {
        Self::Control(Control::Audit(message))
    }
}

impl AuditDraft {
    pub(super) fn open(editor: &LevelEditorState) -> Self {
        let mut audit = Self {
            issues: Vec::new(),
            targets: Vec::new(),
        };
        actions::refresh(&mut audit, editor);
        audit
    }
}

impl Form for AuditDraft {
    fn kind(&self) -> DialogKind {
        DialogKind::Audit
    }

    fn title(&self) -> String {
        "Map audit".to_owned()
    }

    fn view<'a>(&'a self, list: &'a ListScroll) -> Element<'a, DialogMessage> {
        view(self, list)
    }

    fn update(&mut self, cx: &mut Cx<'_>, control: Control) -> Reply {
        let Control::Audit(message) = control else {
            return Reply::None;
        };
        let editor = &mut cx.map.editor;
        match message {
            Message::Rescan => {
                actions::refresh(self, editor);
                Reply::None
            }
            Message::Jump(index) => {
                Reply::Edited(actions::jump_to(self, editor, index), Action::None)
            }
        }
    }

    fn healed(&mut self, editor: &LevelEditorState) {
        actions::refresh(self, editor);
    }
}

fn view<'a>(audit: &'a AuditDraft, scroll: &'a ListScroll) -> Element<'a, DialogMessage> {
    let rescan = button("Rescan").on_press(DialogMessage::from(Message::Rescan));
    let issues = audit.issues.as_slice();
    let list = virtual_list(
        ISSUES,
        scroll,
        issues.len(),
        ROW_MIN,
        move |index| {
            tool_button(row_label(issues[index].as_str()).boxed(), false)
                .width(Length::Fill)
                .height(Length::Fill)
                .on_press(DialogMessage::from(Message::Jump(index)))
                .boxed()
        },
        DialogMessage::Scrolled,
    );
    Column::with_children([rescan.boxed(), list])
        .spacing(GAP)
        .height(Length::Fill)
        .boxed()
}
