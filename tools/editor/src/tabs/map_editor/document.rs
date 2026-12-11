//! Map tab state that belongs to one open document and is rebuilt when another replaces it.

use std::sync::Arc;
use std::time::Instant;

use iced::Point;
use ui_common::draft::NumberField;
use ui_common::menu::MenuEntry;

use super::gesture::Gestures;
use super::inspectors::Drafts;
use super::{ContextAction, LineDrag, POLYGON_SIDES, Trim, overlays, preview};
use crate::bsp_anim::BspAnim;
use crate::level_editor::LevelEditorState;
use crate::level_editor::state::Damage;
use crate::render::cache::MapRender;
use crate::render::scene::CanvasOwner;

pub(crate) struct Document {
    pub(crate) render: MapRender,
    /// The GPU pipeline keeps this map's buffers while the owner lives.
    pub(super) owner: Arc<CanvasOwner>,
    pub(crate) bsp_anim: Option<BspAnim>,
    pub(super) drafts: Drafts,
    pub(super) polygon: NumberField,
    pub(super) trim: Option<Trim>,
    pub(super) trim_fields: overlays::TrimFields,
    pub(super) line_drag: Option<LineDrag>,
    pub(super) gestures: Gestures,
    pub(super) hover: preview::Hover,
    pub(super) context: Option<(Point, Vec<MenuEntry<ContextAction>>)>,
    pub(super) camera_deadline: Option<Instant>,
    pub(super) light_deadline: Option<Instant>,
    pub(super) bsp_deadline: Option<Instant>,
    pub(super) hover_deadline: Option<Instant>,
    /// Damage from a gesture cancelled without the session; applied on the next update or tick.
    pub(super) deferred: Damage,
}

impl Document {
    pub(super) fn new(editor: &LevelEditorState) -> Self {
        Self {
            render: MapRender::default(),
            owner: CanvasOwner::new(),
            bsp_anim: None,
            drafts: Drafts::default(),
            polygon: NumberField::new(polygon_sides(editor), POLYGON_SIDES),
            trim: None,
            trim_fields: overlays::TrimFields::default(),
            line_drag: None,
            gestures: Gestures::default(),
            hover: preview::Hover::default(),
            context: None,
            camera_deadline: None,
            light_deadline: None,
            bsp_deadline: None,
            hover_deadline: None,
            deferred: Damage::None,
        }
    }
}

pub(super) fn polygon_sides(editor: &LevelEditorState) -> i32 {
    i32::try_from(editor.ngon_sides)
        .unwrap_or(i32::MAX)
        .clamp(*POLYGON_SIDES.start(), *POLYGON_SIDES.end())
}
