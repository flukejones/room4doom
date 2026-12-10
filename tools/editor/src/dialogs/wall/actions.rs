//! Wall editor edits write through live as the editor's run: Apply or a close request records it as one undo step, Cancel reverts it, and any other history change first records it as its own step.

use editor_core::geom::line_length;
use editor_core::{EditorMap, LineDef, LineKey, Name8, Sector, SectorKey, SideDef};
use iced::Size;
use ui_common::draft::NumberField;

use super::{BandRect, FIELDS, WallDraft, WallField};
use crate::app::session::Session;
use crate::boundary::TexSlot;
use crate::dialogs::MAP_VALUES;
use crate::dialogs::asset_picker::actions::{entry_index, texture_entries};
use crate::gfx::{WallBand, render_wall};
use crate::level_editor::LevelEditorState;
use crate::level_editor::preview::side_bands_tagged;
use crate::level_editor::state::Damage;
use crate::undo::EditAction;

const NUDGE_STEP: i32 = 1;
const NUDGE_STEP_SHIFT: i32 = 10;
/// Texel→px scale for the wall elevation.
const WALL_PX_PER_UNIT: f32 = 2.0;
/// Fit-box (logical px) for the wall elevation.
const WALL_FIT_W: f32 = 360.0;
const WALL_FIT_H: f32 = 460.0;

/// One side's sector heights; the height fields edit the active tab's copy.
#[derive(Clone, Copy, PartialEq)]
struct SideHeights {
    sector: SectorKey,
    floor_h: i32,
    ceil_h: i32,
}

/// What the editor shows of its line; `length` only tells when the preview must redraw.
#[derive(Clone, Copy, PartialEq)]
struct LineState {
    front: SideDef,
    back: Option<SideDef>,
    front_heights: SideHeights,
    back_heights: Option<SideHeights>,
    length: f32,
}

pub(crate) struct WallEditDraft {
    document: u64,
    line: LineKey,
    state: LineState,
}

pub(crate) fn open(
    wall: &mut WallDraft,
    session: &mut Session,
    editor: &LevelEditorState,
    index: i32,
    ratio: f32,
) -> bool {
    if !session.ensure_gfx() {
        return false;
    }
    let Some((key, state)) = editor.map.as_ref().and_then(|m| {
        let key = m.lines.key_at_slot(u32::try_from(index).ok()?)?;
        Some((key, read_line(m, key)?))
    }) else {
        return false;
    };
    let Session {
        gfx,
        assets,
        wad_data,
        ..
    } = session;
    wall.textures = texture_entries(
        gfx.as_mut().expect("ensured above"),
        assets.as_ref().expect("ensured above"),
        wad_data.as_ref().expect("ensured above"),
        "",
    );
    wall.back = false;
    wall.has_back = state.back.is_some();
    wall.ratio = ratio;
    wall.selected_slot = default_slot_for(editor, key, false);
    wall.edit = Some(WallEditDraft {
        document: session.document_generation,
        line: key,
        state,
    });
    show(wall, session, editor);
    true
}

pub(crate) fn cancel(
    wall: &mut WallDraft,
    session: &Session,
    editor: &mut LevelEditorState,
) -> Damage {
    match wall.edit.take() {
        Some(draft) if draft.document == session.document_generation => editor.cancel_run(),
        Some(_) | None => Damage::None,
    }
}

pub(crate) fn apply(
    wall: &mut WallDraft,
    session: &mut Session,
    editor: &mut LevelEditorState,
) -> Damage {
    let damage = write_through(wall, session, editor);
    if wall
        .edit
        .take()
        .is_some_and(|draft| draft.document == session.document_generation)
    {
        editor.commit_run();
    }
    damage
}

/// Take up the line as the map now holds it; `false` once it or its front sector is gone.
pub(crate) fn reread(
    wall: &mut WallDraft,
    session: &mut Session,
    editor: &LevelEditorState,
) -> bool {
    let Some(draft) = &mut wall.edit else {
        return true;
    };
    if draft.document != session.document_generation {
        return true;
    }
    let Some(state) = editor.map.as_ref().and_then(|m| read_line(m, draft.line)) else {
        return false;
    };
    if state == draft.state {
        return true;
    }
    draft.state = state;
    let line = draft.line;
    wall.has_back = state.back.is_some();
    if wall.back && !wall.has_back {
        wall.back = false;
        wall.selected_slot = default_slot_for(editor, line, false);
    }
    show(wall, session, editor);
    true
}

fn show(wall: &mut WallDraft, session: &mut Session, editor: &LevelEditorState) {
    render(wall, session, editor);
    show_heights(wall);
    show_offsets(wall);
    scroll_to_selected(wall);
}

pub(crate) fn commit(
    wall: &mut WallDraft,
    session: &mut Session,
    editor: &mut LevelEditorState,
) -> Damage {
    let mut changed = false;
    for field in FIELDS {
        let value = wall.fields.get_mut(field).commit();
        changed |= set(wall, field, value);
    }
    if changed {
        write_through(wall, session, editor)
    } else {
        Damage::None
    }
}

/// The other fields keep their typed text.
pub(crate) fn step(
    wall: &mut WallDraft,
    session: &mut Session,
    editor: &mut LevelEditorState,
    field: WallField,
    delta: i32,
) -> Damage {
    let value = wall.fields.get_mut(field).step(delta);
    if set(wall, field, value) {
        write_through(wall, session, editor)
    } else {
        Damage::None
    }
}

pub(crate) fn side_changed(
    wall: &mut WallDraft,
    session: &mut Session,
    editor: &LevelEditorState,
    back: bool,
) {
    wall.back = back;
    if let Some(draft) = &wall.edit {
        wall.selected_slot = default_slot_for(editor, draft.line, back);
    }
    show(wall, session, editor);
}

pub(crate) fn select_band(wall: &mut WallDraft, slot: TexSlot) {
    wall.selected_slot = slot;
    scroll_to_selected(wall);
    show_offsets(wall);
}

pub(crate) fn pick_texture(
    wall: &mut WallDraft,
    session: &mut Session,
    editor: &mut LevelEditorState,
    index: usize,
) -> Damage {
    let Some(entry) = wall.textures.get(index) else {
        return Damage::None;
    };
    let texture = Name8::from_dwd_field(entry.name.trim()).unwrap_or(Name8::EMPTY);
    let slot = wall.selected_slot;
    if let Some(draft) = &mut wall.edit {
        set_slot_tex(draft, slot, texture);
    }
    let damage = write_through(wall, session, editor);
    scroll_to_selected(wall);
    damage
}

pub(crate) fn nudge(
    wall: &mut WallDraft,
    session: &mut Session,
    editor: &mut LevelEditorState,
    x: i32,
    y: i32,
    coarse: bool,
) -> Damage {
    let step = if coarse { NUDGE_STEP_SHIFT } else { NUDGE_STEP };
    let slot = wall.selected_slot;
    if let Some(side) = wall
        .edit
        .as_mut()
        .and_then(|draft| offset_side_mut(draft, slot))
    {
        side.x_offset = side.x_offset.saturating_add(x * step);
        side.y_offset = side.y_offset.saturating_add(y * step);
    }
    let damage = write_through(wall, session, editor);
    show_offsets(wall);
    damage
}

pub(crate) fn rescale(
    wall: &mut WallDraft,
    session: &mut Session,
    editor: &LevelEditorState,
    ratio: f32,
) {
    wall.ratio = ratio;
    render(wall, session, editor);
}

fn read_line(map: &EditorMap, key: LineKey) -> Option<LineState> {
    let line = map.lines.get(key)?;
    Some(LineState {
        front: line.front,
        back: line.back,
        front_heights: side_heights(map, line.front.sector?)?,
        back_heights: line
            .back
            .and_then(|b| b.sector)
            .and_then(|k| side_heights(map, k)),
        length: line_length(map, line).unwrap_or(0.),
    })
}

fn side_heights(map: &EditorMap, sector: SectorKey) -> Option<SideHeights> {
    let s = map.sectors.get(sector)?;
    Some(SideHeights {
        sector,
        floor_h: s.floor_height,
        ceil_h: s.ceil_height,
    })
}

fn default_slot_for(editor: &LevelEditorState, line: LineKey, back: bool) -> TexSlot {
    let is_front = !back;
    let bands = editor
        .map
        .as_ref()
        .and_then(|m| {
            let line = m.lines.get(line)?;
            let side = if is_front { line.front } else { line.back? };
            let own = m.sectors.get(side.sector?)?;
            let other_key = if is_front {
                line.back.and_then(|b| b.sector)
            } else {
                line.front.sector
            };
            let other = other_key.and_then(|k| m.sectors.get(k));
            Some(side_bands_tagged(own, other, &side, is_front))
        })
        .unwrap_or_default();
    let fallback = if is_front {
        TexSlot::FrontMid
    } else {
        TexSlot::BackMid
    };
    bands.first().map_or(fallback, |(slot, _)| *slot)
}

fn render(wall: &mut WallDraft, session: &mut Session, editor: &LevelEditorState) {
    let Some(draft) = wall.edit.as_ref() else {
        return;
    };
    let Some(map) = editor.map.as_ref() else {
        return;
    };
    let Some(line) = map.lines.get(draft.line) else {
        return;
    };
    let side = if wall.back {
        match draft.state.back {
            Some(b) => b,
            None => return,
        }
    } else {
        draft.state.front
    };
    let bands = draft_bands(map, draft, &side, !wall.back);
    let width_world = line_length(map, line).unwrap_or(0.);
    let total: f32 = bands.iter().map(|(_, b)| b.height).sum();
    if width_world <= 0. || total <= 0. {
        wall.image = None;
        wall.size = Size::ZERO;
        wall.bands.clear();
        return;
    }
    let px = (WALL_FIT_W / width_world)
        .min(WALL_FIT_H / total)
        .min(WALL_PX_PER_UNIT);
    let names: Vec<Name8> = bands.iter().filter_map(|(_, b)| b.tex).collect();
    let plain: Vec<WallBand> = bands
        .iter()
        .map(|(_, b)| WallBand {
            tex: b.tex,
            height: b.height,
            masked: b.masked,
        })
        .collect();
    let Session {
        assets,
        wad_data,
        ..
    } = session;
    if let (Some(assets), Some(wad)) = (assets.as_mut(), wad_data.as_ref()) {
        assets.ensure_composed(&names, wad);
        wall.image = render_wall(assets, &plain, width_world, px * wall.ratio);
    }
    wall.size = Size::new(width_world * px, total * px);
    wall.bands = band_rects(&bands, px);
}

fn heights(draft: &WallEditDraft, back: bool) -> Option<SideHeights> {
    if back {
        draft.state.back_heights
    } else {
        Some(draft.state.front_heights)
    }
}

fn heights_mut(draft: &mut WallEditDraft, back: bool) -> Option<&mut SideHeights> {
    if back {
        draft.state.back_heights.as_mut()
    } else {
        Some(&mut draft.state.front_heights)
    }
}

fn show_heights(wall: &mut WallDraft) {
    if let Some(h) = wall
        .edit
        .as_ref()
        .and_then(|draft| heights(draft, wall.back))
    {
        wall.fields.floor = NumberField::new(h.floor_h, MAP_VALUES);
        wall.fields.ceiling = NumberField::new(h.ceil_h, MAP_VALUES);
    }
}

fn show_offsets(wall: &mut WallDraft) {
    if let Some(draft) = &wall.edit {
        let side = offset_side(draft, wall.selected_slot);
        wall.fields.offset_x = NumberField::new(side.x_offset, MAP_VALUES);
        wall.fields.offset_y = NumberField::new(side.y_offset, MAP_VALUES);
    }
}

fn scroll_to_selected(wall: &mut WallDraft) {
    if let Some(draft) = &wall.edit {
        let texture = slot_tex(draft, wall.selected_slot);
        wall.active_index = entry_index(
            wall.textures.iter().map(|e| &e.name),
            texture.to_dwd_field(),
        );
    }
}

/// Put `value` where `field` shows it; `false` when it is already there or the side has none.
fn set(wall: &mut WallDraft, field: WallField, value: i32) -> bool {
    let (back, slot) = (wall.back, wall.selected_slot);
    let Some(draft) = wall.edit.as_mut() else {
        return false;
    };
    let target = match field {
        WallField::OffsetX => offset_side_mut(draft, slot).map(|side| &mut side.x_offset),
        WallField::OffsetY => offset_side_mut(draft, slot).map(|side| &mut side.y_offset),
        WallField::Floor => heights_mut(draft, back).map(|h| &mut h.floor_h),
        WallField::Ceiling => heights_mut(draft, back).map(|h| &mut h.ceil_h),
    };
    match target {
        Some(target) if *target != value => {
            *target = value;
            true
        }
        _ => false,
    }
}

fn write_through(
    wall: &mut WallDraft,
    session: &mut Session,
    editor: &mut LevelEditorState,
) -> Damage {
    let Some(draft) = wall.edit.as_ref() else {
        return Damage::None;
    };
    let Some(map) = editor.map.as_ref() else {
        return Damage::None;
    };
    let current = read_line(map, draft.line);
    let line = draft_line(map, draft);
    let (Some(line), Some(current)) = (line, current) else {
        return Damage::None;
    };
    if draft.document != session.document_generation || current == draft.state {
        return Damage::None;
    }
    editor.begin_run(EditAction::EditLine);
    let heights = [Some(draft.state.front_heights), draft.state.back_heights];
    let mut damage = editor.set_line(draft.line, line);
    for h in heights.into_iter().flatten() {
        let old = editor
            .map
            .as_ref()
            .and_then(|m| m.sectors.get(h.sector))
            .copied();
        if let Some(old) = old {
            damage = damage.combine(editor.set_sector(
                h.sector,
                Sector {
                    floor_height: h.floor_h,
                    ceil_height: h.ceil_h,
                    ..old
                },
            ));
        }
    }
    render(wall, session, editor);
    damage
}

fn draft_line(map: &EditorMap, draft: &WallEditDraft) -> Option<LineDef> {
    let l = map.lines.get(draft.line)?;
    Some(LineDef {
        front: draft.state.front,
        back: draft.state.back,
        ..*l
    })
}

/// Band hit-rects in logical px, top to bottom.
fn band_rects(bands: &[(TexSlot, WallBand)], px: f32) -> Vec<BandRect> {
    let mut rects = Vec::with_capacity(bands.len());
    let mut y = 0.0f32;
    for (slot, band) in bands {
        let h = band.height * px;
        rects.push(BandRect {
            y,
            h,
            slot: *slot,
        });
        y += h;
    }
    rects
}

/// Side owning the selected band: Front* slots -> front, else back.
fn offset_side(draft: &WallEditDraft, slot: TexSlot) -> SideDef {
    if is_front_slot(slot) {
        draft.state.front
    } else {
        draft.state.back.unwrap_or(draft.state.front)
    }
}

fn offset_side_mut(draft: &mut WallEditDraft, slot: TexSlot) -> Option<&mut SideDef> {
    if is_front_slot(slot) {
        Some(&mut draft.state.front)
    } else {
        draft.state.back.as_mut()
    }
}

fn is_front_slot(slot: TexSlot) -> bool {
    matches!(
        slot,
        TexSlot::FrontTop | TexSlot::FrontMid | TexSlot::FrontBottom
    )
}

fn slot_tex(draft: &WallEditDraft, slot: TexSlot) -> Name8 {
    let side = offset_side(draft, slot);
    match slot {
        TexSlot::FrontTop | TexSlot::BackTop => side.top_tex,
        TexSlot::FrontMid | TexSlot::BackMid => side.middle_tex,
        TexSlot::FrontBottom | TexSlot::BackBottom => side.bottom_tex,
    }
}

fn set_slot_tex(draft: &mut WallEditDraft, slot: TexSlot, tex: Name8) {
    let Some(side) = offset_side_mut(draft, slot) else {
        return;
    };
    match slot {
        TexSlot::FrontTop | TexSlot::BackTop => side.top_tex = tex,
        TexSlot::FrontMid | TexSlot::BackMid => side.middle_tex = tex,
        TexSlot::FrontBottom | TexSlot::BackBottom => side.bottom_tex = tex,
    }
}

/// Bands for the active side; the map already carries the written-through edits.
fn draft_bands(
    map: &EditorMap,
    draft: &WallEditDraft,
    side: &SideDef,
    is_front: bool,
) -> Vec<(TexSlot, WallBand)> {
    let other_sector_idx = if is_front {
        draft.state.back.and_then(|b| b.sector)
    } else {
        draft.state.front.sector
    };
    let Some(own) = side.sector.and_then(|k| map.sectors.get(k)) else {
        return Vec::new();
    };
    let other = other_sector_idx.and_then(|k| map.sectors.get(k).copied());
    side_bands_tagged(own, other.as_ref(), side, is_front)
}

#[cfg(test)]
mod tests {
    use editor_core::import_wad_map;
    use wad::WadData;

    use super::*;
    use crate::app::preferences::EditorPreferences;
    use crate::dialogs::tests::{one_sided_line, x_offset};

    fn type_offset(
        wall: &mut WallDraft,
        session: &mut Session,
        editor: &mut LevelEditorState,
        value: i32,
    ) {
        wall.fields
            .get_mut(WallField::OffsetX)
            .input(value.to_string());
        commit(wall, session, editor);
    }

    #[test]
    fn wall_popup_cancel_reverts_and_apply_records_one_undo_step() {
        let iwad = test_utils::doom1_wad_path();
        let wad = WadData::new(&iwad);
        let original = import_wad_map(&wad, "E1M1").expect("E1M1 imports from doom1.wad");
        let mut editor = LevelEditorState::new();
        editor.load_map(original.clone(), "E1M1");
        let (line, offset, slot) = one_sided_line(&editor);
        let mut session = Session::new(Some(iwad), EditorPreferences::default());
        let mut wall = WallDraft::default();

        assert!(open(&mut wall, &mut session, &editor, slot, 1.));
        type_offset(&mut wall, &mut session, &mut editor, offset + 4);
        assert_eq!(
            x_offset(&editor, line),
            offset + 4,
            "a committed field writes through"
        );
        cancel(&mut wall, &session, &mut editor);
        assert_eq!(editor.map.as_ref(), Some(&original));
        assert_eq!(editor.undo(), Damage::None);

        assert!(open(&mut wall, &mut session, &editor, slot, 1.));
        for delta in [4, 8] {
            type_offset(&mut wall, &mut session, &mut editor, offset + delta);
        }
        apply(&mut wall, &mut session, &mut editor);
        cancel(&mut wall, &session, &mut editor);
        assert_eq!(x_offset(&editor, line), offset + 8);
        assert_eq!(editor.undo(), Damage::Edited);
        assert_eq!(editor.map.as_ref(), Some(&original));
        assert_eq!(editor.undo(), Damage::None);

        assert!(open(&mut wall, &mut session, &editor, slot, 1.));
        type_offset(&mut wall, &mut session, &mut editor, offset + 12);
        let replacement = import_wad_map(&wad, "E1M2").expect("E1M2 imports from doom1.wad");
        editor.load_map(replacement.clone(), "E1M2");
        session.reset_map();
        type_offset(&mut wall, &mut session, &mut editor, offset + 16);
        cancel(&mut wall, &session, &mut editor);
        assert_eq!(editor.map.as_ref(), Some(&replacement));
        assert_eq!(editor.undo(), Damage::None);
    }
}
