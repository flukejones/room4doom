use std::mem;
use std::ops::RangeInclusive;

use iced::widget;

const HISTORY_LIMIT: usize = 100;

/// A key aimed at the focused field's draft history.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DraftKey {
    Undo,
    Redo,
    Step(i32),
}

/// What a `NumberInput` publishes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NumberEvent {
    Input(String),
    Step(i32),
    Submit,
}

pub struct Draft {
    text: String,
    baseline: String,
    undo: Vec<String>,
    redo: Vec<String>,
}

pub struct NumberField {
    id: widget::Id,
    text: String,
    value: i32,
    range: RangeInclusive<i32>,
    undo: Vec<i32>,
}

impl Draft {
    pub fn new(text: String) -> Self {
        Self {
            baseline: text.clone(),
            text,
            undo: Vec::new(),
            redo: Vec::new(),
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn edit(&mut self, text: String) {
        if text == self.text {
            return;
        }
        self.undo.push(mem::replace(&mut self.text, text));
        if self.undo.len() > HISTORY_LIMIT {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    pub fn undo(&mut self) -> bool {
        let Some(previous) = self.undo.pop() else {
            return false;
        };
        self.redo.push(mem::replace(&mut self.text, previous));
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(next) = self.redo.pop() else {
            return false;
        };
        self.undo.push(mem::replace(&mut self.text, next));
        true
    }

    pub fn is_changed(&self) -> bool {
        self.text != self.baseline
    }

    pub fn has_history(&self) -> bool {
        !self.undo.is_empty() || !self.redo.is_empty()
    }

    pub fn take(&mut self) -> String {
        self.baseline = self.text.clone();
        self.text.clone()
    }
}

impl NumberField {
    pub fn new(value: i32, range: RangeInclusive<i32>) -> Self {
        assert!(!range.is_empty(), "number field needs an ordered range");
        let value = value.clamp(*range.start(), *range.end());
        Self {
            id: widget::Id::unique(),
            text: value.to_string(),
            value,
            range,
            undo: Vec::new(),
        }
    }

    /// The id its text input takes, for focus and for routing keys to it.
    pub fn id(&self) -> &widget::Id {
        &self.id
    }

    /// Show `value` with no history, keeping the id so a focused input stays this field's.
    pub fn reset(&mut self, value: i32) {
        self.value = value.clamp(*self.range.start(), *self.range.end());
        self.text = self.value.to_string();
        self.undo.clear();
    }

    /// Typed text moves the value only while it is a number in range; a step or a submit clamps it.
    pub fn update(&mut self, event: NumberEvent) {
        match event {
            NumberEvent::Input(text) => {
                self.text = text;
                if let Some(typed) = self.typed().filter(|typed| self.range.contains(typed)) {
                    self.set_value(typed);
                }
            }
            NumberEvent::Step(delta) => {
                self.step(delta);
            }
            NumberEvent::Submit => {
                self.commit();
            }
        }
    }

    /// Whether the key changed the field; it has no redo.
    pub fn key(&mut self, key: DraftKey) -> bool {
        match key {
            DraftKey::Undo => self.undo(),
            DraftKey::Redo => false,
            DraftKey::Step(delta) => {
                self.step(delta);
                true
            }
        }
    }

    pub fn step(&mut self, delta: i32) -> i32 {
        let target = self.typed().unwrap_or(self.value).saturating_add(delta);
        self.apply(target)
    }

    pub fn commit(&mut self) -> i32 {
        self.apply(self.typed().unwrap_or(self.value))
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn value(&self) -> i32 {
        self.value
    }

    pub(crate) fn can_decrease(&self) -> bool {
        self.typed().unwrap_or(self.value) > *self.range.start()
    }

    pub(crate) fn can_increase(&self) -> bool {
        self.typed().unwrap_or(self.value) < *self.range.end()
    }

    fn undo(&mut self) -> bool {
        if self.text != self.value.to_string() {
            self.text = self.value.to_string();
            return true;
        }
        let Some(previous) = self.undo.pop() else {
            return false;
        };
        self.value = previous;
        self.text = previous.to_string();
        true
    }

    fn typed(&self) -> Option<i32> {
        self.text.trim().parse().ok()
    }

    fn apply(&mut self, target: i32) -> i32 {
        let target = target.clamp(*self.range.start(), *self.range.end());
        self.set_value(target);
        self.text = target.to_string();
        self.value
    }

    fn set_value(&mut self, value: i32) {
        if value == self.value {
            return;
        }
        self.undo.push(mem::replace(&mut self.value, value));
        if self.undo.len() > HISTORY_LIMIT {
            self.undo.remove(0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typing_stepping_undo_and_bounds() {
        let mut field = NumberField::new(6, 3..=32);
        field.update(NumberEvent::Input("1".into()));
        field.update(NumberEvent::Input("12".into()));
        assert_eq!(field.commit(), 12);
        assert_eq!(field.step(100), 32);
        assert_eq!(field.step(-100), 3);
        field.update(NumberEvent::Input("x".into()));
        field.update(NumberEvent::Submit);
        assert_eq!((field.value(), field.text()), (3, "3"));
        assert!(field.key(DraftKey::Undo));
        assert_eq!(field.text(), "32");
        assert!(!field.key(DraftKey::Redo));
        assert!(field.key(DraftKey::Step(-1)));
        assert_eq!(field.value(), 31);
    }

    #[test]
    fn reset_keeps_the_id_and_drops_history() {
        let mut field = NumberField::new(6, 3..=32);
        let id = field.id().clone();
        field.step(1);
        field.update(NumberEvent::Input("x".into()));
        field.reset(99);
        assert_eq!((field.value(), field.text()), (32, "32"));
        assert_eq!(field.id(), &id);
        assert!(
            !field.key(DraftKey::Undo),
            "a reset field has nothing to undo"
        );
    }

    #[test]
    fn draft_undo_redo_walks_edits_and_new_edit_clears_redo() {
        let mut draft = Draft::new("A".into());
        draft.edit("AB".into());
        draft.edit("ABC".into());
        assert!(draft.undo());
        assert_eq!(draft.text(), "AB");
        draft.edit("ABX".into());
        assert!(!draft.redo());
        assert!(draft.is_changed());
    }

    #[test]
    fn draft_take_rebaselines_and_keeps_history() {
        let mut draft = Draft::new("A".into());
        draft.edit("AB".into());
        draft.edit("ABC".into());
        assert_eq!(draft.take(), "ABC");
        assert!(!draft.is_changed());
        assert_eq!(draft.text(), "ABC");
        assert!(draft.undo());
        assert_eq!(draft.text(), "AB");
        assert!(draft.is_changed());
    }

    #[test]
    fn draft_undo_to_baseline_clears_changed() {
        let mut draft = Draft::new("A".into());
        draft.edit("AB".into());
        assert!(draft.is_changed());
        assert!(draft.undo());
        assert!(!draft.is_changed());
    }

    #[test]
    fn steppers_follow_typed_text_beyond_the_bounds() {
        let mut field = NumberField::new(6, 3..=32);
        assert!(field.can_decrease() && field.can_increase());
        field.update(NumberEvent::Input("99".into()));
        assert_eq!(field.value(), 6);
        assert!(field.can_decrease() && !field.can_increase());
        field.update(NumberEvent::Input("x".into()));
        assert!(field.can_decrease() && field.can_increase());
    }
}
