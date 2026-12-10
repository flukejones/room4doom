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
