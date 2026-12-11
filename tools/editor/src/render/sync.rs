//! Reconcile editor damage into the paged [`MapScene`]: diff the last-synced map and rewrite only dirty sector/line/vertex/thing slots. Only map load and deliberate restyling rebuild the layers.

use std::collections::HashSet;
use std::mem;
use std::sync::Arc;

use bytemuck::{Pod, Zeroable as _};
use colorous::Gradient;
use editor_core::{
    Arena, ArenaKey, EditorMap, LineDef, LineKey, Name8, SectorKey, SideDef, Thing, ThingKey,
    VertKey,
};
use ui_common::appearance::CanvasColors;

use crate::app::session::Session;
use crate::level_editor::bvh::MeshBvh;
use crate::level_editor::selection::SelItem;
use crate::level_editor::state::{Damage, SectorFill};
use crate::level_editor::view::vert_pair;
use crate::level_editor::{LevelEditorState, thing_leaves};
use crate::light_anim::{self, SectorLight};
use crate::render::cache::{MapLinks, MapRender};
use crate::render::camera3d::Camera;
use crate::render::editor_camera::CameraMode;
use crate::render::frame::{
    self, FrameInput, SELECTED_SECTOR_ALPHA, WireKey, thing_world_half_extent,
};
use crate::render::frame3d::{SurfaceKey, line_wall_verts, sector_surface_verts};
use crate::render::paged::{PagedVec, next_revision};
use crate::render::scene::{
    FrameUniforms, LineInst, MapScene, MarkerInst, Sector3D, SectorAttr, ThingInst,
};
use crate::render::spans::SpanTable;
use crate::render::triangulate::{self, retriangulate_sectors};
use crate::render::{atlas, fnv_fold};
use crate::{defaults, gfx};

/// The work a reconcile must apply, derived purely from old-vs-new map state.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct ReconcilePlan {
    /// Sectors whose XY outline changed — re-triangulate, then re-emit.
    pub retri: Vec<SectorKey>,
    /// Sectors whose fill span re-emits (outline or floor/ceil height changed).
    pub respan_sectors: Vec<SectorKey>,
    /// Lines whose wall span re-emits.
    pub rewall: Vec<LineKey>,
    pub sectors_removed: Vec<SectorKey>,
    pub lines_removed: Vec<LineKey>,
    pub verts_removed: Vec<VertKey>,
    pub things_removed: Vec<ThingKey>,
    /// Keys new or edited since the snapshot; each needs instance or storage patches.
    pub lines_changed: Vec<LineKey>,
    pub verts_changed: Vec<VertKey>,
    pub things_changed: Vec<ThingKey>,
    pub sectors_changed: Vec<SectorKey>,
    /// The line set or its endpoints/sector assignments changed (edge map rebuild).
    pub lines_structural: bool,
    /// A sector's floor/ceil flat name changed (atlas gate).
    pub flats_changed: bool,
    /// A side's texture name changed (atlas gate).
    pub wall_tex_changed: bool,
    /// A thing's kind changed (sprite cache + atlas gate).
    pub thing_kinds_changed: bool,
}

/// Update the scene; return whether the light-effect set needs reconciliation.
pub(crate) fn apply_damage(
    editor: &mut LevelEditorState,
    render: &mut MapRender,
    session: &mut Session,
    colours: &CanvasColors,
    damage: Damage,
    pixel_ratio: f32,
) -> bool {
    match damage {
        Damage::None => return false,
        Damage::Overlay => {}
        // Grid-plane and DPI changes re-emit instance sizes through reconcile.
        Damage::View | Damage::Repaint
            if !instance_metrics_changed(editor, render, pixel_ratio) =>
        {
            regrid(editor, render, colours, pixel_ratio);
        }
        Damage::View | Damage::Repaint | Damage::Edited => {
            reconcile(editor, render, session, colours, pixel_ratio);
        }
        Damage::Restyle => {
            render.last_synced = None;
            reconcile(editor, render, session, colours, pixel_ratio);
        }
    }
    upload_edit_preview(editor, render, colours, pixel_ratio);
    // Pan/zoom must preserve flicker phases; only changes to light inputs rebuild the list.
    match damage {
        Damage::Edited => mem::take(&mut render.light_set_dirty),
        Damage::Restyle | Damage::Repaint => true,
        _ => false,
    }
}

/// Cached instances contain both world-space heights and physical-pixel sizes.
fn instance_metrics_changed(
    editor: &LevelEditorState,
    render: &MapRender,
    pixel_ratio: f32,
) -> bool {
    render.last_synced.is_some()
        && ((editor.camera.grid_z() - render.last_grid_z).abs() > f32::EPSILON
            || (pixel_ratio - render.last_pixel_ratio).abs() > f32::EPSILON)
}

/// Restyle the procedural grid for the current view without touching the layers.
pub(crate) fn regrid(
    editor: &LevelEditorState,
    render: &mut MapRender,
    colours: &CanvasColors,
    pixel_ratio: f32,
) {
    if editor.map.is_none() {
        return;
    }
    let style = frame::grid_style(
        colours,
        editor.grid,
        editor.camera.mode(),
        editor.sector_fill,
        pixel_ratio,
    );
    if render.scene.grid != style {
        MapScene::edit(&mut render.scene).grid = style;
    }
}

/// Diff map + selection against the last-synced snapshot and patch the scene; first sync = full build.
fn reconcile(
    editor: &mut LevelEditorState,
    render: &mut MapRender,
    session: &mut Session,
    colours: &CanvasColors,
    pixel_ratio: f32,
) {
    if editor.map.is_none() {
        render.last_synced = None;
        return;
    }
    if render.last_synced.is_none() {
        ensure_thing_sprites(editor, render, session);
        refresh_atlases(editor, render, session, None);
        full_sync(editor, render, session, colours, pixel_ratio);
        return;
    }
    let mut plan = plan_reconcile_with_links(
        render.last_synced.as_ref().expect("checked above"),
        editor.map.as_ref().expect("checked above"),
        &render.links,
    );
    // Resource replacement can restart asset counters while retaining every map record.
    let resources_changed = render.last_resource_generation != Some(session.resource_generation);
    // Texture names, kinds and asset generation gate atlas work.
    let atlas_dirty = plan.flats_changed
        || plan.wall_tex_changed
        || plan.thing_kinds_changed
        || assets_changed(render, session);
    let repacked = atlas_dirty && {
        if plan.thing_kinds_changed || resources_changed || render.thing_sprites.is_none() {
            ensure_thing_sprites(editor, render, session);
        }
        let dirty_sectors: Vec<SectorKey> = plan
            .sectors_changed
            .iter()
            .chain(&plan.sectors_removed)
            .copied()
            .collect();
        refresh_atlases(editor, render, session, Some(&dirty_sectors))
    };
    if repacked {
        // Every wall span bakes atlas rects; a repack moves them all.
        plan.rewall = editor
            .map
            .as_ref()
            .expect("checked above")
            .lines
            .keys()
            .collect();
    }
    let gradient = session.sector_gradient().gradient();
    apply_reconcile(
        editor,
        render,
        colours,
        gradient,
        pixel_ratio,
        &plan,
        repacked,
    );
}

/// Decode not-yet-cached thing icons; project `things.dsp` icon overrides the built-in sprite prefix, kinds with neither fall back to a colour square.
fn ensure_thing_sprites(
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
fn refresh_atlases(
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
    session.missing_resources = session.missing_resources(Some(map));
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

/// Build every layer from scratch (map load / restyle) and snapshot for future reconciles.
fn full_sync(
    editor: &mut LevelEditorState,
    render: &mut MapRender,
    session: &Session,
    colours: &CanvasColors,
    pixel_ratio: f32,
) {
    let Some(map) = &editor.map else {
        render.last_synced = None;
        return;
    };
    log::info!(
        "full map build: {} lines, {} sectors",
        map.lines.len(),
        map.sectors.len()
    );
    render.sector_tris = triangulate::build_sector_tris(map);
    render.vertex_floor_z = frame::build_vertex_floor_z(map);
    render.links = MapLinks::build(map);

    let highlighted = editor.highlighted_sectors();
    let skill = editor.skill_filter;
    let visible = move |t: &Thing| skill.allows(t.options);
    // Atlases and the overlay outlive a rebuild; every layer is replaced.
    let mut scene = MapScene {
        overlay_lines: Arc::clone(&render.scene.overlay_lines),
        overlay_markers: Arc::clone(&render.scene.overlay_markers),
        atlases: render.scene.atlases.clone(),
        atlas_revision: render.scene.atlas_revision,
        revision: next_revision(),
        ..MapScene::default()
    };
    let input = frame_input(
        editor,
        render,
        colours,
        session.sector_gradient().gradient(),
        pixel_ratio,
        &highlighted,
        &visible,
    );
    let (surface_slots, wire_slots) = frame::build_map_geometry(&input, &render.links, &mut scene);
    scene.brightness = PagedVec::from_vec(compute_brightness(
        map,
        editor.sector_fill,
        &render.light_anim,
    ));
    scene.grid = frame::grid_style(
        colours,
        editor.grid,
        editor.camera.mode(),
        editor.sector_fill,
        pixel_ratio,
    );
    // Picking reads the editor's handle; both share the surface pages.
    editor.surface_mesh = scene.surface.clone();
    render.scene = Arc::new(scene);
    render.surface_slots = surface_slots;
    render.wire_slots = wire_slots;
    editor.rebuild_bvh();
    if let Some(map) = &mut editor.map {
        let snapshot = render.last_synced.get_or_insert_with(EditorMap::default);
        sync_map_snapshot(snapshot, map);
    }
    render.last_selection = editor.selection.clone();
    render.last_highlighted = highlighted;
    render.last_grid_z = editor.camera.grid_z();
    render.last_fill = editor.sector_fill;
    render.last_pixel_ratio = pixel_ratio;
    render.last_resource_generation = Some(session.resource_generation);
    render.last_asset_gen = session.assets.as_ref().map(|assets| assets.generation());
    render.light_set_dirty = true;
}

/// Frame inputs over the editor and its render caches; the caller has checked a map is loaded.
fn frame_input<'a>(
    editor: &'a LevelEditorState,
    render: &'a MapRender,
    colours: &'a CanvasColors,
    gradient: Gradient,
    pixel_ratio: f32,
    highlighted: &'a [SectorKey],
    thing_visible: &'a dyn Fn(&Thing) -> bool,
) -> FrameInput<'a> {
    FrameInput {
        map: editor.map.as_ref().expect("checked by caller"),
        tris: &render.sector_tris,
        pixel_ratio,
        colours,
        selection: &editor.selection,
        fill: editor.sector_fill,
        selected_sectors: highlighted,
        thing_visible,
        thing_extents: &editor.thing_extents,
        thing_colors: &editor.thing_colors,
        atlas: &render.atlas_maps,
        thing_radius: &defaults::thing_radius,
        sector_gradient: gradient,
        highlight_unenclosed: editor.highlight_unenclosed,
        grid_z: editor.camera.grid_z(),
        vert_z: &render.vertex_floor_z,
    }
}

/// Per-sector-slot brightness scalar (0..1), applying active light effects.
fn compute_brightness(map: &EditorMap, fill: SectorFill, light_anim: &[SectorLight]) -> Vec<f32> {
    let mut brightness = vec![0.0f32; map.sectors.slot_count()];
    for (key, s) in map.sectors.iter() {
        brightness[key.slot() as usize] = brightness_of(s.light_level);
    }
    if fill == SectorFill::Texture {
        for light in light_anim {
            if let Some(b) = brightness.get_mut(light.sector.slot() as usize) {
                *b = brightness_of(light.current);
            }
        }
    }
    brightness
}

/// A 0–255 light level as a 0..1 shader brightness.
#[expect(
    clippy::cast_precision_loss,
    reason = "light levels clamp to 0..=255, exact in f32"
)]
fn brightness_of(level: i32) -> f32 {
    level.clamp(0, 255) as f32 / 255.0
}

fn sync_map_snapshot(snapshot: &mut EditorMap, map: &mut EditorMap) {
    snapshot.vertices.sync_snapshot_from(&mut map.vertices);
    snapshot.lines.sync_snapshot_from(&mut map.lines);
    snapshot.sectors.sync_snapshot_from(&mut map.sectors);
    snapshot.things.sync_snapshot_from(&mut map.things);
    snapshot.required_wads.clone_from(&map.required_wads);
}

/// Resource set or asset edits moved since the atlases were packed.
pub(crate) fn assets_changed(render: &MapRender, session: &Session) -> bool {
    render.last_resource_generation != Some(session.resource_generation)
        || session.assets.as_ref().map(|a| a.generation()) != render.last_asset_gen
}

/// Derive the dirty sets from a keyed diff; `atlas_repacked` re-emits every wall span (rects moved).
#[expect(
    clippy::too_many_lines,
    reason = "keep the complete dispatch or geometry pass together without changing its established ordering"
)]
fn plan_reconcile_with_links(old: &EditorMap, new: &EditorMap, links: &MapLinks) -> ReconcilePlan {
    fn sorted<K: Ord>(set: HashSet<K>) -> Vec<K> {
        let mut v: Vec<K> = set.into_iter().collect();
        v.sort_unstable();
        v
    }

    let (verts_changed, verts_removed) = diff_arena(&old.vertices, &new.vertices);
    let (lines_changed, lines_removed) = diff_arena(&old.lines, &new.lines);
    let (sectors_changed, sectors_removed) = diff_arena(&old.sectors, &new.sectors);
    let (things_changed, things_removed) = diff_arena(&old.things, &new.things);

    let dirty_verts: HashSet<VertKey> = verts_changed
        .iter()
        .chain(&verts_removed)
        .copied()
        .collect();

    let mut rewall: HashSet<LineKey> = lines_changed.iter().copied().collect();
    let mut retri: HashSet<SectorKey> = HashSet::new();
    let mut lines_structural = !lines_removed.is_empty();

    for &k in &lines_changed {
        let n = &new.lines[k];
        match old.lines.get(k) {
            None => {
                lines_structural = true;
                retri.extend(line_sectors(n));
            }
            Some(o) => {
                if line_structural(o, n) {
                    lines_structural = true;
                    retri.extend(line_sectors(o));
                    retri.extend(line_sectors(n));
                }
            }
        }
    }
    for &k in &lines_removed {
        retri.extend(line_sectors(&old.lines[k]));
    }

    // A moved vertex shifts every touching line's walls and both bordering fills.
    if !dirty_verts.is_empty() {
        for vertex in verts_changed.iter().chain(&verts_removed) {
            for &key in links.vertices.get(vertex).into_iter().flatten() {
                if let Some(line) = new
                    .lines
                    .get(key)
                    .filter(|line| dirty_verts.contains(&line.v1) || dirty_verts.contains(&line.v2))
                {
                    rewall.insert(key);
                    retri.extend(line_sectors(line));
                }
            }
        }
    }

    // New sectors need a fresh tris-cache entry even with no line churn.
    for &s in &sectors_changed {
        if !old.sectors.contains(s) {
            retri.insert(s);
        }
    }
    retri.retain(|&s| new.sectors.contains(s));

    // Height changes re-emit the fill at the new Z and every border line's walls.
    let mut respan: HashSet<SectorKey> = retri.clone();
    let mut height_changed = Vec::new();
    for &s in &sectors_changed {
        let n = &new.sectors[s];
        let same_heights = old
            .sectors
            .get(s)
            .is_some_and(|o| o.floor_height == n.floor_height && o.ceil_height == n.ceil_height);
        if !same_heights {
            respan.insert(s);
            height_changed.push(s);
        }
    }
    if !height_changed.is_empty() {
        for sector in &height_changed {
            for &key in links.sectors.get(sector).into_iter().flatten() {
                if new.lines.contains(key) {
                    rewall.insert(key);
                }
            }
        }
    }

    let flats_changed = !sectors_removed.is_empty()
        || sectors_changed.iter().any(|&s| {
            let n = &new.sectors[s];
            old.sectors
                .get(s)
                .is_none_or(|o| o.floor_flat != n.floor_flat || o.ceil_flat != n.ceil_flat)
        });
    let wall_tex_changed = !lines_removed.is_empty()
        || lines_changed.iter().any(|&k| {
            let n = &new.lines[k];
            old.lines.get(k).is_none_or(|o| {
                side_tex(&o.front) != side_tex(&n.front)
                    || o.back.as_ref().map(side_tex) != n.back.as_ref().map(side_tex)
            })
        });
    let thing_kinds_changed = !things_removed.is_empty()
        || things_changed.iter().any(|&k| {
            let n = &new.things[k];
            old.things.get(k).is_none_or(|o| o.kind != n.kind)
        });

    ReconcilePlan {
        retri: sorted(retri),
        respan_sectors: sorted(respan),
        rewall: sorted(rewall),
        sectors_removed,
        lines_removed,
        verts_removed,
        things_removed,
        lines_changed,
        verts_changed,
        things_changed,
        sectors_changed,
        lines_structural,
        flats_changed,
        wall_tex_changed,
        thing_kinds_changed,
    }
}

/// Keys new or edited, and keys removed, between two arenas.
fn diff_arena<K: ArenaKey + Ord, T: PartialEq>(
    old: &Arena<K, T>,
    new: &Arena<K, T>,
) -> (Vec<K>, Vec<K>) {
    if let Some(slots) = new.changed_slots_since(old) {
        let mut changed = Vec::new();
        let mut removed = Vec::new();
        for &slot in slots {
            let before = old.key_at_slot(slot);
            let after = new.key_at_slot(slot);
            if before != after {
                removed.extend(before);
                changed.extend(after);
            } else if let Some(key) = after
                && old.get(key) != new.get(key)
            {
                changed.push(key);
            }
        }
        changed.sort_unstable();
        removed.sort_unstable();
        return (changed, removed);
    }
    let changed = new
        .iter()
        .filter(|&(k, v)| old.get(k) != Some(v))
        .map(|(k, _)| k)
        .collect();
    let removed = old.keys().filter(|&k| !new.contains(k)).collect();
    (changed, removed)
}

/// A line change that can alter sector outlines (not just wall appearance).
fn line_structural(a: &LineDef, b: &LineDef) -> bool {
    a.v1 != b.v1
        || a.v2 != b.v2
        || a.front.sector != b.front.sector
        || a.back.as_ref().and_then(|s| s.sector) != b.back.as_ref().and_then(|s| s.sector)
        || a.back.is_some() != b.back.is_some()
}

fn line_sectors(l: &LineDef) -> impl Iterator<Item = SectorKey> {
    l.sides().filter_map(|s| s.sector)
}

fn side_tex(s: &SideDef) -> (Name8, Name8, Name8) {
    (s.top_tex, s.middle_tex, s.bottom_tex)
}

#[cfg(test)]
pub(crate) fn plan_reconcile(old: &EditorMap, new: &EditorMap) -> ReconcilePlan {
    plan_reconcile_with_links(old, new, &MapLinks::build(old))
}

/// Re-triangulate dirty sectors, rewrite spans + slots, storage, wire, BVH, then snapshot.
#[expect(
    clippy::too_many_lines,
    reason = "keep the complete dispatch or geometry pass together without changing its established ordering"
)]
fn apply_reconcile(
    editor: &mut LevelEditorState,
    render: &mut MapRender,
    colours: &CanvasColors,
    gradient: Gradient,
    pixel_ratio: f32,
    plan: &ReconcilePlan,
    atlas_repacked: bool,
) {
    fn live_sorted<K: ArenaKey + Ord>(set: HashSet<K>, live: impl Fn(K) -> bool) -> Vec<K> {
        let mut v: Vec<K> = set.into_iter().filter(|&k| live(k)).collect();
        v.sort_unstable();
        v
    }

    let highlighted = editor.highlighted_sectors();
    let skill = editor.skill_filter;
    let LevelEditorState {
        map,
        surface_mesh,
        thing_extents,
        thing_colors,
        selection,
        camera,
        grid,
        sector_fill,
        highlight_unenclosed,
        bvh,
        edge_lines,
        snap_index,
        ..
    } = editor;
    let Some(map) = map.as_mut() else { return };
    let MapRender {
        scene,
        sector_tris,
        atlas_maps,
        vertex_floor_z,
        surface_slots,
        wire_slots,
        last_synced,
        last_selection,
        last_highlighted,
        last_grid_z,
        last_fill,
        last_pixel_ratio,
        light_anim,
        light_set_dirty,
        links,
        ..
    } = render;

    retriangulate_sectors(map, &plan.retri, sector_tris);
    for s in &plan.sectors_removed {
        sector_tris.sector.remove(s);
    }
    // Wireframe marker Z only: rebuild when its inputs move or when entering wireframe fill.
    let wire_z_dirty = !plan.verts_changed.is_empty()
        || !plan.verts_removed.is_empty()
        || !plan.rewall.is_empty()
        || plan.lines_structural
        || !plan.respan_sectors.is_empty();
    // Snap buckets hold positions; any vertex/line change invalidates them.
    if !plan.verts_changed.is_empty()
        || !plan.verts_removed.is_empty()
        || !plan.lines_changed.is_empty()
        || !plan.lines_removed.is_empty()
    {
        *snap_index = None;
    }
    if *sector_fill == SectorFill::None && (wire_z_dirty || *last_fill != SectorFill::None) {
        *vertex_floor_z = frame::build_vertex_floor_z(map);
    }
    // Fill transitions count: the light list is built only in Texture fill.
    *light_set_dirty |= !plan.sectors_changed.is_empty()
        || !plan.sectors_removed.is_empty()
        || !plan.lines_changed.is_empty()
        || !plan.lines_removed.is_empty()
        || *sector_fill != *last_fill;

    let old = last_synced
        .as_ref()
        .expect("reconcile diffed this snapshot");
    // Wireframe marker Z and posts follow these; resolved before `links` moves to the edited map.
    let wire_verts = if *sector_fill == SectorFill::None {
        wire_z_verts(plan, map, old, links)
    } else {
        HashSet::new()
    };
    links.update(old, map, &plan.lines_changed, &plan.lines_removed);

    let visible = move |t: &Thing| skill.allows(t.options);
    let input = FrameInput {
        map,
        tris: sector_tris,
        pixel_ratio,
        colours,
        selection,
        fill: *sector_fill,
        selected_sectors: &highlighted,
        thing_visible: &visible,
        thing_extents,
        thing_colors,
        atlas: atlas_maps,
        thing_radius: &defaults::thing_radius,
        sector_gradient: gradient,
        highlight_unenclosed: *highlight_unenclosed,
        grid_z: camera.grid_z(),
        vert_z: vertex_floor_z,
    };

    // Surface spans: free removed, rewrite dirty; overflow relocates to the tail.
    let used_before = surface_slots.used;
    for &s in &plan.sectors_removed {
        surface_slots.free(surface_mesh, SurfaceKey::Sector(s));
    }
    for &l in &plan.lines_removed {
        surface_slots.free(surface_mesh, SurfaceKey::Line(l));
    }
    for &s in &plan.respan_sectors {
        let verts = sector_surface_verts(map, sector_tris, s);
        surface_slots.update(surface_mesh, SurfaceKey::Sector(s), verts);
    }
    for &l in &plan.rewall {
        let verts = line_wall_verts(map, l, &atlas_maps.wall_rects);
        surface_slots.update(surface_mesh, SurfaceKey::Line(l), verts);
    }
    let surface_dirty = !plan.sectors_removed.is_empty()
        || !plan.lines_removed.is_empty()
        || !plan.respan_sectors.is_empty()
        || !plan.rewall.is_empty();

    // Line instances derive from vertex positions + heights → follow `rewall`, not the record diff.
    let mut lines_to_patch: HashSet<LineKey> = plan.rewall.iter().copied().collect();
    let mut verts_to_patch: HashSet<VertKey> = plan.verts_changed.iter().copied().collect();
    verts_to_patch.extend(&wire_verts);
    let mut things_to_patch: HashSet<ThingKey> = plan.things_changed.iter().copied().collect();
    let mut sectors_to_patch: HashSet<SectorKey> = plan.sectors_changed.iter().copied().collect();
    if atlas_repacked {
        // Tile origins, sprite UVs and sprite extents may change without editing the map.
        things_to_patch.extend(map.things.keys());
        sectors_to_patch.extend(map.sectors.keys());
    }
    let selection_changed = *last_selection != *selection;
    let mut selected_lines: Vec<LineKey> = Vec::new();
    if selection_changed {
        let old_items: HashSet<SelItem> = last_selection.items().iter().copied().collect();
        let new_items: HashSet<SelItem> = selection.items().iter().copied().collect();
        for item in old_items.symmetric_difference(&new_items) {
            match *item {
                SelItem::Line(k) => {
                    lines_to_patch.insert(k);
                    selected_lines.push(k);
                }
                SelItem::Vertex(k) => {
                    verts_to_patch.insert(k);
                }
                SelItem::Thing(k) => {
                    things_to_patch.insert(k);
                }
                SelItem::Sector(k) => {
                    sectors_to_patch.insert(k);
                }
            }
        }
    }
    let highlights_changed = *last_highlighted != highlighted;
    if highlights_changed {
        let old_tint: HashSet<SectorKey> = last_highlighted.iter().copied().collect();
        let new_tint: HashSet<SectorKey> = highlighted.iter().copied().collect();
        sectors_to_patch.extend(old_tint.symmetric_difference(&new_tint));
    }
    let lines_to_patch = live_sorted(lines_to_patch, |k| map.lines.contains(k));
    let verts_to_patch = live_sorted(verts_to_patch, |k| map.vertices.contains(k));
    let things_to_patch = live_sorted(things_to_patch, |k| map.things.contains(k));
    let sectors_to_patch = live_sorted(sectors_to_patch, |k| map.sectors.contains(k));

    // Grid-plane, fill-mode, and DPI changes reshape every instance: re-emit the layers.
    let ratio_changed = (pixel_ratio - *last_pixel_ratio).abs() > f32::EPSILON;
    let view_changed = *sector_fill != *last_fill
        || (camera.grid_z() - *last_grid_z).abs() > f32::EPSILON
        || ratio_changed;

    // Wire spans: touched lines' outlines and their endpoints' posts; entering None fill or a DPI change lays out afresh.
    let wire_live = *sector_fill == SectorFill::None;
    let wire_rebuild = wire_live && (*last_fill != SectorFill::None || ratio_changed);
    let wire_clear = !wire_live && *last_fill == SectorFill::None;
    let (wire_lines, wire_posts) = if wire_live && !wire_rebuild {
        let mut posts = wire_verts;
        posts.extend(&plan.verts_removed);
        for line in selected_lines.iter().filter_map(|&l| map.lines.get(l)) {
            posts.insert(line.v1);
            posts.insert(line.v2);
        }
        let mut posts: Vec<VertKey> = posts.into_iter().collect();
        posts.sort_unstable();
        let lines: HashSet<LineKey> = plan.rewall.iter().chain(&selected_lines).copied().collect();
        (live_sorted(lines, |k| map.lines.contains(k)), posts)
    } else {
        (Vec::new(), Vec::new())
    };
    let wire_dirty = wire_rebuild
        || wire_clear
        || (wire_live
            && !(wire_lines.is_empty() && wire_posts.is_empty() && plan.lines_removed.is_empty()));
    let grid_style = frame::grid_style(colours, *grid, camera.mode(), *sector_fill, pixel_ratio);

    let instances_dirty = view_changed
        || !plan.lines_removed.is_empty()
        || !plan.verts_removed.is_empty()
        || !plan.things_removed.is_empty()
        || !lines_to_patch.is_empty()
        || !verts_to_patch.is_empty()
        || !things_to_patch.is_empty();
    let sectors_dirty = !plan.sectors_removed.is_empty() || !sectors_to_patch.is_empty();
    if surface_dirty || instances_dirty || sectors_dirty || wire_dirty || scene.grid != grid_style {
        let scene = MapScene::edit(scene);
        if surface_dirty {
            scene.surface = surface_mesh.clone();
        }
        if view_changed {
            let (lines, normals) = frame::build_line_instances(&input);
            scene.lines = PagedVec::from_vec(lines);
            scene.normals = PagedVec::from_vec(normals);
            scene.verts = PagedVec::from_vec(frame::build_vert_instances(&input));
            scene.things = PagedVec::from_vec(frame::build_thing_instances(&input));
        } else {
            // Instance slots: tombstone removed, rewrite the rest.
            for l in &plan.lines_removed {
                put(&mut scene.lines, l.slot(), LineInst::default());
                put(&mut scene.normals, l.slot(), LineInst::default());
            }
            for v in &plan.verts_removed {
                put(&mut scene.verts, v.slot(), MarkerInst::default());
            }
            for t in &plan.things_removed {
                put(&mut scene.things, t.slot(), ThingInst::default());
            }
            for &l in &lines_to_patch {
                let (seg, normal) = frame::line_instances(&input, l);
                put(&mut scene.lines, l.slot(), seg);
                put(&mut scene.normals, l.slot(), normal);
            }
            for &v in &verts_to_patch {
                put(&mut scene.verts, v.slot(), frame::vert_instance(&input, v));
            }
            for &t in &things_to_patch {
                put(
                    &mut scene.things,
                    t.slot(),
                    frame::thing_instance(&input, t),
                );
            }
        }

        // Sector storage by slot; removed slots read zero.
        for s in &plan.sectors_removed {
            put(&mut scene.sector_attr, s.slot(), SectorAttr::zeroed());
            put(&mut scene.sector_3d, s.slot(), Sector3D::zeroed());
        }
        for &s in &sectors_to_patch {
            put(
                &mut scene.sector_attr,
                s.slot(),
                frame::sector_attr(&input, s),
            );
            put(&mut scene.sector_3d, s.slot(), frame::sector_3d(&input, s));
        }
        for &s in plan.sectors_removed.iter().chain(&sectors_to_patch) {
            let value = sector_brightness(map, s, *sector_fill, light_anim);
            put(&mut scene.brightness, s.slot(), value);
        }

        if wire_rebuild {
            (scene.wire, *wire_slots) = frame::build_wire(&input, links);
        } else if wire_clear {
            scene.wire = PagedVec::new();
            *wire_slots = SpanTable::default();
        } else if wire_live {
            for &l in &plan.lines_removed {
                wire_slots.free(&mut scene.wire, WireKey::Line(l));
            }
            for &l in &wire_lines {
                let outlines = frame::wire_outlines(&input, l);
                wire_slots.update(&mut scene.wire, WireKey::Line(l), outlines);
            }
            for &v in &wire_posts {
                if map.vertices.contains(v) {
                    let posts = frame::wire_posts(&input, links, v);
                    wire_slots.update(&mut scene.wire, WireKey::Post(v), posts);
                } else {
                    wire_slots.free(&mut scene.wire, WireKey::Post(v));
                }
            }
        }
        scene.grid = grid_style;
    }

    // BVH: refit for value edits; leaf-set checks only when things or the mesh length moved.
    let things_dirty =
        atlas_repacked || !plan.things_changed.is_empty() || !plan.things_removed.is_empty();
    if things_dirty || surface_slots.used != used_before {
        let things = thing_leaves(map, thing_extents);
        if bvh.covers(surface_mesh, &things) {
            bvh.refit(surface_mesh, &things);
        } else {
            *bvh = MeshBvh::build(surface_mesh, &things);
        }
    } else if surface_dirty {
        // Thing payloads are still valid; refresh triangle bounds only.
        bvh.refit(surface_mesh, &[]);
    }
    if plan.lines_structural {
        // Drop stale pairs (keyed by OLD endpoints) before inserting the new ones.
        let mut orphaned: HashSet<(VertKey, VertKey)> = HashSet::new();
        for &k in plan.lines_removed.iter().chain(&plan.lines_changed) {
            if let Some(l) = old.lines.get(k) {
                let pair = vert_pair(l.v1, l.v2);
                if edge_lines.get(&pair) == Some(&k) {
                    edge_lines.remove(&pair);
                    orphaned.insert(pair);
                }
            }
        }
        for &k in &plan.lines_changed {
            if let Some(l) = map.lines.get(k) {
                let pair = vert_pair(l.v1, l.v2);
                edge_lines.insert(pair, k);
                orphaned.remove(&pair);
            }
        }
        // A surviving coincident twin (imported maps allow duplicates) re-registers its pair.
        for key in plan.lines_removed.iter().chain(&plan.lines_changed) {
            let Some(line) = old.lines.get(*key) else {
                continue;
            };
            let pair = vert_pair(line.v1, line.v2);
            if !orphaned.remove(&pair) {
                continue;
            }
            let twin = links
                .vertices
                .get(&pair.0)
                .into_iter()
                .flatten()
                .copied()
                .filter(|&key| {
                    map.lines
                        .get(key)
                        .is_some_and(|line| vert_pair(line.v1, line.v2) == pair)
                })
                .max();
            if let Some(key) = twin {
                edge_lines.insert(pair, key);
            }
        }
    }

    let snapshot = last_synced
        .as_mut()
        .expect("reconcile diffed this snapshot");
    sync_map_snapshot(snapshot, map);
    if selection_changed {
        *last_selection = selection.clone();
    }
    if highlights_changed {
        last_highlighted.clone_from(&highlighted);
    }
    *last_grid_z = camera.grid_z();
    *last_fill = *sector_fill;
    *last_pixel_ratio = pixel_ratio;
}

/// Vertices whose wireframe floor Z and posts can move under `plan`: endpoints of rewall lines before and after the edit, plus endpoints of removed lines and removed sectors' border lines (resolved via the pre-edit map and `links` before its update).
fn wire_z_verts(
    plan: &ReconcilePlan,
    map: &EditorMap,
    old: &EditorMap,
    links: &MapLinks,
) -> HashSet<VertKey> {
    let mut verts: HashSet<VertKey> = HashSet::new();
    for &l in &plan.rewall {
        for line in [map.lines.get(l), old.lines.get(l)].into_iter().flatten() {
            verts.insert(line.v1);
            verts.insert(line.v2);
        }
    }
    for &l in &plan.lines_removed {
        if let Some(line) = old.lines.get(l) {
            verts.insert(line.v1);
            verts.insert(line.v2);
        }
    }
    for sector in &plan.sectors_removed {
        for &key in links.sectors.get(sector).into_iter().flatten() {
            if let Some(line) = old.lines.get(key) {
                verts.insert(line.v1);
                verts.insert(line.v2);
            }
        }
    }
    verts
}

/// Write one slot, growing the layer with zeroed records when the slot is new.
fn put<T: Pod>(layer: &mut PagedVec<T>, slot: u32, value: T) {
    let slot = slot as usize;
    if slot >= layer.len() {
        layer.resize(slot + 1, T::zeroed());
    }
    layer.set(slot, value);
}

/// One sector slot's brightness scalar; a removed sector reads 0. Active effects win in Texture fill.
fn sector_brightness(
    map: &EditorMap,
    key: SectorKey,
    fill: SectorFill,
    light_anim: &[SectorLight],
) -> f32 {
    if fill == SectorFill::Texture
        && let Some(light) = light_anim.iter().find(|l| l.sector == key)
    {
        return brightness_of(light.current);
    }
    map.sectors
        .get(key)
        .map_or(0.0, |s| brightness_of(s.light_level))
}

/// Publish the edit preview + transform handles as the scene overlay.
fn upload_edit_preview(
    editor: &LevelEditorState,
    render: &mut MapRender,
    colours: &CanvasColors,
    pixel_ratio: f32,
) {
    let z = editor.camera.grid_z();
    let mut lines = Vec::new();
    let mut markers = Vec::new();
    frame::build_preview(
        &mut lines,
        &mut markers,
        &editor.overlay,
        colours,
        pixel_ratio,
        z,
    );
    if let Some(h) = editor.transform_handles() {
        frame::push_handles(&mut lines, &mut markers, &h, colours, pixel_ratio, z);
    }
    render.set_overlay(lines, markers);
}

/// Per-frame canvas uniforms for the editor's current view.
pub(crate) fn frame_uniforms(editor: &LevelEditorState, colours: &CanvasColors) -> FrameUniforms {
    let [r, g, b, _] = colours.selected;
    FrameUniforms {
        camera: editor.render_camera(),
        viewport: editor.camera.viewport(),
        grid_z: editor.camera.grid_z(),
        clear: colours.back,
        selected: [r, g, b, SELECTED_SECTOR_ALPHA],
        fill: editor.sector_fill,
        grid_on_top: editor.editing_active(),
        overlays_visible: editor.overlays_visible,
    }
}

/// The synced scene re-coloured with `colours` at pixel ratio 1 for a top-down image, without the overlay; `None` before the first sync.
pub(crate) fn export_scene(
    editor: &LevelEditorState,
    render: &MapRender,
    colours: &CanvasColors,
    gradient: Gradient,
) -> Option<MapScene> {
    if editor.map.is_none() || render.last_synced.is_none() {
        return None;
    }
    let highlighted = editor.highlighted_sectors();
    let skill = editor.skill_filter;
    let visible = move |t: &Thing| skill.allows(t.options);
    let input = frame_input(
        editor,
        render,
        colours,
        gradient,
        1.0,
        &highlighted,
        &visible,
    );
    let (lines, normals) = frame::build_line_instances(&input);
    let wire = if editor.sector_fill == SectorFill::None {
        frame::build_wire(&input, &render.links).0
    } else {
        PagedVec::new()
    };
    Some(MapScene {
        wire,
        lines: PagedVec::from_vec(lines),
        normals: PagedVec::from_vec(normals),
        verts: PagedVec::from_vec(frame::build_vert_instances(&input)),
        things: PagedVec::from_vec(frame::build_thing_instances(&input)),
        overlay_lines: Arc::default(),
        overlay_markers: Arc::default(),
        grid: frame::grid_style(
            colours,
            editor.grid,
            CameraMode::TopDown,
            editor.sector_fill,
            1.0,
        ),
        revision: next_revision(),
        ..MapScene::clone(&render.scene)
    })
}

/// Top-down ortho camera for PNG export / headless render (width follows aspect).
pub(crate) fn export_camera(centre: [f32; 2], scale: f32, h: f32) -> Camera {
    let mut cam = Camera::default();
    cam.look_down_at([centre[0], centre[1], 0.0]);
    cam.set_ortho_height(h / scale.max(1e-6));
    cam
}

/// Reconcile light effects and report whether animation runs; `enabled` is the caller's gate (preference, BSP replay). Camera changes keep phases.
pub(crate) fn refresh_light_anim(
    editor: &LevelEditorState,
    render: &mut MapRender,
    enabled: bool,
    set_may_change: bool,
) -> bool {
    if set_may_change {
        let next = match (&editor.map, editor.sector_fill) {
            (Some(map), SectorFill::Texture) => light_anim::build(map),
            _ => Vec::new(),
        };
        let same_set = next.len() == render.light_anim.len()
            && next
                .iter()
                .zip(&render.light_anim)
                .all(|(a, b)| a.sector == b.sector);
        if !same_set {
            // Keys of deleted sectors may be reused; revert only live slots leaving the set.
            revert_lights(editor, render, &next);
            render.light_anim = next;
        }
    }
    if enabled && lights_animate(editor, render) {
        true
    } else {
        stop_light_anim(editor, render);
        false
    }
}

/// Restore authored brightness on live animated slots absent from `keep`.
fn revert_lights(editor: &LevelEditorState, render: &mut MapRender, keep: &[SectorLight]) {
    let Some(map) = &editor.map else { return };
    let reverts: Vec<(u32, f32)> = render
        .light_anim
        .iter()
        .filter(|light| {
            map.sectors.contains(light.sector) && !keep.iter().any(|k| k.sector == light.sector)
        })
        .map(|light| {
            let value = sector_brightness(map, light.sector, editor.sector_fill, &[]);
            (light.sector.slot(), value)
        })
        .collect();
    if reverts.is_empty() {
        return;
    }
    let scene = MapScene::edit(&mut render.scene);
    for (slot, value) in reverts {
        put(&mut scene.brightness, slot, value);
    }
}

/// Effects animate only over a loaded map's textured fill.
fn lights_animate(editor: &LevelEditorState, render: &MapRender) -> bool {
    editor.map.is_some()
        && editor.sector_fill == SectorFill::Texture
        && !render.light_anim.is_empty()
}

/// Revert animated slots to authored brightness and clear the active effects.
fn stop_light_anim(editor: &LevelEditorState, render: &mut MapRender) {
    revert_lights(editor, render, &[]);
    render.light_anim.clear();
}

/// Advance the light effects one tic; false once nothing animates.
pub(crate) fn light_tic(editor: &LevelEditorState, render: &mut MapRender) -> bool {
    if !lights_animate(editor, render) {
        stop_light_anim(editor, render);
        return false;
    }
    light_anim::tic(&mut render.light_anim);
    let MapRender {
        scene,
        light_anim,
        ..
    } = render;
    let scene = MapScene::edit(scene);
    for light in light_anim.iter() {
        put(
            &mut scene.brightness,
            light.sector.slot(),
            brightness_of(light.current),
        );
    }
    true
}

#[cfg(test)]
mod tests {
    use std::hint::black_box;
    use std::time::{Instant, SystemTime, UNIX_EPOCH};
    use std::{env, fs, process};

    use bytemuck::bytes_of;
    use editor_core::geom::split_line_at;
    use editor_core::move_vertices;
    use wad::write::save_pwad;
    use wad::{Lump, WadData};

    use super::*;
    use crate::app::preferences::EditorPreferences;
    use crate::level_editor::default_sector;
    use crate::render::pipeline::render_offscreen;
    use crate::undo::{EditAction, UndoStack};

    /// A colour no theme or map element uses, so its pixels identify the probed layer.
    const PROBE: [u8; 4] = [0xff, 0x00, 0xff, 0xff];

    fn e1m1() -> EditorMap {
        let wad = WadData::new(&test_utils::doom1_wad_path());
        editor_core::import_wad_map(&wad, "E1M1").expect("E1M1 imports")
    }

    fn session(iwad: bool) -> Session {
        Session::new(
            iwad.then(test_utils::doom1_wad_path),
            EditorPreferences::default(),
        )
    }

    /// The editor's current frame of `render`'s scene, rendered square at `size` physical px.
    fn draw(
        editor: &LevelEditorState,
        render: &MapRender,
        colours: &CanvasColors,
        size: u32,
    ) -> Vec<u8> {
        render_offscreen(
            &render.scene,
            &frame_uniforms(editor, colours),
            [size, size],
        )
        .expect("the map renders offscreen")
    }

    fn is_probe(pixel: &[u8; 4]) -> bool {
        pixel[0] > 240 && pixel[1] < 10 && pixel[2] > 240
    }

    fn probe_pixels(bytes: &[u8]) -> usize {
        bytes
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|pixel| is_probe(pixel))
            .count()
    }

    /// Drawn wire records, order-free: incremental and full layouts differ, their records must not.
    fn live_wire(wire: &PagedVec<LineInst>) -> Vec<Vec<u8>> {
        let blank = LineInst::default();
        let mut live: Vec<Vec<u8>> = wire
            .iter()
            .filter(|inst| bytes_of(*inst) != bytes_of(&blank))
            .map(|inst| bytes_of(inst).to_vec())
            .collect();
        live.sort_unstable();
        live
    }

    /// Reconcile `edit` and compare the wire against a full build of the edited map.
    fn assert_wire_matches_full_build(
        editor: &mut LevelEditorState,
        render: &mut MapRender,
        session: &mut Session,
        edit: &str,
    ) {
        let colours = CanvasColors::PRINT;
        apply_damage(editor, render, session, &colours, Damage::Edited, 1.0);
        let highlighted = editor.highlighted_sectors();
        let input = frame_input(
            editor,
            render,
            &colours,
            session.sector_gradient().gradient(),
            1.0,
            &highlighted,
            &|_| true,
        );
        let full = live_wire(&frame::build_wire(&input, &MapLinks::build(input.map)).0);
        let incremental = live_wire(&render.scene.wire);
        assert!(
            incremental == full,
            "after {edit}: {} live records incrementally, {} from a full build",
            incremental.len(),
            full.len()
        );
    }

    #[test]
    fn tracked_reconciliation_matches_full_diffs_across_edits_and_undo() {
        fn check(snapshot: &mut EditorMap, map: &mut EditorMap, links: &mut MapLinks) {
            let plan = plan_reconcile_with_links(snapshot, map, links);
            // Independent copies discard mutation logs and rebuild incidence.
            let expected = plan_reconcile(&snapshot.clone(), &map.clone());
            assert_eq!(plan, expected);
            links.update(snapshot, map, &plan.lines_changed, &plan.lines_removed);
            sync_map_snapshot(snapshot, map);
            assert_eq!(snapshot, map);
        }

        let mut map = e1m1();
        let mut snapshot = EditorMap::default();
        sync_map_snapshot(&mut snapshot, &mut map);
        let mut links = MapLinks::build(&snapshot);
        let mut undo = UndoStack::new();
        let line = map.lines.keys().next().unwrap();
        let vertex = map.lines[line].v1;
        let sector = map.sectors.keys().next().unwrap();
        let thing = map.things.keys().next().unwrap();

        undo.record(EditAction::MoveSelection, &map);
        map.vertices[vertex].x += 8.;
        map.sectors[sector].floor_height += 8;
        check(&mut snapshot, &mut map, &mut links);

        undo.record(EditAction::SplitLines, &map);
        let edge = map.lines[line];
        let a = map.vertices[edge.v1];
        let b = map.vertices[edge.v2];
        split_line_at(
            &mut map,
            line,
            [f32::midpoint(a.x, b.x), f32::midpoint(a.y, b.y)],
        );
        check(&mut snapshot, &mut map, &mut links);

        undo.record(EditAction::DeleteSelection, &map);
        let mut replacement = map.things.remove(thing).unwrap();
        replacement.kind = 3004;
        map.things.insert(replacement);
        check(&mut snapshot, &mut map, &mut links);

        for _ in 0..3 {
            undo.undo(&mut map).unwrap();
            check(&mut snapshot, &mut map, &mut links);
        }
        for _ in 0..3 {
            undo.redo(&mut map).unwrap();
            check(&mut snapshot, &mut map, &mut links);
        }
        // Mutable iteration may expose unchanged values; these are not edits.
        for _ in map.lines.values_mut() {}
        assert_eq!(
            plan_reconcile_with_links(&snapshot, &map, &links),
            ReconcilePlan::default()
        );
    }

    /// CPU planning and snapshot traffic, with identical incidence caches in both paths.
    #[test]
    #[ignore = "manual optimized profiling workload"]
    fn profile_reconciliation() {
        let wad = WadData::new(&test_utils::doom1_wad_path());
        for name in ["E1M1", "E1M8"] {
            let fixture = editor_core::import_wad_map(&wad, name).unwrap();
            for tracked in [false, true] {
                let mut map = fixture.clone();
                let mut snapshot = map.clone();
                if tracked {
                    sync_map_snapshot(&mut snapshot, &mut map);
                }
                let mut links = MapLinks::build(&snapshot);
                let vertex = map.vertices.keys().next().unwrap();
                let sector = map.sectors.keys().next().unwrap();
                let line = map.lines.keys().next().unwrap();
                let thing = map.things.keys().next().unwrap();
                let started = Instant::now();
                for step in 0..10000 {
                    let delta: i16 = if step % 8 < 4 { 1 } else { -1 };
                    match step % 4 {
                        0 => map.vertices[vertex].x += f32::from(delta),
                        1 => map.sectors[sector].floor_height += i32::from(delta),
                        2 => map.lines[line].special ^= 1,
                        _ => map.things[thing].angle ^= 1,
                    }
                    let plan = plan_reconcile_with_links(&snapshot, &map, &links);
                    links.update(&snapshot, &map, &plan.lines_changed, &plan.lines_removed);
                    if tracked {
                        sync_map_snapshot(&mut snapshot, &mut map);
                    } else {
                        snapshot = map.clone();
                    }
                    black_box(&plan);
                }
                println!(
                    "EDITOR_RECONCILE: {name}, tracked={tracked}, 10000 edits: {:?}",
                    started.elapsed()
                );
                assert_eq!(snapshot, map);
            }
        }
    }

    #[test]
    fn selected_line_outline_survives_mesh_reconciliation() {
        let map = e1m1();
        let key = map.lines.keys().next().unwrap();
        let line = map.lines[key];
        let a = map.vertices[line.v1];
        let b = map.vertices[line.v2];
        let mut editor = LevelEditorState::new();
        editor.load_map(map, "E1M1");
        editor.camera.set_viewport(256.0, 256.0);
        editor.camera.set_zoom(1.0);
        let [x, y] = editor
            .camera
            .world_to_screen([a.x.midpoint(b.x), a.y.midpoint(b.y)]);
        editor.camera.pan(128.0 - x, 128.0 - y);
        let colours = CanvasColors {
            point: PROBE,
            ..CanvasColors::PRINT
        };
        let mut render = MapRender::default();
        let mut session = session(false);
        apply_damage(
            &mut editor,
            &mut render,
            &mut session,
            &colours,
            Damage::Restyle,
            1.0,
        );
        editor.selection.replace(SelItem::Line(key));
        let corners = editor.transform_handles().unwrap().corners;
        let middle = [
            corners[0][0].midpoint(corners[1][0]),
            corners[0][1].midpoint(corners[1][1]),
        ];
        let [x, y] = editor.camera.world_to_screen(middle);
        let near =
            |px: u16, py: u16| (f32::from(px) - x).abs() <= 2.0 && (f32::from(py) - y).abs() <= 2.0;
        for damage in [Damage::Edited, Damage::Restyle] {
            apply_damage(
                &mut editor,
                &mut render,
                &mut session,
                &colours,
                damage,
                1.0,
            );
            let pixels = draw(&editor, &render, &colours, 256);
            let rows = pixels.as_chunks::<4>().0.as_chunks::<256>().0;
            let outlined = (0..256_u16).zip(rows).any(|(py, row)| {
                (0..256_u16)
                    .zip(row)
                    .any(|(px, pixel)| near(px, py) && is_probe(pixel))
            });
            assert!(
                outlined,
                "selection outline must remain visible after {damage:?}"
            );
        }
    }

    #[test]
    fn incremental_wire_matches_a_full_build() {
        let mut editor = LevelEditorState::new();
        editor.load_map(e1m1(), "E1M1");
        editor.sector_fill = SectorFill::None;
        let mut render = MapRender::default();
        let mut session = session(false);
        apply_damage(
            &mut editor,
            &mut render,
            &mut session,
            &CanvasColors::PRINT,
            Damage::Restyle,
            1.0,
        );
        let map = editor.map.as_ref().expect("map loaded");
        let (step, front, back) = map
            .lines
            .iter()
            .find_map(|(key, line)| {
                let back_side = line.back.as_ref()?;
                let (front, back) = (line.front.sector?, back_side.sector?);
                let lower = !line.front.bottom_tex.is_empty() || !back_side.bottom_tex.is_empty();
                (lower && map.sectors[front].floor_height != map.sectors[back].floor_height)
                    .then_some((key, front, back))
            })
            .expect("E1M1 has a textured floor step");
        let doomed = map
            .lines
            .keys()
            .find(|&key| key != step)
            .expect("a second line");
        let vertex = map.lines[step].v1;

        // Levelling drops the step's lower band, shrinking its outline span.
        let map = editor.map.as_mut().expect("map loaded");
        let level = map.sectors[back].floor_height;
        map.sectors[front].floor_height = level;
        assert_wire_matches_full_build(&mut editor, &mut render, &mut session, "levelling a step");

        editor.selection.replace(SelItem::Line(step));
        assert_wire_matches_full_build(&mut editor, &mut render, &mut session, "selecting a line");

        let map = editor.map.as_mut().expect("map loaded");
        let at = map.vertices[vertex];
        move_vertices(
            map,
            &[(vertex, [at.x + 8.0, at.y])],
            &[],
            1.0,
            default_sector(),
        );
        assert_wire_matches_full_build(&mut editor, &mut render, &mut session, "nudging a vertex");

        let map = editor.map.as_mut().expect("map loaded");
        map.lines.remove(doomed).expect("the line exists");
        assert_wire_matches_full_build(&mut editor, &mut render, &mut session, "removing a line");
    }

    #[test]
    fn normal_ticks_keep_their_screen_length_when_zoom_changes() {
        let map = e1m1();
        let key = map.lines.keys().next().unwrap();
        let line = map.lines[key];
        let a = map.vertices[line.v1];
        let b = map.vertices[line.v2];
        let centre = [a.x.midpoint(b.x), a.y.midpoint(b.y)];
        let mut editor = LevelEditorState::new();
        editor.load_map(map, "E1M1");
        editor.camera.set_viewport(256.0, 256.0);
        editor.camera.set_zoom(1.0);
        let render = MapRender::default();
        let colours = CanvasColors::PRINT;
        for ratio in [1_u16, 2] {
            let size = 256 * u32::from(ratio);
            let input = frame_input(
                &editor,
                &render,
                &colours,
                colorous::PLASMA,
                f32::from(ratio),
                &[],
                &|_| true,
            );
            let (_, mut normal) = frame::line_instances(&input, key);
            normal.rgba = frame::rgba_f32(PROBE);
            let scene = MapScene {
                normals: PagedVec::from_vec(vec![normal]),
                ..MapScene::default()
            };
            let mut counts = [0; 3];
            for (count, zoom) in counts.iter_mut().zip([1.0, 0.25, 4.0]) {
                editor.camera.set_zoom(zoom);
                let [x, y] = editor.camera.world_to_screen(centre);
                editor.camera.pan(128.0 - x, 128.0 - y);
                let uniforms = FrameUniforms {
                    fill: SectorFill::None,
                    overlays_visible: false,
                    ..frame_uniforms(&editor, &colours)
                };
                let pixels = render_offscreen(&scene, &uniforms, [size, size])
                    .expect("the tick renders offscreen");
                *count = probe_pixels(&pixels);
            }
            assert!(
                counts[0] > 0 && counts.iter().all(|n| n.abs_diff(counts[0]) <= 2),
                "normal pixels at zoom 1, 0.25, 4 and DPI {ratio}: {counts:?}"
            );
        }
    }

    #[test]
    fn dpi_change_resizes_markers_without_retriangulating_sectors() {
        let mut map = e1m1();
        map.things.retain(|_, _| false);
        let vertex = map.vertices.values().next().unwrap();
        let centre = [vertex.x, vertex.y];
        let mut editor = LevelEditorState::new();
        editor.load_map(map, "E1M1");
        editor.camera.set_viewport(256.0, 256.0);
        editor.camera.set_zoom(1.0);
        let [x, y] = editor.camera.world_to_screen(centre);
        editor.camera.pan(128.0 - x, 128.0 - y);
        editor.sector_fill = SectorFill::None;
        let colours = CanvasColors {
            point: PROBE,
            ..CanvasColors::PRINT
        };
        let mut render = MapRender::default();
        let mut session = session(false);
        apply_damage(
            &mut editor,
            &mut render,
            &mut session,
            &colours,
            Damage::Restyle,
            1.0,
        );
        let normal = probe_pixels(&draw(&editor, &render, &colours, 256));
        assert!(
            normal > 0,
            "the fixture must contain visible vertex markers"
        );
        let allocations: Vec<_> = render
            .sector_tris
            .sector
            .iter()
            .map(|(&sector, tris)| (sector, tris.as_ptr()))
            .collect();

        apply_damage(
            &mut editor,
            &mut render,
            &mut session,
            &colours,
            Damage::View,
            2.0,
        );
        let retina = probe_pixels(&draw(&editor, &render, &colours, 512));
        assert!(
            retina > normal * 3 && retina < normal * 5,
            "markers should keep their logical size: {normal} pixels at 1x, {retina} at 2x"
        );
        for (sector, allocation) in allocations {
            assert_eq!(render.sector_tris.sector[&sector].as_ptr(), allocation);
        }
    }

    /// `ensure_thing_sprites` early-returned on maps with no things, blocking `refresh_atlases` (needs the sprite cache); result: atlas empty → textured 3D surfaces sampled nothing, canvas showed only lines.
    #[test]
    fn map_without_things_still_textures_walls_and_floors() {
        let mut map = e1m1();
        map.things.retain(|_, _| false);

        let mut editor = LevelEditorState::new();
        editor.load_map(map, "E1M1");
        let mut render = MapRender::default();
        let mut session = session(true);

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

    #[test]
    #[expect(
        clippy::too_many_lines,
        reason = "exercise resource replacement and incremental texture refresh through the real renderer"
    )]
    fn resource_reload_and_texture_edits_refresh_atlases_without_retriangulating() {
        let mut editor = LevelEditorState::new();
        editor.load_map(e1m1(), "E1M1");
        editor.set_viewport(256.0, 256.0);
        editor.zoom_fit();
        editor.sector_fill = SectorFill::Texture;
        let colours = CanvasColors::PRINT;
        let mut render = MapRender::default();
        let mut session = session(true);
        apply_damage(
            &mut editor,
            &mut render,
            &mut session,
            &colours,
            Damage::Restyle,
            1.0,
        );
        let before = draw(&editor, &render, &colours, 256);
        let allocations: Vec<_> = render
            .sector_tris
            .sector
            .iter()
            .map(|(&key, tris)| (key, tris.as_ptr()))
            .collect();
        let generation = session.assets.as_ref().unwrap().generation();
        let sprite_kind = editor
            .map
            .as_ref()
            .unwrap()
            .things
            .values()
            .map(|thing| thing.kind)
            .find(|&kind| render.thing_sprites.as_ref().unwrap().get(kind).is_some())
            .unwrap();

        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = env::temp_dir().join(format!("editor-palette-{}-{unique}.wad", process::id()));
        let pnames = session
            .wad_data
            .as_ref()
            .unwrap()
            .get_lump("PNAMES")
            .unwrap()
            .data
            .clone();
        save_pwad(
            &path,
            &[
                Lump {
                    name: "PLAYPAL".into(),
                    data: [255, 0, 0].repeat(256),
                },
                Lump {
                    name: "PNAMES".into(),
                    data: pnames,
                },
            ],
        )
        .unwrap();
        assert!(session.add_pwad(path.clone()));
        assert!(session.ensure_assets());
        fs::remove_file(path).unwrap();
        assert!(
            session.assets.as_ref().unwrap().generation() == generation,
            "reloaded resources start with the same local asset edit counters"
        );
        apply_damage(
            &mut editor,
            &mut render,
            &mut session,
            &colours,
            Damage::Edited,
            1.0,
        );
        let after = draw(&editor, &render, &colours, 256);
        let changed = before.iter().zip(&after).filter(|(a, b)| a != b).count();
        assert!(
            changed > before.len() / 100,
            "the replacement palette must reach the GPU; {changed} framebuffer bytes changed"
        );
        assert!(
            render
                .thing_sprites
                .as_ref()
                .unwrap()
                .get(sprite_kind)
                .is_some(),
            "resource reload restores decoded sprites"
        );

        let name = *render.atlas_maps.wall_rects.keys().next().unwrap();
        let assets = session.assets.as_mut().unwrap();
        let index = assets
            .textures()
            .iter()
            .position(|texture| texture.name == name)
            .unwrap();
        let texture = assets.texture_mut(index).unwrap();
        texture.width += 7;
        let width = texture.width;
        assets.refresh_texture_index();
        apply_damage(
            &mut editor,
            &mut render,
            &mut session,
            &colours,
            Damage::Edited,
            1.0,
        );
        assert_eq!(
            render.atlas_maps.wall_rects[&name].w,
            u32::try_from(width).unwrap()
        );
        for (key, allocation) in allocations {
            assert_eq!(
                render.sector_tris.sector[&key].as_ptr(),
                allocation,
                "resource changes keep existing sector triangulations"
            );
        }
    }

    /// Nudging one vertex dirties exactly its incident sectors and touching lines.
    #[test]
    fn vertex_nudge_plans_only_incident_work() {
        let old = e1m1();
        let mut new = old.clone();
        let vk = new.vertices.keys().next().expect("has vertices");
        new.vertices[vk].x += 8.0;

        let plan = plan_reconcile(&old, &new);

        let touching: Vec<LineKey> = new
            .lines
            .iter()
            .filter(|(_, l)| l.v1 == vk || l.v2 == vk)
            .map(|(k, _)| k)
            .collect();
        let incident: HashSet<SectorKey> = touching
            .iter()
            .flat_map(|&k| line_sectors(&new.lines[k]))
            .collect();

        assert_eq!(plan.verts_changed, vec![vk]);
        assert_eq!(
            plan.rewall.len(),
            touching.len(),
            "only touching lines re-emit"
        );
        assert_eq!(
            plan.retri.iter().copied().collect::<HashSet<_>>(),
            incident,
            "only incident sectors re-triangulate"
        );
        assert_eq!(plan.respan_sectors.len(), plan.retri.len());
        assert!(plan.lines_removed.is_empty() && plan.sectors_removed.is_empty());
        assert!(!plan.lines_structural, "a move is not structural");
        assert!(plan.lines_changed.is_empty(), "no line record changed");
        assert!(
            !plan.flats_changed && !plan.wall_tex_changed && !plan.thing_kinds_changed,
            "a move never dirties the atlas"
        );
    }

    /// A height spin re-emits that sector's span and its border lines' walls only.
    #[test]
    fn height_spin_plans_sector_and_border_walls() {
        let old = e1m1();
        let mut new = old.clone();
        let sk = new.sectors.keys().next().expect("has sectors");
        new.sectors[sk].floor_height += 8;

        let plan = plan_reconcile(&old, &new);

        let borders: HashSet<LineKey> = new
            .lines
            .iter()
            .filter(|(_, l)| line_sectors(l).any(|s| s == sk))
            .map(|(k, _)| k)
            .collect();

        assert_eq!(plan.sectors_changed, vec![sk]);
        assert_eq!(plan.respan_sectors, vec![sk]);
        assert!(plan.retri.is_empty(), "heights never re-triangulate");
        assert_eq!(plan.rewall.iter().copied().collect::<HashSet<_>>(), borders);
        assert!(!plan.lines_structural);
    }

    /// Wireframe vertex markers ride floor Z: a height spin must repatch every border vertex.
    #[test]
    fn height_spin_repatches_wire_vertex_markers() {
        let old = e1m1();
        let mut new = old.clone();
        let sk = new.sectors.keys().next().expect("has sectors");
        new.sectors[sk].floor_height += 8;

        let plan = plan_reconcile(&old, &new);
        let patched = wire_z_verts(&plan, &new, &old, &MapLinks::build(&old));

        let border_verts: HashSet<VertKey> = new
            .lines
            .values()
            .filter(|l| line_sectors(l).any(|s| s == sk))
            .flat_map(|l| [l.v1, l.v2])
            .collect();
        assert!(!border_verts.is_empty());
        assert!(
            border_verts.is_subset(&patched),
            "every vertex bordering the edited sector repatches"
        );
    }

    /// A texture-only wall edit re-emits that wall span; no triangulation, no fills.
    #[test]
    fn texture_swap_plans_wall_only() {
        let old = e1m1();
        let mut new = old.clone();
        let lk = new
            .lines
            .iter()
            .find(|(_, l)| l.back.is_none())
            .map(|(k, _)| k)
            .expect("a one-sided line");
        new.lines[lk].front.middle_tex = Name8::new("STARTAN3").expect("name");

        let plan = plan_reconcile(&old, &new);
        assert_eq!(plan.rewall, vec![lk]);
        assert!(plan.retri.is_empty(), "texture edits never re-triangulate");
        assert!(plan.respan_sectors.is_empty());
        assert!(!plan.lines_structural, "texture edits are not structural");
        assert!(plan.wall_tex_changed, "texture edits open the atlas gate");
    }

    /// Deleting a line frees its span and re-triangulates its old sectors.
    #[test]
    fn line_delete_plans_removal_and_sector_retri() {
        let old = e1m1();
        let mut new = old.clone();
        let lk = new.lines.keys().next().expect("has lines");
        let old_sectors: HashSet<SectorKey> = line_sectors(&new.lines[lk]).collect();
        new.lines.remove(lk);

        let plan = plan_reconcile(&old, &new);
        assert_eq!(plan.lines_removed, vec![lk]);
        assert!(plan.lines_structural);
        let mut old_sectors: Vec<SectorKey> = old_sectors.into_iter().collect();
        old_sectors.sort_unstable();
        for s in old_sectors {
            assert!(
                plan.retri.contains(&s),
                "old bordering sector re-triangulates"
            );
        }
    }

    /// Undo restores the pre-delete map exactly, so the line reappears at its old key — no special path.
    #[test]
    fn undo_of_delete_reconciles_as_reinsertion() {
        let restored = e1m1();
        let mut deleted = restored.clone();
        let lk = deleted.lines.keys().next().expect("has lines");
        deleted.lines.remove(lk);

        let plan = plan_reconcile(&deleted, &restored);
        assert!(
            plan.lines_changed.contains(&lk),
            "line reappears at its original key"
        );
        assert!(plan.rewall.contains(&lk), "its wall span re-emits");
        assert!(plan.lines_structural, "edge map rebuilds");
        assert!(plan.lines_removed.is_empty());
    }

    /// Flat and thing-kind edits open the atlas gate; an identical map leaves it shut.
    #[test]
    fn atlas_gate_tracks_flat_and_kind_changes() {
        let old = e1m1();
        assert_eq!(plan_reconcile(&old, &old), ReconcilePlan::default());

        let mut new = old.clone();
        let sk = new.sectors.keys().next().expect("has sectors");
        new.sectors[sk].floor_flat = Name8::new("ZZNEWFLT").expect("name");
        let plan = plan_reconcile(&old, &new);
        assert!(plan.flats_changed);
        assert!(plan.retri.is_empty(), "a flat swap never re-triangulates");

        let mut new = old.clone();
        let tk = new.things.keys().next().expect("has things");
        new.things[tk].kind += 1000;
        assert!(plan_reconcile(&old, &new).thing_kinds_changed);
    }
}
