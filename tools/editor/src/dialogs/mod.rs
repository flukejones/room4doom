//! Dialog windows: one open at a time, its form owning its draft, with persisted geometry.

mod animations;
pub(crate) mod asset_picker;
mod audit;
mod build_bsp;
mod choose_map;
mod form;
mod geometry;
mod new_map;
mod preferences;
mod project_settings;
mod remap;
mod sector;
mod wall;

use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};

use editor_core::NodesFormat;
use iced::widget::scrollable::Viewport;
use iced::widget::{self, Column, Widget as _, scrollable, space};
use iced::{Length, Pixels, Point, Size, Task, window};
use rfd::AsyncFileDialog;
use serde::{Deserialize, Serialize};
use ui_common::Element;
use ui_common::appearance::CanvasColors;
use ui_common::draft::Draft;
use ui_common::form::actions as form_actions;
use ui_common::metrics::{DIALOG_TITLE_SIZE, GAP, PADDING};
use ui_common::virtual_list::{ListScroll, scroll_to_index};
use ui_common::widgets::{button, primary_button, scrollbar};

use crate::app::Message as AppMessage;
use crate::app::action::Action;
use crate::app::commands::AppCommand;
use crate::app::session::Session;
use crate::level_editor::state::Damage;
use crate::tabs::map_editor::MapTab;
use crate::tabs::texture_editor;
use animations::AnimationsDraft;
use asset_picker::AssetPickerDraft;
use asset_picker::actions::TexBrowseTarget;
use audit::AuditDraft;
use build_bsp::BuildBspDraft;
use choose_map::MapsDraft;
use form::{Cx, Form, Reply};
use new_map::NewMapDraft;
use preferences::PreferencesDraft;
use project_settings::ProjectSettingsDraft;
use remap::RemapDraft;
use sector::SectorDraft;
use wall::WallDraft;

/// WAD sidedef offsets and sector heights are 16-bit.
const MAP_VALUES: RangeInclusive<i32> = -32768..=32767;
const NODES_FORMATS: [(NodesFormat, &str); 3] = [
    (NodesFormat::Room4Doom, "Room4Doom"),
    (NodesFormat::Classic, "Classic"),
    (NodesFormat::Both, "Both"),
];
/// Line height of a dialog's title.
const TITLE_HEIGHT: f32 = 24.;
/// Height `Dialogs::view` adds above the content of a dialog without Apply.
const FRAME_HEIGHT: f32 = 2. * PADDING + TITLE_HEIGHT + GAP;

/// The key a dialog's window geometry is saved under.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub(crate) enum DialogKind {
    MapList,
    Browser,
    Remap,
    Prefs,
    WallEdit,
    SectorEdit,
    ProjectSettings,
    BuildBsp,
    NewMap,
    Audit,
    Animations,
}

#[derive(Clone, Debug)]
pub(crate) enum DialogRequest {
    Animations,
    Preferences,
    ProjectSettings,
    BuildBsp,
    NewMap,
    ChooseMap,
    Audit,
    Remap,
    Wall(i32),
    Sector(i32),
    AssetPicker {
        target: TexBrowseTarget,
        current: Option<String>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PathField {
    Engine,
    Iwad,
    ProjectIwad,
}

#[derive(Clone, Debug)]
pub(crate) enum Message {
    /// A dialog window's event, or the main window's `Opened` or `Moved`.
    Window(window::Id, window::Event),
    /// The main window's position and its display's size, read for the dialog opened as `generation`.
    Placed {
        generation: u64,
        main: Option<Point>,
        display: Option<Size>,
    },
    HealMap,
    Nudge {
        x: i32,
        y: i32,
        coarse: bool,
    },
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
    Scrolled(Viewport),
    Cancel,
    Apply,
    /// A file picked for the dialog opened as `generation`, over resources `resources`.
    Picked {
        field: PathField,
        generation: u64,
        resources: u64,
        path: PathBuf,
    },
    Control(Control),
}

/// A control of one dialog; it means nothing to another.
#[derive(Clone, Debug)]
pub(crate) enum Control {
    ChooseMap(usize),
    Browse(PathField),
    Picker(asset_picker::Message),
    Remap(remap::Message),
    Prefs(preferences::Message),
    Wall(wall::Message),
    Sector(sector::Message),
    Project(project_settings::Message),
    BuildBsp(build_bsp::Message),
    NewMap(new_map::Message),
    Audit(audit::Message),
    Animations(animations::Message),
}

struct OpenDialog {
    form: Box<dyn Form>,
    /// The document the form was opened on; it means nothing to another.
    document: u64,
    title: String,
    /// `None` until placed: the window's size needs its display's size, which a task reads.
    window: Option<window::Id>,
    /// Size of the main window's display, once placed.
    display: Option<Size>,
    /// The window's outer position, from its placement and `Moved` events.
    position: Option<Point>,
    generation: u64,
    list: ListScroll,
    /// Width of the list's last viewport; the grid's columns follow it.
    list_width: f32,
    /// Grid entry to scroll into view once the list reports its viewport.
    reveal: Option<usize>,
}

pub(crate) struct Dialogs {
    /// The window every dialog is placed beside and parented to.
    main: window::Id,
    open: Option<OpenDialog>,
    /// The last generation handed out; a window or file pick answering an older one is stale.
    generation: u64,
    /// The main window's outer position, from its `Opened` and `Moved` events.
    main_position: Option<Point>,
    /// Display scale the previews render for.
    ratio: f32,
}

impl Dialogs {
    pub(crate) fn new(main: window::Id) -> Self {
        Self {
            main,
            open: None,
            generation: 0,
            main_position: None,
            ratio: 1.,
        }
    }

    pub(crate) fn window(&self) -> Option<window::Id> {
        self.open.as_ref()?.window
    }

    pub(crate) fn title(&self, window: window::Id) -> Option<&str> {
        self.open
            .as_ref()
            .filter(|open| open.window == Some(window))
            .map(|open| open.title.as_str())
    }

    /// The open dialog, unless it belongs to a document that has since closed.
    fn current(&mut self, session: &Session) -> Option<&mut OpenDialog> {
        self.open
            .as_mut()
            .filter(|open| open.document == session.document_generation)
    }

    /// Run `act` on the current dialog's form.
    fn with_form<R>(
        &mut self,
        session: &mut Session,
        map: &mut MapTab,
        act: impl FnOnce(&mut dyn Form, &mut Cx<'_>) -> R,
    ) -> Option<R> {
        let ratio = self.ratio;
        let open = self.current(session)?;
        Some(act(
            open.form.as_mut(),
            &mut Cx {
                session,
                map,
                ratio,
            },
        ))
    }

    /// Close the open dialog keeping its edits, then open `request` beside the main window.
    pub(crate) fn open(
        &mut self,
        request: DialogRequest,
        session: &mut Session,
        map: &mut MapTab,
        colours: &CanvasColors,
    ) -> Task<AppMessage> {
        let closed = self.end(session, map, colours);
        let document = session.document_generation;
        let mut cx = Cx {
            session,
            map,
            ratio: self.ratio,
        };
        let Some(form) = open_form(request, &mut cx) else {
            return closed;
        };
        self.generation = self
            .generation
            .checked_add(1)
            .expect("dialog generation exhausted");
        let generation = self.generation;
        self.open = Some(OpenDialog {
            title: form.title(),
            reveal: form.active_entry(),
            form,
            document,
            window: None,
            display: None,
            position: None,
            generation,
            list: ListScroll::default(),
            list_width: 0.,
        });
        let main = self.main;
        let placed = window::position(main).then(move |position| {
            window::monitor_size(main).map(move |display| {
                AppMessage::Dialog(Message::Placed {
                    generation,
                    main: position,
                    display,
                })
            })
        });
        Task::batch([closed, placed])
    }

    pub(crate) fn update(
        &mut self,
        session: &mut Session,
        map: &mut MapTab,
        colours: &CanvasColors,
        message: Message,
    ) -> Action {
        match message {
            Message::Window(id, event) => self.window_event(session, map, colours, id, &event),
            Message::Placed {
                generation,
                main,
                display,
            } => self.place(session, generation, main, display),
            Message::HealMap => {
                self.heal(session, map, colours);
                Action::None
            }
            Message::Nudge {
                x,
                y,
                coarse,
            } => {
                self.nudge(session, map, colours, x, y, coarse);
                Action::None
            }
            Message::DraftUndo {
                id,
            } => self.draft_undo(session, &id),
            Message::DraftRedo {
                id,
            } => self.draft_redo(session, &id),
            Message::DraftStep {
                id,
                delta,
            } => {
                let damage = self.with_form(session, map, |form, cx| form.step(cx, &id, delta));
                map.apply(session, colours, damage.unwrap_or(Damage::None));
                Action::None
            }
            Message::Scrolled(viewport) => self.scrolled(viewport),
            Message::Cancel => Action::Task(self.close(session, map, colours, false)),
            Message::Apply => self.apply(session, map, colours),
            Message::Picked {
                field,
                generation,
                resources,
                path,
            } => {
                self.picked(session, field, generation, resources, &path);
                Action::None
            }
            Message::Control(control) => self.control(session, map, colours, control),
        }
    }

    fn window_event(
        &mut self,
        session: &mut Session,
        map: &mut MapTab,
        colours: &CanvasColors,
        id: window::Id,
        event: &window::Event,
    ) -> Action {
        if self.window() == Some(id) && matches!(event, window::Event::CloseRequested) {
            return Action::Task(self.end(session, map, colours));
        }
        self.track(session, map, id, event)
    }

    pub(crate) fn commit_draft(
        &mut self,
        session: &mut Session,
        map: &mut MapTab,
        colours: &CanvasColors,
    ) {
        let damage = self.with_form(session, map, |form, cx| form.commit(cx));
        map.apply(session, colours, damage.unwrap_or(Damage::None));
    }

    /// A close request: commit the typed values, keep the edits and close; Preferences drops its preview.
    fn end(
        &mut self,
        session: &mut Session,
        map: &mut MapTab,
        colours: &CanvasColors,
    ) -> Task<AppMessage> {
        self.commit_draft(session, map, colours);
        self.close(session, map, colours, true)
    }

    /// A live editor shows its line or sector as the map now holds it, and closes once that is gone.
    pub(crate) fn follow_map(
        &mut self,
        session: &mut Session,
        map: &mut MapTab,
        colours: &CanvasColors,
    ) -> Task<AppMessage> {
        if self
            .with_form(session, map, |form, cx| form.follow_map(cx))
            .unwrap_or(true)
        {
            Task::none()
        } else {
            self.close(session, map, colours, true)
        }
    }

    /// `keep` records a live editor's edits as one undo step, else they revert.
    fn close(
        &mut self,
        session: &mut Session,
        map: &mut MapTab,
        colours: &CanvasColors,
        keep: bool,
    ) -> Task<AppMessage> {
        let damage = self.with_form(session, map, |form, cx| form.close(cx, keep));
        map.apply(session, colours, damage.unwrap_or(Damage::None));
        let Some(open) = self.open.take() else {
            return Task::none();
        };
        session.save_prefs();
        open.window.map_or_else(Task::none, window::close)
    }

    fn apply(&mut self, session: &mut Session, map: &mut MapTab, colours: &CanvasColors) -> Action {
        self.commit_draft(session, map, colours);
        let Some((damage, action)) = self
            .with_form(session, map, |form, cx| form.apply(cx))
            .flatten()
        else {
            return Action::None;
        };
        map.apply(session, colours, damage);
        let closed = self.close(session, map, colours, true);
        batch([action, Action::Task(closed)])
    }

    fn control(
        &mut self,
        session: &mut Session,
        map: &mut MapTab,
        colours: &CanvasColors,
        control: Control,
    ) -> Action {
        let before = self.active_entry();
        let Some(reply) = self.with_form(session, map, |form, cx| form.update(cx, control)) else {
            return Action::None;
        };
        let action = match reply {
            Reply::None => Action::None,
            Reply::Edited(damage, action) => {
                map.apply(session, colours, damage);
                action
            }
            Reply::Run(command) => return self.run(session, map, colours, command),
            Reply::Pick(target, name) => return self.pick(session, map, colours, target, name),
            Reply::Browse(field) => return self.browse(session, field),
        };
        batch([action, self.follow(before)])
    }

    fn run(
        &mut self,
        session: &mut Session,
        map: &mut MapTab,
        colours: &CanvasColors,
        command: AppCommand,
    ) -> Action {
        let closed = self.close(session, map, colours, true);
        Action::Batch(vec![Action::Command(command), Action::Task(closed)])
    }

    fn pick(
        &mut self,
        session: &mut Session,
        map: &mut MapTab,
        colours: &CanvasColors,
        target: TexBrowseTarget,
        name: String,
    ) -> Action {
        let picked = if target == TexBrowseTarget::Patch {
            Action::Textures(texture_editor::Message::ChoosePatch(name))
        } else {
            map.apply_asset_pick(session, colours, target, &name);
            Action::None
        };
        let closed = self.close(session, map, colours, true);
        batch([picked, Action::Task(closed)])
    }

    fn heal(&mut self, session: &mut Session, map: &mut MapTab, colours: &CanvasColors) {
        let damage = map.editor.heal_geometry();
        map.apply(session, colours, damage);
        self.with_form(session, map, |form, cx| form.healed(&cx.map.editor));
    }

    fn nudge(
        &mut self,
        session: &mut Session,
        map: &mut MapTab,
        colours: &CanvasColors,
        x: i32,
        y: i32,
        coarse: bool,
    ) {
        self.commit_draft(session, map, colours);
        let damage = self.with_form(session, map, |form, cx| form.nudge(cx, x, y, coarse));
        map.apply(session, colours, damage.unwrap_or(Damage::None));
    }

    fn draft_undo(&mut self, session: &mut Session, id: &widget::Id) -> Action {
        let before = self.active_entry();
        let Some(open) = self.current(session) else {
            return Action::None;
        };
        let form = open.form.as_mut();
        if let Some(field) = form.number_field(id) {
            field.undo();
        } else if form.text_draft(id).is_some_and(Draft::undo) {
            form.refilter(session);
        }
        self.follow(before)
    }

    fn draft_redo(&mut self, session: &mut Session, id: &widget::Id) -> Action {
        let before = self.active_entry();
        let Some(open) = self.current(session) else {
            return Action::None;
        };
        let form = open.form.as_mut();
        if form.text_draft(id).is_some_and(Draft::redo) {
            form.refilter(session);
        }
        self.follow(before)
    }

    fn active_entry(&self) -> Option<usize> {
        self.open.as_ref()?.form.active_entry()
    }

    fn follow(&mut self, before: Option<usize>) -> Action {
        let Some(open) = &mut self.open else {
            return Action::None;
        };
        let after = open.form.active_entry();
        if after == before {
            return Action::None;
        }
        open.reveal = after;
        self.reveal()
    }

    fn reveal(&mut self) -> Action {
        let Some(open) = &mut self.open else {
            return Action::None;
        };
        let Some(index) = open.reveal else {
            return Action::None;
        };
        if open.list_width <= 0. {
            return Action::None;
        }
        open.reveal = None;
        let row = index / asset_picker::columns(open.list_width);
        Action::Task(scroll_to_index(
            asset_picker::GRID,
            &open.list,
            row,
            asset_picker::TILE_ROW,
        ))
    }

    fn scrolled(&mut self, viewport: Viewport) -> Action {
        let Some(open) = &mut self.open else {
            return Action::None;
        };
        let width = viewport.bounds.width;
        // A new column count moves every tile to another row.
        if open.list_width > 0.
            && asset_picker::columns(open.list_width) != asset_picker::columns(width)
        {
            open.reveal = open.form.active_entry();
        }
        open.list.on_scroll(viewport);
        open.list_width = width;
        self.reveal()
    }

    fn browse(&self, session: &Session, field: PathField) -> Action {
        let Some(open) = &self.open else {
            return Action::None;
        };
        let (generation, resources) = (open.generation, session.resource_generation);
        let title = match field {
            PathField::Engine => "Choose engine executable",
            PathField::Iwad | PathField::ProjectIwad => "Choose IWAD",
        };
        // The dialog is built inside the future: macOS raises it on construction, never inside `update`.
        let pick = Task::future(async move {
            let file = AsyncFileDialog::new().set_title(title).pick_file().await;
            file.map(|file| file.path().to_path_buf())
        });
        Action::Task(pick.and_then(move |path| {
            Task::done(AppMessage::Dialog(Message::Picked {
                field,
                generation,
                resources,
                path,
            }))
        }))
    }

    /// A pick lands only in the dialog and resources it was asked for.
    fn picked(
        &mut self,
        session: &Session,
        field: PathField,
        generation: u64,
        resources: u64,
        path: &Path,
    ) {
        let Some(open) = self
            .current(session)
            .filter(|open| open.generation == generation)
            .filter(|_| session.resource_generation == resources)
        else {
            log::warn!("file choice ignored: its dialog or the resources changed meanwhile");
            return;
        };
        open.form.picked(field, path.display().to_string());
    }

    /// Only Preferences outlives the document; a live editor's run belongs to the old one.
    pub(crate) fn document_changed(&mut self, session: &Session) -> Task<AppMessage> {
        let Some(open) = &mut self.open else {
            return Task::none();
        };
        if open.form.outlives_document() {
            open.document = session.document_generation;
            return Task::none();
        }
        let window = open.window;
        self.open = None;
        session.save_prefs();
        window.map_or_else(Task::none, window::close)
    }

    pub(crate) fn view(&self) -> Element<'_, Message> {
        let Some(open) = &self.open else {
            return space().boxed();
        };
        let heading = widget::text(open.title.as_str())
            .size(DIALOG_TITLE_SIZE)
            .line_height(Pixels(TITLE_HEIGHT));
        let mut body = vec![heading.boxed(), open.form.view(&open.list)];
        if open.form.has_apply() {
            let cancel = button("Cancel").on_press(Message::Cancel);
            let apply = primary_button("Apply").on_press(Message::Apply);
            body.push(form_actions([cancel.boxed(), apply.boxed()]));
        }
        Column::with_children(body)
            .spacing(GAP)
            .padding(PADDING)
            .width(Length::Fill)
            .height(Length::Fill)
            .boxed()
    }
}

/// The form `request` opens on, or `None` when what it edits or shows cannot load.
fn open_form(request: DialogRequest, cx: &mut Cx<'_>) -> Option<Box<dyn Form>> {
    Some(match request {
        DialogRequest::Animations => Box::new(AnimationsDraft::open(cx.session)?),
        DialogRequest::Preferences => Box::new(PreferencesDraft::open(cx.session)),
        DialogRequest::ProjectSettings => Box::new(ProjectSettingsDraft::open(cx.session)),
        DialogRequest::BuildBsp => Box::new(BuildBspDraft::open(cx.map)),
        DialogRequest::NewMap => Box::new(NewMapDraft::open()),
        DialogRequest::ChooseMap => Box::new(MapsDraft::open(cx.session)),
        DialogRequest::Audit => Box::new(AuditDraft::open(&cx.map.editor)),
        DialogRequest::Remap => Box::new(RemapDraft::open(cx.session, &cx.map.editor)),
        DialogRequest::Wall(index) => Box::new(WallDraft::open(cx, index)?),
        DialogRequest::Sector(index) => Box::new(SectorDraft::open(cx, index)?),
        DialogRequest::AssetPicker {
            target,
            current,
        } => Box::new(AssetPickerDraft::open(cx.session, target, current)?),
    })
}

/// A short form scrolls when the window is shorter than it.
fn scrolling(content: Element<'_, Message>) -> Element<'_, Message> {
    scrollable(content)
        .direction(scrollbar())
        .width(Length::Fill)
        .height(Length::Fill)
        .boxed()
}

fn batch(actions: impl IntoIterator<Item = Action>) -> Action {
    let mut actions: Vec<Action> = actions
        .into_iter()
        .filter(|action| !matches!(action, Action::None))
        .collect();
    match actions.len() {
        0 => Action::None,
        1 => actions.pop().expect("one action"),
        _ => Action::Batch(actions),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::task::{Context, Poll, Waker};

    use editor_core::{ArenaKey as _, LineKey, import_wad_map};
    use iced::{Settings, Theme};
    use iced_test::Simulator;
    use iced_test::core::widget::Operation;
    use iced_test::futures::futures::StreamExt as _;
    use iced_test::runtime::{Action as Runtime, task};
    use wad::WadData;

    use super::geometry::clamp_to_display;
    use super::*;
    use crate::app::preferences::EditorPreferences;
    use crate::level_editor::LevelEditorState;
    use wall::WallField;

    pub(super) struct Fixture {
        pub(super) dialogs: Dialogs,
        pub(super) session: Session,
        pub(super) map: MapTab,
    }

    impl Dialogs {
        /// What the main window's position and display tasks answer for the open dialog.
        pub(crate) fn placement(&self, main: Option<Point>, display: Option<Size>) -> Message {
            Message::Placed {
                generation: self.generation,
                main,
                display,
            }
        }
    }

    impl Fixture {
        pub(super) fn blank() -> Self {
            Self {
                dialogs: Dialogs::new(window::Id::unique()),
                session: Session::new(None, EditorPreferences::default()),
                map: MapTab::new(LevelEditorState::new()),
            }
        }

        pub(super) fn doom1() -> Self {
            let iwad = test_utils::doom1_wad_path();
            let e1m1 =
                import_wad_map(&WadData::new(&iwad), "E1M1").expect("E1M1 imports from doom1.wad");
            let mut editor = LevelEditorState::new();
            editor.load_map(e1m1, "E1M1");
            Self {
                dialogs: Dialogs::new(window::Id::unique()),
                session: Session::new(Some(iwad), EditorPreferences::default()),
                map: MapTab::new(editor),
            }
        }

        pub(super) fn open(&mut self, request: DialogRequest) -> window::Id {
            self.open_beside(request, None, None)
        }

        /// Open `request` and place its window as the main window's position task answers.
        pub(super) fn open_beside(
            &mut self,
            request: DialogRequest,
            main: Option<Point>,
            display: Option<Size>,
        ) -> window::Id {
            let _ = self.dialogs.open(
                request,
                &mut self.session,
                &mut self.map,
                &CanvasColors::PRINT,
            );
            let placed = self.dialogs.placement(main, display);
            self.send(placed);
            self.dialogs.window().expect("the dialog opened its window")
        }

        pub(super) fn send(&mut self, message: Message) -> Action {
            self.dialogs.update(
                &mut self.session,
                &mut self.map,
                &CanvasColors::PRINT,
                message,
            )
        }

        pub(super) fn simulate<R>(
            &self,
            size: Size,
            inspect: impl FnOnce(Simulator<'_, Message>) -> R,
        ) -> R {
            inspect(Simulator::with_size(
                Settings::default(),
                size,
                self.dialogs.view(),
            ))
        }

        pub(super) fn laid_out(&self, size: Size, text: &str) -> bool {
            self.simulate(size, |mut ui| ui.find(text).is_ok())
        }

        /// Run `operations` on a fresh layout at `size`, draw once and send back what the dialog published.
        pub(super) fn settle(
            &mut self,
            size: Size,
            operations: Vec<Box<dyn Operation>>,
        ) -> Vec<Action> {
            let published = self.simulate(size, |mut ui| {
                for mut operation in operations {
                    ui.operate(operation.as_mut());
                }
                ui.draw(&Theme::Light);
                ui.drain().collect::<Vec<_>>()
            });
            self.send_all(published)
        }

        pub(super) fn send_all(&mut self, messages: Vec<Message>) -> Vec<Action> {
            messages
                .into_iter()
                .map(|message| self.send(message))
                .collect()
        }

        /// Type `value` into the wall editor's X offset without committing it.
        pub(super) fn type_offset(&mut self, value: i32) {
            self.send(Message::from(wall::Message::Input(
                WallField::OffsetX,
                value.to_string(),
            )));
        }
    }

    /// The widget operations the tasks of `actions` run.
    pub(super) fn operations(actions: impl IntoIterator<Item = Action>) -> Vec<Box<dyn Operation>> {
        let mut pending: Vec<Action> = actions.into_iter().collect();
        let mut found = Vec::new();
        let mut context = Context::from_waker(Waker::noop());
        while let Some(action) = pending.pop() {
            match action {
                Action::Task(task) => {
                    let Some(mut stream) = task::into_stream(task) else {
                        continue;
                    };
                    while let Poll::Ready(Some(step)) = stream.poll_next_unpin(&mut context) {
                        if let Runtime::Widget(operation) = step {
                            found.push(operation);
                        }
                    }
                }
                Action::Batch(actions) => pending.extend(actions),
                _ => {}
            }
        }
        found
    }

    /// A one-sided line of the open map: its key, front x offset and slot.
    pub(crate) fn one_sided_line(editor: &LevelEditorState) -> (LineKey, i32, i32) {
        let (line, offset) = editor
            .map
            .as_ref()
            .expect("a map is open")
            .lines
            .iter()
            .find(|(_, line)| line.back.is_none() && line.front.sector.is_some())
            .map(|(key, line)| (key, line.front.x_offset))
            .expect("the map has a one-sided line");
        let slot = i32::try_from(line.slot()).expect("line slots fit i32");
        (line, offset, slot)
    }

    pub(crate) fn x_offset(editor: &LevelEditorState, line: LineKey) -> i32 {
        editor.map.as_ref().expect("a map is open").lines[line]
            .front
            .x_offset
    }

    #[test]
    fn dialog_size_clamps_to_display() {
        assert_eq!(
            clamp_to_display(Size::new(2000., 1500.), Size::new(1280., 800.)),
            Size::new(1232., 752.)
        );
    }

    #[test]
    fn close_request_commits_the_draft_then_closes() {
        let mut fixture = Fixture::doom1();
        let (line, offset, slot) = one_sided_line(&fixture.map.editor);
        let dialog = fixture.open(DialogRequest::Wall(slot));

        let typed = offset + 4;
        fixture.type_offset(typed);
        assert_eq!(
            x_offset(&fixture.map.editor, line),
            offset,
            "typing leaves the draft pending"
        );
        let closed = fixture.send(Message::Window(dialog, window::Event::CloseRequested));

        assert_eq!(
            x_offset(&fixture.map.editor, line),
            typed,
            "the close request commits the typed offset"
        );
        assert!(fixture.dialogs.open.is_none(), "the dialog is gone");
        assert!(
            matches!(closed, Action::Task(_)),
            "the close request closes its window"
        );
        assert_eq!(
            fixture.map.editor.undo(),
            Damage::Edited,
            "the edit is one undo step"
        );
        assert_eq!(x_offset(&fixture.map.editor, line), offset);
    }

    #[test]
    fn a_draft_step_for_no_field_of_the_dialog_commits_nothing() {
        let mut fixture = Fixture::doom1();
        let (line, offset, slot) = one_sided_line(&fixture.map.editor);
        let dialog = fixture.open(DialogRequest::Wall(slot));
        fixture.type_offset(offset + 4);

        fixture.send(Message::DraftStep {
            id: widget::Id::new("not-a-dialog-field"),
            delta: 1,
        });

        assert_eq!(
            x_offset(&fixture.map.editor, line),
            offset,
            "the line keeps its offset"
        );
        fixture.send(Message::Window(dialog, window::Event::CloseRequested));
        assert_eq!(
            x_offset(&fixture.map.editor, line),
            offset + 4,
            "the typed offset stayed pending until the close"
        );
    }

    #[test]
    fn a_wall_editor_of_a_replaced_map_leaves_the_new_map_alone() {
        let mut fixture = Fixture::doom1();
        let (_, offset, slot) = one_sided_line(&fixture.map.editor);
        fixture.open(DialogRequest::Wall(slot));
        fixture.type_offset(offset + 12);
        fixture.send(Message::from(wall::Message::Submit));

        let wad = WadData::new(&test_utils::doom1_wad_path());
        let replacement = import_wad_map(&wad, "E1M2").expect("E1M2 imports from doom1.wad");
        fixture.map.editor.load_map(replacement.clone(), "E1M2");
        fixture.session.reset_map();
        fixture.type_offset(offset + 16);
        fixture.send(Message::from(wall::Message::Submit));
        fixture.send(Message::Cancel);

        assert_eq!(fixture.map.editor.map.as_ref(), Some(&replacement));
        assert_eq!(fixture.map.editor.undo(), Damage::None);
        assert!(
            fixture.dialogs.open.is_none(),
            "Cancel still closes the window"
        );
    }
}
