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

    pub(super) fn toggle(&mut self, index: usize) {
        let Some(node) = self.nodes.get_mut(index) else {
            return;
        };
        let NodeKey::Dir(dir) = &node.key else {
            return;
        };
        let depth = node.depth;
        let below = index + 1;
        if node.expanded {
            node.expanded = false;
            self.expanded.remove(&node.key);
            let end = self.nodes[below..]
                .iter()
                .position(|next| next.depth <= depth)
                .map_or(self.nodes.len(), |offset| below + offset);
            self.nodes.drain(below..end);
            self.selected_node = match self.selected_node {
                Some(selected) if selected >= end => Some(selected - (end - below)),
                Some(selected) if selected >= below => None,
                selected => selected,
            };
        } else {
            node.expanded = true;
            self.expanded.insert(node.key.clone());
            let mut children = Vec::new();
            append_directory(&mut children, dir, depth + 1, &self.expanded);
            let added = children.len();
            self.nodes.splice(below..below, children);
            self.selected_node = self.selected_node.map(|selected| {
                if selected >= below {
                    selected + added
                } else {
                    selected
                }
            });
        }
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

#[cfg(test)]
mod tests {
    use std::env;
    use std::fs;
    use std::path::PathBuf;
    use std::process;

    use editor_core::{Project, ProjectPreferences};

    use super::{NodeKey, WadTab};
    use crate::app::preferences::EditorPreferences;
    use crate::app::session::Session;

    fn project(tag: &str) -> (PathBuf, Session) {
        let root = env::temp_dir().join(format!("room4doom-wad-tree-{tag}-{}", process::id()));
        fs::create_dir_all(root.join("a/inner")).expect("create a/inner");
        fs::create_dir_all(root.join("b")).expect("create b");
        for file in ["a/inner/deep.txt", "a/one.txt", "b/two.txt", "c.txt"] {
            fs::write(root.join(file), b"").expect("write a scratch file");
        }
        let mut session = Session::new(None, EditorPreferences::default());
        session.project = Some(Project {
            dir: Some(root.clone()),
            wadfile: PathBuf::new(),
            bsp_program: String::new(),
            bsp_host: String::new(),
            maps: Vec::new(),
            things: Vec::new(),
            sector_specials: Vec::new(),
            line_specials: Vec::new(),
            animations: Vec::new(),
            imported_patches: Vec::new(),
            textures: Vec::new(),
            settings: ProjectPreferences::default(),
        });
        (root, session)
    }

    fn index_of(tab: &WadTab, key: &NodeKey) -> usize {
        tab.nodes
            .iter()
            .position(|node| node.key == *key)
            .expect("the node is listed")
    }

    fn listing(tab: &WadTab) -> Vec<(NodeKey, String, u16, bool, bool)> {
        tab.nodes
            .iter()
            .map(|node| {
                (
                    node.key.clone(),
                    node.label.clone(),
                    node.depth,
                    node.expandable,
                    node.expanded,
                )
            })
            .collect()
    }

    #[test]
    fn toggling_in_place_matches_a_full_rebuild() {
        let (root, session) = project("rebuild");
        let mut tab = WadTab::new();
        tab.rebuild_tree(&session);

        for dir in ["a", "a/inner", "b", "a", "b", "a", "a/inner"] {
            let index = index_of(&tab, &NodeKey::Dir(root.join(dir)));
            tab.toggle(index);
            let mut rebuilt = WadTab::new();
            rebuilt.expanded.clone_from(&tab.expanded);
            rebuilt.rebuild_tree(&session);
            assert_eq!(listing(&tab), listing(&rebuilt), "after toggling {dir}");
        }
        let shown: Vec<(&str, u16)> = tab
            .nodes
            .iter()
            .map(|node| (node.label.as_str(), node.depth))
            .collect();
        assert_eq!(
            shown,
            [
                ("a", 0),
                ("inner", 1),
                ("one.txt", 1),
                ("b", 0),
                ("c.txt", 0)
            ],
            "a is open, inner and b are closed"
        );

        fs::remove_dir_all(&root).expect("remove the scratch project");
    }

    #[test]
    fn selection_follows_its_node_until_an_ancestor_collapses() {
        let (root, session) = project("selection");
        let mut tab = WadTab::new();
        tab.rebuild_tree(&session);
        let b = NodeKey::Dir(root.join("b"));
        let two = NodeKey::File(root.join("b/two.txt"));

        tab.toggle(index_of(&tab, &b));
        tab.select_node(index_of(&tab, &two));
        for dir in ["a", "a/inner", "a"] {
            let index = index_of(&tab, &NodeKey::Dir(root.join(dir)));
            tab.toggle(index);
            assert_eq!(
                tab.selected_node.map(|selected| &tab.nodes[selected].key),
                Some(&two),
                "after toggling {dir} above the selection"
            );
        }
        tab.toggle(index_of(&tab, &b));
        assert_eq!(
            tab.selected_node, None,
            "two.txt left the list with its folder"
        );

        tab.select_node(index_of(&tab, &b));
        for state in ["open", "closed"] {
            tab.toggle(index_of(&tab, &b));
            assert_eq!(
                tab.selected_node.map(|selected| &tab.nodes[selected].key),
                Some(&b),
                "b stays selected once {state}"
            );
        }

        fs::remove_dir_all(&root).expect("remove the scratch project");
    }
}
