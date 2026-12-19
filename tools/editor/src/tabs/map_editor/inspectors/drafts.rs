//! Inspector drafts: one per shown field, kept per element so a field's history stays with what it edits.

use std::collections::HashMap;
use std::collections::hash_map::Entry;

use editor_core::SectorKey;
use ui_common::draft::Draft;

use super::actions::{fields, owner};
use super::{FieldKey, Owner};
use crate::level_editor::tool::Tool;
use crate::level_editor::{LevelEditorState, ThingTemplate};

/// What decides the shown fields: selection revision, current sector, tool and placement template.
type Trigger = (u64, Option<SectorKey>, Tool, ThingTemplate);

#[derive(Default)]
pub(crate) struct Drafts {
    owners: HashMap<Owner, HashMap<FieldKey, Draft>>,
    /// The trigger the drafts were last read for; `None` forces the next sync.
    synced: Option<Trigger>,
}

fn trigger(editor: &LevelEditorState) -> Trigger {
    (
        editor.selection.revision(),
        editor.current_sector,
        editor.tool,
        editor.thing_template,
    )
}

impl Drafts {
    /// Re-read the shown fields when the selection, current sector, tool or template moved.
    pub(crate) fn sync(&mut self, editor: &LevelEditorState) {
        if self.synced != Some(trigger(editor)) {
            self.refresh(editor);
        }
    }

    /// Keep one draft per shown field; a draft without pending text follows the document.
    pub(crate) fn refresh(&mut self, editor: &LevelEditorState) {
        self.synced = Some(trigger(editor));
        let shown = fields(editor);
        self.owners.retain(|owner, drafts| {
            shown.iter().any(|(current, _)| current == owner)
                || drafts.values().any(Draft::has_history)
        });
        for (owner, texts) in shown {
            let drafts = self.owners.entry(owner).or_default();
            for (key, model) in texts {
                match drafts.entry(key) {
                    Entry::Vacant(slot) => {
                        slot.insert(Draft::new(model));
                    }
                    Entry::Occupied(mut slot) => {
                        let draft = slot.get_mut();
                        if !draft.is_changed() && draft.text() != model {
                            draft.edit(model);
                            draft.take();
                        }
                    }
                }
            }
        }
    }

    /// The shown text of `owner`'s `key` field.
    pub(crate) fn text(&self, owner: &Owner, key: FieldKey) -> &str {
        self.owners
            .get(owner)
            .and_then(|drafts| drafts.get(&key))
            .map_or("", Draft::text)
    }

    /// The shown text of `owner`'s `key` field, when it is a whole number.
    pub(crate) fn number(&self, owner: &Owner, key: FieldKey) -> Option<i32> {
        self.text(owner, key).trim().parse().ok()
    }

    /// Replace the shown `key` text as one undoable step.
    pub(crate) fn edit(&mut self, editor: &LevelEditorState, key: FieldKey, text: String) {
        self.sync(editor);
        if let Some(draft) = self.shown(editor, key) {
            draft.edit(text);
        }
    }

    pub(crate) fn undo(&mut self, editor: &LevelEditorState, key: FieldKey) {
        if let Some(draft) = self.shown(editor, key) {
            draft.undo();
        }
    }

    pub(crate) fn redo(&mut self, editor: &LevelEditorState, key: FieldKey) {
        if let Some(draft) = self.shown(editor, key) {
            draft.redo();
        }
    }

    /// The draft of `key` for the element the selection shows.
    fn shown(&mut self, editor: &LevelEditorState, key: FieldKey) -> Option<&mut Draft> {
        let owner = owner(editor, key)?;
        self.owners.get_mut(&owner)?.get_mut(&key)
    }

    /// Rebaseline `owner`'s changed drafts and return their text.
    pub(crate) fn take_changed(&mut self, owner: &Owner) -> Vec<(FieldKey, String)> {
        let Some(drafts) = self.owners.get_mut(owner) else {
            return Vec::new();
        };
        drafts
            .iter_mut()
            .filter(|(_, draft)| draft.is_changed())
            .map(|(key, draft)| (*key, draft.take()))
            .collect()
    }

    /// Drop `owner`'s drafts and return their text.
    pub(crate) fn discard(&mut self, owner: &Owner) -> Vec<(FieldKey, String)> {
        self.owners
            .remove(owner)
            .into_iter()
            .flatten()
            .map(|(key, draft)| (key, draft.text().to_owned()))
            .collect()
    }
}
