//! Reconcile editor damage into the paged [`MapScene`]: diff the last-synced map and rewrite only dirty sector/line/vertex/thing slots. Only map load and deliberate restyling rebuild the layers.

mod apply;
mod lights;
mod plan;
mod resources;

use std::mem;
use std::sync::Arc;

use bytemuck::Pod;
use colorous::Gradient;
use editor_core::{EditorMap, SectorKey, Thing};
use ui_common::appearance::CanvasColors;

use crate::app::session::Session;
use crate::defaults;
use crate::level_editor::LevelEditorState;
use crate::level_editor::state::Damage;
use crate::render::cache::{MapLinks, MapRender};
use crate::render::frame::{self, FrameInput, SELECTED_SECTOR_ALPHA};
use crate::render::paged::{PagedVec, next_revision};
use crate::render::scene::{FrameUniforms, MapScene};
use crate::render::triangulate;
use apply::apply_reconcile;
pub(crate) use lights::{light_tic, refresh_light_anim};
use plan::ReconcilePlan;
use resources::{ensure_thing_sprites, refresh_atlases};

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
    let mut plan = ReconcilePlan::new(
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
    scene.brightness = lights::brightness_layer(map, editor.sector_fill, &render.light_anim);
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
pub(super) fn frame_input<'a>(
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

/// Write one slot, growing the layer with zeroed records when the slot is new.
fn put<T: Pod>(layer: &mut PagedVec<T>, slot: u32, value: T) {
    let slot = slot as usize;
    if slot >= layer.len() {
        layer.resize(slot + 1, T::zeroed());
    }
    layer.set(slot, value);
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

#[cfg(test)]
mod tests {
    use std::time::{SystemTime, UNIX_EPOCH};
    use std::{env, fs, process};

    use bytemuck::bytes_of;
    use editor_core::move_vertices;
    use wad::write::save_pwad;
    use wad::{Lump, WadData};

    use super::*;
    use crate::app::preferences::EditorPreferences;
    use crate::level_editor::default_sector;
    use crate::level_editor::selection::SelItem;
    use crate::level_editor::state::SectorFill;
    use crate::render::pipeline::render_offscreen;
    use crate::render::scene::LineInst;

    /// A colour no theme or map element uses, so its pixels identify the probed layer.
    const PROBE: [u8; 4] = [0xff, 0x00, 0xff, 0xff];

    pub(super) fn e1m1() -> EditorMap {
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
}
