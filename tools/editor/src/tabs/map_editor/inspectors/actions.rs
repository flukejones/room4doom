//! Inspector values derived from the selection, and the edits committed drafts make. Invalid text keeps the existing value.

use editor_core::{LineDef, LineFlags, LineKey, Name8, Sector, SideDef, Thing, ThingFlags};

use super::{
    DRAW_FIELDS, DrawField, FieldKey, Owner, SECTOR_FIELDS, SIDE_PARTS, SectorField, SideField,
};
use crate::dialogs::DialogRequest;
use crate::dialogs::asset_picker::actions::TexBrowseTarget;
use crate::level_editor::state::{Damage, FlatSlot, TexSlot};
use crate::level_editor::tool::Tool;
use crate::level_editor::{DrawBrush, LevelEditorState, ThingTemplate, default_sector};
use crate::tabs::map_editor::MapTab;

/// Side texture and offset overrides; `None` keeps the side's value.
#[derive(Clone, Copy, Default)]
struct SideEdit {
    top: Option<Name8>,
    middle: Option<Name8>,
    bottom: Option<Name8>,
    x: Option<i32>,
    y: Option<i32>,
}

/// Line overrides; only touched flag bits and fields change.
#[derive(Default)]
struct LineEdit {
    flag_set: LineFlags,
    flag_on: LineFlags,
    special: Option<i32>,
    tag: Option<i32>,
    front: SideEdit,
    back: SideEdit,
}

/// Thing overrides; only touched option bits and fields change.
#[derive(Default)]
struct ThingEdit {
    kind: Option<i32>,
    angle: Option<i32>,
    opt_set: ThingFlags,
    opt_on: ThingFlags,
}

fn number(text: &str) -> Option<i32> {
    text.trim().parse().ok()
}

/// A typed texture name; an invalid one clears the slot.
fn texture(text: &str) -> Name8 {
    Name8::from_dwd_field(text.trim()).unwrap_or(Name8::EMPTY)
}

fn parse_or(text: &str, fallback: i32) -> i32 {
    number(text).unwrap_or(fallback)
}

fn name_or(text: &str, fallback: Name8) -> Name8 {
    Name8::from_dwd_field(text.trim()).unwrap_or(fallback)
}

impl SideEdit {
    fn set(&mut self, part: SideField, text: &str) {
        match part {
            SideField::Top => self.top = Some(texture(text)),
            SideField::Middle => self.middle = Some(texture(text)),
            SideField::Bottom => self.bottom = Some(texture(text)),
            SideField::X => self.x = number(text),
            SideField::Y => self.y = number(text),
        }
    }

    fn apply_to(&self, old: &SideDef) -> SideDef {
        SideDef {
            x_offset: self.x.unwrap_or(old.x_offset),
            y_offset: self.y.unwrap_or(old.y_offset),
            top_tex: self.top.unwrap_or(old.top_tex),
            bottom_tex: self.bottom.unwrap_or(old.bottom_tex),
            middle_tex: self.middle.unwrap_or(old.middle_tex),
            sector: old.sector,
        }
    }
}

impl LineEdit {
    fn set(&mut self, key: FieldKey, text: &str) {
        match key {
            FieldKey::LineSpecial => self.special = number(text),
            FieldKey::LineTag => self.tag = number(text),
            FieldKey::Side {
                back: false,
                part,
            } => self.front.set(part, text),
            FieldKey::Side {
                back: true,
                part,
            } => self.back.set(part, text),
            FieldKey::Sector(_) | FieldKey::ThingAngle | FieldKey::Draw(_) => {}
        }
    }

    fn apply_to(&self, old: &LineDef) -> LineDef {
        // bitflags `!` masks to known flags; raw masks preserve pass-through bits.
        let flags = LineFlags::from_bits_retain(
            (old.flags.bits() & !self.flag_set.bits()) | self.flag_on.bits(),
        );
        LineDef {
            v1: old.v1,
            v2: old.v2,
            flags,
            special: self.special.unwrap_or(old.special),
            tag: self.tag.unwrap_or(old.tag),
            front: self.front.apply_to(&old.front),
            back: old.back.map(|back| self.back.apply_to(&back)),
        }
    }
}

impl ThingEdit {
    fn options(&self, old: ThingFlags) -> ThingFlags {
        // Raw-bit mask preserves pass-through bits.
        ThingFlags::from_bits_retain((old.bits() & !self.opt_set.bits()) | self.opt_on.bits())
    }

    fn apply_to(&self, old: &Thing) -> Thing {
        Thing {
            angle: self.angle.unwrap_or(old.angle),
            kind: self.kind.unwrap_or(old.kind),
            options: self.options(old.options),
            ..*old
        }
    }

    fn apply_template(&self, template: &mut ThingTemplate) {
        template.angle = self.angle.unwrap_or(template.angle);
        template.kind = self.kind.unwrap_or(template.kind);
        template.options = self.options(template.options);
    }
}

/// Common value of `field` across `items`, or `None` when they differ or are empty.
pub(super) fn fold_common<T: Copy + PartialEq, I>(
    items: &[I],
    field: impl Fn(&I) -> T,
) -> Option<T> {
    let first = field(items.first()?);
    items.iter().all(|i| field(i) == first).then_some(first)
}

/// Shared flag bit across lines; mixed reads as off.
pub(super) fn common_flag(lines: &[LineDef], bit: LineFlags) -> bool {
    fold_common(lines, |l| l.flags.contains(bit)).unwrap_or(false)
}

/// Number as text, or blank for a mixed selection.
fn opt_num(v: Option<i32>) -> String {
    v.map_or_else(String::new, |v| v.to_string())
}

/// Texture as text, or blank for a mixed selection.
fn opt_name(name: Option<Name8>) -> String {
    name.map(|name| name.to_dwd_field().to_owned())
        .unwrap_or_default()
}

pub(super) fn line_keys(editor: &LevelEditorState) -> Vec<LineKey> {
    let mut keys = editor.selected_lines();
    keys.sort_unstable();
    keys
}

/// The selected lines that still exist, with their owner.
pub(super) fn lines(editor: &LevelEditorState) -> Option<(Owner, Vec<LineDef>)> {
    let map = editor.map.as_ref()?;
    let keys = line_keys(editor);
    let lines: Vec<LineDef> = keys
        .iter()
        .filter_map(|key| map.lines.get(*key).copied())
        .collect();
    (!lines.is_empty()).then_some((Owner::Lines(keys), lines))
}

/// The selected things, or the placement template while the THING tool has nothing selected.
pub(super) fn things(editor: &LevelEditorState) -> Option<(Owner, Vec<Thing>)> {
    let map = editor.map.as_ref()?;
    let mut keys = editor.selected_things();
    keys.sort_unstable();
    let things: Vec<Thing> = keys
        .iter()
        .filter_map(|key| map.things.get(*key).copied())
        .collect();
    if !things.is_empty() {
        return Some((Owner::Things(keys), things));
    }
    (editor.tool == Tool::Thing).then_some((Owner::Template, Vec::new()))
}

pub(super) fn sector(editor: &LevelEditorState) -> Option<(Owner, Sector)> {
    let key = editor.current_sector?;
    let sector = *editor.map.as_ref()?.sectors.get(key)?;
    Some((Owner::Sector(key), sector))
}

pub(crate) fn owner(editor: &LevelEditorState, key: FieldKey) -> Option<Owner> {
    match key {
        FieldKey::LineSpecial
        | FieldKey::LineTag
        | FieldKey::Side {
            ..
        } => lines(editor).map(|(owner, _)| owner),
        FieldKey::Sector(_) => sector(editor).map(|(owner, _)| owner),
        FieldKey::ThingAngle => things(editor).map(|(owner, _)| owner),
        FieldKey::Draw(_) => Some(Owner::Brush),
    }
}

fn side_text(lines: &[LineDef], back: bool, part: SideField) -> String {
    let side = |line: &LineDef| if back { line.back } else { Some(line.front) };
    let name = |pick: fn(&SideDef) -> Name8| {
        opt_name(fold_common(lines, |line| side(line).map(|s| pick(&s))).flatten())
    };
    let offset = |pick: fn(&SideDef) -> i32| {
        opt_num(fold_common(lines, |line| side(line).map(|s| pick(&s))).flatten())
    };
    match part {
        SideField::Top => name(|s| s.top_tex),
        SideField::Middle => name(|s| s.middle_tex),
        SideField::Bottom => name(|s| s.bottom_tex),
        SideField::X => offset(|s| s.x_offset),
        SideField::Y => offset(|s| s.y_offset),
    }
}

fn sector_text(sector: &Sector, field: SectorField) -> String {
    match field {
        SectorField::Floor => sector.floor_height.to_string(),
        SectorField::Ceiling => sector.ceil_height.to_string(),
        SectorField::Light => sector.light_level.to_string(),
        SectorField::Special => sector.special.to_string(),
        SectorField::Tag => sector.tag.to_string(),
        SectorField::FloorFlat => sector.floor_flat.to_dwd_field().to_owned(),
        SectorField::CeilingFlat => sector.ceil_flat.to_dwd_field().to_owned(),
    }
}

fn draw_text(brush: &DrawBrush, field: DrawField) -> String {
    match field {
        DrawField::Floor => brush.floor_h.to_string(),
        DrawField::Ceiling => brush.ceil_h.to_string(),
        DrawField::FloorFlat => brush.floor_flat.to_dwd_field().to_owned(),
        DrawField::CeilingFlat => brush.ceil_flat.to_dwd_field().to_owned(),
        DrawField::Wall => brush.wall_tex.to_dwd_field().to_owned(),
    }
}

/// Every field the inspectors show, grouped by owner, with the document's value as text.
pub(crate) fn fields(editor: &LevelEditorState) -> Vec<(Owner, Vec<(FieldKey, String)>)> {
    let mut fields = Vec::with_capacity(4);
    if let Some((owner, lines)) = lines(editor) {
        let mut texts = vec![
            (
                FieldKey::LineSpecial,
                opt_num(fold_common(&lines, |l| l.special)),
            ),
            (FieldKey::LineTag, opt_num(fold_common(&lines, |l| l.tag))),
        ];
        for back in [false, true] {
            texts.extend(SIDE_PARTS.map(|part| {
                let key = FieldKey::Side {
                    back,
                    part,
                };
                (key, side_text(&lines, back, part))
            }));
        }
        fields.push((owner, texts));
    }
    if let Some((owner, things)) = things(editor) {
        let angle = match owner {
            Owner::Template => editor.thing_template.angle.to_string(),
            _ => opt_num(fold_common(&things, |t| t.angle)),
        };
        fields.push((owner, vec![(FieldKey::ThingAngle, angle)]));
    }
    if let Some((owner, sector)) = sector(editor) {
        let texts =
            SECTOR_FIELDS.map(|field| (FieldKey::Sector(field), sector_text(&sector, field)));
        fields.push((owner, Vec::from(texts)));
    }
    if matches!(editor.tool, Tool::Draw(_)) {
        let texts =
            DRAW_FIELDS.map(|field| (FieldKey::Draw(field), draw_text(&editor.draw_brush, field)));
        fields.push((Owner::Brush, Vec::from(texts)));
    }
    fields
}

fn sector_with(sector: Sector, field: SectorField, text: &str) -> Sector {
    match field {
        SectorField::Floor => Sector {
            floor_height: parse_or(text, sector.floor_height),
            ..sector
        },
        SectorField::Ceiling => Sector {
            ceil_height: parse_or(text, sector.ceil_height),
            ..sector
        },
        SectorField::Light => Sector {
            light_level: parse_or(text, sector.light_level),
            ..sector
        },
        SectorField::Special => Sector {
            special: parse_or(text, sector.special),
            ..sector
        },
        SectorField::Tag => Sector {
            tag: parse_or(text, sector.tag),
            ..sector
        },
        SectorField::FloorFlat => Sector {
            floor_flat: name_or(text, sector.floor_flat),
            ..sector
        },
        SectorField::CeilingFlat => Sector {
            ceil_flat: name_or(text, sector.ceil_flat),
            ..sector
        },
    }
}

fn brush_with(brush: DrawBrush, field: DrawField, text: &str) -> DrawBrush {
    match field {
        DrawField::Floor => DrawBrush {
            floor_h: parse_or(text, brush.floor_h),
            ..brush
        },
        DrawField::Ceiling => DrawBrush {
            ceil_h: parse_or(text, brush.ceil_h),
            ..brush
        },
        DrawField::FloorFlat => DrawBrush {
            floor_flat: name_or(text, brush.floor_flat),
            ..brush
        },
        DrawField::CeilingFlat => DrawBrush {
            ceil_flat: name_or(text, brush.ceil_flat),
            ..brush
        },
        DrawField::Wall => DrawBrush {
            wall_tex: name_or(text, brush.wall_tex),
            ..brush
        },
    }
}

fn apply_things(tab: &mut MapTab, edit: &ThingEdit) -> Damage {
    let mut keys = tab.editor.selected_things();
    if keys.is_empty() {
        edit.apply_template(&mut tab.editor.thing_template);
        return Damage::None;
    }
    keys.sort_unstable();
    tab.editor.apply_things(&keys, |old| edit.apply_to(old))
}

/// Apply the current owners' changed drafts; each section is one undoable edit.
pub(crate) fn commit(tab: &mut MapTab) -> Damage {
    let mut damage = Damage::None;
    if let Some((owner, _)) = lines(&tab.editor) {
        let changed = tab.document.drafts.take_changed(&owner);
        if !changed.is_empty() {
            let mut edit = LineEdit::default();
            for (key, text) in &changed {
                edit.set(*key, text);
            }
            let keys = line_keys(&tab.editor);
            damage = damage.combine(tab.editor.apply_lines(&keys, |old| edit.apply_to(old)));
        }
    }
    if let Some((owner, _)) = things(&tab.editor) {
        let changed = tab.document.drafts.take_changed(&owner);
        if let Some((_, text)) = changed.iter().find(|(key, _)| *key == FieldKey::ThingAngle) {
            let edit = ThingEdit {
                angle: number(text),
                ..ThingEdit::default()
            };
            damage = damage.combine(apply_things(tab, &edit));
        }
    }
    if let Some(key) = tab.editor.current_sector
        && let Some((owner, old)) = sector(&tab.editor)
    {
        let mut new = old;
        for (field, text) in tab.document.drafts.take_changed(&owner) {
            if let FieldKey::Sector(field) = field {
                new = sector_with(new, field, &text);
            }
        }
        if new != old {
            damage = damage.combine(tab.editor.apply_sector(key, new));
        }
    }
    for (key, text) in tab.document.drafts.take_changed(&Owner::Brush) {
        if let FieldKey::Draw(field) = key {
            tab.editor.draw_brush = brush_with(tab.editor.draw_brush, field, &text);
        }
    }
    damage
}

/// Create a sector from the sector panel's text, discarding those drafts.
pub(super) fn new_sector(tab: &mut MapTab) -> Damage {
    let Some((owner, _)) = sector(&tab.editor) else {
        return Damage::None;
    };
    let mut new = default_sector();
    for (key, text) in tab.document.drafts.discard(&owner) {
        if let FieldKey::Sector(field) = key {
            new = sector_with(new, field, &text);
        }
    }
    match tab.editor.new_sector(new) {
        Some(_) => Damage::Edited,
        None => Damage::None,
    }
}

pub(super) fn line_flag(tab: &mut MapTab, bit: LineFlags, on: bool) -> Damage {
    let edit = LineEdit {
        flag_set: bit,
        flag_on: if on { bit } else { LineFlags::empty() },
        ..LineEdit::default()
    };
    let keys = line_keys(&tab.editor);
    tab.editor.apply_lines(&keys, |old| edit.apply_to(old))
}

pub(super) fn thing_type(tab: &mut MapTab, kind: i32) -> Damage {
    let edit = ThingEdit {
        kind: Some(kind),
        ..ThingEdit::default()
    };
    apply_things(tab, &edit)
}

pub(super) fn thing_option(tab: &mut MapTab, bit: ThingFlags, on: bool) -> Damage {
    let edit = ThingEdit {
        opt_set: bit,
        opt_on: if on { bit } else { ThingFlags::empty() },
        ..ThingEdit::default()
    };
    apply_things(tab, &edit)
}

pub(crate) fn side_key(slot: TexSlot) -> FieldKey {
    let (back, part) = match slot {
        TexSlot::FrontTop => (false, SideField::Top),
        TexSlot::FrontMid => (false, SideField::Middle),
        TexSlot::FrontBottom => (false, SideField::Bottom),
        TexSlot::BackTop => (true, SideField::Top),
        TexSlot::BackMid => (true, SideField::Middle),
        TexSlot::BackBottom => (true, SideField::Bottom),
    };
    FieldKey::Side {
        back,
        part,
    }
}

pub(crate) fn flat_key(slot: FlatSlot) -> FieldKey {
    FieldKey::Sector(match slot {
        FlatSlot::Floor => SectorField::FloorFlat,
        FlatSlot::Ceil => SectorField::CeilingFlat,
    })
}

/// The picker request for `target`, opened on the slot's current name.
pub(super) fn asset_request(tab: &MapTab, target: TexBrowseTarget) -> DialogRequest {
    let shown = |key: FieldKey| {
        owner(&tab.editor, key).map(|owner| tab.document.drafts.text(&owner, key).to_owned())
    };
    let brush = &tab.editor.draw_brush;
    let current = match target {
        TexBrowseTarget::LineSlot(slot) => shown(side_key(slot)),
        TexBrowseTarget::SectorSlot(slot) => shown(flat_key(slot)),
        TexBrowseTarget::Brush => Some(brush.wall_tex.to_dwd_field().to_owned()),
        TexBrowseTarget::DrawFloor => Some(brush.floor_flat.to_dwd_field().to_owned()),
        TexBrowseTarget::DrawCeil => Some(brush.ceil_flat.to_dwd_field().to_owned()),
        TexBrowseTarget::Patch => None,
    };
    DialogRequest::AssetPicker {
        target,
        current,
    }
}
