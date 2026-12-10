//! Plain dialog drafts; each dialog's draft outlives its window so reopening keeps its last values.

use super::animations::AnimationsDraft;
use super::asset_picker::AssetPickerDraft;
use super::audit::AuditDraft;
use super::build_bsp::BuildBspDraft;
use super::choose_map::MapsDraft;
use super::new_map::NewMapDraft;
use super::preferences::PreferencesDraft;
use super::project_settings::ProjectSettingsDraft;
use super::remap::RemapDraft;
use super::sector::SectorDraft;
use super::wall::WallDraft;

#[derive(Default)]
pub(crate) struct DialogDrafts {
    pub(super) maps: MapsDraft,
    pub(super) picker: AssetPickerDraft,
    pub(super) remap: RemapDraft,
    pub(super) prefs: PreferencesDraft,
    pub(super) wall: WallDraft,
    pub(super) sector: SectorDraft,
    pub(super) project: ProjectSettingsDraft,
    pub(super) build_bsp: BuildBspDraft,
    pub(super) new_map: NewMapDraft,
    pub(super) audit: AuditDraft,
    pub(super) animations: AnimationsDraft,
}
