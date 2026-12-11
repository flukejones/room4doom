//! What an open dialog's form does for the host that owns its window, list and lifetime.

use iced::{Size, widget};
use ui_common::Element;
use ui_common::draft::{Draft, NumberField};
use ui_common::virtual_list::ListScroll;

use super::asset_picker::actions::TexBrowseTarget;
use super::{Control, DialogKind, Message, PathField};
use crate::app::action::Action;
use crate::app::commands::AppCommand;
use crate::app::session::Session;
use crate::level_editor::LevelEditorState;
use crate::level_editor::state::Damage;
use crate::tabs::map_editor::MapTab;

/// What a form reads and edits: the session, the open map and the dialog's display scale.
pub(super) struct Cx<'a> {
    pub(super) session: &'a mut Session,
    pub(super) map: &'a mut MapTab,
    pub(super) ratio: f32,
}

/// The host's part of a control: apply an edit, or end the dialog with a command or a pick.
pub(super) enum Reply {
    None,
    Edited(Damage, Action),
    Run(AppCommand),
    Pick(TexBrowseTarget, String),
    Browse(PathField),
}

pub(super) trait Form {
    fn kind(&self) -> DialogKind;

    fn title(&self) -> String;

    fn view<'a>(&'a self, list: &'a ListScroll) -> Element<'a, Message>;

    /// A control of another dialog leaves the form alone.
    fn update(&mut self, cx: &mut Cx<'_>, control: Control) -> Reply;

    fn has_apply(&self) -> bool {
        false
    }

    /// Size that shows the whole form, overriding any saved size.
    fn fitted_size(&self) -> Option<Size> {
        None
    }

    /// The grid entry to keep in view.
    fn active_entry(&self) -> Option<usize> {
        None
    }

    /// Write the typed values.
    fn commit(&mut self, _: &mut Cx<'_>) -> Damage {
        Damage::None
    }

    /// Take up the map as it now is; `false` once what the form edits is gone.
    fn follow_map(&mut self, _: &mut Cx<'_>) -> bool {
        true
    }

    /// `keep` records a live edit as one undo step, else it reverts.
    fn close(&mut self, _: &mut Cx<'_>, _: bool) -> Damage {
        Damage::None
    }

    /// The edit Apply makes before the dialog closes; `None` keeps the dialog open.
    fn apply(&mut self, _: &mut Cx<'_>) -> Option<(Damage, Action)> {
        Some((Damage::None, Action::None))
    }

    fn number_field(&mut self, _: &widget::Id) -> Option<&mut NumberField> {
        None
    }

    fn text_draft(&mut self, _: &widget::Id) -> Option<&mut Draft> {
        None
    }

    /// Step the number field `id` by `delta` and write it.
    fn step(&mut self, _: &mut Cx<'_>, _: &widget::Id, _: i32) -> Damage {
        Damage::None
    }

    /// Re-run the filter after its text changed outside `update`.
    fn refilter(&mut self, _: &mut Session) {}

    /// Re-render previews for `cx.ratio`.
    fn rescale(&mut self, _: &mut Cx<'_>) {}

    fn picked(&mut self, _: PathField, _: String) {}

    fn nudge(&mut self, _: &mut Cx<'_>, _: i32, _: i32, _: bool) -> Damage {
        Damage::None
    }

    /// The map's geometry was healed.
    fn healed(&mut self, _: &LevelEditorState) {}

    /// Stays open, and keeps its draft, when another document opens.
    fn outlives_document(&self) -> bool {
        false
    }
}
