//! Application commands, the native file pickers and prompts they open, and their continuations.

use std::path::PathBuf;

use editor_core::EditorMap;
use iced::Task;
use rfd::{AsyncFileDialog, AsyncMessageDialog, MessageButtons, MessageDialogResult, MessageLevel};
use ui_common::appearance::CanvasColors;

use crate::app::action::Action;
use crate::app::menus::PngScale;
use crate::app::project::{self, Notice, OpenWad, Save, WadLoad};
use crate::app::session::{Session, SessionIdentity};
use crate::app::{Message, QuitAnswer, jobs};
use crate::dialogs::DialogRequest;
use crate::tabs::map_editor::MapTab;
use crate::tabs::texture_editor;

#[derive(Clone, Copy)]
enum PathKind {
    File,
    Folder,
    Save,
}

#[derive(Clone)]
pub(crate) enum PickTarget {
    Wad,
    Pwad,
    PatchPng,
    ProjectFolder,
    Dpr,
    ExportWad,
    ExportPng(PngScale),
    SaveFolder,
    NewProjectIwad,
    NewProjectFolder(PathBuf),
}

/// A native file dialog's purpose, checked against the session it was opened for.
#[derive(Clone)]
pub(crate) struct Pick {
    pub(crate) target: PickTarget,
    pub(crate) identity: SessionIdentity,
}

/// Picker-opening commands replace nothing; the path-carrying command a pick continues with is gated.
pub(crate) enum AppCommand {
    NewProject,
    CreateProject { iwad: PathBuf, dir: PathBuf },
    CloseProject,
    OpenWad,
    AddPwad,
    ImportPatch,
    OpenProject,
    LoadProject(PathBuf),
    ImportProject,
    ImportDpr(PathBuf),
    Save,
    ExportWad,
    ExportPng(PngScale),
    Quit,
    LoadMap { map: Box<EditorMap>, name: String },
    LoadWad(PathBuf),
    ChooseMap(String),
    NewMap(String),
    BuildBsp { interval_ms: i32, keep_all: bool },
    Launch,
}

impl AppCommand {
    /// Whether running now would discard unsaved work.
    pub(crate) fn discards(&self, map_dirty: bool, assets_dirty: bool) -> bool {
        match self {
            Self::CreateProject {
                ..
            }
            | Self::CloseProject
            | Self::LoadProject(_)
            | Self::ImportDpr(_)
            | Self::LoadWad(_)
            | Self::Quit => map_dirty || assets_dirty,
            Self::LoadMap {
                ..
            }
            | Self::ChooseMap(_)
            | Self::NewMap(_) => map_dirty,
            Self::NewProject
            | Self::OpenWad
            | Self::AddPwad
            | Self::ImportPatch
            | Self::OpenProject
            | Self::ImportProject
            | Self::Save
            | Self::ExportWad
            | Self::ExportPng(_)
            | Self::BuildBsp {
                ..
            }
            | Self::Launch => false,
        }
    }
}

impl PickTarget {
    /// The native dialog that asks for this target's path.
    fn dialog(&self, session: &Session, map: &MapTab) -> (AsyncFileDialog, PathKind) {
        let dialog = AsyncFileDialog::new();
        match self {
            Self::Wad => (dialog.add_filter("WAD", &["wad", "WAD"]), PathKind::File),
            Self::Pwad => (
                dialog
                    .set_title("Load PWAD")
                    .add_filter("WAD", &["wad", "WAD"]),
                PathKind::File,
            ),
            Self::PatchPng => (
                dialog
                    .set_title("Import PNG patch")
                    .add_filter("PNG", &["png", "PNG"]),
                PathKind::File,
            ),
            Self::ProjectFolder => (dialog.set_title("Open project folder"), PathKind::Folder),
            Self::Dpr => (
                dialog.add_filter("DoomEd project", &["dpr"]),
                PathKind::File,
            ),
            Self::ExportWad => (
                dialog
                    .set_file_name(format!("{}.wad", map.editor.map_name))
                    .add_filter("WAD", &["wad"]),
                PathKind::Save,
            ),
            Self::ExportPng(_) => (
                dialog
                    .set_file_name(format!("{}.png", map.editor.map_name))
                    .add_filter("PNG", &["png"]),
                PathKind::Save,
            ),
            Self::SaveFolder => (
                dialog.set_title("Choose a project folder"),
                PathKind::Folder,
            ),
            Self::NewProjectIwad => {
                let mut dialog = dialog
                    .set_title("Choose the IWAD for the new project")
                    .add_filter("WAD", &["wad", "WAD"]);
                if let Some(parent) = session.prefs.iwad.parent()
                    && !session.prefs.iwad.as_os_str().is_empty()
                {
                    dialog = dialog.set_directory(parent);
                }
                (dialog, PathKind::File)
            }
            Self::NewProjectFolder(_) => (
                dialog.set_title("Choose a folder for the new project"),
                PathKind::Folder,
            ),
        }
    }
}

/// Run a command the shell has already cleared against unsaved changes.
pub(crate) fn run(session: &mut Session, map: &mut MapTab, command: AppCommand) -> Action {
    match command {
        AppCommand::NewProject => ask(session, map, PickTarget::NewProjectIwad),
        AppCommand::CreateProject {
            iwad,
            dir,
        } => {
            project::new_project(session, map, iwad, &dir);
            Action::None
        }
        AppCommand::CloseProject => {
            project::close_project(session, map);
            Action::None
        }
        AppCommand::OpenWad => {
            if session.iwad.is_some() {
                return choose_wad_map(session);
            }
            ask(session, map, PickTarget::Wad)
        }
        AppCommand::AddPwad => ask(session, map, PickTarget::Pwad),
        AppCommand::ImportPatch => ask(session, map, PickTarget::PatchPng),
        AppCommand::OpenProject => ask(session, map, PickTarget::ProjectFolder),
        AppCommand::LoadProject(dir) => {
            project::open_project(session, map, &dir);
            Action::None
        }
        AppCommand::ImportProject => ask(session, map, PickTarget::Dpr),
        AppCommand::ImportDpr(path) => {
            project::import_dpr(session, map, &path);
            Action::None
        }
        AppCommand::Save => match project::save_project(session, &mut map.editor) {
            Save::Saved | Save::Failed => Action::None,
            Save::NeedsFolder => ask(session, map, PickTarget::SaveFolder),
        },
        AppCommand::ExportWad => {
            if session.job_busy {
                log::warn!("export already running");
                return Action::None;
            }
            ask(session, map, PickTarget::ExportWad)
        }
        AppCommand::ExportPng(scale) => {
            if map.editor.map.is_none() {
                return Action::None;
            }
            ask(session, map, PickTarget::ExportPng(scale))
        }
        AppCommand::Quit => {
            project::save_prefs_now(session, &map.editor);
            Action::Task(iced::exit())
        }
        AppCommand::LoadMap {
            map: document,
            name,
        } => {
            project::load_into(session, map, *document, &name);
            Action::None
        }
        AppCommand::LoadWad(path) => match project::load_wad_file(session, &path) {
            WadLoad::Iwad | WadLoad::Pwad | WadLoad::Skipped => Action::None,
            WadLoad::Refused(notice) => Action::Task(notify(notice)),
        },
        AppCommand::ChooseMap(name) => {
            project::open_wad_map(session, map, &name);
            Action::None
        }
        AppCommand::NewMap(name) => {
            if !name.is_empty() {
                project::new_map(session, map, &name);
            }
            Action::None
        }
        AppCommand::BuildBsp {
            interval_ms,
            keep_all,
        } => {
            map.anim_interval_ms = u64::try_from(interval_ms).unwrap_or(1);
            map.anim_keep_all = keep_all;
            started(jobs::build(session, &map.editor), "building BSP…")
        }
        AppCommand::Launch => started(jobs::launch(session, &map.editor), "launching…"),
    }
}

/// Continue a command with the path its file dialog returned.
pub(crate) fn picked(
    session: &mut Session,
    map: &mut MapTab,
    colours: &CanvasColors,
    target: PickTarget,
    path: PathBuf,
) -> Action {
    match target {
        // An IWAD loads only while none is open; the map it continues to is gated by `ChooseMap`.
        PickTarget::Wad => match project::load_wad_file(session, &path) {
            WadLoad::Iwad => choose_wad_map(session),
            WadLoad::Pwad | WadLoad::Skipped => Action::None,
            WadLoad::Refused(notice) => Action::Task(notify(notice)),
        },
        PickTarget::Pwad => Action::Command(AppCommand::LoadWad(path)),
        PickTarget::PatchPng => Action::Textures(texture_editor::Message::Import(path)),
        PickTarget::ProjectFolder => Action::Command(AppCommand::LoadProject(path)),
        PickTarget::Dpr => Action::Command(AppCommand::ImportDpr(path)),
        PickTarget::ExportWad => started(jobs::export(session, &map.editor, path), "exporting…"),
        PickTarget::ExportPng(scale) => {
            // The scene catches up on asset edits only while the Map tab shows; the export reads it now.
            map.sync_assets(session, colours);
            started(
                jobs::png(
                    session,
                    &map.editor,
                    &map.document.render,
                    scale.factor(),
                    path,
                ),
                "exporting png…",
            )
        }
        PickTarget::SaveFolder => {
            project::save_project_at(session, &mut map.editor, &path);
            Action::None
        }
        PickTarget::NewProjectIwad => ask(session, map, PickTarget::NewProjectFolder(path)),
        PickTarget::NewProjectFolder(iwad) => Action::Command(AppCommand::CreateProject {
            iwad,
            dir: path,
        }),
    }
}

/// A native file pick for `target`, answered by `Message::Picked`; macOS raises the panel inside the future, never in `update`.
pub(crate) fn ask(session: &Session, map: &MapTab, target: PickTarget) -> Action {
    let (dialog, kind) = target.dialog(session, map);
    let pick = Pick {
        target,
        identity: session.identity(),
    };
    Action::Task(Task::perform(
        async move {
            let handle = match kind {
                PathKind::File => dialog.pick_file().await,
                PathKind::Folder => dialog.pick_folder().await,
                PathKind::Save => dialog.save_file().await,
            };
            handle.map(|handle| handle.path().to_path_buf())
        },
        move |path| Message::Picked(pick, path),
    ))
}

/// After an IWAD is known: open the requested or only map, or ask which one.
fn choose_wad_map(session: &mut Session) -> Action {
    match project::open_wad(session, None) {
        OpenWad::None => Action::None,
        OpenWad::Map(name) => Action::Command(AppCommand::ChooseMap(name)),
        OpenWad::ChooseMap => Action::Dialog(DialogRequest::ChooseMap),
    }
}

pub(crate) fn notify(notice: Notice) -> Task<Message> {
    Task::future(async move {
        AsyncMessageDialog::new()
            .set_level(MessageLevel::Warning)
            .set_title(notice.title)
            .set_description(notice.message)
            .set_buttons(MessageButtons::Ok)
            .show()
            .await
    })
    .discard()
}

fn started(job: Option<Task<jobs::JobOutcome>>, status: &str) -> Action {
    job.map_or(Action::None, |task| {
        Action::Batch(vec![
            Action::Status(status.to_owned()),
            Action::Task(task.map(Message::Job)),
        ])
    })
}

pub(crate) fn ask_unsaved() -> Task<Message> {
    Task::perform(
        async {
            AsyncMessageDialog::new()
                .set_level(MessageLevel::Warning)
                .set_title("Unsaved changes")
                .set_description("The project has unsaved changes. Save them?")
                .set_buttons(MessageButtons::YesNoCancel)
                .show()
                .await
        },
        |answer| {
            Message::QuitAnswer(match answer {
                MessageDialogResult::Yes => QuitAnswer::Save,
                MessageDialogResult::No => QuitAnswer::Discard,
                MessageDialogResult::Ok
                | MessageDialogResult::Cancel
                | MessageDialogResult::Custom(_) => QuitAnswer::Cancel,
            })
        },
    )
}
