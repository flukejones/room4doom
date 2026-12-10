//! Texture and animation commands. All mutations pass through the tab's undo stack.

use editor_core::{AnimDef, Name8, PatchPlacement, TextureDef};
use ui_common::metrics::ROW_MIN;
use ui_common::virtual_list::scroll_to_index;

use super::{EditAction, Field, PATCH_OFFSETS, TEXTURE_LIST, TextureTab};
use crate::app::action::Action;
use crate::app::session::Session;

impl TextureTab {
    pub(super) fn edit_action(&mut self, session: &mut Session, action: EditAction) {
        match action {
            EditAction::Undo => self.restore(session, false),
            EditAction::Redo => self.restore(session, true),
            EditAction::Copy => self.copy_patch(session),
            EditAction::Cut => {
                self.copy_patch(session);
                if let Some(patch) = self.selected_patch.take() {
                    self.edit_texture(session, |def| {
                        if patch < def.patches.len() {
                            def.patches.remove(patch);
                        }
                    });
                }
            }
            EditAction::Paste => {
                let clipboard = self.clipboard.clone();
                if !clipboard.is_empty() {
                    let mut selected = None;
                    self.edit_texture(session, |def| {
                        for mut patch in clipboard {
                            patch.origin_x = offset(patch.origin_x, 8);
                            patch.origin_y = offset(patch.origin_y, 8);
                            def.patches.push(patch);
                        }
                        selected = def.patches.len().checked_sub(1);
                    });
                    self.selected_patch = selected;
                }
            }
        }
    }

    fn copy_patch(&mut self, session: &Session) {
        if let Some(patch) = self
            .current
            .and_then(|index| session.assets.as_ref()?.textures().get(index))
            .and_then(|def| def.patches.get(self.selected_patch?))
        {
            self.clipboard = vec![*patch];
        }
    }

    fn restore(&mut self, session: &mut Session, redo: bool) {
        let Some(assets) = session.assets.as_mut() else {
            return;
        };
        let stepped = if redo {
            self.history.redo(assets)
        } else {
            self.history.undo(assets)
        };
        let Some(count) = stepped else { return };
        assets.refresh_texture_index();
        session.assets_dirty = true;
        self.numbers.clear();
        self.selected_patch = None;
        let current = self.current.unwrap_or(0);
        self.select(count.checked_sub(1).map(|last| current.min(last)));
    }

    pub(super) fn select(&mut self, index: Option<usize>) {
        if self.current != index {
            self.current = index;
            self.selected_patch = None;
            self.drag = None;
            self.numbers.clear();
        }
    }

    pub(super) fn new_texture(&mut self, session: &mut Session, duplicate: bool) {
        let Some(assets) = session.assets.as_mut() else {
            return;
        };
        let def = if duplicate {
            let Some(source) = self.current.and_then(|index| assets.textures().get(index)) else {
                return;
            };
            source.clone()
        } else {
            TextureDef {
                name: Name8::new("NEWTEX").expect("known-valid name"),
                width: 128,
                height: 128,
                patches: Vec::new(),
            }
        };
        self.history.record(assets);
        let set = assets.textures_vec_mut();
        set.push(def);
        let index = set.len() - 1;
        assets.refresh_texture_index();
        session.assets_dirty = true;
        self.select(Some(index));
    }

    pub(super) fn delete_texture(&mut self, session: &mut Session) {
        let Some(index) = self.current else { return };
        let Some(assets) = session.assets.as_mut() else {
            return;
        };
        if index >= assets.textures().len() {
            return;
        }
        self.history.record(assets);
        assets.textures_vec_mut().remove(index);
        assets.refresh_texture_index();
        let count = assets.textures().len();
        session.assets_dirty = true;
        self.current = None;
        self.select(count.checked_sub(1).map(|last| index.min(last)));
    }

    /// Apply `edit` to the current texture, recording history only when it changes something.
    pub(super) fn edit_texture(
        &mut self,
        session: &mut Session,
        edit: impl FnOnce(&mut TextureDef),
    ) {
        let Some(index) = self.current else { return };
        let Some(assets) = session.assets.as_mut() else {
            return;
        };
        let Some(old) = assets.textures().get(index) else {
            return;
        };
        let mut changed = old.clone();
        edit(&mut changed);
        if &changed == old {
            return;
        }
        self.history.record(assets);
        if let Some(def) = assets.texture_mut(index) {
            *def = changed;
        }
        assets.refresh_texture_index();
        session.assets_dirty = true;
    }

    pub(super) fn apply_animations(&mut self, session: &mut Session, definitions: Vec<AnimDef>) {
        let Some(assets) = session.assets.as_mut() else {
            return;
        };
        if definitions == assets.animations() {
            return;
        }
        self.history.record(assets);
        assets.replace_animations(definitions);
        session.assets_dirty = true;
    }

    pub(super) fn add_patch(&mut self, session: &mut Session, name: &str) {
        let Some(name) = Name8::new(name.trim()).ok().filter(|name| !name.is_empty()) else {
            self.status = "Invalid patch name".to_owned();
            return;
        };
        self.edit_texture(session, |def| {
            def.patches.push(PatchPlacement {
                origin_x: 0,
                origin_y: 0,
                patch: name,
                step_dir: 1,
                colormap: 0,
            });
        });
    }

    pub(super) fn delete_patch(&mut self, session: &mut Session, index: usize) {
        self.edit_texture(session, |def| {
            if index < def.patches.len() {
                def.patches.remove(index);
            }
        });
        self.selected_patch = None;
        self.numbers
            .retain(|field, _| matches!(field, Field::Width | Field::Height));
    }

    pub(super) fn nudge(&mut self, session: &mut Session, x: i32, y: i32) -> Action {
        if let Some(patch) = self.selected_patch {
            self.edit_texture(session, |def| {
                if let Some(patch) = def.patches.get_mut(patch) {
                    patch.origin_x = offset(patch.origin_x, x);
                    patch.origin_y = offset(patch.origin_y, y);
                }
            });
            return Action::None;
        }
        let count = session
            .assets
            .as_ref()
            .map_or(0, |assets| assets.textures().len());
        let Some(last) = count.checked_sub(1) else {
            return Action::None;
        };
        let current = self.current.unwrap_or(0);
        let next = match y.signum() {
            -1 => current.saturating_sub(1),
            1 => (current + 1).min(last),
            _ => return Action::None,
        };
        self.select(Some(next));
        Action::Task(scroll_to_index(
            TEXTURE_LIST,
            &self.texture_scroll,
            next,
            ROW_MIN,
        ))
    }

    pub(super) fn commit_numbers(&mut self, session: &mut Session) {
        let pending: Vec<Field> = self
            .numbers
            .iter()
            .filter(|(_, draft)| draft.pending())
            .map(|(field, _)| *field)
            .collect();
        for field in pending {
            self.commit_number(session, field);
        }
    }

    pub(super) fn commit_number(&mut self, session: &mut Session, field: Field) {
        if let Some(value) = self.numbers.get_mut(&field).map(|draft| {
            draft.model = draft.field.commit();
            draft.model
        }) {
            self.write_number(session, field, value);
        }
    }

    pub(super) fn step_number(&mut self, session: &mut Session, field: Field, delta: i32) {
        if let Some(value) = self.numbers.get_mut(&field).map(|draft| {
            draft.model = draft.field.step(delta);
            draft.model
        }) {
            self.write_number(session, field, value);
        }
    }

    fn write_number(&mut self, session: &mut Session, field: Field, value: i32) {
        self.edit_texture(session, |def| match field {
            Field::Width => def.width = value,
            Field::Height => def.height = value,
            Field::PatchX(index) => {
                if let Some(patch) = def.patches.get_mut(index) {
                    patch.origin_x = value;
                }
            }
            Field::PatchY(index) => {
                if let Some(patch) = def.patches.get_mut(index) {
                    patch.origin_y = value;
                }
            }
        });
    }
}

/// A patch origin moved by `delta`, kept within what a TEXTURE lump stores.
pub(super) fn offset(origin: i32, delta: i32) -> i32 {
    origin
        .saturating_add(delta)
        .clamp(*PATCH_OFFSETS.start(), *PATCH_OFFSETS.end())
}
