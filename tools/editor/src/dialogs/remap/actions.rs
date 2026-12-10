//! Bulk remap: list the values in use, take a replacement per row, apply them as one undo step.

use editor_core::{Name8, SpecialDef};
use ui_common::draft::Draft;

use super::{RemapDraft, RemapRow};
use crate::app::session::Session;
use crate::level_editor::LevelEditorState;
use crate::level_editor::remap::{RemapKind, RemapPair, apply_remap, collect_unknown};
use crate::level_editor::state::Damage;
use crate::undo::EditAction;

fn specials_for(session: &Session, kind: RemapKind) -> Option<&[SpecialDef]> {
    let project = session.project.as_ref()?;
    match kind {
        RemapKind::LineSpecial => Some(&project.line_specials),
        RemapKind::SectorSpecial => Some(&project.sector_specials),
        RemapKind::Thing | RemapKind::Texture | RemapKind::Flat => None,
    }
}

fn special_desc(specials: &[SpecialDef], value: i32) -> Option<&str> {
    specials
        .iter()
        .find(|s| s.value == value)
        .map(|s| s.desc.as_str())
}

/// Special kinds label a row by its description; the row keeps the numeric value for Apply.
fn rebuild_rows(
    remap: &mut RemapDraft,
    session: &mut Session,
    editor: &LevelEditorState,
    kind: RemapKind,
) {
    remap.kind = kind;
    session.ensure_assets();
    let specials = specials_for(session, kind);
    let unknown = match &editor.map {
        Some(map) => collect_unknown(map, kind, session.assets.as_ref(), specials),
        None => Vec::new(),
    };
    remap.rows = unknown
        .into_iter()
        .map(|from| {
            let desc = specials.and_then(|sp| special_desc(sp, from.parse::<i32>().ok()?));
            RemapRow {
                label: desc.map_or_else(|| from.clone(), str::to_owned),
                from,
                to: Draft::new(String::new()),
            }
        })
        .collect();
}

pub(crate) fn populate(remap: &mut RemapDraft, session: &mut Session, editor: &LevelEditorState) {
    rebuild_rows(remap, session, editor, RemapKind::Thing);
    remap.status.clear();
}

pub(crate) fn kind_changed(
    remap: &mut RemapDraft,
    session: &mut Session,
    editor: &LevelEditorState,
    kind: RemapKind,
) {
    rebuild_rows(remap, session, editor, kind);
}

/// A special's description resolves to its numeric value; other text passes through.
fn resolve(specials: Option<&[SpecialDef]>, text: &str) -> String {
    specials
        .and_then(|sp| {
            sp.iter()
                .find(|d| d.desc.eq_ignore_ascii_case(text.trim()))
                .map(|d| d.value.to_string())
        })
        .unwrap_or_else(|| text.to_owned())
}

/// Why `to` is no value of `kind`, if it is not.
fn rejects(kind: RemapKind, to: &str) -> Option<&'static str> {
    match kind {
        RemapKind::Thing | RemapKind::LineSpecial | RemapKind::SectorSpecial => {
            to.parse::<i32>().is_err().then_some("not a number")
        }
        RemapKind::Texture | RemapKind::Flat => {
            Name8::from_dwd_field(to).is_err().then_some("not a name")
        }
    }
}

pub(crate) fn apply(
    remap: &mut RemapDraft,
    session: &mut Session,
    editor: &mut LevelEditorState,
) -> Damage {
    let kind = remap.kind;
    let specials = specials_for(session, kind);
    let mut pairs = Vec::with_capacity(remap.rows.len());
    let mut skipped: Option<(usize, &str)> = None;
    for row in &remap.rows {
        let to = row.to.text().trim();
        if to.is_empty() {
            continue;
        }
        let to = resolve(specials, to);
        match rejects(kind, &to) {
            Some(reason) => skipped.get_or_insert((0, reason)).0 += 1,
            None => pairs.push(RemapPair {
                from: row.from.clone(),
                to,
            }),
        }
    }
    let (damage, changed) = match &mut editor.map {
        Some(map) if !pairs.is_empty() => {
            editor.undo.record(EditAction::RemapApply, map);
            let changed = apply_remap(map, kind, &pairs);
            if changed > 0 {
                editor.undo.mark_dirty();
                (Damage::Edited, changed)
            } else {
                editor.undo.discard_last();
                (Damage::None, 0)
            }
        }
        Some(_) => (Damage::None, 0),
        None => return Damage::None,
    };
    remap.status = match skipped {
        Some((count, reason)) => format!("changed {changed} fields, {count} skipped ({reason})"),
        None => format!("changed {changed} fields"),
    };
    rebuild_rows(remap, session, editor, kind);
    damage
}
