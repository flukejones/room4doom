//! Top-down still frames of the synced map, for PNG export and headless renders.

use std::sync::Arc;

use colorous::Gradient;
use editor_core::Thing;
use ui_common::appearance::CanvasColors;

use crate::level_editor::LevelEditorState;
use crate::level_editor::state::SectorFill;
use crate::render::cache::MapRender;
use crate::render::camera3d::Camera;
use crate::render::editor_camera::CameraMode;
use crate::render::frame;
use crate::render::paged::{PagedVec, next_revision};
use crate::render::scene::MapScene;
use crate::render::sync::frame_input;

/// The synced scene re-coloured with `colours` at pixel ratio 1 for a top-down image, without the overlay; `None` before the first sync.
pub(crate) fn scene(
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

/// Top-down ortho camera centred on `centre`, `h` pixels tall at `scale` pixels per unit (width follows aspect).
pub(crate) fn camera(centre: [f32; 2], scale: f32, h: f32) -> Camera {
    let mut cam = Camera::default();
    cam.look_down_at([centre[0], centre[1], 0.0]);
    cam.set_ortho_height(h / scale.max(1e-6));
    cam
}
