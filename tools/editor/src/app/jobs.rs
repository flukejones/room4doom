//! Background export, BSP, PNG and launch jobs: each runs on a worker thread and resolves as a task.

use std::fs;
use std::path::{Path, PathBuf};
use std::thread;

use editor_core::wad_export::{export_map_pwad_with_lumps, export_map_pwad_with_lumps_traced};
use editor_core::{AnimDef, EditorMap, ExportOptions, Name8, TextureDef};
use iced::Task;
use iced::futures::channel::oneshot;
use wad::Lump;
use wad::boom::{AnimatedEntry, encode_animated};

use crate::app::preferences::BspAnimPref;
use crate::app::project;
use crate::app::session::Session;
use crate::launch::{self, LaunchPlan, MapSlot};
use crate::level_editor::LevelEditorState;
use crate::png_export;
use crate::render::cache::MapRender;
use crate::render::view::snap;

const LOST: &str = "job thread ended without a result";

/// A launch WAD ready to play; the engine spawns on the UI thread, which owns the child.
#[derive(Clone)]
pub(crate) struct LaunchWad {
    wad: PathBuf,
    iwad: PathBuf,
    slot: MapSlot,
}

#[derive(Clone)]
pub(crate) enum JobOutcome {
    Export {
        document: u64,
        path: PathBuf,
        /// BSP trace events (for animation) or failure message.
        result: Result<Vec<rbsp::BuildEvent>, String>,
    },
    /// BSP build with no file written; events only.
    Build {
        document: u64,
        result: Result<Vec<rbsp::BuildEvent>, String>,
    },
    Launch {
        result: Result<LaunchWad, String>,
    },
    /// PNG encode + write of an already-rendered map image.
    PngExport {
        path: PathBuf,
        result: Result<(), String>,
    },
}

pub(crate) struct JobEffect {
    pub(crate) status: String,
    /// Trace events, present only while their document is the open one.
    pub(crate) build_events: Option<Vec<rbsp::BuildEvent>>,
}

/// Runs `work` on a worker; a worker that dies without answering resolves to `lost`.
fn spawn(work: impl FnOnce() -> JobOutcome + Send + 'static, lost: JobOutcome) -> Task<JobOutcome> {
    let (sender, receiver) = oneshot::channel();
    thread::spawn(move || {
        if sender.send(work()).is_err() {
            log::warn!("job result dropped: UI receiver gone");
        }
    });
    Task::perform(receiver, move |outcome| outcome.unwrap_or(lost))
}

pub(crate) fn finish(session: &mut Session, outcome: JobOutcome) -> JobEffect {
    session.job_busy = false;
    let (document, result, success, failure) = match outcome {
        JobOutcome::Export {
            document,
            path,
            result,
        } => {
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            (
                document,
                result,
                format!("exported {name}"),
                "export failed",
            )
        }
        JobOutcome::Build {
            document,
            result,
        } => (document, result, "BSP built".into(), "build failed"),
        JobOutcome::Launch {
            result,
        } => return finish_launch(session, result),
        JobOutcome::PngExport {
            path,
            result,
        } => {
            let status = match result {
                Ok(()) => {
                    log::info!("wrote {}", path.display());
                    "png exported"
                }
                Err(error) => {
                    log::error!("PNG export: {error}");
                    "png export failed"
                }
            };
            return JobEffect {
                status: status.into(),
                build_events: None,
            };
        }
    };
    match result {
        Ok(events) => JobEffect {
            status: success,
            build_events: (session.document_generation == document).then_some(events),
        },
        Err(error) => {
            log::error!("{failure}: {error}");
            JobEffect {
                status: failure.into(),
                build_events: None,
            }
        }
    }
}

fn finish_launch(session: &mut Session, result: Result<LaunchWad, String>) -> JobEffect {
    let spawned = result.and_then(|ready| {
        launch::spawn_engine(&session.prefs, &ready.iwad, &ready.wad, ready.slot)
            .map_err(|e| e.to_string())
    });
    let status = match spawned {
        Ok(child) => {
            log::info!("launched (pid {})", child.id());
            session.launched = Some(child);
            "launched"
        }
        Err(error) => {
            log::error!("launch: {error}");
            "launch failed"
        }
    };
    JobEffect {
        status: status.into(),
        build_events: None,
    }
}

/// Export the open map to `path`; `None` when busy or nothing to export.
pub(crate) fn export(
    session: &mut Session,
    editor: &LevelEditorState,
    path: PathBuf,
) -> Option<Task<JobOutcome>> {
    if session.job_busy {
        log::warn!("export already running");
        return None;
    }
    let snapshot = snapshot(editor, "export")?;
    let opts = ExportOptions {
        nodes: session.effective_nodes_format(),
        ..ExportOptions::default()
    };
    project::sync_project_assets(session);
    let extra = project_lumps(session);
    let traced = session.prefs.bsp_anim != BspAnimPref::Off;
    session.job_busy = true;
    let document = session.document_generation;
    let map_name = editor.map_name.clone();
    let lost = JobOutcome::Export {
        document,
        path: path.clone(),
        result: Err(LOST.to_owned()),
    };
    Some(spawn(
        move || {
            let result = run_export(&snapshot, &map_name, &opts, extra, traced, &path);
            JobOutcome::Export {
                document,
                path,
                result,
            }
        },
        lost,
    ))
}

fn snapshot(editor: &LevelEditorState, job: &str) -> Option<Vec<u8>> {
    let map = editor.map.as_ref()?;
    match bincode::serialize(map) {
        Ok(bytes) => Some(bytes),
        Err(e) => {
            log::error!("snapshot map for {job}: {e}");
            None
        }
    }
}

fn run_export(
    snapshot: &[u8],
    map_name: &str,
    opts: &ExportOptions,
    extra: Vec<Lump>,
    traced: bool,
    path: &Path,
) -> Result<Vec<rbsp::BuildEvent>, String> {
    let map: EditorMap = bincode::deserialize(snapshot).map_err(|e| e.to_string())?;
    let (bytes, events) = if traced {
        export_map_pwad_with_lumps_traced(&map, map_name, opts, extra).map_err(|e| e.to_string())?
    } else {
        let bytes =
            export_map_pwad_with_lumps(&map, map_name, opts, extra).map_err(|e| e.to_string())?;
        (bytes, Vec::new())
    };
    // Temp + rename: a crash mid-write must not destroy an existing WAD.
    let tmp = path.with_extension("wad.tmp");
    fs::write(&tmp, bytes).map_err(|e| e.to_string())?;
    fs::rename(&tmp, path).map_err(|e| e.to_string())?;
    Ok(events)
}

/// Render on the UI thread (it owns the scene), encode and write on a worker.
pub(crate) fn png(
    session: &mut Session,
    editor: &LevelEditorState,
    render: &MapRender,
    scale: f32,
    path: PathBuf,
) -> Option<Task<JobOutcome>> {
    if session.job_busy {
        log::warn!("a job is already running");
        return None;
    }
    let gradient = session.sector_gradient().gradient();
    let (rgba, width, height) = match png_export::render_map_rgba(editor, render, gradient, scale) {
        Ok(image) => image,
        Err(e) => {
            log::error!("png export: {e}");
            return None;
        }
    };
    session.job_busy = true;
    let lost = JobOutcome::PngExport {
        path: path.clone(),
        result: Err(LOST.to_owned()),
    };
    Some(spawn(
        move || {
            let result =
                png_export::write_png(&path, width, height, &rgba).map_err(|e| e.to_string());
            JobOutcome::PngExport {
                path,
                result,
            }
        },
        lost,
    ))
}

/// Build the BSP for its trace events only; no file is written.
pub(crate) fn build(session: &mut Session, editor: &LevelEditorState) -> Option<Task<JobOutcome>> {
    if session.job_busy {
        log::warn!("a job is already running");
        return None;
    }
    let snapshot = snapshot(editor, "build")?;
    let opts = ExportOptions {
        nodes: session.effective_nodes_format(),
        ..ExportOptions::default()
    };
    session.job_busy = true;
    let document = session.document_generation;
    let map_name = editor.map_name.clone();
    let lost = JobOutcome::Build {
        document,
        result: Err(LOST.to_owned()),
    };
    Some(spawn(
        move || JobOutcome::Build {
            document,
            result: run_build(&snapshot, &map_name, &opts),
        },
        lost,
    ))
}

fn run_build(
    snapshot: &[u8],
    map_name: &str,
    opts: &ExportOptions,
) -> Result<Vec<rbsp::BuildEvent>, String> {
    let map: EditorMap = bincode::deserialize(snapshot).map_err(|e| e.to_string())?;
    let (_bytes, events) = export_map_pwad_with_lumps_traced(&map, map_name, opts, Vec::new())
        .map_err(|e| e.to_string())?;
    Ok(events)
}

/// Write the play-test WAD from the clicked spot; the engine starts when the outcome arrives.
#[expect(
    clippy::cast_possible_truncation,
    reason = "map and viewport coordinates deliberately use float precision; GPU and image records retain their packed widths"
)]
pub(crate) fn launch(session: &mut Session, editor: &LevelEditorState) -> Option<Task<JobOutcome>> {
    if session.job_busy {
        log::warn!("a job is already running");
        return None;
    }
    if let Some(child) = &mut session.launched
        && child.try_wait().ok().flatten().is_none()
    {
        log::warn!("previous launch still running");
        return None;
    }
    let Some(iwad) = session.iwad.clone() else {
        log::warn!("no IWAD known - cannot launch");
        return None;
    };
    let map = editor.map.as_ref()?;
    let click = editor.cursor_world;
    let snapped = [
        snap(click[0], editor.grid) as i32,
        snap(click[1], editor.grid) as i32,
    ];
    let launch_type = session.effective_launch_type();
    let nodes = session.effective_nodes_format();
    let plan = match launch::plan_launch(map, &editor.map_name, launch_type, nodes, snapped) {
        Ok(plan) => plan,
        Err(e) => {
            log::error!("launch: {e}");
            return None;
        }
    };
    let snapshot = snapshot(editor, "launch")?;
    session.job_busy = true;
    let lost = JobOutcome::Launch {
        result: Err(LOST.to_owned()),
    };
    Some(spawn(
        move || JobOutcome::Launch {
            result: write_launch(&snapshot, &plan, iwad),
        },
        lost,
    ))
}

fn write_launch(snapshot: &[u8], plan: &LaunchPlan, iwad: PathBuf) -> Result<LaunchWad, String> {
    let mut map: EditorMap = bincode::deserialize(snapshot).map_err(|e| e.to_string())?;
    let wad = launch::export_launch_wad(&mut map, plan).map_err(|e| e.to_string())?;
    Ok(LaunchWad {
        wad,
        iwad,
        slot: plan.slot,
    })
}

/// Lumps after the map: imported patches, TEXTURE1/2+PNAMES (if edited), ANIMATED (if defined).
fn project_lumps(session: &Session) -> Vec<Lump> {
    let Some(project) = &session.project else {
        return Vec::new();
    };
    let mut lumps = Vec::new();
    for patch in &project.imported_patches {
        lumps.push(Lump {
            name: patch.name.as_str().to_owned(),
            data: patch.lump.clone(),
        });
    }
    let edited: Vec<Vec<TextureDef>> = project
        .textures
        .iter()
        .filter(|g| g.edited && !g.defs.is_empty())
        .map(|g| g.defs.clone())
        .collect();
    if !edited.is_empty() {
        let extra: Vec<Name8> = project.imported_patches.iter().map(|p| p.name).collect();
        match editor_core::encode_texture_lumps(&edited, &extra) {
            Ok((texture_lumps, pnames)) => {
                lumps.extend(texture_lumps);
                lumps.push(pnames);
            }
            Err(e) => log::error!("texture lumps: {e}"),
        }
    }
    if !project.animations.is_empty() {
        lumps.push(animated_lump(&project.animations));
    }
    lumps
}

fn animated_lump(animations: &[AnimDef]) -> Lump {
    let entries: Vec<AnimatedEntry> = animations
        .iter()
        .map(|a| AnimatedEntry {
            is_texture: a.is_texture,
            end_name: a.end.as_str().to_owned(),
            start_name: a.start.as_str().to_owned(),
            speed: a.speed.max(0) as u32,
        })
        .collect();
    Lump {
        name: "ANIMATED".to_owned(),
        data: encode_animated(&entries),
    }
}
