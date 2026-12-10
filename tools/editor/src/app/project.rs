//! Project/WAD lifecycle: open, load, save, close. Native prompts run in the caller first.

use std::path::{Path, PathBuf};

use editor_core::{EditorMap, Project, import_wad_map, load_map_ron, save_map_ron};
use rbsp::wad_io::find_maps;
use wad::WadData;

use crate::app::preferences::{self as prefs, EditorPreferences};
use crate::app::session::Session;
use crate::level_editor::LevelEditorState;
use crate::tabs::map_editor::MapTab;

/// A warning the user must see; the caller shows it natively.
#[derive(Clone, Copy)]
pub(crate) struct Notice {
    pub(crate) title: &'static str,
    pub(crate) message: &'static str,
}

/// Where opening a WAD leads.
pub(crate) enum OpenWad {
    None,
    /// One map to open, requested or the WAD's only one.
    Map(String),
    ChooseMap,
}

/// Outcome of routing a WAD file through [`load_wad_file`].
pub(crate) enum WadLoad {
    /// File became the project IWAD (draft created if needed).
    Iwad,
    /// File registered as a PWAD.
    Pwad,
    /// Already loaded; nothing changed.
    Skipped,
    /// A loading rule rejected the file.
    Refused(Notice),
}

/// Outcome of [`save_project`].
pub(crate) enum Save {
    Saved,
    Failed,
    /// A draft project needs a folder; continue with [`save_project_at`].
    NeedsFolder,
}

/// An editor carrying the persisted grid and snap preferences.
pub(crate) fn editor_from_prefs(prefs: &EditorPreferences) -> LevelEditorState {
    let mut editor = LevelEditorState::new();
    editor.grid = prefs.grid.max(1);
    editor.snap = prefs.snap;
    editor.snap_to_vertex = prefs.snap_to_vertex;
    editor.snap_to_line = prefs.snap_to_line;
    editor.angle_snap = prefs.angle_snap;
    editor
}

/// Start a new document lifetime: the session generation plus the map tab's per-document state.
pub(crate) fn reset_document(session: &mut Session, map: &mut MapTab) {
    session.reset_map();
    map.reset_document();
}

pub(crate) fn open_project(session: &mut Session, map: &mut MapTab, dir: &Path) {
    let project = match Project::load(dir) {
        Ok(project) => project,
        Err(e) => {
            log::error!("project {}: {e}", dir.display());
            return;
        }
    };
    let last_map = project.settings.last_map.clone();
    adopt_project(session, map, project, Some(&dir.display().to_string()));
    if let Some(name) = last_map {
        open_project_map(session, map, &name);
    }
}

/// Import a legacy DoomEd `.dpr` (not added to recent list).
pub(crate) fn import_dpr(session: &mut Session, map: &mut MapTab, path: &Path) {
    match Project::load_dpr(path) {
        Ok(project) => adopt_project(session, map, project, None),
        Err(e) => log::error!("import {}: {e}", path.display()),
    }
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "map and viewport coordinates deliberately use float precision; GPU and image records retain their packed widths"
)]
fn adopt_project(session: &mut Session, map: &mut MapTab, project: Project, recent: Option<&str>) {
    for thing in &project.things {
        let to_byte = |c: f32| (c.clamp(0.0, 1.0) * 255.0) as u8;
        map.editor.thing_colors.insert(
            thing.value,
            [
                to_byte(thing.color[0]),
                to_byte(thing.color[1]),
                to_byte(thing.color[2]),
                0xff,
            ],
        );
    }
    if session.iwad.is_none() {
        session.set_iwad(project.settings.iwad.clone());
    }
    session.pwads = project.settings.pwads.clone();
    match project.dir() {
        Some(dir) => log::info!("opened project {}", dir.display()),
        None => log::info!("opened draft project"),
    }
    session.project = Some(project);
    map.editor.clear_map();
    reset_document(session, map);
    session.invalidate_wad_caches();
    if let Some(recent) = recent {
        prefs::push_recent_project(&mut session.prefs, recent);
    }
    session.save_prefs();
}

/// Create in-memory draft project from open IWAD if none exists. Requires `ensure_wad`.
fn ensure_draft_project(session: &mut Session) {
    if session.project.is_some() {
        return;
    }
    let Some(iwad) = session.iwad.clone() else {
        return;
    };
    let wad = session.wad_data.as_ref().expect("ensure_wad ran");
    session.project = Some(Project::draft(&iwad, wad));
}

fn open_project_map(session: &mut Session, map: &mut MapTab, name: &str) {
    let Some(path) = session
        .project
        .as_ref()
        .and_then(|project| project.map_ron_path(name))
    else {
        return;
    };
    match load_map_ron(&path) {
        Ok(document) => load_into(session, map, document, name),
        Err(e) => log::error!("open map {}: {e}", path.display()),
    }
}

/// Apply `--pwad` and `--map` after `--iwad`; refusals come back for the caller to show.
pub(crate) fn open_from_options(
    session: &mut Session,
    pwads: &[PathBuf],
    requested: Option<&str>,
) -> (OpenWad, Vec<Notice>) {
    let mut notices = Vec::new();
    for pwad in pwads {
        match load_wad_file(session, pwad) {
            WadLoad::Iwad | WadLoad::Pwad => {}
            WadLoad::Skipped => log::warn!("ignored --pwad {}", pwad.display()),
            WadLoad::Refused(notice) => {
                log::warn!("ignored --pwad {}", pwad.display());
                notices.push(notice);
            }
        }
    }
    (open_wad(session, requested), notices)
}

/// Pick the map to open from the WAD set, or ask for the map chooser.
pub(crate) fn open_wad(session: &mut Session, requested: Option<&str>) -> OpenWad {
    if !session.ensure_wad() {
        return OpenWad::None;
    }
    ensure_draft_project(session);
    let maps = find_maps(session.wad_data.as_ref().expect("ensured above"));
    if let Some(name) = requested.or_else(|| (maps.len() == 1).then(|| maps[0].as_str())) {
        OpenWad::Map(name.to_owned())
    } else {
        session.wad_maps = maps;
        OpenWad::ChooseMap
    }
}

/// Classify WAD by header: IWAD sets project base (one only); PWAD appends (requires IWAD).
pub(crate) fn load_wad_file(session: &mut Session, path: &Path) -> WadLoad {
    let is_iwad = WadData::file_wad_type(path).as_deref() == Some("IWAD");
    if is_iwad {
        if session.iwad.is_some() {
            return WadLoad::Refused(Notice {
                title: "IWAD already loaded",
                message: "An IWAD is already loaded for this project. Close the project to \
                          use a different IWAD.",
            });
        }
        session.set_iwad(path.to_path_buf());
        if session.project.is_none() {
            session.project = Some(Project::draft(path, &WadData::new(path)));
        }
        return WadLoad::Iwad;
    }
    if session.iwad.is_none() {
        return WadLoad::Refused(Notice {
            title: "Load an IWAD first",
            message: "A PWAD adds to an IWAD. Open an IWAD before loading PWADs.",
        });
    }
    if session.add_pwad(path.to_path_buf()) {
        WadLoad::Pwad
    } else {
        WadLoad::Skipped
    }
}

pub(crate) fn open_wad_map(session: &mut Session, map: &mut MapTab, name: &str) -> bool {
    if !session.ensure_wad() {
        return false;
    }
    match import_wad_map(session.wad_data.as_ref().expect("ensured above"), name) {
        Ok(document) => {
            load_into(session, map, document, name);
            true
        }
        Err(e) => {
            log::error!("import {name}: {e}");
            false
        }
    }
}

/// Replace the open map; the caller has already guarded unsaved changes.
pub(crate) fn load_into(session: &mut Session, map: &mut MapTab, document: EditorMap, name: &str) {
    reset_document(session, map);
    map.editor.load_map(document, name);
    session.missing_resources = session.missing_resources(map.editor.map.as_ref());
}

/// Save working assets and the optional map, unless a draft project still needs a folder.
pub(crate) fn save_project(session: &mut Session, editor: &mut LevelEditorState) -> Save {
    if session.project.is_none() {
        if !session.ensure_wad() {
            return Save::Failed;
        }
        ensure_draft_project(session);
    }
    if session.project.as_ref().is_none_or(Project::is_draft) {
        return Save::NeedsFolder;
    }
    if write_project_files(session, editor) {
        Save::Saved
    } else {
        Save::Failed
    }
}

/// Materialise the draft project in `dir`, then save into it.
pub(crate) fn save_project_at(
    session: &mut Session,
    editor: &mut LevelEditorState,
    dir: &Path,
) -> bool {
    sync_project_assets(session);
    let Some(project) = session.project.as_mut() else {
        log::error!("create project: no IWAD loaded");
        return false;
    };
    if let Err(e) = project.materialise_at(dir) {
        log::error!("create project {}: {e}", dir.display());
        return false;
    }
    prefs::push_recent_project(&mut session.prefs, &dir.display().to_string());
    write_project_files(session, editor)
}

pub(crate) fn new_project(session: &mut Session, map: &mut MapTab, iwad: PathBuf, dir: &Path) {
    let project = match Project::create(dir, &iwad, &WadData::new(&iwad)) {
        Ok(project) => project,
        Err(e) => {
            log::error!("create project {}: {e}", dir.display());
            return;
        }
    };
    session.set_iwad(iwad);
    adopt_project(session, map, project, Some(&dir.display().to_string()));
}

pub(crate) fn new_map(session: &mut Session, map: &mut MapTab, name: &str) {
    load_into(session, map, EditorMap::default(), name);
}

/// Close project: reset to cold-start (no project, map, IWAD).
pub(crate) fn close_project(session: &mut Session, map: &mut MapTab) {
    session.project = None;
    session.pwads.clear();
    session.iwad = None;
    session.invalidate_wad_caches();
    session.reset_map();
    map.replace_editor(editor_from_prefs(&session.prefs));
}

pub(crate) fn sync_project_assets(session: &mut Session) {
    if let (Some(assets), Some(project)) = (&mut session.assets, &mut session.project) {
        assets.write_into(project);
    }
}

/// Write working assets and the optional map. Failed writes leave `dirty` set.
fn write_project_files(session: &mut Session, editor: &mut LevelEditorState) -> bool {
    sync_project_assets(session);
    let map_name = editor.map_name.clone();
    let pwads = session.pwads.clone();
    let required_wads = loaded_wad_basenames(session);
    if let Some(map) = editor.map.as_mut() {
        map.required_wads = required_wads;
    }
    let Some(project) = session.project.as_mut() else {
        return false;
    };
    let has_map = editor.map.is_some() && !map_name.is_empty();
    if has_map && !project.maps.contains(&map_name) {
        project.maps.push(map_name.clone());
    }
    if has_map {
        project.settings.last_map = Some(map_name.clone());
    }
    project.settings.pwads = pwads;
    if let Err(e) = project.save() {
        log::error!("save project: {e}");
        return false;
    }
    if let Some(map) = &editor.map
        && !map_name.is_empty()
        && let Some(path) = project.map_ron_path(&map_name)
    {
        match save_map_ron(&path, map) {
            Ok(()) => log::info!("saved {}", path.display()),
            Err(e) => {
                log::error!("save map {}: {e}", path.display());
                return false;
            }
        }
    }
    editor.undo.mark_saved(editor.map.as_ref());
    session.assets_dirty = false;
    true
}

/// A path's file name as an owned `String`, if valid UTF-8.
pub(crate) fn path_basename(p: &Path) -> Option<String> {
    p.file_name().and_then(|s| s.to_str()).map(str::to_owned)
}

/// IWAD basename + PWAD basenames in load order; stored as `required_wads` on save.
fn loaded_wad_basenames(session: &Session) -> Vec<String> {
    session
        .iwad
        .as_deref()
        .and_then(path_basename)
        .into_iter()
        .chain(session.pwads.iter().filter_map(|p| path_basename(p)))
        .collect()
}

pub(crate) fn save_prefs_now(session: &mut Session, editor: &LevelEditorState) {
    session.prefs.grid = editor.grid;
    session.prefs.snap = editor.snap;
    session.prefs.snap_to_vertex = editor.snap_to_vertex;
    session.prefs.snap_to_line = editor.snap_to_line;
    session.prefs.angle_snap = editor.angle_snap;
    if let Some(iwad) = &session.iwad {
        session.prefs.iwad = iwad.clone();
    }
    session.save_prefs();
}

#[cfg(test)]
mod tests {
    use std::env;
    use std::fs;
    use std::process;
    use std::time::{SystemTime, UNIX_EPOCH};

    use editor_core::{AnimDef, ImportedPatch, Name8};

    use super::*;
    use crate::assets::encode_patch;

    #[test]
    fn save_assets_without_open_map_round_trips_working_edits() {
        let iwad = test_utils::doom1_wad_path();
        let dir = env::temp_dir().join(format!(
            "room4doom-editor-asset-save-{}-{}",
            process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("system time")
                .as_nanos()
        ));
        let mut session = Session::new(Some(iwad.clone()), EditorPreferences::default());
        let mut editor = LevelEditorState::new();
        assert!(session.ensure_assets());
        let mut project = Project::draft(&iwad, session.wad_data.as_ref().unwrap());
        project.dir = Some(dir.clone());
        session.project = Some(project);
        let assets = session.assets.as_mut().unwrap();
        let texture = assets.textures()[0].name;
        assets.texture_mut(0).unwrap().width = 73;
        let animation = AnimDef {
            is_texture: true,
            start: texture,
            end: texture,
            speed: 13,
        };
        let mut animations = assets.animations().to_vec();
        animations.push(animation);
        assets.replace_animations(animations);
        let patch_name = Name8::new("GPTEST").unwrap();
        let patch_lump = encode_patch(1, 1, &[27]);
        assets
            .import_patch(ImportedPatch {
                name: patch_name,
                lump: patch_lump.clone(),
            })
            .unwrap();

        assert!(matches!(
            save_project(&mut session, &mut editor),
            Save::Saved
        ));
        let saved = Project::load(&dir).unwrap();
        assert!(saved.maps.is_empty());
        let saved_texture = saved
            .textures
            .iter()
            .flat_map(|group| &group.defs)
            .find(|def| def.name == texture)
            .unwrap();
        assert_eq!(saved_texture.width, 73);
        assert!(saved.animations.contains(&animation));
        assert_eq!(
            saved
                .imported_patches
                .iter()
                .find(|patch| patch.name == patch_name)
                .unwrap()
                .lump,
            patch_lump
        );
        fs::remove_dir_all(&dir).unwrap();
    }
}
