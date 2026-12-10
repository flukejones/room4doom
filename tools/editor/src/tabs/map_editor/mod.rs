//! The map tab: canvas input, selection inspectors, overlays and incremental rendering of the open map.

mod canvas;
mod commands;
mod gesture;
pub(crate) mod inspectors;
mod layout;
mod overlays;
mod preview;
mod render_sync;
mod status;
mod toolbar;

use std::mem;
use std::ops::RangeInclusive;
use std::sync::Arc;
use std::time::{Duration, Instant};

use editor_core::Name8;
use iced::Point;
use ui_common::Element;
use ui_common::appearance::CanvasColors;
use ui_common::draft::NumberField;
use ui_common::menu::{MenuEntry, MenuRow};

use crate::app::action::Action;
use crate::app::session::Session;
use crate::boundary::Tool;
use crate::bsp_anim::{self, BspAnim};
use crate::components::types::ToolKind;
use crate::dialogs::asset_picker::actions::TexBrowseTarget;
use crate::level_editor::LevelEditorState;
use crate::level_editor::state::{Damage, MapClipboard};
use crate::render::cache::MapRender;
use crate::render::input::SelItem;
use crate::render::scene::CanvasOwner;
use crate::render::sync;
use canvas::MapCanvas;
pub(crate) use commands::MapCommand;
use gesture::Gestures;
pub(crate) use gesture::{PointerEvent, PointerKind};
use inspectors::{Drafts, actions};

const POLYGON_SIDES: RangeInclusive<i32> = 3..=32;
/// Spacing inside one compound control, such as a field and its browse button.
const INLINE_SPACING: f32 = 4.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Trim {
    Fillet,
    Chamfer,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum ContextAction {
    Command(MapCommand),
    /// Open the trim panel for the selected corner.
    Trim(Trim),
}

/// A finished line drag waiting for Move or Extrude, with where its choice panel opens.
#[derive(Clone, Copy)]
struct LineDrag {
    at: [f32; 2],
    extrude: bool,
}

#[derive(Clone, Debug)]
pub(crate) enum Message {
    Pointer(PointerEvent),
    Viewport([f32; 2]),
    #[cfg(target_os = "macos")]
    Pinch(f32),
    Command(MapCommand),
    /// A canvas key; a pending line drag reinterprets it as its Move or Extrude choice.
    Key(MapCommand),
    ContextMenu(Point),
    ContextAction(ContextAction),
    DismissContext,
    Inspector(inspectors::Message),
    Toolbar(toolbar::Message),
    HoverCard(overlays::Message),
}

pub(crate) struct MapTab {
    pub(crate) editor: LevelEditorState,
    pub(crate) render: MapRender,
    /// The GPU pipeline keeps this map's buffers while the owner lives.
    owner: Arc<CanvasOwner>,
    pub(crate) bsp_anim: Option<BspAnim>,
    pub(crate) anim_interval_ms: u64,
    pub(crate) anim_keep_all: bool,
    bsp_interval: Duration,
    drafts: Drafts,
    models: inspectors::Models,
    polygon: NumberField,
    trim: Option<Trim>,
    trim_fields: overlays::TrimFields,
    line_drag: Option<LineDrag>,
    gestures: Gestures,
    hover: preview::Hover,
    context: Option<(Point, Vec<MenuEntry<ContextAction>>)>,
    camera_deadline: Option<Instant>,
    light_deadline: Option<Instant>,
    bsp_deadline: Option<Instant>,
    hover_deadline: Option<Instant>,
    /// Damage from a gesture cancelled without the session; applied on the next update or tick.
    deferred: Damage,
    pixel_ratio: f32,
    last_select: ToolKind,
    last_shape: ToolKind,
    inspector_width: f32,
}

fn polygon_sides(editor: &LevelEditorState) -> i32 {
    i32::try_from(editor.ngon_sides)
        .unwrap_or(i32::MAX)
        .clamp(*POLYGON_SIDES.start(), *POLYGON_SIDES.end())
}

/// The canvas context menu for the selection and the point under the pointer.
fn context_entries(editor: &LevelEditorState) -> Vec<MenuEntry<ContextAction>> {
    let command = |shown: bool, label: &str, command: MapCommand| {
        shown.then(|| MenuEntry::Item(MenuRow::new(label, ContextAction::Command(command))))
    };
    let trim = |shown: bool, label: &str, trim: Trim| {
        shown.then(|| MenuEntry::Item(MenuRow::new(label, ContextAction::Trim(trim))))
    };
    let line_selected = editor.selection.items().iter().any(|item| {
        matches!(item, SelItem::Line(key)
            if editor.map.as_ref().is_some_and(|map| map.lines.contains(*key)))
    });
    let selected = !editor.selection.is_empty();
    let fillet = editor.can_fillet();
    let align = editor.can_align();
    let transform = editor.can_transform();
    let at = editor.cursor_world;
    [
        command(line_selected, "Split Line Here", MapCommand::SplitLineHere),
        command(
            editor.selected_vertices().len() > 1,
            "Weld Vertices",
            MapCommand::Weld,
        ),
        command(
            editor.lines_mergeable(),
            "Merge Lines",
            MapCommand::MergeLines,
        ),
        command(
            editor.can_dissolve(),
            "Dissolve Collinear",
            MapCommand::Dissolve,
        ),
        trim(fillet, "Fillet…", Trim::Fillet),
        trim(fillet, "Chamfer…", Trim::Chamfer),
        command(align, "Align X", MapCommand::AlignX),
        command(align, "Align Y", MapCommand::AlignY),
        command(align, "Distribute X", MapCommand::DistributeX),
        command(align, "Distribute Y", MapCommand::DistributeY),
        command(
            editor.can_straighten(),
            "Straighten",
            MapCommand::Straighten,
        ),
        command(transform, "Rotate Clockwise", MapCommand::RotateCw),
        command(transform, "Rotate Counterclockwise", MapCommand::RotateCcw),
        command(transform, "Mirror Horizontal", MapCommand::MirrorH),
        command(transform, "Mirror Vertical", MapCommand::MirrorV),
        command(
            editor.can_add_sector(at),
            "Add Sector",
            MapCommand::AddSector,
        ),
        command(
            editor.can_merge_sectors(),
            "Merge Sectors",
            MapCommand::MergeSectors,
        ),
        command(
            editor.can_unmerge_sector(at),
            "Unmerge Sector",
            MapCommand::UnmergeSector,
        ),
        Some(MenuEntry::Separator),
        command(selected, "Copy", MapCommand::Copy),
        command(selected, "Cut", MapCommand::Cut),
        command(editor.can_paste(), "Paste", MapCommand::Paste),
        command(
            !editor.clipboard.sectors.is_empty(),
            "Paste to Selected",
            MapCommand::PasteSectorToSelected,
        ),
        command(selected, "Delete", MapCommand::Delete),
    ]
    .into_iter()
    .flatten()
    .collect()
}

impl MapTab {
    pub(crate) fn new(editor: LevelEditorState) -> Self {
        let tool = ToolKind::from(editor.tool);
        let last_select = match editor.tool {
            Tool::Select(_) => tool,
            Tool::Draw(_) | Tool::Thing | Tool::Sector | Tool::Launch => ToolKind::Select,
        };
        let last_shape = match editor.tool {
            Tool::Draw(_) => tool,
            Tool::Select(_) | Tool::Thing | Tool::Sector | Tool::Launch => ToolKind::Line,
        };
        let polygon = NumberField::new(polygon_sides(&editor), POLYGON_SIDES);
        Self {
            editor,
            render: MapRender::default(),
            owner: CanvasOwner::new(),
            bsp_anim: None,
            anim_interval_ms: bsp_anim::DEFAULT_INTERVAL_MS,
            anim_keep_all: true,
            bsp_interval: Duration::from_millis(bsp_anim::DEFAULT_INTERVAL_MS),
            drafts: Drafts::default(),
            models: inspectors::Models::default(),
            polygon,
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
            pixel_ratio: 1.,
            last_select,
            last_shape,
            inspector_width: inspectors::WIDTH,
        }
    }

    pub(crate) fn update(
        &mut self,
        session: &mut Session,
        colours: &CanvasColors,
        message: Message,
    ) -> Action {
        let deferred = mem::replace(&mut self.deferred, Damage::None);
        self.apply(session, colours, deferred);
        self.drafts.sync(&self.editor);
        let action = match message {
            Message::Pointer(event) => gesture::pointer(self, session, colours, event),
            Message::Viewport([width, height]) => {
                // A tab switch re-reports the same size; applying it would clear BSP replay.
                if [width, height] != self.editor.camera.viewport() {
                    let damage = self.editor.set_viewport(width, height);
                    self.apply(session, colours, damage);
                }
                Action::None
            }
            #[cfg(target_os = "macos")]
            Message::Pinch(delta) => {
                gesture::pinch(self, session, colours, delta);
                Action::None
            }
            Message::Command(command) | Message::ContextAction(ContextAction::Command(command)) => {
                self.dismiss();
                self.commit_draft(session, colours);
                self.dispatch(session, colours, &[command])
            }
            Message::Key(command) => {
                self.dismiss();
                self.commit_draft(session, colours);
                self.key(session, colours, command)
            }
            Message::ContextMenu(at) => self.open_context(session, colours, at),
            Message::ContextAction(ContextAction::Trim(trim)) => {
                self.dismiss();
                self.trim = Some(trim);
                Action::None
            }
            Message::DismissContext => {
                self.dismiss();
                Action::None
            }
            Message::Inspector(message) => inspectors::update(self, session, colours, message),
            Message::Toolbar(message) => toolbar::update(self, session, colours, message),
            Message::HoverCard(message) => overlays::update(self, session, colours, message),
        };
        self.drafts.sync(&self.editor);
        action
    }

    /// Render `damage`; an edit or restyle may change the values the drafts show.
    pub(crate) fn apply(&mut self, session: &mut Session, colours: &CanvasColors, damage: Damage) {
        render_sync::apply_damage(self, session, colours, damage);
        if matches!(damage, Damage::Edited | Damage::Restyle) {
            self.drafts.refresh(&self.editor);
        }
    }

    /// Run `commands` in order and repaint once for their combined damage.
    fn dispatch(
        &mut self,
        session: &mut Session,
        colours: &CanvasColors,
        commands: &[MapCommand],
    ) -> Action {
        let mut damage = Damage::None;
        let mut actions = Vec::new();
        for &command in commands {
            let (done, action) = self.run(session, command);
            damage = damage.combine(done);
            if !matches!(action, Action::None) {
                actions.push(action);
            }
        }
        self.apply(session, colours, damage);
        match actions.len() {
            0 => Action::None,
            1 => actions.pop().expect("one action"),
            _ => Action::Batch(actions),
        }
    }

    fn key(
        &mut self,
        session: &mut Session,
        colours: &CanvasColors,
        command: MapCommand,
    ) -> Action {
        if self.trim.is_some() {
            if command == MapCommand::CancelOrClear {
                self.trim = None;
            }
            return Action::None;
        }
        let Some(drag) = self.line_drag.as_mut() else {
            return self.dispatch(session, colours, &[command]);
        };
        let choice = match command {
            MapCommand::HeightStep {
                ..
            } => {
                drag.extrude = !drag.extrude;
                return Action::None;
            }
            MapCommand::CommitOrClear if drag.extrude => MapCommand::LineDragExtrude,
            MapCommand::CommitOrClear => MapCommand::LineDragMove,
            MapCommand::CancelOrClear => MapCommand::LineDragCancel,
            _ => return Action::None,
        };
        self.dispatch(session, colours, &[choice])
    }

    fn open_context(&mut self, session: &mut Session, colours: &CanvasColors, at: Point) -> Action {
        if self.trim.is_some() || self.line_drag.is_some() {
            return Action::None;
        }
        self.dismiss();
        self.commit_draft(session, colours);
        let action = self.dispatch(
            session,
            colours,
            &[MapCommand::ContextMenuOpening(at.x, at.y)],
        );
        self.context = Some((at, context_entries(&self.editor)));
        action
    }

    fn dismiss(&mut self) {
        self.context = None;
    }

    pub(crate) fn view<'a>(
        &'a self,
        session: &'a Session,
        colours: &CanvasColors,
    ) -> Element<'a, Message> {
        layout::view(self, session, colours)
    }

    /// Apply every pending inspector edit to the element it was typed for.
    pub(crate) fn commit_draft(&mut self, session: &mut Session, colours: &CanvasColors) {
        let damage = actions::commit(self);
        self.apply(session, colours, damage);
    }

    fn set_polygon(&mut self) {
        self.editor
            .set_ngon_sides(self.polygon.value().unsigned_abs());
    }

    /// Abandon the canvas gesture in flight; an unfinished edit drag leaves the map untouched.
    pub(crate) fn cancel_gesture(&mut self) {
        if self.gestures.cancel() {
            self.deferred = self.deferred.combine(self.editor.discard_gesture());
        }
    }

    pub(crate) fn animating(&self) -> bool {
        self.deferred != Damage::None
            || [
                self.camera_deadline,
                self.light_deadline,
                self.bsp_deadline,
                self.hover_deadline,
            ]
            .iter()
            .any(Option::is_some)
    }

    pub(crate) fn tick(&mut self, session: &mut Session, colours: &CanvasColors, now: Instant) {
        render_sync::tick(self, session, colours, now);
    }

    pub(crate) fn set_pixel_ratio(
        &mut self,
        ratio: f32,
        session: &mut Session,
        colours: &CanvasColors,
    ) {
        if (ratio - self.pixel_ratio).abs() <= f32::EPSILON {
            return;
        }
        self.pixel_ratio = ratio;
        preview::reset(self);
        self.apply(session, colours, Damage::Repaint);
    }

    /// Re-read resources and colours: project specials, thing types, previews and, with a map open, the whole scene.
    pub(crate) fn restyle(&mut self, session: &mut Session, colours: &CanvasColors) {
        self.models = inspectors::Models::new(session);
        preview::reset(self);
        if self.editor.map.is_some() {
            self.apply(session, colours, Damage::Restyle);
        }
    }

    /// Re-read assets edited elsewhere: drop stale previews and reconcile, which repacks atlases only when needed.
    pub(crate) fn sync_assets(&mut self, session: &mut Session, colours: &CanvasColors) {
        if self.editor.map.is_none() || !sync::assets_changed(&self.render, session) {
            return;
        }
        preview::reset(self);
        self.apply(session, colours, Damage::Edited);
    }

    /// Replay a traced BSP build over the map, paced by `anim_interval_ms`.
    pub(crate) fn play_build(
        &mut self,
        session: &Session,
        colours: &CanvasColors,
        events: Vec<rbsp::BuildEvent>,
    ) {
        render_sync::play_build(self, session, colours, events);
    }

    /// Install `editor` for a new document lifetime, keeping the canvas size the mounted canvas already reported.
    pub(crate) fn replace_editor(&mut self, mut editor: LevelEditorState) {
        let [width, height] = self.editor.camera.viewport();
        editor.camera.set_viewport(width, height);
        self.editor = editor;
        self.reset_document();
    }

    /// Drop everything tied to the previous document; the shell installs the next map after.
    pub(crate) fn reset_document(&mut self) {
        self.editor.clipboard = MapClipboard::default();
        self.render = MapRender::default();
        self.owner = CanvasOwner::new();
        self.bsp_anim = None;
        self.drafts.clear();
        self.polygon = NumberField::new(polygon_sides(&self.editor), POLYGON_SIDES);
        self.trim = None;
        self.trim_fields = overlays::TrimFields::default();
        self.line_drag = None;
        self.gestures = Gestures::default();
        self.hover = preview::Hover::default();
        self.context = None;
        self.camera_deadline = None;
        self.light_deadline = None;
        self.bsp_deadline = None;
        self.hover_deadline = None;
        self.deferred = Damage::None;
    }

    /// Put a name chosen in the asset picker into the slot it was opened for.
    pub(crate) fn apply_asset_pick(
        &mut self,
        session: &mut Session,
        colours: &CanvasColors,
        target: TexBrowseTarget,
        name: &str,
    ) {
        let key = match target {
            TexBrowseTarget::LineSlot(slot) => actions::side_key(slot),
            TexBrowseTarget::SectorSlot(slot) => actions::flat_key(slot),
            TexBrowseTarget::Brush | TexBrowseTarget::DrawFloor | TexBrowseTarget::DrawCeil => {
                let Ok(name) = Name8::from_dwd_field(name) else {
                    log::warn!("asset pick {name:?} is not a texture name");
                    return;
                };
                let brush = &mut self.editor.draw_brush;
                match target {
                    TexBrowseTarget::DrawFloor => brush.floor_flat = name,
                    TexBrowseTarget::DrawCeil => brush.ceil_flat = name,
                    _ => brush.wall_tex = name,
                }
                self.drafts.refresh(&self.editor);
                return;
            }
            TexBrowseTarget::Patch => return,
        };
        self.drafts.edit(&self.editor, key, name.to_owned());
        self.commit_draft(session, colours);
    }
}

#[cfg(test)]
mod commands_tests;

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use editor_core::{EditorMap, LineKey, import_wad_map};
    use iced::widget;
    use iced::widget::shader::{self, Program as _};
    use iced::{Event, Rectangle, Size, event, keyboard, mouse};
    use iced_test::simulator;
    use wad::WadData;

    use super::canvas::CanvasState;
    use super::inspectors::{FieldKey, Owner, SideField};
    use super::*;
    use crate::app::preferences::EditorPreferences;
    use crate::boundary::{DrawShape, SelectMode};
    use crate::level_editor::GRID_STEPS;
    use crate::render::view::WorldRect;

    /// Pixels per world unit while clicking a line, so a midpoint hit cannot land on a neighbour.
    const ZOOM: f32 = 8.;

    fn send(tab: &mut MapTab, session: &mut Session, message: Message) -> Action {
        tab.update(session, &CanvasColors::PRINT, message)
    }

    fn pointer(tab: &mut MapTab, session: &mut Session, kind: PointerKind, pos: [f32; 2]) {
        let event = PointerEvent {
            kind,
            pos,
            modifiers: keyboard::Modifiers::default(),
        };
        send(tab, session, Message::Pointer(event));
    }

    fn click(tab: &mut MapTab, session: &mut Session, pos: [f32; 2]) {
        pointer(tab, session, PointerKind::Press(mouse::Button::Left), pos);
        pointer(tab, session, PointerKind::Release(mouse::Button::Left), pos);
    }

    fn type_tag(tab: &mut MapTab, session: &mut Session, text: &str) {
        let edit = inspectors::Message::LineTag(text.to_owned());
        send(tab, session, Message::Inspector(edit));
    }

    /// E1M1 rendered into a 1280×800 canvas with the line selector active.
    fn e1m1() -> (MapTab, Session) {
        let wad = WadData::new(&test_utils::doom1_wad_path());
        let map = import_wad_map(&wad, "E1M1").expect("E1M1 imports");
        let mut editor = LevelEditorState::new();
        editor.load_map(map, "E1M1");
        editor.set_tool(Tool::Select(SelectMode::Line));
        let mut tab = MapTab::new(editor);
        let mut session = Session::new(None, EditorPreferences::default());
        tab.restyle(&mut session, &CanvasColors::PRINT);
        send(&mut tab, &mut session, Message::Viewport([1280., 800.]));
        (tab, session)
    }

    fn middle(tab: &MapTab, key: LineKey) -> [f32; 2] {
        let map = tab.editor.map.as_ref().expect("a map is open");
        let line = map.lines[key];
        let [a, b] = [line.v1, line.v2].map(|vertex| map.vertices[vertex]);
        [a.x.midpoint(b.x), a.y.midpoint(b.y)]
    }

    fn distance(a: [f32; 2], b: [f32; 2]) -> f32 {
        (a[0] - b[0]).hypot(a[1] - b[1])
    }

    fn tag(tab: &MapTab, key: LineKey) -> i32 {
        tab.editor.map.as_ref().expect("a map is open").lines[key].tag
    }

    /// The first line and the line farthest from it, with the view zoomed in on the far one.
    fn far_lines(tab: &mut MapTab) -> (LineKey, LineKey) {
        let map = tab.editor.map.as_ref().expect("a map is open");
        let first = map.lines.keys().next().expect("the map has lines");
        let origin = middle(tab, first);
        let far = map
            .lines
            .keys()
            .max_by(|a, b| {
                distance(origin, middle(tab, *a)).total_cmp(&distance(origin, middle(tab, *b)))
            })
            .expect("the map has lines");
        let [x, y] = middle(tab, far);
        tab.editor.camera.center_on(WorldRect::point(x, y));
        tab.editor.camera.settle();
        tab.editor.camera.set_zoom(ZOOM);
        (first, far)
    }

    /// Click the far line; returns the line the click selected.
    fn click_far(tab: &mut MapTab, session: &mut Session, far: LineKey) -> LineKey {
        let target = tab.editor.camera.world_to_screen(middle(tab, far));
        click(tab, session, target);
        let [SelItem::Line(picked)] = tab.editor.selection.items() else {
            panic!("the click selects one line");
        };
        *picked
    }

    #[test]
    fn inspector_edits_flush_and_stay_with_their_selection() {
        let (mut tab, mut session) = e1m1();
        let (first, far) = far_lines(&mut tab);
        let map = tab.editor.map.as_ref().expect("a map is open");
        let before: BTreeMap<LineKey, i32> = map
            .lines
            .iter()
            .map(|(key, line)| (key, line.tag))
            .collect();
        assert_ne!(before[&first], 7, "the edit must change the tag");
        tab.editor.selection.replace(SelItem::Line(first));

        type_tag(&mut tab, &mut session, "7");
        assert_eq!(
            tag(&tab, first),
            before[&first],
            "typing leaves the draft pending"
        );
        let picked = click_far(&mut tab, &mut session, far);

        assert_ne!(picked, first);
        assert_eq!(
            tag(&tab, first),
            7,
            "the press commits to the line it was typed for"
        );
        for (key, tag_before) in &before {
            if *key != first {
                assert_eq!(tag(&tab, *key), *tag_before, "only the edited line changes");
            }
        }
        let owner = Owner::Lines(vec![first]);
        assert_eq!(tab.drafts.text(&owner, FieldKey::LineTag), "7");
        assert!(
            tab.drafts.take_changed(&owner).is_empty(),
            "the committed draft is no longer pending"
        );
    }

    #[test]
    fn field_history_stays_with_the_edited_selection() {
        let (mut tab, mut session) = e1m1();
        let (first, far) = far_lines(&mut tab);
        tab.editor.selection.replace(SelItem::Line(first));
        type_tag(&mut tab, &mut session, "1");
        type_tag(&mut tab, &mut session, "12");
        let picked = click_far(&mut tab, &mut session, far);
        assert_ne!(picked, first);
        assert_eq!(tag(&tab, first), 12);

        type_tag(&mut tab, &mut session, "5");
        let submit = inspectors::Message::Submit;
        send(&mut tab, &mut session, Message::Inspector(submit.clone()));
        tab.editor.selection.replace(SelItem::Line(first));
        let undo = inspectors::Message::DraftUndo {
            id: FieldKey::LineTag.id(),
        };
        send(&mut tab, &mut session, Message::Inspector(undo));
        send(&mut tab, &mut session, Message::Inspector(submit));

        assert_eq!(
            tag(&tab, first),
            1,
            "undo steps back through the first line's own edits"
        );
        assert_eq!(tag(&tab, picked), 5);
    }

    #[test]
    fn draft_undo_steps_only_the_focused_field() {
        let (mut tab, mut session) = e1m1();
        let map = tab.editor.map.as_ref().expect("a map is open");
        let line = map.lines.keys().next().expect("the map has lines");
        let x_offset = map.lines[line].front.x_offset.to_string();
        assert_ne!(x_offset, "9", "the edit must change the offset");
        tab.editor.selection.replace(SelItem::Line(line));
        type_tag(&mut tab, &mut session, "42");
        let front_x = FieldKey::Side {
            back: false,
            part: SideField::X,
        };
        let edit = inspectors::Message::Side {
            back: false,
            part: SideField::X,
            text: "9".to_owned(),
        };
        send(&mut tab, &mut session, Message::Inspector(edit));
        let owner = Owner::Lines(vec![line]);
        let undo = |tab: &mut MapTab, session: &mut Session, id| {
            let undo = inspectors::Message::DraftUndo {
                id,
            };
            send(tab, session, Message::Inspector(undo));
            (
                tab.drafts.text(&owner, FieldKey::LineTag).to_owned(),
                tab.drafts.text(&owner, front_x).to_owned(),
            )
        };

        let unmatched = undo(&mut tab, &mut session, widget::Id::new("not-a-map-field"));
        assert_eq!(
            unmatched,
            ("42".to_owned(), "9".to_owned()),
            "an unknown id edits nothing"
        );
        let stepped = undo(&mut tab, &mut session, front_x.id());
        assert_eq!(
            stepped,
            ("42".to_owned(), x_offset),
            "only the focused offset steps back"
        );
    }

    #[test]
    fn replacing_the_editor_keeps_the_canvas_size_and_the_sides_field() {
        let mut tab = MapTab::new(LevelEditorState::new());
        let mut session = Session::new(None, EditorPreferences::default());
        send(&mut tab, &mut session, Message::Viewport([1280., 800.]));
        let sides = toolbar::Message::Polygon("7".to_owned());
        send(&mut tab, &mut session, Message::Toolbar(sides));
        assert_eq!(tab.editor.ngon_sides, 7);

        tab.replace_editor(LevelEditorState::new());

        assert_eq!(tab.editor.camera.viewport(), [1280., 800.]);
        assert_eq!(
            u32::try_from(tab.polygon.value()),
            Ok(tab.editor.ngon_sides),
            "the sides field shows what the polygon tool draws"
        );
    }

    /// A tab with no map open and a laid-out canvas.
    fn mapless() -> (MapTab, Session) {
        let mut tab = MapTab::new(LevelEditorState::new());
        let mut session = Session::new(None, EditorPreferences::default());
        send(&mut tab, &mut session, Message::Viewport([1280., 800.]));
        (tab, session)
    }

    /// Click the pick list showing `face`, then its `row`; returns what the pick published.
    fn pick(view: Element<'_, Message>, face: &str, row: &str) -> Vec<Message> {
        let mut ui = simulator(view);
        ui.click(face).expect("a closed pick list shows its face");
        ui.click(row).expect("the open pick list shows the row");
        ui.into_messages().collect()
    }

    #[test]
    fn draw_list_shows_the_active_or_last_shape_and_picks_a_tool() {
        let (mut tab, mut session) = mapless();
        tab.editor.set_tool(Tool::Draw(DrawShape::Ngon));
        assert_eq!(
            tab.last_shape,
            ToolKind::Line,
            "the face must not come from the last shape"
        );

        let picked = pick(toolbar::view(&tab, &session), "Polygon", "Triangle");
        for message in picked {
            send(&mut tab, &mut session, message);
        }
        assert_eq!(
            ToolKind::from(tab.editor.tool),
            ToolKind::Triangle,
            "the picked row is the tool"
        );

        let thing = Message::Command(MapCommand::ToolChanged(ToolKind::Thing));
        send(&mut tab, &mut session, thing);
        assert!(
            simulator(toolbar::view(&tab, &session))
                .find("Triangle")
                .is_ok(),
            "a group without the active tool shows its last-used one"
        );
    }

    #[test]
    fn status_lists_show_the_live_zoom_and_grid_and_apply_picks() {
        let (mut tab, mut session) = mapless();
        let zoom = format!("zoom {:.2}x", tab.editor.camera.zoom_level());
        let grid = format!("grid {}", tab.editor.grid);
        let step = GRID_STEPS
            .iter()
            .copied()
            .find(|&step| step != tab.editor.grid)
            .expect("the grid has another step");

        let mut picked = pick(status::view(&tab), &zoom, "400%");
        picked.extend(pick(status::view(&tab), &grid, &format!("grid {step}")));
        for message in picked {
            send(&mut tab, &mut session, message);
        }

        let level = tab.editor.camera.zoom_level();
        assert!(
            (level - 4.).abs() < 1e-3,
            "400% zooms to 4 pixels per unit, got {level}"
        );
        assert_eq!(tab.editor.grid, step, "the picked row is the grid");
    }

    fn published(action: Option<shader::Action<Message>>) -> (Option<Message>, event::Status) {
        let (message, _, status) = action.expect("the canvas handles the event").into_inner();
        (message, status)
    }

    fn pointer_event(action: Option<shader::Action<Message>>) -> (PointerEvent, event::Status) {
        let (message, status) = published(action);
        let Some(Message::Pointer(event)) = message else {
            panic!("the canvas publishes a pointer event, got {message:?}");
        };
        (event, status)
    }

    #[test]
    fn drag_outside_bounds_keeps_capture_until_release() {
        let tab = MapTab::new(LevelEditorState::new());
        let program = MapCanvas {
            tab: &tab,
            colours: CanvasColors::PRINT,
        };
        let mut state = CanvasState::default();
        let bounds = Rectangle::new(Point::ORIGIN, Size::new(200., 200.));
        let outside = Point::new(-50., -50.);
        let at = |kind, pos| PointerEvent {
            kind,
            pos,
            modifiers: keyboard::Modifiers::default(),
        };

        let press = Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
        let inside = mouse::Cursor::Available(Point::new(50., 50.));
        let pressed = program.update(&mut state, &press, bounds, inside);
        let moved_out = Event::Mouse(mouse::Event::CursorMoved {
            position: outside,
        });
        let cursor = mouse::Cursor::Available(outside);
        let moved = program.update(&mut state, &moved_out, bounds, cursor);
        let release = Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
        let released = program.update(&mut state, &release, bounds, mouse::Cursor::Unavailable);

        let left = mouse::Button::Left;
        let captured = event::Status::Captured;
        assert_eq!(
            pointer_event(pressed),
            (at(PointerKind::Press(left), [50., 50.]), captured)
        );
        assert_eq!(
            pointer_event(moved),
            (at(PointerKind::Move, [-50., -50.]), captured)
        );
        assert_eq!(
            pointer_event(released),
            (at(PointerKind::Release(left), [-50., -50.]), captured)
        );
    }

    #[test]
    fn right_press_opens_context_menu_at_pointer() {
        let mut editor = LevelEditorState::new();
        editor.load_map(EditorMap::default(), "NEW");
        let mut tab = MapTab::new(editor);
        let mut session = Session::new(None, EditorPreferences::default());
        send(&mut tab, &mut session, Message::Viewport([1280., 800.]));
        tab.editor.camera.set_zoom(1.);
        let at = [120., 80.];
        let [x, y] = tab.editor.screen_to_world(at);
        tab.editor.set_tool(Tool::Draw(DrawShape::Rect));
        for corner in [[x - 64., y - 64.], [x + 64., y + 64.]] {
            let screen = tab.editor.camera.world_to_screen(corner);
            tab.editor.tool_click(screen, false);
        }
        let map = tab.editor.map.as_ref().expect("a map is open");
        assert_eq!(
            map.sectors.len(),
            1,
            "the rectangle encloses a room under the pointer"
        );
        let wall = map.lines.keys().next().expect("the room has walls");
        tab.editor.set_tool(Tool::Select(SelectMode::All));
        tab.editor.selection.replace(SelItem::Line(wall));

        let (message, status) = {
            let program = MapCanvas {
                tab: &tab,
                colours: CanvasColors::PRINT,
            };
            let press = Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right));
            let bounds = Rectangle::new(Point::ORIGIN, Size::new(1280., 800.));
            let cursor = mouse::Cursor::Available(Point::new(at[0], at[1]));
            published(program.update(&mut CanvasState::default(), &press, bounds, cursor))
        };
        assert_eq!(status, event::Status::Captured);
        let message = message.expect("a right press publishes a message");
        send(&mut tab, &mut session, message);

        let entry = |label: &str, command| {
            MenuEntry::Item(MenuRow::new(label, ContextAction::Command(command)))
        };
        let expected = vec![
            entry("Split Line Here", MapCommand::SplitLineHere),
            entry("Rotate Clockwise", MapCommand::RotateCw),
            entry("Rotate Counterclockwise", MapCommand::RotateCcw),
            entry("Mirror Horizontal", MapCommand::MirrorH),
            entry("Mirror Vertical", MapCommand::MirrorV),
            MenuEntry::Separator,
            entry("Copy", MapCommand::Copy),
            entry("Cut", MapCommand::Cut),
            entry("Delete", MapCommand::Delete),
        ];
        assert_eq!(tab.context, Some((Point::new(120., 80.), expected)));
    }
}
