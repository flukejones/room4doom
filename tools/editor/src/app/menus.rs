//! Editor menu model, shown as the native macOS menu or the in-window bar.

use iced::Task;
use iced::keyboard::{Key, Modifiers};
#[cfg(target_os = "macos")]
use iced::window;
#[cfg(target_os = "macos")]
use ui_common::menu::native::NativeMenu;
use ui_common::menu::{Menu, MenuEntry, MenuRow, Shortcut};

use crate::app::{APP_TITLE, EditorApp, Message};

const COMMAND: Modifiers = Modifiers::COMMAND;
const COMMAND_SHIFT: Modifiers = Modifiers::COMMAND.union(Modifiers::SHIFT);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PngScale {
    Half,
    One,
    Two,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum MenuAction {
    NewProject,
    NewMap,
    OpenWad,
    OpenProject,
    CloseProject,
    SaveProject,
    ImportProject,
    ExportWad,
    OpenRecent(String),
    ExportPng(PngScale),
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    SelectAll,
    ProjectSettings,
    Remap,
    ChooseMap,
    BuildBsp,
    HealMap,
    AuditMap,
    ShowProject,
    ShowMap,
    ShowTextures,
    ZoomIn,
    ZoomOut,
    ResetView,
    ToggleOverlays,
    ToggleFullscreen,
    Preferences,
    Quit,
}

/// The session state a menu model shows.
#[derive(PartialEq)]
struct MenuInputs {
    recent: Vec<String>,
    busy: bool,
    has_map: bool,
}

/// The installed menu model and, on macOS, the native menu built from it.
pub(crate) struct AppMenu {
    pub(crate) model: Menu<MenuAction>,
    /// `None` until the first build.
    built_from: Option<MenuInputs>,
    #[cfg(target_os = "macos")]
    pub(crate) native: NativeMenu<MenuAction>,
    /// The main window once it is open; native installs need an open window.
    #[cfg(target_os = "macos")]
    window: Option<window::Id>,
}

impl PngScale {
    pub(crate) fn factor(self) -> f32 {
        match self {
            Self::Half => 0.5,
            Self::One => 1.0,
            Self::Two => 2.0,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Half => "0.5×",
            Self::One => "1×",
            Self::Two => "2×",
        }
    }
}

impl MenuAction {
    /// Edit rows whose chords belong to a focused text input.
    pub(crate) fn text_edit(&self) -> bool {
        matches!(
            self,
            Self::Undo | Self::Redo | Self::Cut | Self::Copy | Self::Paste | Self::SelectAll
        )
    }
}

impl AppMenu {
    pub(crate) fn new() -> Self {
        Self {
            model: Menu {
                titles: Vec::new(),
            },
            built_from: None,
            #[cfg(target_os = "macos")]
            native: NativeMenu::new(),
            #[cfg(target_os = "macos")]
            window: None,
        }
    }

    /// Install the native menu into the opened main window; later rebuilds reinstall it.
    #[cfg(target_os = "macos")]
    pub(crate) fn install(&mut self, window: window::Id) -> Task<Message> {
        self.window = Some(window);
        self.native.install(window, &self.model).discard()
    }
}

/// Rebuild the model when the state it shows changed.
pub(crate) fn refresh(app: &mut EditorApp) -> Task<Message> {
    let busy = app.session.job_busy;
    let has_map = app.map.editor.map.is_some();
    let recent = &app.session.prefs.recent_projects;
    if app.menu.built_from.as_ref().is_some_and(|inputs| {
        inputs.busy == busy && inputs.has_map == has_map && inputs.recent == *recent
    }) {
        return Task::none();
    }
    app.menu.model = menu_model(app);
    app.menu.built_from = Some(MenuInputs {
        recent: recent.clone(),
        busy,
        has_map,
    });
    #[cfg(target_os = "macos")]
    if let Some(window) = app.menu.window {
        return app.menu.native.install(window, &app.menu.model).discard();
    }
    Task::none()
}

pub(crate) fn menu_model(app: &EditorApp) -> Menu<MenuAction> {
    let busy = app.session.job_busy;
    let has_map = app.map.editor.map.is_some();
    let recent = app
        .session
        .prefs
        .recent_projects
        .iter()
        .map(|path| row(path, MenuAction::OpenRecent(path.clone())))
        .collect();
    let png = [PngScale::Half, PngScale::One, PngScale::Two]
        .into_iter()
        .map(|scale| {
            item(
                scale.label(),
                None,
                !busy && has_map,
                MenuAction::ExportPng(scale),
            )
        })
        .collect();
    Menu {
        titles: vec![
            (
                APP_TITLE.to_owned(),
                vec![
                    chord("Preferences…", ",", COMMAND, MenuAction::Preferences),
                    MenuEntry::Separator,
                    chord("Quit Room4Doom Editor", "q", COMMAND, MenuAction::Quit),
                ],
            ),
            (
                "File".to_owned(),
                vec![
                    chord("New Project…", "n", COMMAND, MenuAction::NewProject),
                    chord("New Map…", "n", COMMAND_SHIFT, MenuAction::NewMap),
                    MenuEntry::Separator,
                    chord("Open WAD…", "o", COMMAND, MenuAction::OpenWad),
                    chord("Open Project…", "o", COMMAND_SHIFT, MenuAction::OpenProject),
                    submenu("Open Recent", recent),
                    MenuEntry::Separator,
                    chord("Save Project", "s", COMMAND, MenuAction::SaveProject),
                    row("Import DoomEd Project…", MenuAction::ImportProject),
                    submenu(
                        "Export",
                        vec![
                            item("WAD…", None, !busy && has_map, MenuAction::ExportWad),
                            submenu("PNG", png),
                        ],
                    ),
                    MenuEntry::Separator,
                    chord("Close Project", "w", COMMAND, MenuAction::CloseProject),
                ],
            ),
            (
                "Edit".to_owned(),
                vec![
                    chord("Undo", "z", COMMAND, MenuAction::Undo),
                    chord("Redo", "z", COMMAND_SHIFT, MenuAction::Redo),
                    MenuEntry::Separator,
                    chord("Cut", "x", COMMAND, MenuAction::Cut),
                    chord("Copy", "c", COMMAND, MenuAction::Copy),
                    chord("Paste", "v", COMMAND, MenuAction::Paste),
                    chord("Select All", "a", COMMAND, MenuAction::SelectAll),
                    MenuEntry::Separator,
                    row("Project Settings…", MenuAction::ProjectSettings),
                    row("Remap…", MenuAction::Remap),
                ],
            ),
            (
                "Map".to_owned(),
                vec![
                    row("Choose Map…", MenuAction::ChooseMap),
                    item("Build BSP…", None, !busy && has_map, MenuAction::BuildBsp),
                    item("Heal Geometry", None, has_map, MenuAction::HealMap),
                    item("Audit Map…", None, has_map, MenuAction::AuditMap),
                ],
            ),
            (
                "View".to_owned(),
                vec![
                    chord("Project", "1", COMMAND, MenuAction::ShowProject),
                    chord("Map", "2", COMMAND, MenuAction::ShowMap),
                    chord("Texture Editor", "3", COMMAND, MenuAction::ShowTextures),
                    MenuEntry::Separator,
                    item("Zoom In", None, has_map, MenuAction::ZoomIn),
                    item("Zoom Out", None, has_map, MenuAction::ZoomOut),
                    item("Reset View", None, has_map, MenuAction::ResetView),
                    item("Toggle Overlays", None, has_map, MenuAction::ToggleOverlays),
                    MenuEntry::Separator,
                    row("Toggle Full Screen", MenuAction::ToggleFullscreen),
                ],
            ),
        ],
    }
}

fn row(label: &str, action: MenuAction) -> MenuEntry<MenuAction> {
    item(label, None, true, action)
}

fn chord(
    label: &str,
    key: &str,
    modifiers: Modifiers,
    action: MenuAction,
) -> MenuEntry<MenuAction> {
    let shortcut = Shortcut {
        key: Key::Character(key.into()),
        modifiers,
    };
    item(label, Some(shortcut), true, action)
}

fn item(
    label: &str,
    shortcut: Option<Shortcut>,
    enabled: bool,
    action: MenuAction,
) -> MenuEntry<MenuAction> {
    MenuEntry::Item(MenuRow {
        label: label.to_owned(),
        shortcut,
        checked: false,
        enabled,
        text_edit: action.text_edit(),
        action,
    })
}

fn submenu(label: &str, entries: Vec<MenuEntry<MenuAction>>) -> MenuEntry<MenuAction> {
    MenuEntry::Submenu {
        label: label.to_owned(),
        entries,
    }
}
