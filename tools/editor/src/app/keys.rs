//! Keyboard routing: focused-field draft keys, menu chords, dialog keys, then canvas keys.

use iced::keyboard::key::Named;
use iced::keyboard::{self, Key, Modifiers};
use iced::window;
use ui_common::menu::Menu;

use crate::app::menus::MenuAction;
use crate::app::{Message, Shell};
use crate::dialogs;
use crate::tabs::Tab;
use crate::tabs::map_editor::{self, MapCommand, inspectors};
use crate::tabs::texture_editor;
use crate::tabs::wad_browser::{self, Nav};

const NUDGE: i32 = 1;
const NUDGE_FAST: i32 = 10;

/// A key aimed at the focused field's draft history.
#[derive(Clone, Copy)]
enum DraftKey {
    Undo,
    Redo,
    Step(i32),
}

/// Only presses route: an open menu captures presses but not releases or modifier changes.
pub(crate) fn route(
    shell: &Shell,
    menu: &Menu<MenuAction>,
    event: &keyboard::Event,
) -> Option<Message> {
    let keyboard::Event::KeyPressed {
        key,
        modified_key,
        modifiers,
        ..
    } = event
    else {
        return None;
    };
    if let Some(message) = draft_chord(shell, event) {
        return Some(message);
    }
    if modifiers.command() {
        return command_key(shell, menu, key, *modifiers);
    }
    let dialog = shell.focused_window.filter(|window| *window != shell.main);
    if let Some(dialog) = dialog
        && matches!(key.as_ref(), Key::Named(Named::Escape))
    {
        let close = dialogs::Message::Window(dialog, window::Event::CloseRequested);
        return Some(Message::Dialog(close));
    }
    if shell.text_focus {
        return match key.as_ref() {
            Key::Named(Named::ArrowUp) => draft(shell, DraftKey::Step(1)),
            Key::Named(Named::ArrowDown) => draft(shell, DraftKey::Step(-1)),
            _ => None,
        };
    }
    if dialog.is_some() {
        return arrow(key).map(|(x, y)| {
            Message::Dialog(dialogs::Message::Nudge {
                x,
                y,
                coarse: modifiers.shift(),
            })
        });
    }
    match shell.tab {
        Tab::Map => map_key(key, modified_key, *modifiers)
            .map(|command| Message::Map(map_editor::Message::Key(command))),
        Tab::Textures => nudge(key, *modifiers).map(|(x, y)| {
            Message::Textures(texture_editor::Message::Nudge {
                x,
                y,
            })
        }),
        Tab::Project => {
            browse(key, *modifiers).map(|nav| Message::Wad(wad_browser::Message::Key(nav)))
        }
    }
}

/// The focused field's undo chords, matched as `text_input` binds them so none reach its own history.
pub(crate) fn draft_chord(shell: &Shell, event: &keyboard::Event) -> Option<Message> {
    let keyboard::Event::KeyPressed {
        key,
        physical_key,
        modifiers,
        ..
    } = event
    else {
        return None;
    };
    if !shell.text_focus || !modifiers.command() {
        return None;
    }
    let step = match key.to_latin(*physical_key) {
        Some('z') if modifiers.shift() => DraftKey::Redo,
        Some('z') => DraftKey::Undo,
        Some('y') => DraftKey::Redo,
        _ => return None,
    };
    draft(shell, step)
}

fn command_key(
    shell: &Shell,
    menu: &Menu<MenuAction>,
    key: &Key,
    modifiers: Modifiers,
) -> Option<Message> {
    // Cmd/Ctrl-Y redoes but is not shown in the menu, so no menu row carries it.
    let redo_y = matches!(key.as_ref(), Key::Character("y")) && modifiers == Modifiers::COMMAND;
    let action = if redo_y {
        Some(MenuAction::Redo)
    } else if cfg!(target_os = "macos") {
        None
    } else {
        menu.action_for(key, modifiers)
    };
    action
        .filter(|action| !(shell.text_focus && action.text_edit()))
        .map(Message::Menu)
}

/// Draft keys go to the owner of the focused window, a dialog or the main window's tab, naming the focused field.
fn draft(shell: &Shell, key: DraftKey) -> Option<Message> {
    let id = shell.focused_field.clone()?;
    if shell
        .focused_window
        .is_some_and(|window| window != shell.main)
    {
        let message = match key {
            DraftKey::Undo => dialogs::Message::DraftUndo {
                id,
            },
            DraftKey::Redo => dialogs::Message::DraftRedo {
                id,
            },
            DraftKey::Step(delta) => dialogs::Message::DraftStep {
                id,
                delta,
            },
        };
        return Some(Message::Dialog(message));
    }
    match shell.tab {
        Tab::Map => {
            let message = match key {
                DraftKey::Undo => inspectors::Message::DraftUndo {
                    id,
                },
                DraftKey::Redo => inspectors::Message::DraftRedo {
                    id,
                },
                DraftKey::Step(delta) => inspectors::Message::DraftStep {
                    id,
                    delta,
                },
            };
            Some(Message::Map(map_editor::Message::Inspector(message)))
        }
        Tab::Textures => {
            let message = match key {
                DraftKey::Undo => texture_editor::Message::DraftUndo {
                    id,
                },
                DraftKey::Redo => texture_editor::Message::DraftRedo {
                    id,
                },
                DraftKey::Step(delta) => texture_editor::Message::DraftStep {
                    id,
                    delta,
                },
            };
            Some(Message::Textures(message))
        }
        Tab::Project => None,
    }
}

/// An arrow key as a unit direction; up is y −1.
fn arrow(key: &Key) -> Option<(i32, i32)> {
    match key.as_ref() {
        Key::Named(Named::ArrowLeft) => Some((-1, 0)),
        Key::Named(Named::ArrowRight) => Some((1, 0)),
        Key::Named(Named::ArrowUp) => Some((0, -1)),
        Key::Named(Named::ArrowDown) => Some((0, 1)),
        _ => None,
    }
}

fn map_key(key: &Key, modified_key: &Key, modifiers: Modifiers) -> Option<MapCommand> {
    if modifiers.control() || modifiers.alt() || modifiers.logo() {
        return None;
    }
    let shift = modifiers.shift();
    let height = |raise| MapCommand::HeightStep {
        raise,
        opposite: shift,
    };
    match (key.as_ref(), shift) {
        (Key::Named(Named::ArrowUp), _) => return Some(height(true)),
        (Key::Named(Named::ArrowDown), _) => return Some(height(false)),
        (Key::Named(Named::Space), false) => return Some(MapCommand::ToggleOverlays),
        (Key::Named(Named::Escape), false) => return Some(MapCommand::CancelOrClear),
        (Key::Named(Named::Enter), false) => return Some(MapCommand::CommitOrClear),
        (Key::Named(Named::Backspace | Named::Delete), false) => {
            return Some(MapCommand::Delete);
        }
        _ => {}
    }
    // The shifted character matters for `+`, which most layouts type as Shift-=.
    match modified_key.as_ref() {
        Key::Character("g") => Some(MapCommand::CycleGrid),
        Key::Character("f") => Some(MapCommand::FlipLines),
        Key::Character("i") => Some(MapCommand::SplitIntersections),
        Key::Character("b") => Some(MapCommand::PickBrush),
        Key::Character("+" | "=") => Some(MapCommand::ZoomIn),
        Key::Character("-") => Some(MapCommand::ZoomOut),
        Key::Character("3") => Some(MapCommand::ResetView),
        _ => None,
    }
}

fn nudge(key: &Key, modifiers: Modifiers) -> Option<(i32, i32)> {
    if modifiers.control() || modifiers.alt() || modifiers.logo() {
        return None;
    }
    let step = if modifiers.shift() { NUDGE_FAST } else { NUDGE };
    arrow(key).map(|(x, y)| (x * step, y * step))
}

fn browse(key: &Key, modifiers: Modifiers) -> Option<Nav> {
    if modifiers.control() || modifiers.alt() || modifiers.logo() {
        return None;
    }
    match key.as_ref() {
        Key::Named(Named::ArrowUp) => Some(Nav::Up),
        Key::Named(Named::ArrowDown) => Some(Nav::Down),
        Key::Named(Named::ArrowLeft) => Some(Nav::Left),
        Key::Named(Named::ArrowRight) => Some(Nav::Right),
        Key::Named(Named::Home) => Some(Nav::Home),
        Key::Named(Named::End) => Some(Nav::End),
        Key::Named(Named::Enter) => Some(Nav::Enter),
        _ => None,
    }
}
