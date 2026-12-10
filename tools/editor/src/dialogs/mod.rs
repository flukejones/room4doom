//! Dialog windows: one open at a time, each with its drafts, persisted geometry and commands.

mod animations;
pub(crate) mod asset_picker;
mod audit;
mod build_bsp;
mod choose_map;
mod drafts;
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
use ui_common::appearance::CanvasColors;
use ui_common::draft::{Draft, NumberField};
use ui_common::metrics::{DIALOG_TITLE_SIZE, GAP, PADDING};
use ui_common::virtual_list::{ListScroll, scroll_to_index};
use ui_common::widgets::{button, primary_button, scrollbar};
use ui_common::{Element, form};

use crate::app::Message as AppMessage;
use crate::app::action::Action;
use crate::app::commands::AppCommand;
use crate::app::session::Session;
use crate::level_editor::state::Damage;
use crate::tabs::map_editor::MapTab;
use crate::tabs::texture_editor;
use asset_picker::actions::{self as picker_actions, TexBrowseTarget};
use audit::actions as audit_actions;
use drafts::DialogDrafts;
use preferences::PrefsField;
use preferences::actions as preference_actions;
use remap::actions as remap_actions;
use sector::actions as sector_actions;
use wall::WallField;
use wall::actions as wall_actions;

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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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
    kind: DialogKind,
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
    drafts: DialogDrafts,
    /// The last generation handed out; a window or file pick answering an older one is stale.
    generation: u64,
    /// The main window's outer position, from its `Opened` and `Moved` events.
    main_position: Option<Point>,
    /// Display scale the previews render for.
    ratio: f32,
}

impl DialogKind {
    pub(crate) fn has_apply(self, session: &Session) -> bool {
        match self {
            Self::Prefs | Self::WallEdit | Self::SectorEdit | Self::Animations => true,
            Self::ProjectSettings => session.project.is_some(),
            Self::MapList
            | Self::Browser
            | Self::Remap
            | Self::BuildBsp
            | Self::NewMap
            | Self::Audit => false,
        }
    }
}

impl DialogRequest {
    fn kind(&self) -> DialogKind {
        match self {
            Self::Animations => DialogKind::Animations,
            Self::Preferences => DialogKind::Prefs,
            Self::ProjectSettings => DialogKind::ProjectSettings,
            Self::BuildBsp => DialogKind::BuildBsp,
            Self::NewMap => DialogKind::NewMap,
            Self::ChooseMap => DialogKind::MapList,
            Self::Audit => DialogKind::Audit,
            Self::Remap => DialogKind::Remap,
            Self::Wall(_) => DialogKind::WallEdit,
            Self::Sector(_) => DialogKind::SectorEdit,
            Self::AssetPicker {
                ..
            } => DialogKind::Browser,
        }
    }

    fn title(&self) -> String {
        match self {
            Self::Animations => "Animations".to_owned(),
            Self::Preferences => "Preferences".to_owned(),
            Self::ProjectSettings => "Project settings".to_owned(),
            Self::BuildBsp => "Build BSP".to_owned(),
            Self::NewMap => "New map".to_owned(),
            Self::ChooseMap => "Choose map".to_owned(),
            Self::Audit => "Map audit".to_owned(),
            Self::Remap => "Remap".to_owned(),
            Self::Wall(index) => format!("Wall editor · Line {index}"),
            Self::Sector(index) => format!("Sector editor · Sector {index}"),
            Self::AssetPicker {
                target,
                ..
            } => picker_actions::title(*target).to_owned(),
        }
    }
}

impl Control {
    fn dialog(&self) -> DialogKind {
        match self {
            Self::ChooseMap(_) => DialogKind::MapList,
            Self::Browse(PathField::Engine | PathField::Iwad) | Self::Prefs(_) => DialogKind::Prefs,
            Self::Browse(PathField::ProjectIwad) | Self::Project(_) => DialogKind::ProjectSettings,
            Self::Picker(_) => DialogKind::Browser,
            Self::Remap(_) => DialogKind::Remap,
            Self::Wall(_) => DialogKind::WallEdit,
            Self::Sector(_) => DialogKind::SectorEdit,
            Self::BuildBsp(_) => DialogKind::BuildBsp,
            Self::NewMap(_) => DialogKind::NewMap,
            Self::Audit(_) => DialogKind::Audit,
            Self::Animations(_) => DialogKind::Animations,
        }
    }
}

impl Dialogs {
    pub(crate) fn new(main: window::Id) -> Self {
        Self {
            main,
            open: None,
            drafts: DialogDrafts::default(),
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

    fn kind(&self) -> Option<DialogKind> {
        self.open.as_ref().map(|open| open.kind)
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
        let kind = request.kind();
        let title = request.title();
        if !self.populate(request, session, map) {
            return closed;
        }
        self.generation = self
            .generation
            .checked_add(1)
            .expect("dialog generation exhausted");
        let generation = self.generation;
        let reveal = self.active_entry(kind);
        self.open = Some(OpenDialog {
            kind,
            title,
            window: None,
            display: None,
            position: None,
            generation,
            list: ListScroll::default(),
            list_width: 0.,
            reveal,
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

    fn populate(&mut self, request: DialogRequest, session: &mut Session, map: &MapTab) -> bool {
        let drafts = &mut self.drafts;
        let editor = &map.editor;
        match request {
            DialogRequest::Animations => {
                if !session.ensure_assets() {
                    return false;
                }
                drafts
                    .animations
                    .begin(session.assets.as_ref().expect("ensured above"));
            }
            DialogRequest::Preferences => preference_actions::begin(&mut drafts.prefs, session),
            DialogRequest::ProjectSettings => {
                project_settings::populate(&mut drafts.project, session);
            }
            DialogRequest::BuildBsp | DialogRequest::NewMap => {}
            DialogRequest::ChooseMap => drafts.maps.maps.clone_from(&session.wad_maps),
            DialogRequest::Audit => audit_actions::refresh(&mut drafts.audit, editor),
            DialogRequest::Remap => remap_actions::populate(&mut drafts.remap, session, editor),
            DialogRequest::Wall(index) => {
                return wall_actions::open(&mut drafts.wall, session, editor, index, self.ratio);
            }
            DialogRequest::Sector(index) => {
                return sector_actions::open(
                    &mut drafts.sector,
                    session,
                    editor,
                    index,
                    self.ratio,
                );
            }
            DialogRequest::AssetPicker {
                target,
                current,
            } => return picker_actions::populate(&mut drafts.picker, session, target, current),
        }
        true
    }

    fn active_entry(&self, kind: DialogKind) -> Option<usize> {
        match kind {
            DialogKind::Browser => self.drafts.picker.active_index,
            DialogKind::WallEdit => self.drafts.wall.active_index,
            DialogKind::SectorEdit => self.drafts.sector.active_index,
            DialogKind::MapList
            | DialogKind::Remap
            | DialogKind::Prefs
            | DialogKind::ProjectSettings
            | DialogKind::BuildBsp
            | DialogKind::NewMap
            | DialogKind::Audit
            | DialogKind::Animations => None,
        }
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
                self.draft_step(session, map, colours, &id, delta);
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
            Message::Control(control) if self.kind() == Some(control.dialog()) => {
                self.control(session, map, colours, control)
            }
            Message::Control(_) => Action::None,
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
        let damage = match self.kind() {
            Some(DialogKind::WallEdit) => {
                wall_actions::commit(&mut self.drafts.wall, session, &mut map.editor)
            }
            Some(DialogKind::SectorEdit) => {
                sector_actions::commit(&mut self.drafts.sector, session, &mut map.editor)
            }
            Some(DialogKind::BuildBsp) => {
                self.drafts.build_bsp.interval.commit();
                Damage::None
            }
            _ => Damage::None,
        };
        map.apply(session, colours, damage);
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
        let present = match self.kind() {
            Some(DialogKind::WallEdit) => {
                wall_actions::reread(&mut self.drafts.wall, session, &map.editor)
            }
            Some(DialogKind::SectorEdit) => {
                sector_actions::reread(&mut self.drafts.sector, session, &map.editor)
            }
            _ => true,
        };
        if present {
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
        let Some(open) = self.open.take() else {
            return Task::none();
        };
        let editor = &mut map.editor;
        let damage = match open.kind {
            DialogKind::WallEdit if keep => {
                wall_actions::apply(&mut self.drafts.wall, session, editor)
            }
            DialogKind::WallEdit => wall_actions::cancel(&mut self.drafts.wall, session, editor),
            DialogKind::SectorEdit if keep => {
                sector_actions::apply(&mut self.drafts.sector, session, editor)
            }
            DialogKind::SectorEdit => {
                sector_actions::cancel(&mut self.drafts.sector, session, editor)
            }
            DialogKind::Prefs => preference_actions::close(session),
            DialogKind::MapList
            | DialogKind::Browser
            | DialogKind::Remap
            | DialogKind::ProjectSettings
            | DialogKind::BuildBsp
            | DialogKind::NewMap
            | DialogKind::Audit
            | DialogKind::Animations => Damage::None,
        };
        map.apply(session, colours, damage);
        session.save_prefs();
        open.window.map_or_else(Task::none, window::close)
    }

    fn apply(&mut self, session: &mut Session, map: &mut MapTab, colours: &CanvasColors) -> Action {
        self.commit_draft(session, map, colours);
        match self.kind() {
            Some(DialogKind::Animations) => match self.drafts.animations.parse() {
                Ok(definitions) => {
                    let applied = texture_editor::Message::ApplyAnimations(definitions);
                    let closed = self.close(session, map, colours, true);
                    return Action::Batch(vec![Action::Textures(applied), Action::Task(closed)]);
                }
                Err(error) => {
                    self.drafts.animations.error = error;
                    return Action::None;
                }
            },
            Some(DialogKind::Prefs) => {
                let damage =
                    preference_actions::apply(&self.drafts.prefs, session, &mut map.editor);
                map.apply(session, colours, damage);
            }
            Some(DialogKind::ProjectSettings) => {
                project_settings::apply(&self.drafts.project, session);
                map.apply(session, colours, Damage::Edited);
            }
            _ => {}
        }
        Action::Task(self.close(session, map, colours, true))
    }

    fn control(
        &mut self,
        session: &mut Session,
        map: &mut MapTab,
        colours: &CanvasColors,
        control: Control,
    ) -> Action {
        let before = self.kind().and_then(|kind| self.active_entry(kind));
        let drafts = &mut self.drafts;
        let editor = &mut map.editor;
        let (damage, action) = match control {
            Control::ChooseMap(index) => {
                let command = choose_map::chosen(&drafts.maps, index);
                return self.run(session, map, colours, command);
            }
            Control::Browse(field) => return self.browse(session, field),
            Control::Picker(message) => {
                match asset_picker::update(&mut drafts.picker, session, message) {
                    Some((target, name)) => return self.pick(session, map, colours, target, name),
                    None => (Damage::None, Action::None),
                }
            }
            Control::Remap(message) => (
                remap::update(&mut drafts.remap, session, editor, message),
                Action::None,
            ),
            Control::Prefs(message) => (
                preference_actions::update(&mut drafts.prefs, session, message),
                Action::None,
            ),
            Control::Wall(message) => wall::update(&mut drafts.wall, session, editor, message),
            Control::Sector(message) => {
                sector::update(&mut drafts.sector, session, editor, message)
            }
            Control::Project(message) => {
                project_settings::update(&mut drafts.project, message);
                (Damage::None, Action::None)
            }
            Control::BuildBsp(message) => {
                let command = build_bsp::update(&mut drafts.build_bsp, message);
                return self.run(session, map, colours, command);
            }
            Control::NewMap(message) => {
                let command = new_map::update(&mut drafts.new_map, message);
                return self.run(session, map, colours, command);
            }
            Control::Audit(message) => (
                audit::update(&mut drafts.audit, editor, message),
                Action::None,
            ),
            Control::Animations(message) => {
                drafts.animations.update(message);
                (Damage::None, Action::None)
            }
        };
        map.apply(session, colours, damage);
        batch([action, self.follow(before)])
    }

    fn run(
        &mut self,
        session: &mut Session,
        map: &mut MapTab,
        colours: &CanvasColors,
        command: Option<AppCommand>,
    ) -> Action {
        let Some(command) = command else {
            return Action::None;
        };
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
        if self.kind() == Some(DialogKind::Audit) {
            audit_actions::refresh(&mut self.drafts.audit, &map.editor);
        }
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
        if self.kind() != Some(DialogKind::WallEdit) {
            return;
        }
        self.commit_draft(session, map, colours);
        let damage = wall_actions::nudge(
            &mut self.drafts.wall,
            session,
            &mut map.editor,
            x,
            y,
            coarse,
        );
        map.apply(session, colours, damage);
    }

    fn draft_undo(&mut self, session: &mut Session, id: &widget::Id) -> Action {
        let Some(kind) = self.kind() else {
            return Action::None;
        };
        let before = self.active_entry(kind);
        if let Some(field) = self.number_field(kind, id) {
            field.undo();
        } else if self.text_draft(kind, id).is_some_and(Draft::undo) {
            self.refilter(kind, session);
        }
        self.follow(before)
    }

    fn draft_redo(&mut self, session: &mut Session, id: &widget::Id) -> Action {
        let Some(kind) = self.kind() else {
            return Action::None;
        };
        let before = self.active_entry(kind);
        if self.text_draft(kind, id).is_some_and(Draft::redo) {
            self.refilter(kind, session);
        }
        self.follow(before)
    }

    fn draft_step(
        &mut self,
        session: &mut Session,
        map: &mut MapTab,
        colours: &CanvasColors,
        id: &widget::Id,
        delta: i32,
    ) {
        let editor = &mut map.editor;
        let damage = match self.kind() {
            Some(DialogKind::WallEdit) => WallField::from_id(id).map_or(Damage::None, |field| {
                wall_actions::step(&mut self.drafts.wall, session, editor, field, delta)
            }),
            Some(DialogKind::SectorEdit) => sector::slot_of(id).map_or(Damage::None, |slot| {
                sector_actions::step(&mut self.drafts.sector, session, editor, slot, delta)
            }),
            Some(DialogKind::BuildBsp) if *id == build_bsp::INTERVAL => {
                self.drafts.build_bsp.interval.step(delta);
                Damage::None
            }
            _ => Damage::None,
        };
        map.apply(session, colours, damage);
    }

    fn number_field(&mut self, kind: DialogKind, id: &widget::Id) -> Option<&mut NumberField> {
        let drafts = &mut self.drafts;
        match kind {
            DialogKind::WallEdit => {
                WallField::from_id(id).map(|field| drafts.wall.fields.get_mut(field))
            }
            DialogKind::SectorEdit => sector::slot_of(id).map(|slot| drafts.sector.height(slot)),
            DialogKind::BuildBsp => {
                (*id == build_bsp::INTERVAL).then_some(&mut drafts.build_bsp.interval)
            }
            DialogKind::MapList
            | DialogKind::Browser
            | DialogKind::Remap
            | DialogKind::Prefs
            | DialogKind::ProjectSettings
            | DialogKind::NewMap
            | DialogKind::Audit
            | DialogKind::Animations => None,
        }
    }

    fn text_draft(&mut self, kind: DialogKind, id: &widget::Id) -> Option<&mut Draft> {
        let drafts = &mut self.drafts;
        match kind {
            DialogKind::Browser => {
                (*id == asset_picker::FILTER).then_some(&mut drafts.picker.filter)
            }
            DialogKind::Prefs => {
                PrefsField::from_id(id).map(|field| drafts.prefs.texts.get_mut(field))
            }
            DialogKind::ProjectSettings => {
                (*id == project_settings::IWAD).then_some(&mut drafts.project.iwad_path)
            }
            DialogKind::NewMap => (*id == new_map::NAME).then_some(&mut drafts.new_map.name),
            DialogKind::Remap => {
                remap::row_of(&drafts.remap, id).map(|row| &mut drafts.remap.rows[row].to)
            }
            DialogKind::Animations => drafts.animations.draft(id),
            DialogKind::MapList
            | DialogKind::WallEdit
            | DialogKind::SectorEdit
            | DialogKind::BuildBsp
            | DialogKind::Audit => None,
        }
    }

    fn refilter(&mut self, kind: DialogKind, session: &mut Session) {
        if kind == DialogKind::Browser {
            picker_actions::rebuild_entries(&mut self.drafts.picker, session);
        }
    }

    fn follow(&mut self, before: Option<usize>) -> Action {
        let Some(kind) = self.kind() else {
            return Action::None;
        };
        let after = self.active_entry(kind);
        if after == before {
            return Action::None;
        }
        if let Some(open) = &mut self.open {
            open.reveal = after;
        }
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
        let active = self.kind().and_then(|kind| self.active_entry(kind));
        let Some(open) = &mut self.open else {
            return Action::None;
        };
        let width = viewport.bounds.width;
        // A new column count moves every tile to another row.
        if open.list_width > 0.
            && asset_picker::columns(open.list_width) != asset_picker::columns(width)
        {
            open.reveal = active;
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
        let current = self
            .open
            .as_ref()
            .is_some_and(|open| open.generation == generation);
        if !current || session.resource_generation != resources {
            log::warn!("file choice ignored: its dialog or the resources changed meanwhile");
            return;
        }
        let value = path.display().to_string();
        let prefs = &mut self.drafts.prefs;
        match field {
            PathField::Engine => preference_actions::set_path(prefs, PrefsField::Engine, value),
            PathField::Iwad => preference_actions::set_path(prefs, PrefsField::Iwad, value),
            PathField::ProjectIwad => self.drafts.project.iwad_path.edit(value),
        }
    }

    /// Only Preferences outlives the document; the live editors' sessions belong to the old one.
    pub(crate) fn document_changed(&mut self, session: &Session) -> Task<AppMessage> {
        self.drafts.wall.edit = None;
        self.drafts.sector.edit = None;
        let Some(open) = self.open.take_if(|open| open.kind != DialogKind::Prefs) else {
            return Task::none();
        };
        session.save_prefs();
        open.window.map_or_else(Task::none, window::close)
    }

    pub(crate) fn view<'a>(&'a self, session: &'a Session) -> Element<'a, Message> {
        let Some(open) = &self.open else {
            return space().boxed();
        };
        let drafts = &self.drafts;
        let list = &open.list;
        let content = match open.kind {
            DialogKind::MapList => choose_map::view(&drafts.maps),
            DialogKind::Browser => asset_picker::view(&drafts.picker, list),
            DialogKind::WallEdit => wall::view(&drafts.wall, list),
            DialogKind::SectorEdit => sector::view(&drafts.sector, list),
            DialogKind::Prefs => preferences::view(&drafts.prefs),
            DialogKind::Audit => audit::view(&drafts.audit, list),
            DialogKind::Remap => scrolling(remap::view(&drafts.remap)),
            DialogKind::ProjectSettings => scrolling(project_settings::view(&drafts.project)),
            DialogKind::BuildBsp => scrolling(build_bsp::view(&drafts.build_bsp)),
            DialogKind::NewMap => scrolling(new_map::view(&drafts.new_map)),
            DialogKind::Animations => scrolling(animations::view(&drafts.animations)),
        };
        let heading = widget::text(open.title.as_str())
            .size(DIALOG_TITLE_SIZE)
            .line_height(Pixels(TITLE_HEIGHT));
        let mut body = vec![heading.boxed(), content];
        if open.kind.has_apply(session) {
            let cancel = button("Cancel").on_press(Message::Cancel);
            let apply = primary_button("Apply").on_press(Message::Apply);
            body.push(form::actions([cancel.boxed(), apply.boxed()]));
        }
        Column::with_children(body)
            .spacing(GAP)
            .padding(PADDING)
            .width(Length::Fill)
            .height(Length::Fill)
            .boxed()
    }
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
            let view = self.dialogs.view(&self.session);
            inspect(Simulator::with_size(Settings::default(), size, view))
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
        fixture.send(Message::from(wall::Message::Input(
            WallField::OffsetX,
            typed.to_string(),
        )));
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
        fixture.open(DialogRequest::Wall(slot));
        let typed = (offset + 4).to_string();
        fixture.send(Message::from(wall::Message::Input(
            WallField::OffsetX,
            typed.clone(),
        )));

        fixture.send(Message::DraftStep {
            id: widget::Id::new("not-a-dialog-field"),
            delta: 1,
        });

        assert_eq!(
            x_offset(&fixture.map.editor, line),
            offset,
            "the line keeps its offset"
        );
        let field = fixture
            .dialogs
            .drafts
            .wall
            .fields
            .get_mut(WallField::OffsetX);
        assert_eq!(field.text(), typed, "the typed offset stays pending");
    }
}
