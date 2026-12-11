use editor_core::{EditorMap, import_wad_map};
use ui_common::appearance::CanvasColors;
use wad::WadData;

use super::inspectors::{FieldKey, SideField};
use super::{MapCommand, MapTab, render_sync};
use crate::app::preferences::{BspAnimPref, EditorPreferences};
use crate::app::session::Session;
use crate::level_editor::LevelEditorState;
use crate::level_editor::selection::SelItem;
use crate::level_editor::state::{Damage, Overlay, SectorFill};
use crate::level_editor::tool::{DrawShape, SelectMode, Tool};
use crate::render::camera3d::Projection;

const COLOURS: &CanvasColors = &CanvasColors::PRINT;

#[test]
fn angled_line_choice_commits_the_preview_after_pointer_moves() {
    for projection in [Projection::Ortho, Projection::Perspective] {
        for choice in [MapCommand::LineDragMove, MapCommand::LineDragExtrude] {
            let mut editor = LevelEditorState::new();
            editor.load_map(EditorMap::default(), "NEW");
            editor.camera.set_zoom(2.0);
            editor.set_tool(Tool::Draw(DrawShape::Rect));
            for point in [[0.0, 0.0], [128.0, 128.0]] {
                editor.tool_click(editor.camera.world_to_screen(point), false);
            }
            assert_eq!(editor.map.as_ref().unwrap().sectors.len(), 1);
            editor.set_tool(Tool::Select(SelectMode::Line));
            editor.camera.set_pivot([64.0, 64.0, 0.0]);
            editor.orbit(45.0, 60.0);
            editor.camera.set_projection(projection);
            editor.rebuild_pick_mesh();
            let from = editor.camera.world_to_screen([64.0, 0.0]);
            let before_release = editor.camera.world_to_screen([64.0, -40.0]);
            let to = editor.camera.world_to_screen([64.0, -48.0]);
            let mut tab = MapTab::new(editor);
            let mut session = Session::new(None, EditorPreferences::default());
            tab.run(
                &mut session,
                MapCommand::ToolDragStart(from[0], from[1], false),
            );
            tab.run(
                &mut session,
                MapCommand::ToolDrag(before_release[0], before_release[1]),
            );
            tab.run(&mut session, MapCommand::ToolDragEnd(to[0], to[1]));
            assert!(tab.document.line_drag.is_some());
            let Overlay::Move {
                points,
                ..
            } = &tab.editor.overlay
            else {
                panic!("move preview")
            };
            let positions: &[[f32; 3]; 2] = points.as_slice().try_into().unwrap();
            let mut expected = positions.map(|p| [p[0], p[1]]);
            expected.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
            assert_eq!(
                expected,
                [[0.0, -48.0], [128.0, -48.0]],
                "preview includes the release position"
            );
            let release_world = tab.editor.cursor_world;
            tab.run(&mut session, MapCommand::Hover(to[0] + 16.0, to[1] + 40.0));
            assert_ne!(tab.editor.cursor_world, release_world);
            assert_eq!(tab.run(&mut session, choice).0, Damage::Edited);
            let [SelItem::Line(key)] = tab.editor.selection.items() else {
                panic!("selected result")
            };
            let map = tab.editor.map.as_ref().unwrap();
            let line = map.lines[*key];
            let mut actual = [line.v1, line.v2].map(|key| {
                let p = map.vertices[key];
                [p.x, p.y]
            });
            actual.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
            assert_eq!(
                actual, expected,
                "choice must use the displayed preview, not the menu pointer"
            );
        }
    }
}

fn animated_map(mode: BspAnimPref) -> (Session, MapTab) {
    let wad = WadData::new(&test_utils::doom1_wad_path());
    let mut map = import_wad_map(&wad, "E1M1").expect("E1M1 imports");
    for sector in map.sectors.values_mut() {
        sector.special = 0;
    }
    let sector = map.sectors.values_mut().next().expect("fixture sector");
    sector.special = 13; // Synchronized fast strobe changes on its first tic.
    sector.light_level = 255;
    let mut editor = LevelEditorState::new();
    editor.load_map(map, "E1M1");
    editor.sector_fill = SectorFill::Texture;
    let prefs = EditorPreferences {
        bsp_anim: mode,
        light_anim: true,
        ..Default::default()
    };
    let mut session = Session::new(None, prefs);
    let mut tab = MapTab::new(editor);
    render_sync::apply_damage(&mut tab, &mut session, COLOURS, Damage::Edited);
    (session, tab)
}

fn partition_events() -> Vec<rbsp::BuildEvent> {
    vec![rbsp::BuildEvent::PartitionChosen {
        p1: [0., 0.],
        p2: [128., 0.],
    }]
}

#[test]
fn skipped_bsp_playback_keeps_animated_lights_ticking() {
    for (mode, events) in [
        (BspAnimPref::Off, partition_events()),
        (BspAnimPref::Timed, Vec::new()),
    ] {
        let (mut session, mut tab) = animated_map(mode);
        let next_tick = tab
            .document
            .light_deadline
            .expect("animated lights scheduled");
        let initial = tab.document.render.light_anim[0].current;
        render_sync::play_build(&mut tab, &session, COLOURS, events);
        render_sync::tick(&mut tab, &mut session, COLOURS, next_tick);
        assert_ne!(
            tab.document.render.light_anim[0].current, initial,
            "skipped BSP playback must leave the next light tic active"
        );
    }
}

#[test]
fn dismissing_bsp_overlay_repaints_and_resumes_animated_lights() {
    for command in [MapCommand::CancelOrClear, MapCommand::CommitOrClear] {
        let (mut session, mut tab) = animated_map(BspAnimPref::Instant);
        render_sync::play_build(&mut tab, &session, COLOURS, partition_events());
        assert!(tab.document.bsp_anim.is_some(), "BSP overlay is displayed");
        let (damage, _) = tab.run(&mut session, command);
        assert_eq!(damage, Damage::Repaint, "dismissal must repaint the canvas");
        render_sync::apply_damage(&mut tab, &mut session, COLOURS, damage);
        assert!(
            tab.document.bsp_anim.is_none(),
            "dismissal releases BSP replay"
        );
        let next_tick = tab
            .document
            .light_deadline
            .expect("dismissal resumes animated lights");
        let initial = tab.document.render.light_anim[0].current;
        render_sync::tick(&mut tab, &mut session, COLOURS, next_tick);
        assert_ne!(
            tab.document.render.light_anim[0].current, initial,
            "the resumed deadline advances lighting"
        );
    }
}

#[test]
fn batch_line_edit_preserves_other_fields() {
    let wad = WadData::new(&test_utils::doom1_wad_path());
    let mut map = import_wad_map(&wad, "E1M1").expect("E1M1 imports");
    let (first, second) = {
        let mut keys = map.lines.keys();
        (
            keys.next().expect("first line"),
            keys.next().expect("second line"),
        )
    };
    map.lines[first].tag = 11;
    map.lines[first].front.x_offset = -8;
    map.lines[second].tag = 29;
    map.lines[second].front.x_offset = 13;
    let before = [map.lines[first], map.lines[second]];

    let mut editor = LevelEditorState::new();
    editor.load_map(map, "E1M1");
    editor.selection.push(SelItem::Line(first));
    editor.selection.push(SelItem::Line(second));
    let mut session = Session::new(None, EditorPreferences::default());
    let mut tab = MapTab::new(editor);
    let offset = FieldKey::Side {
        back: false,
        part: SideField::X,
    };
    tab.document
        .drafts
        .edit(&tab.editor, offset, "37".to_owned());
    tab.commit_draft(&mut session, COLOURS);

    let map = tab.editor.map.as_ref().expect("open map");
    for (key, original) in [first, second].into_iter().zip(before) {
        let mut expected = original;
        expected.front.x_offset = 37;
        assert_eq!(map.lines[key], expected, "only the edited offset changes");
    }

    tab.run(&mut session, MapCommand::Undo);
    let map = tab.editor.map.as_ref().expect("open map");
    assert_eq!(
        [map.lines[first], map.lines[second]],
        before,
        "one undo restores the entire batch"
    );
}
