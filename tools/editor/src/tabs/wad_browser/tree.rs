//! The source tree: loaded WADs, then the project folder.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use editor_core::{Project, load_map_ron};
use iced::Length;
use iced::widget::{Column, Text, Widget as _};
use ui_common::Element;
use ui_common::metrics::GAP;
use ui_common::widgets::{Button, Icon, List, ListRow};

use super::preview::{Content, Wireframe};
use super::{MapSource, Message, TREE_LIST, WadTab, lumps};
use crate::app::action::Action;
use crate::app::session::Session;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) enum NodeKey {
    Wad(usize),
    Dir(PathBuf),
    File(PathBuf),
}

#[derive(Clone)]
enum Leaf {
    Wad(usize),
    File(PathBuf),
}

pub(super) struct TreeNode {
    key: NodeKey,
    label: String,
    depth: u16,
    pub(super) expandable: bool,
    pub(super) expanded: bool,
    leaf: Option<Leaf>,
}

impl WadTab {
    pub(super) fn rebuild_tree(&mut self, session: &Session) {
        let selected = self
            .selected_node
            .and_then(|index| self.nodes.get(index))
            .map(|node| node.key.clone());
        let mut nodes: Vec<TreeNode> = self
            .wads
            .iter()
            .enumerate()
            .map(|(index, loaded)| TreeNode {
                key: NodeKey::Wad(index),
                label: format!(
                    "{} ({})",
                    loaded.name,
                    if loaded.is_iwad { "iwad" } else { "pwad" }
                ),
                depth: 0,
                expandable: false,
                expanded: false,
                leaf: Some(Leaf::Wad(index)),
            })
            .collect();
        if let Some(dir) = session.project.as_ref().and_then(Project::dir) {
            append_directory(&mut nodes, dir, 0, &self.expanded);
        }
        self.nodes = nodes;
        self.selected_node =
            selected.and_then(|key| self.nodes.iter().position(|node| node.key == key));
    }

    pub(super) fn toggle(&mut self, index: usize, session: &Session) {
        let Some(node) = self.nodes.get(index).filter(|node| node.expandable) else {
            return;
        };
        let key = node.key.clone();
        if !self.expanded.remove(&key) {
            self.expanded.insert(key);
        }
        self.rebuild_tree(session);
    }

    pub(super) fn select_node(&mut self, index: usize) {
        let Some(node) = self.nodes.get(index) else {
            return;
        };
        let leaf = node.leaf.clone();
        self.selected_node = Some(index);
        self.selected_map = None;
        self.selected_lump = None;
        self.preview.clear();
        self.selected_wad = match leaf {
            Some(Leaf::Wad(wad)) => Some(wad),
            Some(Leaf::File(_)) | None => None,
        };
        if let Some(wad) = self.selected_wad {
            self.lumps = lumps::rows(&self.wads[wad].wad);
            self.filter_lumps();
        } else if let Some(Leaf::File(path)) = leaf {
            self.show_file(&path);
        }
    }

    pub(super) fn activate_node(&mut self, index: usize) -> Action {
        self.select_node(index);
        self.open_map()
    }

    fn show_file(&mut self, path: &Path) {
        self.preview.title = file_name(path);
        if path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("ron"))
        {
            match load_map_ron(path) {
                Ok(map) => {
                    self.selected_map = Some(MapSource::Ron(path.to_path_buf()));
                    self.preview.content = Content::Wireframe(Wireframe::from_map(&map));
                    return;
                }
                Err(error) => log::error!("Preview {}: {error}", path.display()),
            }
        }
        self.preview.content = Content::Text(match fs::metadata(path) {
            Ok(meta) => format!("{}\n{} bytes", path.display(), meta.len()),
            Err(error) => format!("{}\n{error}", path.display()),
        });
    }

    pub(super) fn tree_view(&self) -> Element<'_, Message> {
        let list = List::new(self.nodes.len(), move |index| {
            let node = &self.nodes[index];
            let kind = if matches!(node.leaf, Some(Leaf::File(_))) {
                Icon::FileGeneric
            } else {
                Icon::Folder
            };
            let row = ListRow::new(node.label.as_str())
                .indent(node.depth)
                .icon(kind)
                .selected(self.selected_node == Some(index))
                .on_press(Message::Node(index));
            if node.expandable {
                row.expander(node.expanded, Message::Toggle(index)).boxed()
            } else {
                row.leaf().boxed()
            }
        })
        .id(TREE_LIST)
        .reveal(self.selected_node)
        .boxed();
        Column::with_children([
            Text::new("Project").boxed(),
            Button::new("Load PWAD…")
                .on_press(Message::LoadPwad)
                .boxed(),
            list,
        ])
        .spacing(GAP)
        .width(Length::Fill)
        .height(Length::Fill)
        .boxed()
    }
}

fn append_directory(
    nodes: &mut Vec<TreeNode>,
    dir: &Path,
    depth: u16,
    expanded: &HashSet<NodeKey>,
) {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) => {
            log::warn!("List {}: {error}", dir.display());
            return;
        }
    };
    let mut entries: Vec<_> = entries.flatten().collect();
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        let path = entry.path();
        let is_dir = path.is_dir();
        let key = if is_dir {
            NodeKey::Dir(path.clone())
        } else {
            NodeKey::File(path.clone())
        };
        let open = expanded.contains(&key);
        nodes.push(TreeNode {
            key,
            label: entry.file_name().to_string_lossy().into_owned(),
            depth,
            expandable: is_dir,
            expanded: open,
            leaf: (!is_dir).then(|| Leaf::File(path.clone())),
        });
        if is_dir && open {
            append_directory(nodes, &path, depth + 1, expanded);
        }
    }
}

pub(super) fn file_name(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}

pub(super) fn file_stem(path: &Path) -> String {
    path.file_stem().map_or_else(
        || path.display().to_string(),
        |stem| stem.to_string_lossy().into_owned(),
    )
}
