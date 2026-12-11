//! Application domain session: open project, WAD set, assets and job state.

use std::path::PathBuf;
use std::process::Child;

use editor_core::{EditorMap, NodesFormat, Project};
use wad::WadData;
use wad::types::GameMode;

use crate::assets::{EditorAssets, MissingResource};
use crate::defaults::{DEFAULT_THINGS, ThingType, thing_palette};
use crate::gfx;

use crate::app::preferences::{self, EditorPreferences, Look, SectorGradient};
use crate::app::project::path_basename;
use crate::gfx::GfxCache;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct SessionIdentity {
    document: u64,
    resources: u64,
}

/// Editing state owned on the UI thread.
pub(crate) struct Session {
    /// Resource replacement identity; changes even when a project reloads from the same path.
    pub(crate) resource_generation: u64,
    /// Identity of the open map lifetime, even when its name and arena keys repeat.
    pub(crate) document_generation: u64,
    /// Map markers from the open WAD, for the picker popup.
    pub(crate) wad_maps: Vec<String>,
    pub(crate) iwad: Option<PathBuf>,
    /// Live PWAD list; `ensure_wad` appends to the WAD, persisted to project on Save.
    pub(crate) pwads: Vec<PathBuf>,
    /// The IWAD then each readable PWAD, each file read once; empty until `ensure_wad`.
    pub(crate) wad_files: Vec<WadData>,
    /// `wad_files` merged, later lumps overriding earlier.
    pub(crate) wad_data: Option<WadData>,
    /// Palette, textures, patches, animations. Built from IWAD + project on first use.
    pub(crate) assets: Option<EditorAssets>,
    /// Working texture, animation or patch edits not yet persisted to the project.
    pub(crate) assets_dirty: bool,
    /// Thumbnail cache over `assets`.
    pub(crate) gfx: Option<GfxCache>,
    /// Applied preferences only; Preferences previews through `preview`.
    pub(crate) prefs: EditorPreferences,
    /// Where `prefs` saves; `None` keeps them in memory only.
    pub(crate) prefs_file: Option<PathBuf>,
    /// The appearance Preferences shows before Apply, over the applied one.
    pub(crate) preview: Option<Look>,
    /// Play-test process; reaped before next launch.
    pub(crate) launched: Option<Child>,
    pub(crate) project: Option<Project>,
    pub(crate) job_busy: bool,
    /// Map resources missing from the loaded WAD set. Drives resources panel + magenta render.
    pub(crate) missing_resources: Vec<MissingResource>,
}

impl Session {
    pub(crate) fn new(iwad: Option<PathBuf>, prefs: EditorPreferences) -> Self {
        Self {
            resource_generation: 0,
            document_generation: 0,
            wad_maps: Vec::new(),
            iwad,
            pwads: Vec::new(),
            wad_files: Vec::new(),
            wad_data: None,
            assets: None,
            assets_dirty: false,
            gfx: None,
            prefs,
            prefs_file: None,
            preview: None,
            launched: None,
            project: None,
            job_busy: false,
            missing_resources: Vec::new(),
        }
    }

    pub(crate) fn save_prefs(&self) {
        let Some(path) = &self.prefs_file else {
            return;
        };
        if let Err(e) = preferences::save_prefs(path, &self.prefs) {
            log::warn!("saving prefs to {}: {e}", path.display());
        }
    }

    pub(crate) fn look(&self) -> Look {
        self.preview.clone().unwrap_or_else(|| self.prefs.look())
    }

    pub(crate) fn sector_gradient(&self) -> SectorGradient {
        self.preview
            .as_ref()
            .map_or(self.prefs.sector_gradient, |look| look.sector_gradient)
    }

    pub(crate) fn collect_missing_resources(&self, map: &EditorMap) -> Vec<MissingResource> {
        match (&self.assets, &self.wad_data) {
            (Some(assets), Some(wad)) => assets.missing_resources(map, wad),
            _ => Vec::new(),
        }
    }

    pub(crate) fn identity(&self) -> SessionIdentity {
        SessionIdentity {
            document: self.document_generation,
            resources: self.resource_generation,
        }
    }

    /// Start a new document lifetime; the map tab resets its own document state alongside.
    pub(crate) fn reset_map(&mut self) {
        self.document_generation = self
            .document_generation
            .checked_add(1)
            .expect("document generation exhausted");
        self.missing_resources.clear();
    }

    /// Open (or reuse) the IWAD + PWADs; PWADs come from `self.pwads` (CLI/draft PWADs only reach project settings on Save, so project settings are not read here).
    pub(crate) fn ensure_wad(&mut self) -> bool {
        if self.wad_data.is_some() {
            return true;
        }
        let Some(iwad) = &self.iwad else {
            return false;
        };
        let iwad = match WadData::try_new(iwad) {
            Ok(wad) => wad,
            Err(e) => {
                log::error!("open IWAD {}: {e}", iwad.display());
                return false;
            }
        };
        let mut files = vec![iwad];
        for pwad in &self.pwads {
            match WadData::try_new(pwad) {
                Ok(wad) => files.push(wad),
                Err(e) => log::warn!("skipping unreadable PWAD {}: {e}", pwad.display()),
            }
        }
        self.wad_data = WadData::merge(&files);
        self.wad_files = files;
        true
    }

    pub(crate) fn ensure_assets(&mut self) -> bool {
        if self.assets.is_some() {
            return true;
        }
        if !self.ensure_wad() {
            return false;
        }
        let wad = self.wad_data.as_ref().expect("ensured above");
        self.assets = Some(EditorAssets::load(
            &self.wad_files,
            wad,
            self.project.as_ref(),
        ));
        true
    }

    pub(crate) fn ensure_gfx(&mut self) -> bool {
        if self.gfx.is_some() {
            return true;
        }
        if !self.ensure_assets() {
            return false;
        }
        let assets = self.assets.as_ref().expect("ensured above");
        self.gfx = Some(GfxCache::new(assets));
        true
    }

    /// Drop WAD/asset/thumbnail caches; rebuild on next `ensure_*`.
    pub(crate) fn invalidate_wad_caches(&mut self) {
        self.resource_generation = self
            .resource_generation
            .checked_add(1)
            .expect("resource generation exhausted");
        self.wad_files.clear();
        self.wad_data = None;
        self.assets = None;
        self.assets_dirty = false;
        self.gfx = None;
    }

    pub(crate) fn set_iwad(&mut self, path: PathBuf) {
        self.iwad = Some(path);
        self.invalidate_wad_caches();
    }

    /// Append a PWAD and rebuild caches; draft re-derives textures, saved project keeps authored textures and gains the PWAD in settings. Returns `false` if path is the IWAD or already registered.
    pub(crate) fn add_pwad(&mut self, path: PathBuf) -> bool {
        if self.iwad.as_ref() == Some(&path) || self.pwads.iter().any(|p| p == &path) {
            return false;
        }
        let was_draft = self.project.as_ref().is_some_and(Project::is_draft);
        if let Some(project) = self.project.as_mut().filter(|p| !p.is_draft()) {
            project.add_pwad(&path);
        }
        self.pwads.push(path);
        self.invalidate_wad_caches();
        if was_draft {
            self.ensure_wad();
            let wad = self.wad_data.as_ref().expect("ensure_wad ran");
            let iwad = self.iwad.clone().expect("draft implies an IWAD");
            self.project = Some(Project::draft(&iwad, wad));
        }
        true
    }

    /// Thing types filtered for the loaded IWAD's game/sprite set; uses the cached WAD (no re-parse per call).
    pub(crate) fn thing_types(&mut self) -> Vec<&'static ThingType> {
        if !self.ensure_wad() {
            return DEFAULT_THINGS.iter().collect();
        }
        let wad = self.wad_data.as_ref().expect("ensured above");
        let doom2 = wad.game_mode().0 == GameMode::Commercial;
        thing_palette(doom2, |prefix| gfx::sprite_present(wad, prefix))
            .into_iter()
            .map(|i| &DEFAULT_THINGS[i])
            .collect()
    }

    /// Export node format: project setting, else prefs default.
    pub(crate) fn effective_nodes_format(&self) -> NodesFormat {
        match &self.project {
            Some(p) => p.settings.nodes_format,
            None => self.prefs.nodes_format,
        }
    }

    /// Launch-tool thing type: project setting, else prefs default.
    pub(crate) fn effective_launch_type(&self) -> i32 {
        match &self.project {
            Some(p) => p.settings.launch_type,
            None => self.prefs.launch_type,
        }
    }

    /// Directory basename of the open project; `None` if draft or no project.
    pub(crate) fn project_name(&self) -> Option<&str> {
        self.project.as_ref()?.dir()?.file_name()?.to_str()
    }

    /// Texture WAD basename: last PWAD, else IWAD.
    pub(crate) fn texture_wad(&self) -> String {
        self.pwads
            .last()
            .and_then(|p| path_basename(p))
            .or_else(|| self.iwad.as_deref().and_then(path_basename))
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use editor_core::{NodesFormat, ProjectPreferences};

    use super::*;

    fn project_with(settings: ProjectPreferences) -> Project {
        Project {
            dir: Some(PathBuf::from("project")),
            wadfile: PathBuf::new(),
            bsp_program: String::new(),
            bsp_host: String::new(),
            maps: Vec::new(),
            things: Vec::new(),
            sector_specials: Vec::new(),
            line_specials: Vec::new(),
            animations: Vec::new(),
            imported_patches: Vec::new(),
            textures: Vec::new(),
            settings,
        }
    }

    #[test]
    fn effective_settings_fall_back_to_prefs_without_project() {
        let prefs = EditorPreferences {
            launch_type: 11,
            nodes_format: NodesFormat::Classic,
            ..EditorPreferences::default()
        };
        let state = Session::new(None, prefs);
        assert_eq!(state.effective_launch_type(), 11);
        assert_eq!(state.effective_nodes_format(), NodesFormat::Classic);
    }

    #[test]
    fn effective_settings_prefer_open_project() {
        let prefs = EditorPreferences {
            launch_type: 11,
            nodes_format: NodesFormat::Classic,
            ..EditorPreferences::default()
        };
        let mut state = Session::new(None, prefs);
        state.project = Some(project_with(ProjectPreferences {
            nodes_format: NodesFormat::Both,
            launch_type: 1,
            ..ProjectPreferences::default()
        }));
        assert_eq!(state.effective_launch_type(), 1);
        assert_eq!(state.effective_nodes_format(), NodesFormat::Both);
    }
}
