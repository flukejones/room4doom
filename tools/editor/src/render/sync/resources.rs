//! Resource-derived render state: decoded thing icons and the packed texture atlases.

use std::sync::Arc;

use editor_core::SectorKey;

use crate::app::session::Session;
use crate::level_editor::LevelEditorState;
use crate::render::cache::MapRender;
use crate::render::frame::thing_world_half_extent;
use crate::render::paged::next_revision;
use crate::render::scene::MapScene;
use crate::render::{atlas, fnv_fold};
use crate::{defaults, gfx};

/// Decode not-yet-cached thing icons; project `things.dsp` icon overrides the built-in sprite prefix, kinds with neither fall back to a colour square.
pub(super) fn ensure_thing_sprites(
    editor: &mut LevelEditorState,
    render: &mut MapRender,
    session: &mut Session,
) {
    if editor.map.is_none() || !session.ensure_assets() {
        return;
    }
    // Icons decoded from replaced resources are stale.
    if render.last_resource_generation != Some(session.resource_generation) {
        render.thing_sprites = None;
    }
    let Some(map) = &editor.map else { return };
    let wad = session.wad_data.as_ref().expect("ensured by ensure_assets");
    let palette = *session.assets.as_ref().expect("ensured above").palette();
    // Insert cache even for maps with no things so `refresh_atlases` can build wall/flat atlas.
    let cache = render.thing_sprites.get_or_insert_with(Default::default);

    let mut kinds: Vec<i32> = map.things.values().map(|t| t.kind).collect();
    kinds.sort_unstable();
    kinds.dedup();
    for &kind in &kinds {
        let project_icon = session.project.as_ref().and_then(|p| {
            p.things
                .iter()
                .find(|t| t.value == kind)
                .map(|t| t.icon)
                .filter(|icon| !icon.is_empty())
        });
        let prefix = defaults::DEFAULT_THINGS
            .iter()
            .find(|t| t.kind == kind)
            .map(|t| t.sprite)
            .unwrap_or("");
        let source = if let Some(icon) = &project_icon {
            gfx::SpriteSource::Patch(icon.as_str())
        } else if !prefix.is_empty() {
            gfx::SpriteSource::Prefix(prefix)
        } else {
            gfx::SpriteSource::None
        };
        gfx::ensure_thing_sprite(cache, wad, &palette, kind, source);
    }

    editor.thing_extents.clear();
    for &kind in &kinds {
        let fallback = defaults::thing_radius(kind);
        let extent = thing_world_half_extent(Some(cache), kind, fallback);
        editor.thing_extents.insert(kind, extent);
    }
}

/// Re-pack the atlases if the content key moved; true = wall spans must re-emit. A cache hit remaps tiles for `dirty_sectors` only (`None` = every sector, the load path).
pub(super) fn refresh_atlases(
    editor: &LevelEditorState,
    render: &mut MapRender,
    session: &mut Session,
    dirty_sectors: Option<&[SectorKey]>,
) -> bool {
    let Some(map) = &editor.map else {
        return false;
    };
    if !session.ensure_assets() {
        return false;
    }
    session.missing_resources = session.collect_missing_resources(map);
    let map_wad = session.texture_wad();
    let resource_generation = session.resource_generation;
    let (Some(assets), Some(sprites), Some(wad)) = (
        session.assets.as_mut(),
        render.thing_sprites.as_ref(),
        session.wad_data.as_ref(),
    ) else {
        return false;
    };
    assets.set_map_wad(&map_wad);
    let names = atlas::collect_wall_names(assets, map);
    assets.ensure_composed(&names, wad);
    let assets = &*assets;
    render.last_asset_gen = Some(assets.generation());
    render.last_resource_generation = Some(resource_generation);

    let key = fnv_fold(
        atlas::content_key(assets, map, sprites, &names),
        resource_generation,
    );
    if render.atlas_key == Some(key) {
        match dirty_sectors {
            Some(keys) => atlas::remap_sector_tiles_for(map, &mut render.atlas_maps, keys),
            None => atlas::remap_sector_tiles(map, &mut render.atlas_maps),
        }
        return false;
    }
    let (data, maps) = atlas::build(assets, map, sprites);
    let scene = MapScene::edit(&mut render.scene);
    scene.atlases = Some(Arc::new(data));
    scene.atlas_revision = next_revision();
    render.atlas_maps = maps;
    render.atlas_key = Some(key);
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::preferences::EditorPreferences;
    use crate::render::sync::tests::e1m1;

    /// A map with no things still packs the wall and flat atlases its 3D surfaces sample.
    #[test]
    fn map_without_things_still_textures_walls_and_floors() {
        let mut map = e1m1();
        map.things.retain(|_, _| false);

        let mut editor = LevelEditorState::new();
        editor.load_map(map, "E1M1");
        let mut render = MapRender::default();
        let mut session = Session::new(
            Some(test_utils::doom1_wad_path()),
            EditorPreferences::default(),
        );

        ensure_thing_sprites(&mut editor, &mut render, &mut session);
        assert!(render.thing_sprites.is_some(), "sprite cache inserted");

        refresh_atlases(&editor, &mut render, &mut session, None);
        assert!(
            render.scene.atlases.is_some(),
            "the scene carries the packed atlases"
        );
        assert!(
            !render.atlas_maps.wall_rects.is_empty(),
            "wall atlas built (walls texture in 3D)"
        );
        assert!(
            !render.atlas_maps.sector_tile.is_empty(),
            "flat tiles built (floors fill in 3D)"
        );
    }
}
