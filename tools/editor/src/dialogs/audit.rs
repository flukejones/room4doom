//! Geometry audit results and navigation.

pub(crate) mod actions;

use iced::Length;
use iced::widget::{self, Column, Widget as _};
use ui_common::Element;
use ui_common::metrics::{GAP, ROW_MIN};
use ui_common::virtual_list::{ListScroll, virtual_list};
use ui_common::widgets::{button, row_label, tool_button};

use super::{Control, Message as DialogMessage};
use crate::level_editor::LevelEditorState;
use crate::level_editor::state::Damage;
use actions::AuditTarget;

pub(super) const ISSUES: widget::Id = widget::Id::new("dialog-audit-issues");

#[derive(Clone, Copy, Debug)]
pub(crate) enum Message {
    Rescan,
    Jump(usize),
}

/// Issue rows and the map element each points at, index-parallel.
#[derive(Default)]
pub(crate) struct AuditDraft {
    pub(crate) issues: Vec<String>,
    pub(crate) targets: Vec<AuditTarget>,
}

impl From<Message> for DialogMessage {
    fn from(message: Message) -> Self {
        Self::Control(Control::Audit(message))
    }
}

pub(super) fn update(
    audit: &mut AuditDraft,
    editor: &mut LevelEditorState,
    message: Message,
) -> Damage {
    match message {
        Message::Rescan => {
            actions::refresh(audit, editor);
            Damage::None
        }
        Message::Jump(index) => actions::jump_to(audit, editor, index),
    }
}

pub(super) fn view<'a>(
    audit: &'a AuditDraft,
    scroll: &'a ListScroll,
) -> Element<'a, DialogMessage> {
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
