//! Sector editor edits write through live as the editor's run: Apply or a close request records it as one undo step, Cancel reverts it, and any other history change first records it as its own step.

use editor_core::{Name8, Sector, SectorKey};
use ui_common::draft::NumberField;

use super::{SLOTS, SectorDraft};
use crate::app::session::Session;
use crate::assets::FLAT_SIDE;
use crate::boundary::FlatSlot;
use crate::dialogs::MAP_VALUES;
use crate::dialogs::asset_picker::actions::{entry_index, flat_entries};
use crate::gfx::render_flat_square;
use crate::level_editor::LevelEditorState;
use crate::level_editor::state::Damage;
use crate::undo::EditAction;

pub(crate) struct SectorEditDraft {
    document: u64,
    sector_key: SectorKey,
    sector: Sector,
}

pub(crate) fn open(
    sector: &mut SectorDraft,
    session: &mut Session,
    editor: &LevelEditorState,
    index: i32,
    ratio: f32,
) -> bool {
    if !session.ensure_gfx() {
        return false;
    }
    let Some((key, value)) = editor.map.as_ref().and_then(|m| {
        let key = m.sectors.key_at_slot(u32::try_from(index).ok()?)?;
        Some((key, *m.sectors.get(key)?))
    }) else {
        return false;
    };
    sector.selected_slot = FlatSlot::Ceil;
    sector.ratio = ratio;
    sector.entries = flat_entries(
        session.gfx.as_mut().expect("ensured above"),
        session.assets.as_ref().expect("ensured above"),
        "",
    );
    sector.edit = Some(SectorEditDraft {
        document: session.document_generation,
        sector_key: key,
        sector: value,
    });
    render(sector, session);
    show_heights(sector);
    scroll_to_selected(sector);
    true
}

pub(crate) fn cancel(
    sector: &mut SectorDraft,
    session: &Session,
    editor: &mut LevelEditorState,
) -> Damage {
    match sector.edit.take() {
        Some(draft) if draft.document == session.document_generation => editor.cancel_run(),
        Some(_) | None => Damage::None,
    }
}

pub(crate) fn apply(
    sector: &mut SectorDraft,
    session: &Session,
    editor: &mut LevelEditorState,
) -> Damage {
    let damage = write_through(sector, session, editor);
    if sector
        .edit
        .take()
        .is_some_and(|draft| draft.document == session.document_generation)
    {
        editor.commit_run();
    }
    damage
}

/// Take up the sector as the map now holds it; `false` once it is gone.
pub(crate) fn reread(
    sector: &mut SectorDraft,
    session: &Session,
    editor: &LevelEditorState,
) -> bool {
    let Some(draft) = &mut sector.edit else {
        return true;
    };
    if draft.document != session.document_generation {
        return true;
    }
    let Some(current) = editor
        .map
        .as_ref()
        .and_then(|m| m.sectors.get(draft.sector_key))
    else {
        return false;
    };
    if *current == draft.sector {
        return true;
    }
    draft.sector = *current;
    render(sector, session);
    show_heights(sector);
    scroll_to_selected(sector);
    true
}

pub(crate) fn commit(
    sector: &mut SectorDraft,
    session: &Session,
    editor: &mut LevelEditorState,
) -> Damage {
    let mut changed = false;
    for slot in SLOTS {
        let value = sector.height(slot).commit();
        changed |= set_height(sector, slot, value);
    }
    if changed {
        write_through(sector, session, editor)
    } else {
        Damage::None
    }
}

/// The other height keeps its typed text.
pub(crate) fn step(
    sector: &mut SectorDraft,
    session: &Session,
    editor: &mut LevelEditorState,
    slot: FlatSlot,
    delta: i32,
) -> Damage {
    let value = sector.height(slot).step(delta);
    if set_height(sector, slot, value) {
        write_through(sector, session, editor)
    } else {
        Damage::None
    }
}

pub(crate) fn select_flat(sector: &mut SectorDraft, slot: FlatSlot) {
    sector.selected_slot = slot;
    scroll_to_selected(sector);
}

pub(crate) fn pick_flat(
    sector: &mut SectorDraft,
    session: &Session,
    editor: &mut LevelEditorState,
    index: usize,
) -> Damage {
    let Some(entry) = sector.entries.get(index) else {
        return Damage::None;
    };
    let flat = Name8::from_dwd_field(entry.name.trim()).unwrap_or(Name8::EMPTY);
    let slot = sector.selected_slot;
    if let Some(draft) = &mut sector.edit {
        match slot {
            FlatSlot::Floor => draft.sector.floor_flat = flat,
            FlatSlot::Ceil => draft.sector.ceil_flat = flat,
        }
    }
    let damage = write_through(sector, session, editor);
    scroll_to_selected(sector);
    damage
}

pub(crate) fn rescale(sector: &mut SectorDraft, session: &Session, ratio: f32) {
    sector.ratio = ratio;
    render(sector, session);
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    reason = "Preview dimensions fit the bounded flat target."
)]
fn render(sector: &mut SectorDraft, session: &Session) {
    let (Some(draft), Some(assets)) = (&sector.edit, session.assets.as_ref()) else {
        return;
    };
    let physical = (FLAT_SIDE as f32 * sector.ratio).ceil() as u32;
    sector.ceil_img = Some(render_flat_square(assets, draft.sector.ceil_flat, physical));
    sector.floor_img = Some(render_flat_square(
        assets,
        draft.sector.floor_flat,
        physical,
    ));
}

fn show_heights(sector: &mut SectorDraft) {
    if let Some(draft) = &sector.edit {
        let (floor, ceil) = (draft.sector.floor_height, draft.sector.ceil_height);
        sector.floor_h = NumberField::new(floor, MAP_VALUES);
        sector.ceil_h = NumberField::new(ceil, MAP_VALUES);
    }
}

fn scroll_to_selected(sector: &mut SectorDraft) {
    if let Some(draft) = &sector.edit {
        let flat = match sector.selected_slot {
            FlatSlot::Floor => draft.sector.floor_flat,
            FlatSlot::Ceil => draft.sector.ceil_flat,
        };
        sector.active_index =
            entry_index(sector.entries.iter().map(|e| &e.name), flat.to_dwd_field());
    }
}

/// `false` when the sector already has `value`.
fn set_height(sector: &mut SectorDraft, slot: FlatSlot, value: i32) -> bool {
    let Some(draft) = &mut sector.edit else {
        return false;
    };
    let target = match slot {
        FlatSlot::Floor => &mut draft.sector.floor_height,
        FlatSlot::Ceil => &mut draft.sector.ceil_height,
    };
    if *target == value {
        return false;
    }
    *target = value;
    true
}

fn write_through(
    sector: &mut SectorDraft,
    session: &Session,
    editor: &mut LevelEditorState,
) -> Damage {
    let Some(draft) = &sector.edit else {
        return Damage::None;
    };
    let current = editor
        .map
        .as_ref()
        .and_then(|m| m.sectors.get(draft.sector_key));
    if draft.document != session.document_generation
        || current.is_none_or(|current| *current == draft.sector)
    {
        return Damage::None;
    }
    editor.begin_run(EditAction::EditSector);
    let damage = editor.set_sector(draft.sector_key, draft.sector);
    render(sector, session);
    damage
}
