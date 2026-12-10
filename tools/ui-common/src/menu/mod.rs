//! Menu model shared by the native menu bar, dropdowns and context menus.

#[cfg(not(target_os = "macos"))]
pub mod bar;
pub mod list;
#[cfg(target_os = "macos")]
pub mod native;

use iced::keyboard::{Key, Modifiers};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Menu<A> {
    pub titles: Vec<(String, Vec<MenuEntry<A>>)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MenuEntry<A> {
    Item(MenuRow<A>),
    Separator,
    Submenu { label: String, entries: Vec<Self> },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MenuRow<A> {
    pub label: String,
    pub shortcut: Option<Shortcut>,
    pub checked: bool,
    pub enabled: bool,
    // Edit-menu rows yield to a focused text input.
    pub text_edit: bool,
    pub action: A,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shortcut {
    pub key: Key,
    pub modifiers: Modifiers,
}

impl<A> MenuRow<A> {
    /// An enabled, unchecked row without a shortcut.
    pub fn new(label: impl Into<String>, action: A) -> Self {
        Self {
            label: label.into(),
            shortcut: None,
            checked: false,
            enabled: true,
            text_edit: false,
            action,
        }
    }
}

impl<A: Clone> Menu<A> {
    pub fn action_for(&self, key: &Key, modifiers: Modifiers) -> Option<A> {
        self.titles
            .iter()
            .find_map(|(_, entries)| find_action(entries, key, modifiers))
    }
}

fn find_action<A: Clone>(entries: &[MenuEntry<A>], key: &Key, modifiers: Modifiers) -> Option<A> {
    entries.iter().find_map(|entry| match entry {
        MenuEntry::Item(row)
            if row.enabled
                && row.shortcut.as_ref().is_some_and(|shortcut| {
                    shortcut.key == *key && shortcut.modifiers == modifiers
                }) =>
        {
            Some(row.action.clone())
        }
        MenuEntry::Item(_) | MenuEntry::Separator => None,
        MenuEntry::Submenu {
            entries,
            ..
        } => find_action(entries, key, modifiers),
    })
}

impl Shortcut {
    pub fn label(&self) -> String {
        let key = match self.key.as_ref() {
            Key::Character(character) => character.to_uppercase(),
            Key::Named(named) => format!("{named:?}"),
            Key::Unidentified => String::new(),
        };
        let held = self.modifiers;
        let prefixes = if cfg!(target_os = "macos") {
            [
                (held.control(), "\u{2303}"),
                (held.alt(), "\u{2325}"),
                (held.shift(), "\u{21E7}"),
                (held.logo(), "\u{2318}"),
            ]
        } else {
            [
                (held.control(), "Ctrl+"),
                (held.alt(), "Alt+"),
                (held.shift(), "Shift+"),
                (held.logo(), "Super+"),
            ]
        };
        prefixes
            .into_iter()
            .filter_map(|(on, prefix)| on.then_some(prefix))
            .chain([key.as_str()])
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const COMMAND: Modifiers = Modifiers::COMMAND;
    const SHIFT: Modifiers = Modifiers::SHIFT;

    #[derive(Clone, Debug, PartialEq, Eq)]
    enum A {
        Save,
        Build,
        NewMap,
    }

    fn row(label: &str, key: &str, modifiers: Modifiers, enabled: bool, action: A) -> MenuEntry<A> {
        MenuEntry::Item(MenuRow {
            shortcut: Some(Shortcut {
                key: Key::Character(key.into()),
                modifiers,
            }),
            enabled,
            ..MenuRow::new(label, action)
        })
    }

    #[test]
    fn shortcut_matches_platform_modifier_and_skips_disabled_rows() {
        let menu = Menu {
            titles: vec![
                (
                    "File".to_owned(),
                    vec![
                        row("Save", "s", COMMAND, true, A::Save),
                        MenuEntry::Separator,
                        MenuEntry::Submenu {
                            label: "New".to_owned(),
                            entries: vec![row("Map", "n", COMMAND | SHIFT, true, A::NewMap)],
                        },
                    ],
                ),
                (
                    "Map".to_owned(),
                    vec![row("Build", "b", COMMAND, false, A::Build)],
                ),
            ],
        };
        assert_eq!(
            menu.action_for(&Key::Character("s".into()), COMMAND),
            Some(A::Save)
        );
        assert_eq!(menu.action_for(&Key::Character("b".into()), COMMAND), None);
        assert_eq!(menu.action_for(&Key::Character("n".into()), COMMAND), None);
        assert_eq!(
            menu.action_for(&Key::Character("n".into()), COMMAND | SHIFT),
            Some(A::NewMap)
        );
    }
}
