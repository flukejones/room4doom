//! Sector brightness in the scene, and the light effects that animate it in textured fill.

use editor_core::{ArenaKey as _, EditorMap, SectorKey};

use crate::level_editor::LevelEditorState;
use crate::level_editor::state::SectorFill;
use crate::light_anim::{self, SectorLight};
use crate::render::cache::MapRender;
use crate::render::paged::PagedVec;
use crate::render::scene::MapScene;
use crate::render::sync::put;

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

/// The brightness layer for every sector slot.
pub(super) fn brightness_layer(
    map: &EditorMap,
    fill: SectorFill,
    lights: &[SectorLight],
) -> PagedVec<f32> {
    let mut brightness = vec![0.0f32; map.sectors.slot_count()];
    for key in map.sectors.keys() {
        brightness[key.slot() as usize] = sector_brightness(map, key, fill, lights);
    }
    PagedVec::from_vec(brightness)
}

/// One sector slot's brightness scalar; a removed sector reads 0. In Texture fill an active effect wins.
pub(super) fn sector_brightness(
    map: &EditorMap,
    key: SectorKey,
    fill: SectorFill,
    lights: &[SectorLight],
) -> f32 {
    if fill == SectorFill::Texture
        && let Some(light) = effect_on(lights, key)
    {
        return brightness_of(light.current);
    }
    map.sectors
        .get(key)
        .map_or(0.0, |s| brightness_of(s.light_level))
}

/// The effect on `key`; `lights` is in sector-key order, as `light_anim::build` yields it.
fn effect_on(lights: &[SectorLight], key: SectorKey) -> Option<&SectorLight> {
    lights
        .binary_search_by_key(&key, |light| light.sector)
        .ok()
        .map(|index| &lights[index])
}

/// A 0–255 light level as a 0..1 shader brightness.
#[expect(
    clippy::cast_precision_loss,
    reason = "light levels clamp to 0..=255, exact in f32"
)]
fn brightness_of(level: i32) -> f32 {
    level.clamp(0, 255) as f32 / 255.0
}

/// Restore authored brightness on live animated slots absent from `keep`.
fn revert_lights(editor: &LevelEditorState, render: &mut MapRender, keep: &[SectorLight]) {
    let Some(map) = &editor.map else { return };
    let reverts: Vec<(u32, f32)> = render
        .light_anim
        .iter()
        .filter(|light| {
            map.sectors.contains(light.sector) && effect_on(keep, light.sector).is_none()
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
