//! Asset choices for the picker and the wall and sector grids.

use ui_common::draft::Draft;
use wad::WadData;

use super::AssetPickerDraft;
use crate::app::session::Session;
use crate::assets::{EditorAssets, FLAT_SIDE};
use crate::boundary::{FlatSlot, TexSlot};
use crate::components::types::GfxEntry;
use crate::gfx::GfxCache;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum TexBrowseTarget {
    LineSlot(TexSlot),
    SectorSlot(FlatSlot),
    Patch,
    Brush,
    DrawFloor,
    DrawCeil,
}

pub(crate) fn title(target: TexBrowseTarget) -> &'static str {
    match target {
        TexBrowseTarget::LineSlot(TexSlot::FrontTop | TexSlot::BackTop) => "Wall - Upper",
        TexBrowseTarget::LineSlot(TexSlot::FrontMid | TexSlot::BackMid) => "Wall - Middle",
        TexBrowseTarget::LineSlot(TexSlot::FrontBottom | TexSlot::BackBottom) => "Wall - Lower",
        TexBrowseTarget::SectorSlot(FlatSlot::Floor) | TexBrowseTarget::DrawFloor => {
            "Sector - Floor"
        }
        TexBrowseTarget::SectorSlot(FlatSlot::Ceil) | TexBrowseTarget::DrawCeil => {
            "Sector - Ceiling"
        }
        TexBrowseTarget::Brush => "Textures",
        TexBrowseTarget::Patch => "Patches",
    }
}

pub(crate) fn populate(
    picker: &mut AssetPickerDraft,
    session: &mut Session,
    target: TexBrowseTarget,
    current: Option<String>,
) -> bool {
    if !session.ensure_gfx() {
        return false;
    }
    picker.target = Some(target);
    picker.current = current;
    picker.filter = Draft::new(String::new());
    rebuild_entries(picker, session);
    true
}

pub(crate) fn rebuild_entries(picker: &mut AssetPickerDraft, session: &mut Session) {
    let filter = picker.filter.text().to_uppercase();
    let Some(target) = picker.target else {
        return;
    };
    if !session.ensure_gfx() {
        return;
    }
    let Session {
        gfx,
        assets,
        wad_data,
        ..
    } = session;
    let gfx = gfx.as_mut().expect("ensured above");
    let assets = assets.as_ref().expect("ensured above");
    let wad = wad_data.as_ref().expect("ensured above");
    let mut entries = match target {
        TexBrowseTarget::LineSlot(_) | TexBrowseTarget::Brush => {
            texture_entries(gfx, assets, wad, &filter)
        }
        TexBrowseTarget::SectorSlot(_) | TexBrowseTarget::DrawFloor | TexBrowseTarget::DrawCeil => {
            flat_entries(gfx, assets, &filter)
        }
        TexBrowseTarget::Patch => Vec::new(),
    };
    if target == TexBrowseTarget::Patch {
        let names = gfx.patch_names(wad).to_vec();
        for name in &names {
            if name_matches(name, &filter) {
                entries.push(patch_entry(gfx, assets, wad, name));
            }
        }
        for patch in assets.imported_patches() {
            let name = patch.name.as_str();
            if !names.iter().any(|n| n.eq_ignore_ascii_case(name)) && name_matches(name, &filter) {
                entries.push(patch_entry(gfx, assets, wad, name));
            }
        }
    }
    picker.active_index = picker
        .current
        .as_ref()
        .and_then(|name| entry_index(entries.iter().map(|e| &e.name), name.trim()));
    picker.entries = entries;
}

/// Browser entry for a named patch; zero size and no thumb when lookup fails.
fn patch_entry(gfx: &mut GfxCache, assets: &EditorAssets, wad: &WadData, name: &str) -> GfxEntry {
    let (w, h) = gfx.patch_size(assets, wad, name).unwrap_or((0, 0));
    GfxEntry {
        name: name.into(),
        thumb: gfx.patch_image(assets, wad, name),
        tex_w: w as i32,
        tex_h: h as i32,
    }
}

/// Position of `name` (ASCII case-insensitive) among `names`.
pub(crate) fn entry_index<N: AsRef<str>>(
    names: impl IntoIterator<Item = N>,
    name: &str,
) -> Option<usize> {
    names
        .into_iter()
        .position(|n| n.as_ref().eq_ignore_ascii_case(name))
}

/// Case-insensitive substring filter; `filter` must be pre-folded to uppercase once per rebuild, not per row.
pub(crate) fn name_matches(name: &str, filter: &str) -> bool {
    filter.is_empty() || name.to_uppercase().contains(filter)
}

/// Texture entries: "-" first, filtered by uppercased substring.
pub(crate) fn texture_entries(
    gfx: &mut GfxCache,
    assets: &EditorAssets,
    wad: &WadData,
    filter: &str,
) -> Vec<GfxEntry> {
    let mut entries = vec![GfxEntry {
        name: "-".into(),
        thumb: None,
        tex_w: 0,
        tex_h: 0,
    }];
    for (num, def) in assets.textures().iter().enumerate() {
        let name = def.name.as_str();
        if !name_matches(name, filter) {
            continue;
        }
        entries.push(GfxEntry {
            name: name.into(),
            thumb: Some(gfx.texture_image(assets, wad, num)),
            tex_w: def.width.max(0),
            tex_h: def.height.max(0),
        });
    }
    entries
}

/// Flat entries filtered by uppercased substring.
#[expect(
    clippy::cast_possible_truncation,
    reason = "a flat is 64 texels on a side"
)]
pub(crate) fn flat_entries(
    gfx: &mut GfxCache,
    assets: &EditorAssets,
    filter: &str,
) -> Vec<GfxEntry> {
    let mut entries = Vec::with_capacity(assets.iwad_flats().len());
    for (num, flat) in assets.iwad_flats().iter().enumerate() {
        let name = flat.name.as_str();
        if !name_matches(name, filter) {
            continue;
        }
        entries.push(GfxEntry {
            name: name.into(),
            thumb: Some(gfx.flat_image(assets, num)),
            tex_w: FLAT_SIDE as i32,
            tex_h: FLAT_SIDE as i32,
        });
    }
    entries
}
