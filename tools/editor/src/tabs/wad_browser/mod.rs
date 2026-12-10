//! Project resources and WAD contents browsing.

mod lumps;
mod preview;
mod tree;

use std::collections::{HashMap, HashSet};
use std::ops::RangeInclusive;
use std::path::PathBuf;
use std::rc::Rc;

use editor_core::{Project, import_wad_map, load_map_ron};
use iced::advanced::mouse::{Click, click};
use iced::widget::scrollable::Viewport;
use iced::widget::{self, Row, Widget as _};
use iced::{Length, Point, mouse};
use ui_common::Element;
use ui_common::metrics::{GAP, ROW_MIN};
use ui_common::splitter::{Pane, splitter};
use ui_common::virtual_list::{ListScroll, scroll_to_index};
use ui_common::widgets::framed;
use wad::WadData;

use self::lumps::{LumpKind, LumpRow};
use self::preview::{Preview, Wireframe};
use self::tree::{NodeKey, TreeNode};
use crate::app::action::Action;
use crate::app::commands::AppCommand;
use crate::app::session::Session;
use crate::assets::EditorAssets;
use crate::gfx::GfxCache;

const TREE_WIDTHS: RangeInclusive<f32> = 180.0..=640.0;
const LUMP_WIDTHS: RangeInclusive<f32> = 240.0..=640.0;
const TREE_LIST: widget::Id = widget::Id::new("wad-tree");
const LUMP_LIST: widget::Id = widget::Id::new("wad-lumps");
const FILTER_FIELD: widget::Id = widget::Id::new("wad-lump-filter");

/// A browser key, routed by the shell while no text field has focus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Nav {
    Up,
    Down,
    Home,
    End,
    Left,
    Right,
    Enter,
}

/// The list a click landed in, so a double click never spans two lists.
#[derive(Clone, Copy, PartialEq, Eq)]
enum List {
    Tree,
    Lumps,
}

#[derive(Clone)]
enum MapSource {
    Wad(usize, String),
    Ron(PathBuf),
}

#[derive(Clone, Debug)]
pub(crate) enum Message {
    Node(usize),
    Toggle(usize),
    /// A lump row, by its index in the WAD.
    Lump(usize),
    Filter(String),
    Kind(Option<LumpKind>),
    TreeScrolled(Viewport),
    LumpsScrolled(Viewport),
    ResizeTree(f32),
    ResizeLumps(f32),
    /// A column drag ended; the widths persist.
    Resized,
    Key(Nav),
    LoadPwad,
    EditMap,
}

struct LoadedWad {
    name: String,
    is_iwad: bool,
    path: PathBuf,
    wad: WadData,
    /// Decoded on the first image preview from this WAD alone.
    assets: Option<EditorAssets>,
    gfx: Option<GfxCache>,
}

/// What the loaded WADs and the tree were built from.
struct SourceKey {
    generation: u64,
    paths: Vec<PathBuf>,
    project_dir: Option<PathBuf>,
    map_count: usize,
}

pub(crate) struct WadTab {
    wads: Vec<LoadedWad>,
    sources: Option<SourceKey>,
    nodes: Vec<TreeNode>,
    expanded: HashSet<NodeKey>,
    selected_node: Option<usize>,
    selected_wad: Option<usize>,
    selected_lump: Option<usize>,
    lumps_focused: bool,
    lumps: Vec<LumpRow>,
    visible_lumps: Vec<usize>,
    kind: Option<LumpKind>,
    /// Uppercased, as lump names are.
    filter: String,
    preview: Preview,
    selected_map: Option<MapSource>,
    wireframes: HashMap<(usize, String), Rc<Wireframe>>,
    tree_scroll: ListScroll,
    lump_scroll: ListScroll,
    last_click: Option<(List, Click)>,
}

impl SourceKey {
    fn read(session: &Session) -> Self {
        let project = session.project.as_ref();
        Self {
            generation: session.resource_generation,
            paths: session.iwad.iter().chain(&session.pwads).cloned().collect(),
            project_dir: project.and_then(Project::dir).map(PathBuf::from),
            map_count: project.map_or(0, |project| project.maps.len()),
        }
    }

    fn matches(&self, session: &Session) -> bool {
        let project = session.project.as_ref();
        self.generation == session.resource_generation
            && self.project_dir.as_deref() == project.and_then(Project::dir)
            && self.map_count == project.map_or(0, |project| project.maps.len())
            && self
                .paths
                .iter()
                .eq(session.iwad.iter().chain(&session.pwads))
    }
}

impl WadTab {
    pub(crate) fn new() -> Self {
        Self {
            wads: Vec::new(),
            sources: None,
            nodes: Vec::new(),
            expanded: HashSet::new(),
            selected_node: None,
            selected_wad: None,
            selected_lump: None,
            lumps_focused: false,
            lumps: Vec::new(),
            visible_lumps: Vec::new(),
            kind: None,
            filter: String::new(),
            preview: Preview::default(),
            selected_map: None,
            wireframes: HashMap::new(),
            tree_scroll: ListScroll::default(),
            lump_scroll: ListScroll::default(),
            last_click: None,
        }
    }

    /// Reload when the WAD set or the project folder changed.
    pub(crate) fn refresh(&mut self, session: &Session) {
        self.sync_sources(session);
    }

    /// Re-read the project folder on activation, keeping WAD decode caches.
    pub(crate) fn activate(&mut self, session: &Session) {
        if !self.sync_sources(session) {
            self.rebuild_tree(session);
        }
    }

    /// Returns whether the tree was rebuilt.
    fn sync_sources(&mut self, session: &Session) -> bool {
        if self
            .sources
            .as_ref()
            .is_some_and(|key| key.matches(session))
        {
            return false;
        }
        let key = SourceKey::read(session);
        let wads_changed = self
            .sources
            .as_ref()
            .is_none_or(|old| old.generation != key.generation || old.paths != key.paths);
        self.sources = Some(key);
        if wads_changed {
            self.load_wads(session);
        }
        self.rebuild_tree(session);
        true
    }

    fn load_wads(&mut self, session: &Session) {
        self.wads.clear();
        self.wireframes.clear();
        let sources = session
            .iwad
            .iter()
            .map(|path| (path, true))
            .chain(session.pwads.iter().map(|path| (path, false)));
        for (path, is_iwad) in sources {
            match WadData::try_new(path) {
                Ok(wad) => self.wads.push(LoadedWad {
                    name: tree::file_name(path),
                    is_iwad,
                    path: path.clone(),
                    wad,
                    assets: None,
                    gfx: None,
                }),
                Err(error) => log::warn!("Skipping unreadable WAD {}: {error}", path.display()),
            }
        }
        self.selected_node = None;
        self.selected_wad = None;
        self.selected_lump = None;
        self.selected_map = None;
        self.lumps.clear();
        self.visible_lumps.clear();
        self.preview.clear();
    }

    pub(crate) fn update(&mut self, session: &mut Session, message: Message) -> Action {
        match message {
            Message::Node(index) => {
                self.lumps_focused = false;
                if self.double_click(List::Tree, index) {
                    return self.activate_node(index);
                }
                self.select_node(index);
            }
            Message::Toggle(index) => self.toggle(index, session),
            Message::Lump(index) => {
                self.lumps_focused = true;
                if self.double_click(List::Lumps, index) {
                    return self.activate_lump(index);
                }
                self.select_lump(index);
            }
            Message::Filter(text) => {
                self.filter = text.to_uppercase();
                self.filter_lumps();
                return self.reveal_lump();
            }
            Message::Kind(kind) => {
                self.kind = kind;
                self.filter_lumps();
                return self.reveal_lump();
            }
            Message::TreeScrolled(viewport) => self.tree_scroll.on_scroll(viewport),
            Message::LumpsScrolled(viewport) => self.lump_scroll.on_scroll(viewport),
            Message::ResizeTree(width) => {
                session.prefs.browser_tree_w = clamped(width, &TREE_WIDTHS);
            }
            Message::ResizeLumps(width) => {
                session.prefs.browser_lump_w = clamped(width, &LUMP_WIDTHS);
            }
            Message::Resized => session.save_prefs(),
            Message::Key(nav) => return self.key(nav, session),
            Message::LoadPwad => return Action::Command(AppCommand::AddPwad),
            Message::EditMap => return self.open_map(),
        }
        Action::None
    }

    /// Whether this click on `index` of `list` follows a click on the same row.
    fn double_click(&mut self, list: List, index: usize) -> bool {
        // A row stands in for the pointer position, so clicks on two rows are never consecutive.
        #[expect(
            clippy::cast_precision_loss,
            reason = "row offsets only need to differ between rows"
        )]
        let at = Point::new(0., index as f32 * ROW_MIN);
        let previous = self
            .last_click
            .filter(|(last, _)| *last == list)
            .map(|(_, previous)| previous);
        let pressed = Click::new(at, mouse::Button::Left, previous);
        self.last_click = Some((list, pressed));
        pressed.kind() != click::Kind::Single
    }

    fn key(&mut self, nav: Nav, session: &Session) -> Action {
        if self.lumps_focused {
            return self.lump_key(nav);
        }
        match nav {
            Nav::Enter => {
                return self
                    .selected_node
                    .map_or(Action::None, |index| self.activate_node(index));
            }
            Nav::Left | Nav::Right => {
                let Some(index) = self.selected_node else {
                    return Action::None;
                };
                let node = &self.nodes[index];
                if node.expandable && node.expanded == (nav == Nav::Left) {
                    self.toggle(index, session);
                } else if nav == Nav::Right && self.selected_wad.is_some() {
                    self.lumps_focused = true;
                }
            }
            Nav::Up | Nav::Down | Nav::Home | Nav::End => {
                if let Some(index) = step(nav, self.selected_node, self.nodes.len()) {
                    self.select_node(index);
                    return Action::Task(scroll_to_index(
                        TREE_LIST,
                        &self.tree_scroll,
                        index,
                        ROW_MIN,
                    ));
                }
            }
        }
        Action::None
    }

    fn lump_key(&mut self, nav: Nav) -> Action {
        match nav {
            Nav::Left => self.lumps_focused = false,
            Nav::Right => {}
            Nav::Enter => {
                return self
                    .selected_lump
                    .map_or(Action::None, |index| self.activate_lump(index));
            }
            Nav::Up | Nav::Down | Nav::Home | Nav::End => {
                let current = self
                    .selected_lump
                    .and_then(|selected| self.visible_lumps.iter().position(|&i| i == selected));
                if let Some(row) = step(nav, current, self.visible_lumps.len()) {
                    self.select_lump(self.visible_lumps[row]);
                    return self.reveal_lump();
                }
            }
        }
        Action::None
    }

    fn open_map(&self) -> Action {
        let Some(source) = &self.selected_map else {
            return Action::None;
        };
        let (name, result) = match source {
            MapSource::Wad(index, name) => {
                let Some(loaded) = self.wads.get(*index) else {
                    return Action::None;
                };
                (
                    name.clone(),
                    import_wad_map(&loaded.wad, name).map_err(|error| error.to_string()),
                )
            }
            MapSource::Ron(path) => (
                tree::file_stem(path),
                load_map_ron(path).map_err(|error| error.to_string()),
            ),
        };
        match result {
            Ok(map) => Action::Command(AppCommand::LoadMap {
                map: Box::new(map),
                name,
            }),
            Err(error) => {
                log::error!("Open map {name}: {error}");
                Action::Status(format!("Could not open {name}: {error}"))
            }
        }
    }

    pub(crate) fn view<'a>(&'a self, session: &'a Session) -> Element<'a, Message> {
        let tree_width = clamped(session.prefs.browser_tree_w, &TREE_WIDTHS);
        let mut columns = Vec::with_capacity(5);
        columns.push(
            framed(self.tree_view())
                .padding(GAP)
                .width(tree_width)
                .height(Length::Fill)
                .boxed(),
        );
        columns.push(splitter(
            tree_width,
            Pane::Before,
            Message::ResizeTree,
            Some(Message::Resized),
        ));
        if self.selected_wad.is_some() {
            let lump_width = clamped(session.prefs.browser_lump_w, &LUMP_WIDTHS);
            columns.push(
                framed(self.lump_view())
                    .padding(GAP)
                    .width(lump_width)
                    .height(Length::Fill)
                    .boxed(),
            );
            columns.push(splitter(
                lump_width,
                Pane::Before,
                Message::ResizeLumps,
                Some(Message::Resized),
            ));
        }
        columns.push(
            framed(self.preview_view())
                .padding(GAP)
                .width(Length::Fill)
                .height(Length::Fill)
                .boxed(),
        );
        Row::with_children(columns)
            .padding(GAP)
            .width(Length::Fill)
            .height(Length::Fill)
            .boxed()
    }
}

/// The row a vertical key moves to; `None` for an empty list or a horizontal key.
fn step(nav: Nav, current: Option<usize>, len: usize) -> Option<usize> {
    let last = len.checked_sub(1)?;
    match nav {
        Nav::Up => Some(current.unwrap_or(0).saturating_sub(1)),
        Nav::Down => Some(current.map_or(0, |index| (index + 1).min(last))),
        Nav::Home => Some(0),
        Nav::End => Some(last),
        Nav::Left | Nav::Right | Nav::Enter => None,
    }
}

fn clamped(width: f32, range: &RangeInclusive<f32>) -> f32 {
    width.clamp(*range.start(), *range.end())
}
