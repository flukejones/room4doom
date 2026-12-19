//! Application shell: windows, menus, keys, document commands and the unsaved-changes prompt.

pub(crate) mod action;
pub(crate) mod appearance;
pub(crate) mod commands;
pub(crate) mod jobs;
pub(crate) mod keys;
pub(crate) mod menus;
pub(crate) mod preferences;
pub(crate) mod project;
pub(crate) mod session;

use std::path::PathBuf;
use std::time::Instant;

use iced::advanced::widget::operate;
use iced::advanced::widget::operation::{focusable, scope};
use iced::event::{self, Event};
use iced::keyboard::key::Named;
use iced::keyboard::{self, Key};
use iced::theme::Mode;
use iced::widget::{self, Column, Row, Space, Text, Widget as _, container};
use iced::{Length, Padding, Size, Subscription, Task, Theme, mouse, window};
use ui_common::appearance::{backdrop, system_modes};
#[cfg(not(target_os = "macos"))]
use ui_common::menu::bar::menu_bar;
use ui_common::metrics::{BAR_PADDING, GAP};
#[cfg(target_os = "macos")]
use ui_common::pinch::Pinch;
use ui_common::window::settings as window_settings;
#[cfg(target_os = "macos")]
use ui_common::window::{add_glass, glass_settings, titlebar_height};
use ui_common::{Element, intercept_keys};

use crate::Options;
use crate::app::action::Action;
use crate::app::appearance::Appearance;
use crate::app::commands::{AppCommand, Pick, PickTarget};
use crate::app::jobs::JobOutcome;
use crate::app::menus::{AppMenu, MenuAction};
use crate::app::preferences::EditorPreferences;
use crate::app::project::{Notice, OpenWad, Save};
use crate::app::session::Session;
use crate::dialogs::{self, DialogRequest, Dialogs};
use crate::tabs::map_editor::{self, MapCommand, MapTab, PointerEvent, PointerKind};
use crate::tabs::texture_editor::{self, EditAction, TextureTab};
use crate::tabs::wad_browser::{self, WadTab};
use crate::tabs::{Tab, tab_bar};

pub(crate) const APP_TITLE: &str = "Room4Doom Editor";
const MAIN_SIZE: Size = Size::new(1280.0, 850.0);
/// Glass behind the main window on macOS. Off: wgpu 30 presents Metal surfaces opaque, so nothing behind the window shows through.
const MAIN_GLASS: bool = false;
// Focus operations visit every window's tree, so each query is scoped to one window's root.
const MAIN_ROOT: widget::Id = widget::Id::new("editor-main-root");
const DIALOG_ROOT: widget::Id = widget::Id::new("editor-dialog-root");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum QuitState {
    Idle,
    /// The unsaved-changes prompt is showing, or its save is choosing a folder.
    Asking,
}

#[derive(Clone, Copy)]
pub(crate) enum QuitAnswer {
    Save,
    Discard,
    Cancel,
}

/// Startup work that needs the main window open.
struct Startup {
    notices: Vec<Notice>,
    choose_map: bool,
}

#[derive(Clone)]
pub(crate) enum Message {
    Menu(MenuAction),
    #[cfg(not(target_os = "macos"))]
    MenuOpen(Option<usize>),
    SelectTab(Tab),
    Map(map_editor::Message),
    Wad(wad_browser::Message),
    Textures(texture_editor::Message),
    Dialog(dialogs::Message),
    Job(JobOutcome),
    Picked(Pick, Option<PathBuf>),
    Window(window::Id, window::Event),
    Key(keyboard::Event),
    /// A left press, which may have moved text focus.
    PointerCaptured,
    TextFocus(Option<widget::Id>),
    #[cfg(target_os = "macos")]
    Pinch(f32),
    #[cfg(target_os = "macos")]
    Titlebar(f32),
    SystemTheme(Mode),
    Frame(Instant),
    QuitAnswer(QuitAnswer),
}

pub(crate) struct Shell {
    main: window::Id,
    tab: Tab,
    text_focus: bool,
    quit: QuitState,
    /// From the window `Focused`/`Unfocused` events; `None` while another app is active.
    focused_window: Option<window::Id>,
    /// The focused text field, from the last focus query.
    focused_field: Option<widget::Id>,
    #[cfg(not(target_os = "macos"))]
    menu_open: Option<usize>,
    status: Option<String>,
    /// Main window title, rebuilt in place after every update.
    title: String,
    /// The command waiting on the unsaved-changes prompt.
    held: Option<AppCommand>,
    /// Taken when the main window opens.
    startup: Option<Startup>,
    /// Session document generation the tabs were last aligned to.
    seen_document: u64,
    /// Session resource generation the tabs were last aligned to.
    seen_resources: u64,
    /// `None` until the main window opens.
    #[cfg(target_os = "macos")]
    pinch: Option<Pinch>,
    /// Height of the titlebar the main window's content runs under; zero without glass.
    titlebar: f32,
}

pub(crate) struct EditorApp {
    session: Session,
    appearance: Appearance,
    shell: Shell,
    map: MapTab,
    wad: WadTab,
    textures: TextureTab,
    dialogs: Dialogs,
    menu: AppMenu,
}

impl Shell {
    fn new(main: window::Id, session: &Session) -> Self {
        Self {
            main,
            tab: Tab::Project,
            text_focus: false,
            quit: QuitState::Idle,
            focused_window: None,
            focused_field: None,
            #[cfg(not(target_os = "macos"))]
            menu_open: None,
            status: None,
            title: String::new(),
            held: None,
            startup: None,
            seen_document: session.document_generation,
            seen_resources: session.resource_generation,
            #[cfg(target_os = "macos")]
            pinch: None,
            titlebar: 0.,
        }
    }
}

impl EditorApp {
    pub(crate) fn boot(options: Options) -> (Self, Task<Message>) {
        let Options {
            iwad,
            pwad,
            map: requested,
            project: folder,
        } = options;
        let settings = window_settings(MAIN_SIZE, None);
        #[cfg(target_os = "macos")]
        let settings = if MAIN_GLASS {
            glass_settings(settings)
        } else {
            settings
        };
        let (main, open) = window::open(settings);
        let from_wad = iwad.is_some();
        let prefs_file = preferences::prefs_path();
        let prefs = prefs_file
            .as_deref()
            .map_or_else(EditorPreferences::default, preferences::load_prefs);
        let mut session = Session::new(iwad, prefs);
        session.prefs_file = prefs_file;
        let mut app = Self::assemble(main, session);
        if let Some(dir) = folder {
            project::open_project(&mut app.session, &mut app.map, &dir);
        }
        let mut startup = Startup {
            notices: Vec::new(),
            choose_map: false,
        };
        if from_wad {
            let (opened, notices) =
                project::open_from_options(&mut app.session, &pwad, requested.as_deref());
            startup.notices = notices;
            match opened {
                OpenWad::None => {}
                OpenWad::Map(name) => {
                    project::open_wad_map(&mut app.session, &mut app.map, &name);
                }
                OpenWad::ChooseMap => startup.choose_map = true,
            }
        }
        app.shell.startup = Some(startup);
        let synced = app.sync_shell();
        (app, Task::batch([open.discard(), synced]))
    }

    fn assemble(main: window::Id, session: Session) -> Self {
        let shell = Shell::new(main, &session);
        let appearance = Appearance::new(&session.look(), Mode::None);
        let map = MapTab::new(project::editor_from_prefs(&session.prefs));
        Self {
            session,
            appearance,
            shell,
            map,
            wad: WadTab::new(),
            textures: TextureTab::new(),
            dialogs: Dialogs::new(main),
            menu: AppMenu::new(),
        }
    }

    pub(crate) fn update(&mut self, message: Message) -> Task<Message> {
        let handled = self.handle(message);
        let synced = self.sync_shell();
        Task::batch([handled, synced])
    }

    fn handle(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Menu(action) => self.menu(action),
            #[cfg(not(target_os = "macos"))]
            Message::MenuOpen(open) => {
                self.shell.menu_open = open;
                Task::none()
            }
            Message::SelectTab(tab) => self.select_tab(tab),
            Message::Map(message) => {
                if matches!(
                    message,
                    map_editor::Message::Pointer(PointerEvent {
                        kind: PointerKind::Press(_),
                        ..
                    })
                ) {
                    self.commit_drafts();
                }
                self.map_message(message)
            }
            Message::Wad(message) => {
                let action = self.wad.update(&mut self.session, message);
                self.resolve(action)
            }
            Message::Textures(message) => self.textures_message(message),
            Message::Dialog(message) => self.dialog_message(message),
            Message::Job(outcome) => {
                let effect = jobs::finish(&mut self.session, outcome);
                self.shell.status = Some(effect.status);
                if let Some(events) = effect.build_events {
                    self.map
                        .play_build(&self.session, self.appearance.colours(), events);
                }
                Task::none()
            }
            Message::Picked(pick, path) => self.picked(pick, path),
            Message::Window(id, event) => self.window_event(id, event),
            Message::Key(event) => self.key(&event),
            Message::PointerCaptured => self.query_focus(),
            Message::TextFocus(field) => {
                self.text_focus(field);
                Task::none()
            }
            #[cfg(target_os = "macos")]
            Message::Titlebar(height) => {
                self.shell.titlebar = height;
                Task::none()
            }
            #[cfg(target_os = "macos")]
            Message::Pinch(delta) => {
                if matches!(self.shell.tab, Tab::Map) {
                    self.map_message(map_editor::Message::Pinch(delta))
                } else {
                    Task::none()
                }
            }
            Message::SystemTheme(mode) => {
                if self.appearance.refresh(&self.session.look(), mode) {
                    self.map
                        .restyle(&mut self.session, self.appearance.colours());
                }
                Task::none()
            }
            Message::Frame(now) => {
                self.map
                    .tick(&mut self.session, self.appearance.colours(), now);
                Task::none()
            }
            Message::QuitAnswer(answer) => self.answer(answer),
        }
    }

    fn menu(&mut self, action: MenuAction) -> Task<Message> {
        let prepared = self.before_dispatch();
        let task = match action {
            MenuAction::NewProject => self.gate(AppCommand::NewProject),
            MenuAction::NewMap => self.open_dialog(DialogRequest::NewMap),
            MenuAction::OpenWad => self.gate(AppCommand::OpenWad),
            MenuAction::OpenProject => self.gate(AppCommand::OpenProject),
            MenuAction::CloseProject => self.gate(AppCommand::CloseProject),
            MenuAction::SaveProject => self.gate(AppCommand::Save),
            MenuAction::ImportProject => self.gate(AppCommand::ImportProject),
            MenuAction::ExportWad => self.gate(AppCommand::ExportWad),
            MenuAction::OpenRecent(path) => self.gate(AppCommand::LoadProject(PathBuf::from(path))),
            MenuAction::ExportPng(scale) => self.gate(AppCommand::ExportPng(scale)),
            MenuAction::Undo => self.edit(MapCommand::Undo, EditAction::Undo),
            MenuAction::Redo => self.edit(MapCommand::Redo, EditAction::Redo),
            MenuAction::Cut => self.edit(MapCommand::Cut, EditAction::Cut),
            MenuAction::Copy => self.edit(MapCommand::Copy, EditAction::Copy),
            MenuAction::Paste => self.edit(MapCommand::Paste, EditAction::Paste),
            // Select All belongs to a focused text input; the canvas has no select-all.
            MenuAction::SelectAll => Task::none(),
            MenuAction::ProjectSettings => self.open_dialog(DialogRequest::ProjectSettings),
            MenuAction::Remap => self.open_dialog(DialogRequest::Remap),
            MenuAction::ChooseMap => self.open_dialog(DialogRequest::ChooseMap),
            MenuAction::BuildBsp => self.open_dialog(DialogRequest::BuildBsp),
            MenuAction::HealMap => self.dialog_message(dialogs::Message::HealMap),
            MenuAction::AuditMap => self.open_dialog(DialogRequest::Audit),
            MenuAction::ShowProject => self.select_tab(Tab::Project),
            MenuAction::ShowMap => self.select_tab(Tab::Map),
            MenuAction::ShowTextures => self.select_tab(Tab::Textures),
            MenuAction::ZoomIn => self.map_command(MapCommand::ZoomIn),
            MenuAction::ZoomOut => self.map_command(MapCommand::ZoomOut),
            MenuAction::ResetView => self.map_command(MapCommand::ResetView),
            MenuAction::ToggleOverlays => self.map_command(MapCommand::ToggleOverlays),
            MenuAction::ToggleFullscreen => {
                let main = self.shell.main;
                window::mode(main).then(move |mode| {
                    let next = if mode == window::Mode::Fullscreen {
                        window::Mode::Windowed
                    } else {
                        window::Mode::Fullscreen
                    };
                    window::set_mode(main, next)
                })
            }
            MenuAction::Preferences => self.open_dialog(DialogRequest::Preferences),
            MenuAction::Quit => self.gate(AppCommand::Quit),
        };
        Task::batch([prepared, task])
    }

    /// Commit pending drafts and close open menus, so no command acts on stale input.
    fn before_dispatch(&mut self) -> Task<Message> {
        self.commit_drafts();
        #[cfg(not(target_os = "macos"))]
        {
            self.shell.menu_open = None;
        }
        self.map_message(map_editor::Message::DismissContext)
    }

    fn commit_drafts(&mut self) {
        self.commit_tab_drafts();
        self.dialogs
            .commit_draft(&mut self.session, &mut self.map, self.appearance.colours());
    }

    /// The main window's fields; a dialog's draft stays pending.
    fn commit_tab_drafts(&mut self) {
        self.map
            .commit_draft(&mut self.session, self.appearance.colours());
        self.textures.commit_draft(&mut self.session);
    }

    /// Run a command, first asking when it would discard unsaved changes.
    fn gate(&mut self, command: AppCommand) -> Task<Message> {
        let prepared = self.before_dispatch();
        if self.shell.quit == QuitState::Asking {
            log::info!("command ignored while the unsaved-changes prompt is open");
            return prepared;
        }
        if !command.discards(self.map.editor.undo.is_dirty(), self.session.assets_dirty) {
            let ran = self.execute(command);
            return Task::batch([prepared, ran]);
        }
        self.shell.quit = QuitState::Asking;
        self.shell.held = Some(command);
        Task::batch([prepared, commands::ask_unsaved()])
    }

    fn execute(&mut self, command: AppCommand) -> Task<Message> {
        let action = commands::run(&mut self.session, &mut self.map, command);
        self.resolve(action)
    }

    fn resolve(&mut self, action: Action) -> Task<Message> {
        match action {
            Action::None => Task::none(),
            Action::Command(command) => self.gate(command),
            Action::Dialog(request) => self.open_dialog(request),
            Action::ShowTab(tab) => self.select_tab(tab),
            Action::Textures(message) => self.textures_message(message),
            Action::Unfocus => operate(scope(self.focus_root(), focusable::unfocus::<()>()))
                .discard()
                .chain(self.query_focus()),
            Action::Status(status) => {
                self.shell.status = Some(status);
                Task::none()
            }
            Action::Task(task) => task,
            Action::Batch(actions) => {
                let mut tasks = Vec::with_capacity(actions.len());
                for action in actions {
                    tasks.push(self.resolve(action));
                }
                Task::batch(tasks)
            }
        }
    }

    fn map_message(&mut self, message: map_editor::Message) -> Task<Message> {
        let action = self
            .map
            .update(&mut self.session, self.appearance.colours(), message);
        self.resolve(action)
    }

    fn map_command(&mut self, command: MapCommand) -> Task<Message> {
        self.map_message(map_editor::Message::Command(command))
    }

    fn textures_message(&mut self, message: texture_editor::Message) -> Task<Message> {
        let action = self.textures.update(&mut self.session, message);
        self.resolve(action)
    }

    fn dialog_message(&mut self, message: dialogs::Message) -> Task<Message> {
        self.commit_tab_drafts();
        self.update_dialog(message)
    }

    /// Every dialog update may preview or restore an appearance.
    fn update_dialog(&mut self, message: dialogs::Message) -> Task<Message> {
        let action = self.dialogs.update(
            &mut self.session,
            &mut self.map,
            self.appearance.colours(),
            message,
        );
        self.refresh_appearance();
        self.resolve(action)
    }

    fn refresh_appearance(&mut self) {
        if self
            .appearance
            .refresh(&self.session.look(), self.appearance.system())
        {
            self.map
                .restyle(&mut self.session, self.appearance.colours());
        }
    }

    fn open_dialog(&mut self, request: DialogRequest) -> Task<Message> {
        let prepared = self.before_dispatch();
        self.cancel_drags();
        let opened = self.dialogs.open(
            request,
            &mut self.session,
            &mut self.map,
            self.appearance.colours(),
        );
        self.refresh_appearance();
        Task::batch([prepared, opened])
    }

    fn select_tab(&mut self, tab: Tab) -> Task<Message> {
        let prepared = self.before_dispatch();
        self.cancel_drags();
        self.shell.tab = tab;
        match tab {
            Tab::Project => self.wad.activate(&mut self.session),
            Tab::Textures => self.textures.activate(&mut self.session),
            Tab::Map => {}
        }
        Task::batch([prepared, self.query_focus()])
    }

    fn cancel_drags(&mut self) {
        self.map.cancel_gesture();
        self.textures.cancel_drag();
    }

    /// Edit commands act on the focused window: a focused dialog's fields own them.
    fn edit(&mut self, map: MapCommand, texture: EditAction) -> Task<Message> {
        if self.dialog_focused() || self.shell.text_focus {
            return Task::none();
        }
        match self.shell.tab {
            Tab::Map => self.map_command(map),
            Tab::Textures => self.textures_message(texture_editor::Message::Edit(texture)),
            Tab::Project => Task::none(),
        }
    }

    fn answer(&mut self, answer: QuitAnswer) -> Task<Message> {
        if self.shell.quit != QuitState::Asking {
            return Task::none();
        }
        match answer {
            QuitAnswer::Cancel => {
                self.shell.quit = QuitState::Idle;
                self.shell.held = None;
                Task::none()
            }
            QuitAnswer::Discard => {
                self.shell.quit = QuitState::Idle;
                self.shell
                    .held
                    .take()
                    .map_or_else(Task::none, |command| self.execute(command))
            }
            QuitAnswer::Save => {
                self.commit_drafts();
                match project::save_project(&mut self.session, &mut self.map.editor) {
                    Save::NeedsFolder => {
                        let action =
                            commands::ask(&self.session, &self.map, PickTarget::SaveFolder);
                        self.resolve(action)
                    }
                    Save::Saved | Save::Failed => self.settle_held(),
                }
            }
        }
    }

    /// After a prompted save: run the held command only if nothing unsaved remains.
    fn settle_held(&mut self) -> Task<Message> {
        self.shell.quit = QuitState::Idle;
        match self.shell.held.take() {
            Some(command)
                if !command
                    .discards(self.map.editor.undo.is_dirty(), self.session.assets_dirty) =>
            {
                self.execute(command)
            }
            Some(_) => {
                log::warn!("save did not complete; the waiting command was dropped");
                Task::none()
            }
            None => Task::none(),
        }
    }

    fn picked(&mut self, pick: Pick, path: Option<PathBuf>) -> Task<Message> {
        let saving = matches!(pick.target, PickTarget::SaveFolder);
        if !saving && self.shell.quit == QuitState::Asking {
            log::warn!("file choice ignored while the unsaved-changes prompt is open");
            return Task::none();
        }
        let continued = match path {
            Some(path) if pick.identity == self.session.identity() => {
                let colours = self.appearance.colours();
                let action =
                    commands::picked(&mut self.session, &mut self.map, colours, pick.target, path);
                self.resolve(action)
            }
            Some(_) => {
                log::warn!("file choice ignored: the document or resources changed meanwhile");
                Task::none()
            }
            None => Task::none(),
        };
        if saving {
            let settled = self.settle_held();
            return Task::batch([continued, settled]);
        }
        continued
    }

    fn window_event(&mut self, id: window::Id, event: window::Event) -> Task<Message> {
        match event {
            window::Event::Focused => self.shell.focused_window = Some(id),
            window::Event::Unfocused if self.shell.focused_window == Some(id) => {
                self.shell.focused_window = None;
            }
            _ => {}
        }
        if id == self.shell.main {
            self.main_event(&event)
        } else if self.dialogs.window() == Some(id) {
            self.dialog_event(id, event)
        } else if matches!(event, window::Event::Opened { .. }) {
            // A dialog that ended before its window was created still gets that window, hidden.
            window::close(id)
        } else {
            Task::none()
        }
    }

    fn main_event(&mut self, event: &window::Event) -> Task<Message> {
        // Dialogs place themselves relative to the main window.
        let forwarded = if matches!(
            event,
            window::Event::Opened { .. } | window::Event::Moved(_)
        ) {
            self.forward_window(self.shell.main, event.clone())
        } else {
            Task::none()
        };
        let handled = match event {
            window::Event::Opened {
                scale_factor,
                ..
            } => self.opened(*scale_factor),
            window::Event::Rescaled(ratio) => {
                self.map
                    .set_pixel_ratio(*ratio, &mut self.session, self.appearance.colours());
                Task::none()
            }
            // Full screen hides the titlebar the content runs under.
            #[cfg(target_os = "macos")]
            window::Event::Resized(_) if MAIN_GLASS => {
                titlebar_height(self.shell.main).map(Message::Titlebar)
            }
            window::Event::Focused => {
                self.dialogs.commit_draft(
                    &mut self.session,
                    &mut self.map,
                    self.appearance.colours(),
                );
                self.query_focus()
            }
            window::Event::Unfocused => {
                #[cfg(not(target_os = "macos"))]
                {
                    self.shell.menu_open = None;
                }
                self.cancel_drags();
                Task::none()
            }
            window::Event::CloseRequested => self.gate(AppCommand::Quit),
            window::Event::Closed => iced::exit(),
            _ => Task::none(),
        };
        Task::batch([forwarded, handled])
    }

    fn dialog_event(&mut self, id: window::Id, event: window::Event) -> Task<Message> {
        if matches!(event, window::Event::Focused) {
            self.commit_tab_drafts();
            let forwarded = self.forward_window(id, event);
            return Task::batch([forwarded, self.query_focus()]);
        }
        self.forward_window(id, event)
    }

    fn forward_window(&mut self, id: window::Id, event: window::Event) -> Task<Message> {
        self.update_dialog(dialogs::Message::Window(id, event))
    }

    // Native hooks and prompts need an open window: `window::run` skips one that is not.
    fn opened(&mut self, scale_factor: f32) -> Task<Message> {
        self.map
            .set_pixel_ratio(scale_factor, &mut self.session, self.appearance.colours());
        let mut tasks = Vec::new();
        #[cfg(target_os = "macos")]
        {
            tasks.push(self.menu.install(self.shell.main));
            let (pinch, monitor) = Pinch::install(self.shell.main);
            self.shell.pinch = Some(pinch);
            tasks.push(monitor.discard());
            if MAIN_GLASS {
                tasks.push(add_glass(self.shell.main).discard());
                tasks.push(titlebar_height(self.shell.main).map(Message::Titlebar));
            }
        }
        if let Some(startup) = self.shell.startup.take() {
            tasks.extend(startup.notices.into_iter().map(commands::notify));
            if startup.choose_map {
                tasks.push(self.open_dialog(DialogRequest::ChooseMap));
            }
        }
        Task::batch(tasks)
    }

    fn key(&mut self, event: &keyboard::Event) -> Task<Message> {
        let mut requery = false;
        if let keyboard::Event::KeyPressed {
            key,
            modifiers,
            ..
        } = event
        {
            match key.as_ref() {
                Key::Named(Named::Tab) if keys::plain(*modifiers) => {
                    return self.traverse(modifiers.shift());
                }
                // A focused input drops focus on Escape without capturing the key.
                Key::Named(Named::Escape) => requery = self.shell.text_focus,
                _ => {}
            }
        }
        let routed = keys::route(&self.shell, &self.menu.model, event)
            .map_or_else(Task::none, |message| self.handle(message));
        if requery {
            return Task::batch([routed, self.query_focus()]);
        }
        routed
    }

    /// Focus the next field of the focused window; the field it leaves commits first.
    fn traverse(&mut self, backwards: bool) -> Task<Message> {
        self.commit_drafts();
        let root = self.focus_root();
        let step = if backwards {
            operate(scope(root, focusable::focus_previous::<()>()))
        } else {
            operate(scope(root, focusable::focus_next::<()>()))
        };
        step.discard().chain(self.query_focus())
    }

    fn query_focus(&self) -> Task<Message> {
        operate(scope(self.focus_root(), focusable::find_focused()))
            .collect()
            .map(|ids| Message::TextFocus(ids.into_iter().next()))
    }

    fn focus_root(&self) -> widget::Id {
        if self.dialog_focused() {
            DIALOG_ROOT
        } else {
            MAIN_ROOT
        }
    }

    fn dialog_focused(&self) -> bool {
        self.shell
            .focused_window
            .is_some_and(|window| self.dialogs.window() == Some(window))
    }

    /// A focus change is a blur: the field it leaves commits its draft.
    fn text_focus(&mut self, field: Option<widget::Id>) {
        if field != self.shell.focused_field {
            self.commit_drafts();
        }
        self.shell.text_focus = field.is_some();
        self.shell.focused_field = field;
        #[cfg(target_os = "macos")]
        self.menu.native.set_text_focus(self.shell.text_focus);
    }

    /// Align tabs, dialogs, menu and title with the session changes an update made.
    fn sync_shell(&mut self) -> Task<Message> {
        let mut tasks = Vec::new();
        let document = self.session.document_generation;
        let resources = self.session.resource_generation;
        let document_changed = document != self.shell.seen_document;
        let resources_changed = resources != self.shell.seen_resources;
        if document_changed {
            self.shell.seen_document = document;
            self.shell.tab = if self.map.editor.map.is_some() {
                Tab::Map
            } else {
                Tab::Project
            };
            tasks.push(self.dialogs.document_changed(&self.session));
            tasks.push(self.query_focus());
        }
        tasks.push(self.dialogs.follow_map(
            &mut self.session,
            &mut self.map,
            self.appearance.colours(),
        ));
        if resources_changed {
            self.shell.seen_resources = resources;
            self.textures.close_resources();
            if self.shell.tab == Tab::Textures {
                self.textures.activate(&mut self.session);
            }
        }
        if document_changed || resources_changed {
            self.map
                .restyle(&mut self.session, self.appearance.colours());
        }
        if self.shell.tab == Tab::Map {
            self.map
                .sync_assets(&mut self.session, self.appearance.colours());
        }
        self.wad.refresh(&mut self.session);
        tasks.push(menus::refresh(self));
        self.refresh_title();
        Task::batch(tasks)
    }

    fn refresh_title(&mut self) {
        let title = &mut self.shell.title;
        title.clear();
        title.push_str(APP_TITLE);
        if let Some(name) = self.session.project_name() {
            title.push_str(" - ");
            title.push_str(name);
        }
        if self.map.editor.undo.is_dirty() || self.session.assets_dirty {
            title.push_str(" *");
        }
    }

    pub(crate) fn view(&self, window: window::Id) -> Element<'_, Message> {
        let root = if window == self.shell.main {
            self.main_view()
        } else if self.dialogs.window() == Some(window) {
            let dialog = self.dialogs.view().map(Message::Dialog).boxed();
            container(dialog)
                .id(DIALOG_ROOT)
                .width(Length::Fill)
                .height(Length::Fill)
                .style(|theme| backdrop(theme, false))
                .boxed()
        } else {
            return Space::new().boxed();
        };
        // `text_input` binds the undo chords to its own history, which outlives `overwrite`.
        let shell = &self.shell;
        intercept_keys(root, move |event| keys::draft_chord(shell, event))
    }

    fn main_view(&self) -> Element<'_, Message> {
        let mut page: Vec<Element<'_, Message>> = Vec::with_capacity(3);
        let mut header: Vec<Element<'_, Message>> = Vec::with_capacity(2);
        #[cfg(not(target_os = "macos"))]
        header.push(menu_bar(
            &self.menu.model,
            self.shell.menu_open,
            Message::MenuOpen,
            Message::Menu,
        ));
        let editor = &self.map.editor;
        let map = editor.map.is_some().then_some(editor.map_name.as_str());
        header.push(tab_bar(self.shell.tab, map));
        page.push(Row::with_children(header).spacing(GAP).boxed());
        let body = match self.shell.tab {
            Tab::Project => self.wad.view(&self.session).map(Message::Wad).boxed(),
            Tab::Map => self
                .map
                .view(&self.session, self.appearance.colours())
                .map(Message::Map)
                .boxed(),
            Tab::Textures => self
                .textures
                .view(&self.session)
                .map(Message::Textures)
                .boxed(),
        };
        page.push(container(body).height(Length::Fill).boxed());
        if let Some(status) = &self.shell.status {
            page.push(
                container(Text::new(status.as_str()))
                    .padding(BAR_PADDING)
                    .width(Length::Fill)
                    .style(container::rounded_box)
                    .boxed(),
            );
        }
        container(Column::with_children(page))
            .id(MAIN_ROOT)
            .width(Length::Fill)
            .height(Length::Fill)
            .padding(Padding::ZERO.top(self.shell.titlebar))
            .style(|theme| backdrop(theme, MAIN_GLASS))
            .boxed()
    }

    /// Every window shows one theme.
    pub(crate) fn theme(&self) -> Theme {
        self.appearance.theme.clone()
    }

    pub(crate) fn title(&self, window: window::Id) -> String {
        if window == self.shell.main {
            self.shell.title.clone()
        } else {
            self.dialogs.title(window).unwrap_or(APP_TITLE).to_owned()
        }
    }

    pub(crate) fn subscription(&self) -> Subscription<Message> {
        let mut subscriptions = vec![
            keyboard::listen().map(Message::Key),
            // A press outside any capturing widget still blurs the focused input.
            event::listen_with(|event, _, _| {
                matches!(
                    event,
                    Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
                )
                .then_some(Message::PointerCaptured)
            }),
            window::events().map(|(id, event)| Message::Window(id, event)),
            system_modes().map(Message::SystemTheme),
        ];
        if self.map.animating() {
            subscriptions.push(window::frames().map(Message::Frame));
        }
        #[cfg(target_os = "macos")]
        {
            subscriptions.push(self.menu.native.subscription().map(Message::Menu));
            if let Some(pinch) = &self.shell.pinch {
                subscriptions.push(pinch.subscription().map(Message::Pinch));
            }
        }
        Subscription::batch(subscriptions)
    }
}

#[cfg(test)]
impl EditorApp {
    fn for_test() -> Self {
        let session = Session::new(
            Some(test_utils::doom1_wad_path()),
            EditorPreferences::default(),
        );
        let mut app = Self::assemble(window::Id::unique(), session);
        assert!(
            project::open_wad_map(&mut app.session, &mut app.map, "E1M1"),
            "E1M1 opens from doom1.wad"
        );
        let _ = app.sync_shell();
        app
    }
}

#[cfg(test)]
mod tests {
    use std::env;
    use std::fs;
    use std::process;
    use std::sync::Arc;
    use std::time::{SystemTime, UNIX_EPOCH};

    use std::path::Path;

    use editor_core::wad_export::export_map_pwad_with_lumps_traced;
    use editor_core::{ExportOptions, LineKey, Project, VertKey, load_map_ron};
    use iced::Point;
    use iced::keyboard::key::{Code, Physical};
    use iced::keyboard::{Location, Modifiers};
    use iced_test::simulator::click;
    use iced_test::{Simulator, selector};
    use rbsp::BuildEvent;
    use ui_common::appearance::{CanvasColors, ThemeMode};
    use ui_common::draft::DraftKey;
    use ui_common::metrics::CHECKBOX_SIZE;
    use ui_common::window::app_settings;

    use super::*;
    use crate::assets::EditorAssets;
    use crate::dialogs::tests::{one_sided_line, x_offset};
    use crate::level_editor::selection::SelItem;
    use crate::level_editor::state::{Damage, DragState, SectorFill};
    use crate::tabs::map_editor::inspectors;

    fn select_line(app: &mut EditorApp) -> LineKey {
        let line = app
            .map
            .editor
            .map
            .as_ref()
            .expect("a map is open")
            .lines
            .keys()
            .next()
            .expect("the map has lines");
        app.map.editor.selection.replace(SelItem::Line(line));
        line
    }

    fn ends(app: &EditorApp, line: LineKey) -> (VertKey, VertKey) {
        let def = &app.map.editor.map.as_ref().expect("a map is open").lines[line];
        (def.v1, def.v2)
    }

    fn tag(app: &EditorApp, line: LineKey) -> i32 {
        app.map.editor.map.as_ref().expect("a map is open").lines[line].tag
    }

    fn flip_selected(app: &mut EditorApp) {
        let _ = app.update(Message::Map(map_editor::Message::Command(
            MapCommand::FlipLines,
        )));
    }

    fn type_tag(app: &mut EditorApp, text: &str) {
        let _ = app.update(Message::Map(map_editor::Message::Inspector(
            inspectors::Message::Field(inspectors::FieldKey::LineTag, text.to_owned()),
        )));
    }

    fn pointer(app: &mut EditorApp, kind: PointerKind, pos: [f32; 2]) {
        let _ = app.update(Message::Map(map_editor::Message::Pointer(PointerEvent {
            kind,
            pos,
            modifiers: Modifiers::default(),
        })));
    }

    fn press(key: Key, code: Code, modifiers: Modifiers) -> keyboard::Event {
        keyboard::Event::KeyPressed {
            key: key.clone(),
            modified_key: key,
            physical_key: Physical::Code(code),
            location: Location::Standard,
            modifiers,
            text: None,
            repeat: false,
        }
    }

    fn command_z() -> keyboard::Event {
        press(Key::Character("z".into()), Code::KeyZ, Modifiers::COMMAND)
    }

    fn arrow_up(modifiers: Modifiers) -> keyboard::Event {
        press(Key::Named(Named::ArrowUp), Code::ArrowUp, modifiers)
    }

    fn open(app: &mut EditorApp, request: DialogRequest) -> window::Id {
        let _ = app.resolve(Action::Dialog(request));
        let placed = app.dialogs.placement(None, None);
        let _ = app.update(Message::Dialog(placed));
        app.dialogs.window().expect("the dialog opened its window")
    }

    /// Preferences' first theme radio is Auto.
    fn preview_auto_over_dark(app: &mut EditorApp) -> window::Id {
        app.session.prefs.theme_mode = ThemeMode::Dark;
        let dialog = open(app, DialogRequest::Preferences);
        let clicked: Vec<dialogs::Message> = {
            let view = app.dialogs.view();
            let mut ui = Simulator::with_size(app_settings(), Size::new(640., 2000.), view);
            let mode = ui
                .find("Theme mode")
                .expect("the Settings tab shows the theme mode")
                .bounds();
            ui.point_at(Point::new(
                mode.x + mode.width + GAP + CHECKBOX_SIZE / 2.,
                mode.center_y(),
            ));
            let _ = ui.simulate(click());
            ui.into_messages().collect()
        };
        assert!(!clicked.is_empty(), "the radio published its choice");
        for message in clicked {
            let _ = app.update(Message::Dialog(message));
        }
        assert_eq!(
            app.session.look().theme_mode,
            ThemeMode::Auto,
            "the preview is live"
        );
        assert_eq!(
            app.session.prefs.theme_mode,
            ThemeMode::Dark,
            "the preview leaves the applied preferences"
        );
        dialog
    }

    /// Picks `name` from Preferences' Dark theme list, then applies.
    fn apply_dark_theme(app: &mut EditorApp, name: &str) {
        open(app, DialogRequest::Preferences);
        let picked: Vec<dialogs::Message> = {
            let view = app.dialogs.view();
            let mut ui = Simulator::with_size(app_settings(), Size::new(640., 2000.), view);
            let field = ui
                .find("Dark theme")
                .expect("the Settings tab lists dark themes")
                .bounds();
            ui.point_at(Point::new(
                field.x + field.width + 2. * GAP,
                field.center_y(),
            ));
            let _ = ui.simulate(click());
            ui.click(name).expect("the opened list shows the theme");
            ui.into_messages().collect()
        };
        assert!(!picked.is_empty(), "the list published its choice");
        for message in picked {
            let _ = app.update(Message::Dialog(message));
        }
        let _ = app.update(Message::Dialog(dialogs::Message::Apply));
        assert_eq!(app.session.prefs.dark_theme, name, "Apply saved the choice");
    }

    #[test]
    fn applied_dark_theme_reaches_the_window_in_auto_and_dark_modes() {
        for mode in [ThemeMode::Auto, ThemeMode::Dark] {
            let mut app = EditorApp::for_test();
            let _ = app.update(Message::SystemTheme(Mode::Dark));
            app.session.prefs.theme_mode = mode;
            apply_dark_theme(&mut app, "Dracula");
            assert_eq!(
                app.theme(),
                Theme::Dracula,
                "{mode:?} shows the chosen dark theme"
            );
        }
    }

    #[test]
    fn auto_mode_swaps_the_chosen_themes_when_the_system_switches() {
        let mut app = EditorApp::for_test();
        let _ = app.update(Message::SystemTheme(Mode::Dark));
        app.session.prefs.theme_mode = ThemeMode::Auto;
        app.session.prefs.light_theme = Theme::CatppuccinLatte.to_string();
        apply_dark_theme(&mut app, "Dracula");

        let _ = app.update(Message::SystemTheme(Mode::Light));
        assert_eq!(
            app.theme(),
            Theme::CatppuccinLatte,
            "a light system shows the light pick"
        );
        assert_eq!(
            *app.appearance.colours(),
            CanvasColors::from_theme(&Theme::CatppuccinLatte)
        );

        let _ = app.update(Message::SystemTheme(Mode::Dark));
        assert_eq!(
            app.theme(),
            Theme::Dracula,
            "a dark system shows the dark pick"
        );
        assert_eq!(
            *app.appearance.colours(),
            CanvasColors::from_theme(&Theme::Dracula)
        );
    }

    fn read_prefs(file: &Path) -> EditorPreferences {
        let text = fs::read_to_string(file).expect("the preferences were saved");
        ron::from_str(&text).expect("the saved preferences parse")
    }

    fn select_other_line(app: &mut EditorApp, line: LineKey) -> LineKey {
        let other = app
            .map
            .editor
            .map
            .as_ref()
            .expect("a map is open")
            .lines
            .keys()
            .find(|key| *key != line)
            .expect("the map has more than one line");
        app.map.editor.selection.replace(SelItem::Line(other));
        other
    }

    fn send_nudge(app: &mut EditorApp, x: i32) {
        let _ = app.update(Message::Dialog(dialogs::Message::Nudge {
            x,
            y: 0,
        }));
    }

    fn scratch_dir(name: &str) -> PathBuf {
        env::temp_dir().join(format!(
            "room4doom-editor-{name}-{}-{}",
            process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("system time")
                .as_nanos()
        ))
    }

    fn scratch_project(app: &mut EditorApp, name: &str) -> PathBuf {
        let dir = scratch_dir(name);
        let wad = app.session.wad_data.as_ref().expect("E1M1 opened the WAD");
        let mut project = Project::draft(&test_utils::doom1_wad_path(), wad);
        project.dir = Some(dir.clone());
        app.session.project = Some(project);
        dir
    }

    fn save(app: &mut EditorApp) {
        let _ = app.update(Message::Menu(MenuAction::SaveProject));
        assert!(!app.map.editor.undo.is_dirty(), "the save went through");
    }

    /// The first texture's width and first patch origin; the texture tab selects it on activation.
    fn first_texture(app: &EditorApp) -> (i32, i32, i32) {
        let assets = app
            .session
            .assets
            .as_ref()
            .expect("the texture tab loaded assets");
        let def = &assets.textures()[0];
        (def.width, def.patches[0].origin_x, def.patches[0].origin_y)
    }

    fn trace(app: &EditorApp) -> Vec<BuildEvent> {
        let map = app.map.editor.map.as_ref().expect("a map is open");
        let (_, events) = export_map_pwad_with_lumps_traced(
            map,
            &app.map.editor.map_name,
            &ExportOptions::default(),
            Vec::new(),
        )
        .expect("the open map builds");
        assert!(!events.is_empty(), "a traced build emits events");
        events
    }

    #[test]
    fn pending_draft_commits_before_a_document_command() {
        let mut app = EditorApp::for_test();
        let dir = scratch_project(&mut app, "draft-save");
        let line = select_line(&mut app);

        type_tag(&mut app, "42");
        assert_ne!(tag(&app, line), 42, "a draft stays pending until committed");
        let _ = app.update(Message::Menu(MenuAction::SaveProject));

        assert_eq!(tag(&app, line), 42);
        assert!(!app.map.editor.undo.is_dirty() && !app.session.assets_dirty);
        let path = app
            .session
            .project
            .as_ref()
            .and_then(|project| project.map_ron_path("E1M1"))
            .expect("a saved project has a map path");
        let saved = load_map_ron(&path).expect("the saved map reads back");
        assert_eq!(saved.lines[line].tag, 42);
        fs::remove_dir_all(&dir).expect("remove the scratch project");
    }

    #[test]
    fn quit_with_unsaved_changes_asks_instead_of_exiting() {
        let mut app = EditorApp::for_test();
        let line = select_line(&mut app);
        let (v1, v2) = ends(&app, line);
        flip_selected(&mut app);
        assert_eq!(ends(&app, line), (v2, v1), "the flip is the unsaved edit");

        let _ = app.update(Message::Menu(MenuAction::Quit));
        assert_eq!(app.shell.quit, QuitState::Asking);
        let _ = app.update(Message::QuitAnswer(QuitAnswer::Cancel));

        assert_eq!(app.shell.quit, QuitState::Idle);
        assert_eq!(ends(&app, line), (v2, v1));
        assert!(app.map.editor.undo.is_dirty());
    }

    #[test]
    fn main_window_close_request_routes_through_quit() {
        let mut app = EditorApp::for_test();
        select_line(&mut app);
        flip_selected(&mut app);
        let main = app.shell.main;
        let _ = app.update(Message::Window(main, window::Event::CloseRequested));
        assert_eq!(app.shell.quit, QuitState::Asking);
    }

    #[test]
    fn prefs_saved_during_a_theme_preview_keep_the_applied_theme() {
        let mut app = EditorApp::for_test();
        let dir = scratch_dir("preview-prefs");
        let file = dir.join("editor.ron");
        app.session.prefs_file = Some(file.clone());
        preview_auto_over_dark(&mut app);

        let snap = MapCommand::AngleSnapToggled;
        let _ = app.update(Message::Map(map_editor::Message::Command(snap)));
        let written = read_prefs(&file);
        assert!(written.angle_snap, "the snap toggle saved the preferences");
        assert_eq!(
            written.theme_mode,
            ThemeMode::Dark,
            "the preview is not saved"
        );

        let _ = app.update(Message::Menu(MenuAction::Quit));
        assert_eq!(
            read_prefs(&file).theme_mode,
            ThemeMode::Dark,
            "nor is it on quit"
        );
        fs::remove_dir_all(&dir).expect("remove the scratch preferences");
    }

    #[test]
    fn closing_preferences_by_its_window_shows_the_applied_theme() {
        let mut app = EditorApp::for_test();
        let dialog = preview_auto_over_dark(&mut app);

        let _ = app.update(Message::Window(dialog, window::Event::CloseRequested));

        assert_eq!(
            app.session.look().theme_mode,
            ThemeMode::Dark,
            "closing drops the preview"
        );
        let system = app.appearance.system();
        assert!(
            !app.appearance.refresh(&app.session.look(), system),
            "the shown theme already follows the applied preferences"
        );
    }

    #[test]
    fn main_window_undo_takes_back_a_wall_edit_that_cancel_then_keeps() {
        let mut app = EditorApp::for_test();
        let (line, offset, slot) = one_sided_line(&app.map.editor);
        open(&mut app, DialogRequest::Wall(slot));
        send_nudge(&mut app, 1);
        assert_eq!(
            x_offset(&app.map.editor, line),
            offset + 1,
            "the nudge writes through"
        );

        let main = app.shell.main;
        let _ = app.update(Message::Window(main, window::Event::Focused));
        let _ = app.update(Message::Menu(MenuAction::Undo));
        assert_eq!(
            x_offset(&app.map.editor, line),
            offset,
            "Undo takes back the wall editor's edit"
        );
        let _ = app.update(Message::Dialog(dialogs::Message::Cancel));
        assert_eq!(
            x_offset(&app.map.editor, line),
            offset,
            "Cancel does not bring the undone edit back"
        );
        let _ = app.update(Message::Menu(MenuAction::Redo));
        assert_eq!(
            x_offset(&app.map.editor, line),
            offset + 1,
            "Redo restores the wall editor's edit"
        );
    }

    #[test]
    fn cancelling_the_wall_editor_keeps_a_main_window_edit() {
        let mut app = EditorApp::for_test();
        let (line, offset, slot) = one_sided_line(&app.map.editor);
        open(&mut app, DialogRequest::Wall(slot));
        send_nudge(&mut app, 1);
        let other = select_other_line(&mut app, line);
        let (v1, v2) = ends(&app, other);
        flip_selected(&mut app);

        let _ = app.update(Message::Dialog(dialogs::Message::Cancel));

        assert_eq!(ends(&app, other), (v2, v1), "the flip survives Cancel");
        assert_eq!(
            x_offset(&app.map.editor, line),
            offset + 1,
            "the nudge before the flip is its own undo step"
        );
    }

    #[test]
    fn cancelling_the_wall_editor_reverts_its_edits_around_idle_main_window_input_without_history()
    {
        let mut app = EditorApp::for_test();
        let (line, offset, slot) = one_sided_line(&app.map.editor);
        let other = select_other_line(&mut app, line);
        let (v1, v2) = ends(&app, other);
        flip_selected(&mut app);
        open(&mut app, DialogRequest::Wall(slot));

        send_nudge(&mut app, 1);
        let _ = app.update(Message::Map(map_editor::Message::Viewport([1280.0, 800.0])));
        pointer(&mut app, PointerKind::Move, [640.0, 400.0]);
        send_nudge(&mut app, 1);
        assert_eq!(
            x_offset(&app.map.editor, line),
            offset + 2,
            "both nudges write through"
        );
        let _ = app.update(Message::Dialog(dialogs::Message::Cancel));

        assert_eq!(
            x_offset(&app.map.editor, line),
            offset,
            "Cancel reverts both nudges"
        );
        assert_eq!(
            app.map.editor.undo(),
            Damage::Edited,
            "the flip is still the latest step"
        );
        assert_eq!(ends(&app, other), (v1, v2));
        assert_eq!(
            app.map.editor.undo(),
            Damage::None,
            "the wall editor left no step"
        );
    }

    #[test]
    fn applying_the_wall_editor_records_its_edits_as_one_step() {
        let mut app = EditorApp::for_test();
        let (line, offset, slot) = one_sided_line(&app.map.editor);
        open(&mut app, DialogRequest::Wall(slot));
        send_nudge(&mut app, 1);
        send_nudge(&mut app, 1);

        let _ = app.update(Message::Dialog(dialogs::Message::Apply));

        assert_eq!(x_offset(&app.map.editor, line), offset + 2);
        assert_eq!(app.map.editor.undo(), Damage::Edited);
        assert_eq!(
            x_offset(&app.map.editor, line),
            offset,
            "one Undo takes back both nudges"
        );
        assert_eq!(app.map.editor.undo(), Damage::None);
    }

    #[test]
    fn cancelling_a_wall_edit_after_a_main_window_undo_keeps_its_redo() {
        let mut app = EditorApp::for_test();
        let (line, offset, slot) = one_sided_line(&app.map.editor);
        let other = select_other_line(&mut app, line);
        let (v1, v2) = ends(&app, other);
        flip_selected(&mut app);
        open(&mut app, DialogRequest::Wall(slot));
        let main = app.shell.main;
        let _ = app.update(Message::Window(main, window::Event::Focused));
        let _ = app.update(Message::Menu(MenuAction::Undo));
        assert_eq!(ends(&app, other), (v1, v2), "Undo takes back the flip");

        send_nudge(&mut app, 1);
        let _ = app.update(Message::Dialog(dialogs::Message::Cancel));
        assert_eq!(
            x_offset(&app.map.editor, line),
            offset,
            "Cancel reverts the nudge"
        );
        let _ = app.update(Message::Menu(MenuAction::Redo));

        assert_eq!(ends(&app, other), (v2, v1), "Redo still restores the flip");
    }

    #[test]
    fn cancelling_a_wall_edit_saved_mid_run_leaves_the_map_unsaved() {
        let mut app = EditorApp::for_test();
        let dir = scratch_project(&mut app, "run-save-cancel");
        let (line, offset, slot) = one_sided_line(&app.map.editor);
        open(&mut app, DialogRequest::Wall(slot));
        send_nudge(&mut app, 1);
        save(&mut app);

        let _ = app.update(Message::Dialog(dialogs::Message::Cancel));

        assert_eq!(
            x_offset(&app.map.editor, line),
            offset,
            "Cancel reverts the nudge"
        );
        assert!(
            app.map.editor.undo.is_dirty(),
            "the file still holds the nudge"
        );
        fs::remove_dir_all(&dir).expect("remove the scratch project");
    }

    #[test]
    fn applying_a_wall_edit_back_at_its_start_after_a_mid_run_save_leaves_the_map_unsaved() {
        let mut app = EditorApp::for_test();
        let dir = scratch_project(&mut app, "run-save-apply");
        save(&mut app);
        let (line, offset, slot) = one_sided_line(&app.map.editor);
        open(&mut app, DialogRequest::Wall(slot));
        send_nudge(&mut app, 1);
        save(&mut app);
        send_nudge(&mut app, -1);

        let _ = app.update(Message::Dialog(dialogs::Message::Apply));

        assert_eq!(x_offset(&app.map.editor, line), offset);
        assert!(
            app.map.editor.undo.is_dirty(),
            "the file still holds the nudge"
        );
        assert_eq!(
            app.map.editor.undo(),
            Damage::None,
            "the run ended where it began, so it left no step"
        );
        fs::remove_dir_all(&dir).expect("remove the scratch project");
    }

    #[test]
    fn undo_on_an_empty_history_ends_a_wall_run_back_at_its_start_clean() {
        let mut app = EditorApp::for_test();
        let (line, offset, slot) = one_sided_line(&app.map.editor);
        open(&mut app, DialogRequest::Wall(slot));
        send_nudge(&mut app, 1);
        send_nudge(&mut app, -1);
        assert_eq!(x_offset(&app.map.editor, line), offset);
        assert!(app.map.editor.undo.is_dirty(), "each nudge wrote the map");

        let main = app.shell.main;
        let _ = app.update(Message::Window(main, window::Event::Focused));
        let _ = app.update(Message::Menu(MenuAction::Undo));

        assert!(
            !app.map.editor.undo.is_dirty(),
            "the map is back where it opened clean"
        );
    }

    #[test]
    fn redo_with_nothing_to_redo_leaves_the_wall_run_to_cancel() {
        let mut app = EditorApp::for_test();
        let (line, offset, slot) = one_sided_line(&app.map.editor);
        open(&mut app, DialogRequest::Wall(slot));
        send_nudge(&mut app, 1);
        assert_eq!(
            x_offset(&app.map.editor, line),
            offset + 1,
            "the nudge writes through"
        );
        let main = app.shell.main;
        let _ = app.update(Message::Window(main, window::Event::Focused));
        let _ = app.update(Message::Menu(MenuAction::Redo));

        let _ = app.update(Message::Dialog(dialogs::Message::Cancel));

        assert_eq!(
            x_offset(&app.map.editor, line),
            offset,
            "Cancel reverts the nudge"
        );
        assert_eq!(
            app.map.editor.undo(),
            Damage::None,
            "the wall editor left no step"
        );
    }

    #[test]
    fn heal_with_nothing_to_heal_leaves_the_wall_run_to_cancel() {
        let mut app = EditorApp::for_test();
        let _ = app.update(Message::Menu(MenuAction::HealMap));
        let (line, offset, slot) = one_sided_line(&app.map.editor);
        open(&mut app, DialogRequest::Wall(slot));
        send_nudge(&mut app, 1);
        assert_eq!(
            x_offset(&app.map.editor, line),
            offset + 1,
            "the nudge writes through"
        );
        let nudged = app.map.editor.map.clone();
        let _ = app.update(Message::Menu(MenuAction::HealMap));
        assert_eq!(
            app.map.editor.map, nudged,
            "the first Heal left nothing to heal"
        );

        let _ = app.update(Message::Dialog(dialogs::Message::Cancel));

        assert_eq!(
            x_offset(&app.map.editor, line),
            offset,
            "Cancel reverts the nudge"
        );
    }

    #[test]
    fn edit_commands_follow_the_focused_window_while_a_dialog_is_open() {
        let mut app = EditorApp::for_test();
        let line = select_line(&mut app);
        let (v1, v2) = ends(&app, line);
        flip_selected(&mut app);
        let dialog = open(&mut app, DialogRequest::Audit);

        let _ = app.update(Message::Window(dialog, window::Event::Focused));
        let _ = app.update(Message::Menu(MenuAction::Undo));
        assert_eq!(
            ends(&app, line),
            (v2, v1),
            "a focused dialog keeps Undo from the map"
        );

        let main = app.shell.main;
        let _ = app.update(Message::Window(main, window::Event::Focused));
        let _ = app.update(Message::Menu(MenuAction::Undo));
        assert_eq!(
            ends(&app, line),
            (v1, v2),
            "with the main window focused, Undo reaches the map"
        );
        assert_eq!(app.dialogs.window(), Some(dialog), "the dialog stays open");
    }

    #[test]
    fn text_focus_suppresses_edit_shortcuts_and_steps_draft_history() {
        let mut app = EditorApp::for_test();
        let line = select_line(&mut app);
        let (v1, v2) = ends(&app, line);
        flip_selected(&mut app);

        let tag_field = inspectors::FieldKey::LineTag.id();
        let _ = app.update(Message::TextFocus(Some(tag_field)));
        type_tag(&mut app, "4");
        type_tag(&mut app, "42");
        let _ = app.update(Message::Key(command_z()));
        assert_eq!(ends(&app, line), (v2, v1), "the map's own undo did not run");

        let _ = app.update(Message::TextFocus(None));
        assert_eq!(
            tag(&app, line),
            4,
            "the draft stepped back one edit, then blur committed it"
        );
    }

    #[test]
    fn losing_window_focus_cancels_the_active_gesture() {
        let mut app = EditorApp::for_test();
        let _ = app.update(Message::Map(map_editor::Message::Viewport([1280.0, 800.0])));
        let (vertex, position) = app
            .map
            .editor
            .map
            .as_ref()
            .expect("a map is open")
            .vertices
            .iter()
            .next()
            .map(|(key, vertex)| (key, [vertex.x, vertex.y]))
            .expect("the map has vertices");
        app.map.editor.selection.replace(SelItem::Vertex(vertex));
        let start = app.map.editor.camera.world_to_screen(position);

        pointer(&mut app, PointerKind::Press(mouse::Button::Left), start);
        pointer(
            &mut app,
            PointerKind::Move,
            [start[0] + 40.0, start[1] + 40.0],
        );
        assert!(
            matches!(app.map.editor.drag, DragState::MoveSel { .. }),
            "press and move on a selected vertex starts a move"
        );
        let main = app.shell.main;
        let _ = app.update(Message::Window(main, window::Event::Unfocused));

        assert!(matches!(app.map.editor.drag, DragState::None));
        let moved = &app.map.editor.map.as_ref().expect("a map is open").vertices[vertex];
        assert_eq!([moved.x, moved.y], position);
    }

    #[test]
    fn stale_build_outcome_is_ignored() {
        let mut app = EditorApp::for_test();
        let stale = app.session.document_generation;
        let stale_events = trace(&app);
        let _ = app.resolve(Action::Command(AppCommand::ChooseMap("E1M2".to_owned())));
        assert_ne!(app.session.document_generation, stale, "E1M2 replaced E1M1");

        let _ = app.update(Message::Job(JobOutcome::Build {
            document: stale,
            result: Ok(stale_events),
        }));
        assert!(app.map.document.bsp_anim.is_none());

        let current = app.session.document_generation;
        let events = trace(&app);
        let _ = app.update(Message::Job(JobOutcome::Build {
            document: current,
            result: Ok(events),
        }));
        assert!(
            app.map.document.bsp_anim.is_some(),
            "the open document's trace plays"
        );
    }

    #[test]
    fn focused_dialog_closes_on_escape_and_nudges_without_text_focus() {
        let mut app = EditorApp::for_test();
        let dialog = window::Id::unique();
        let _ = app.update(Message::Window(dialog, window::Event::Focused));
        let _ = app.update(Message::TextFocus(Some(widget::Id::unique())));
        let escape = press(
            Key::Named(Named::Escape),
            Code::Escape,
            Modifiers::default(),
        );
        let up = press(Key::Named(Named::ArrowUp), Code::ArrowUp, Modifiers::SHIFT);

        let closed = keys::route(&app.shell, &app.menu.model, &escape);
        assert!(
            matches!(
                closed,
                Some(Message::Dialog(dialogs::Message::Window(id, window::Event::CloseRequested)))
                    if id == dialog
            ),
            "Escape on a focused field closes its dialog"
        );
        let stepped = keys::route(&app.shell, &app.menu.model, &up);
        assert!(
            matches!(
                stepped,
                Some(Message::Dialog(dialogs::Message::Draft {
                    key: DraftKey::Step(1),
                    ..
                }))
            ),
            "arrows step the focused field's draft"
        );

        let _ = app.update(Message::TextFocus(None));
        let nudged = keys::route(&app.shell, &app.menu.model, &up);
        assert!(
            matches!(
                nudged,
                Some(Message::Dialog(dialogs::Message::Nudge {
                    x: 0,
                    y: -10
                }))
            ),
            "Shift-Up nudges ten units up"
        );
    }

    #[test]
    fn edits_during_a_file_pick_prompt_before_replacement() {
        let mut app = EditorApp::for_test();
        assert!(!app.map.editor.undo.is_dirty(), "E1M1 opens clean");
        let _ = app.update(Message::Menu(MenuAction::OpenProject));
        assert_eq!(
            app.shell.quit,
            QuitState::Idle,
            "a clean map opens the picker unprompted"
        );

        let line = select_line(&mut app);
        let (v1, v2) = ends(&app, line);
        flip_selected(&mut app);
        let pick = Pick {
            target: PickTarget::ProjectFolder,
            identity: app.session.identity(),
        };
        let _ = app.update(Message::Picked(pick, Some(env::temp_dir())));

        assert_eq!(app.shell.quit, QuitState::Asking);
        assert_eq!(
            ends(&app, line),
            (v2, v1),
            "the edit survives until the prompt is answered"
        );
        assert!(app.map.editor.undo.is_dirty());
    }

    #[test]
    fn texture_arrows_nudge_the_selected_patch_unless_a_field_has_focus() {
        let mut app = EditorApp::for_test();
        let _ = app.update(Message::SelectTab(Tab::Textures));
        let _ = app.update(Message::Textures(texture_editor::Message::SelectPatch(0)));
        let (width, x, y) = first_texture(&app);
        let left = press(
            Key::Named(Named::ArrowLeft),
            Code::ArrowLeft,
            Modifiers::default(),
        );

        let _ = app.update(Message::Key(left));
        let _ = app.update(Message::Key(arrow_up(Modifiers::SHIFT)));
        assert_eq!(
            first_texture(&app),
            (width, x - 1, y - 10),
            "left moves 1, shift-up moves 10"
        );

        let field = {
            let view = app.textures.view(&app.session);
            let mut ui = Simulator::with_size(app_settings(), Size::new(1280., 800.), view);
            match ui.find(width.to_string()) {
                Ok(selector::Text::Input {
                    id: Some(id),
                    ..
                }) => id,
                found => panic!("the Width input shows the texture's width: {found:?}"),
            }
        };
        let _ = app.update(Message::TextFocus(Some(field)));
        let _ = app.update(Message::Key(arrow_up(Modifiers::default())));
        assert_eq!(
            first_texture(&app),
            (width + 1, x - 1, y - 10),
            "an arrow in the Width field steps the width and leaves the patch"
        );
    }

    #[test]
    fn texture_edits_reach_the_map_without_rebuilding_its_layers() {
        let mut app = EditorApp::for_test();
        // Outside None fill an atlas repack rewrites walls, things and sectors but never vertex markers.
        let _ = app.update(Message::Map(map_editor::Message::Command(
            MapCommand::FillChanged(SectorFill::Texture),
        )));
        let markers = app.map.document.render.scene.verts.pages().to_vec();
        assert!(!markers.is_empty(), "E1M1 synced its vertex markers");
        let assets_now =
            |app: &EditorApp| app.session.assets.as_ref().map(EditorAssets::generation);

        let _ = app.update(Message::SelectTab(Tab::Textures));
        let _ = app.update(Message::Textures(texture_editor::Message::SelectPatch(0)));
        let nudge = texture_editor::Message::Nudge {
            x: 1,
            y: 0,
        };
        let _ = app.update(Message::Textures(nudge));
        assert!(
            app.map.document.render.last_asset_gen != assets_now(&app),
            "the hidden map leaves the edited assets for later"
        );

        let _ = app.update(Message::SelectTab(Tab::Map));
        assert!(
            app.map.document.render.last_asset_gen == assets_now(&app),
            "showing the map reconciles the edited assets"
        );
        let kept = app.map.document.render.scene.verts.pages();
        assert!(
            markers.len() == kept.len()
                && markers
                    .iter()
                    .zip(kept)
                    .all(|(old, new)| Arc::ptr_eq(old, new)),
            "a texture edit must not rebuild the map's vertex layer"
        );
    }
}
