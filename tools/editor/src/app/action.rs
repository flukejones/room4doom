//! What a tab or dialog asks the shell to do after handling its own message.

use iced::Task;

use crate::app::Message;
use crate::app::commands::AppCommand;
use crate::dialogs::DialogRequest;
use crate::tabs::Tab;
use crate::tabs::texture_editor;

pub(crate) enum Action {
    None,
    Command(AppCommand),
    Dialog(DialogRequest),
    ShowTab(Tab),
    Textures(texture_editor::Message),
    /// Release text focus so arrow keys reach the tab again.
    Unfocus,
    Status(String),
    Task(Task<Message>),
    Batch(Vec<Self>),
}

impl Action {
    /// `actions` without their `None`s, unwrapped when one is left.
    pub(crate) fn batch(actions: impl IntoIterator<Item = Self>) -> Self {
        let mut actions: Vec<Self> = actions
            .into_iter()
            .filter(|action| !matches!(action, Self::None))
            .collect();
        match actions.len() {
            0 => Self::None,
            1 => actions.pop().expect("one action"),
            _ => Self::Batch(actions),
        }
    }
}
