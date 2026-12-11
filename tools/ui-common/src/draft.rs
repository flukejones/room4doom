use std::mem;
use std::ops::RangeInclusive;

use iced::Element;
use iced::alignment::Vertical;
use iced::widget::{self, Row, Widget as _, button};

use crate::metrics::{NUMBER_FIELD_WIDTH, STEP_BUTTON_WIDTH, STEPPER_SPACING};
use crate::widgets::{centered_label, control, text_field};

const HISTORY_LIMIT: usize = 100;

/// A key aimed at the focused field's draft history.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DraftKey {
    Undo,
    Redo,
    Step(i32),
}

pub struct Draft {
    text: String,
    baseline: String,
    undo: Vec<String>,
    redo: Vec<String>,
}

pub struct NumberField {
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
            text: value.to_string(),
            value,
            range,
            undo: Vec::new(),
        }
    }

    pub fn input(&mut self, text: String) {
        self.text = text;
        if let Some(typed) = self.typed().filter(|typed| self.range.contains(typed)) {
            self.set_value(typed);
        }
    }

    pub fn step(&mut self, delta: i32) -> i32 {
        let target = self.typed().unwrap_or(self.value).saturating_add(delta);
        self.apply(target)
    }

    pub fn commit(&mut self) -> i32 {
        self.apply(self.typed().unwrap_or(self.value))
    }

    pub fn undo(&mut self) -> bool {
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

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn value(&self) -> i32 {
        self.value
    }

    fn can_decrease(&self) -> bool {
        self.typed().unwrap_or(self.value) > *self.range.start()
    }

    fn can_increase(&self) -> bool {
        self.typed().unwrap_or(self.value) < *self.range.end()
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

pub fn number_field<'a, M: Clone + 'a>(
    id: widget::Id,
    field: &'a NumberField,
    on_input: impl Fn(String) -> M + 'a,
    on_step: impl Fn(i32) -> M + 'a,
    on_submit: M,
) -> Element<'a, M> {
    let decrease = field.can_decrease().then(|| on_step(-1));
    let increase = field.can_increase().then(|| on_step(1));
    let input: Element<'a, M> = text_field(id, "", field.text())
        .on_input(on_input)
        .on_submit(on_submit)
        .boxed();
    Row::with_children([
        step_button("\u{2212}", decrease),
        input,
        step_button("+", increase),
    ])
    .spacing(STEPPER_SPACING)
    .align_y(Vertical::Center)
    .width(NUMBER_FIELD_WIDTH)
    .boxed()
}

fn step_button<'a, M: Clone + 'a>(glyph: &'a str, press: Option<M>) -> Element<'a, M> {
    control(centered_label(glyph))
        .width(STEP_BUTTON_WIDTH)
        .on_press_maybe(press)
        .style(button::secondary)
        .boxed()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typing_stepping_undo_and_bounds() {
        let mut field = NumberField::new(6, 3..=32);
        field.input("1".into());
        field.input("12".into());
        assert_eq!(field.commit(), 12);
        assert_eq!(field.step(100), 32);
        assert_eq!(field.step(-100), 3);
        field.input("x".into());
        assert_eq!(field.commit(), 3);
        assert_eq!(field.text(), "3");
        assert!(field.undo());
        assert_eq!(field.text(), "32");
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
        field.input("99".into());
        assert_eq!(field.value(), 6);
        assert!(field.can_decrease() && !field.can_increase());
        field.input("x".into());
        assert!(field.can_decrease() && field.can_increase());
    }
}
