//! WAD content classification, the lump list and lump previews.

use std::slice;

use editor_core::Name8;
use iced::Length;
use iced::alignment::Vertical;
use iced::widget::image::Handle;
use iced::widget::{Column, Row, Widget as _, text};
use ui_common::Element;
use ui_common::metrics::{GAP, ROW_MIN};
use ui_common::virtual_list::{scroll_to_index, virtual_list};
use ui_common::widgets::{label, pick_list, row_label, text_field, tool_button};
use wad::WadData;

use super::preview::Content;
use super::{FILTER_FIELD, LUMP_LIST, LoadedWad, MapSource, Message, WadTab};
use crate::app::action::Action;
use crate::assets::EditorAssets;
use crate::gfx::GfxCache;
use crate::tabs::Tab;
use crate::tabs::texture_editor;

const KINDS: [Option<LumpKind>; 13] = [
    None,
    Some(LumpKind::Map),
    Some(LumpKind::MapData),
    Some(LumpKind::Flat),
    Some(LumpKind::Patch),
    Some(LumpKind::Sprite),
    Some(LumpKind::Music),
    Some(LumpKind::Sound),
    Some(LumpKind::Textures),
    Some(LumpKind::Palette),
    Some(LumpKind::Colourmap),
    Some(LumpKind::Text),
    Some(LumpKind::Other),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LumpKind {
    Map,
    MapData,
    Flat,
    Patch,
    Sprite,
    Music,
    Sound,
    Textures,
    Palette,
    Colourmap,
    Text,
    Other,
}

pub(super) struct LumpRow {
    name: String,
    size: usize,
    kind: LumpKind,
}

impl WadTab {
    pub(super) fn filter_lumps(&mut self) {
        self.visible_lumps = self
            .lumps
            .iter()
            .enumerate()
            .filter_map(|(index, row)| {
                (self.kind.is_none_or(|kind| kind == row.kind)
                    && row.name.to_uppercase().contains(&self.filter))
                .then_some(index)
            })
            .collect();
    }

    /// Scroll the selected lump into view when the filter shows it.
    pub(super) fn reveal_lump(&self) -> Action {
        self.selected_lump
            .and_then(|selected| self.visible_lumps.iter().position(|&i| i == selected))
            .map_or(Action::None, |row| {
                Action::Task(scroll_to_index(LUMP_LIST, &self.lump_scroll, row, ROW_MIN))
            })
    }

    pub(super) fn select_lump(&mut self, index: usize) {
        let Some(wad) = self.selected_wad else {
            return;
        };
        let Some(row) = self.lumps.get(index) else {
            return;
        };
        let (name, kind, size) = (row.name.clone(), row.kind, row.size);
        self.selected_lump = Some(index);
        self.selected_map = None;
        self.preview.content = match kind {
            LumpKind::Map => {
                self.selected_map = Some(MapSource::Wad(wad, name.clone()));
                self.map_wireframe(wad, &name).map_or_else(
                    || Content::Text(format!("Unable to read map {name}")),
                    Content::Wireframe,
                )
            }
            LumpKind::Flat | LumpKind::Patch | LumpKind::Sprite => {
                self.lump_image(wad, &name, kind).map_or_else(
                    || Content::Text(format!("Unable to decode {name} ({size} bytes)")),
                    Content::Image,
                )
            }
            LumpKind::Text => Content::Text(
                String::from_utf8_lossy(&self.wads[wad].wad.lumps()[index].data).into_owned(),
            ),
            LumpKind::MapData
            | LumpKind::Music
            | LumpKind::Sound
            | LumpKind::Textures
            | LumpKind::Palette
            | LumpKind::Colourmap
            | LumpKind::Other => Content::Text(format!("{size} bytes")),
        };
        self.preview.title = name;
    }

    /// A flat, patch or sprite decoded against its own WAD's palette.
    fn lump_image(&mut self, index: usize, name: &str, kind: LumpKind) -> Option<Handle> {
        let LoadedWad {
            name: wad_name,
            path,
            wad,
            assets,
            gfx,
            ..
        } = &mut self.wads[index];
        let assets = assets.get_or_insert_with(|| {
            let mut assets = EditorAssets::load(slice::from_ref(path), wad, None);
            assets.set_map_wad(wad_name);
            assets
        });
        let gfx = gfx.get_or_insert_with(|| GfxCache::new(assets));
        if kind == LumpKind::Flat {
            let flat = Name8::new(name).ok()?;
            let num = assets.iwad_flat_num(&flat)?;
            Some(gfx.flat_image(assets, num))
        } else {
            gfx.patch_image(assets, wad, name)
        }
    }

    pub(super) fn activate_lump(&mut self, index: usize) -> Action {
        self.select_lump(index);
        let Some(row) = self.lumps.get(index) else {
            return Action::None;
        };
        if row.kind != LumpKind::Textures {
            return self.open_map();
        }
        let (Some(wad), Ok(lump)) = (self.selected_wad, Name8::new(&row.name)) else {
            return Action::None;
        };
        Action::Batch(vec![
            Action::ShowTab(Tab::Textures),
            Action::Textures(texture_editor::Message::OpenSet {
                wad: self.wads[wad].name.clone(),
                lump,
            }),
        ])
    }

    pub(super) fn lump_view(&self) -> Element<'_, Message> {
        let filter = text_field(FILTER_FIELD, "Filter", &self.filter)
            .on_input(Message::Filter)
            .boxed();
        let kind = Row::with_children([
            label("Kind").boxed(),
            pick_list(
                KINDS,
                Some(self.kind),
                |kind| kind_label(*kind).to_owned(),
                Message::Kind,
            )
            .boxed(),
        ])
        .spacing(GAP)
        .align_y(Vertical::Center)
        .boxed();
        let list = virtual_list(
            LUMP_LIST,
            &self.lump_scroll,
            self.visible_lumps.len(),
            ROW_MIN,
            |row| self.lump_row(self.visible_lumps[row]),
            Message::LumpsScrolled,
        );
        Column::with_children([filter, kind, list])
            .spacing(GAP)
            .width(Length::Fill)
            .height(Length::Fill)
            .boxed()
    }

    fn lump_row(&self, index: usize) -> Element<'_, Message> {
        let row = &self.lumps[index];
        let content = Row::with_children([
            row_label(row.name.as_str()).boxed(),
            label(format!("{} B", row.size))
                .style(text::secondary)
                .boxed(),
        ])
        .spacing(GAP)
        .align_y(Vertical::Center);
        tool_button(content.boxed(), self.selected_lump == Some(index))
            .width(Length::Fill)
            .height(Length::Fill)
            .on_press(Message::Lump(index))
            .boxed()
    }
}

fn kind_label(kind: Option<LumpKind>) -> &'static str {
    match kind {
        None => "All",
        Some(LumpKind::Map) => "Maps",
        Some(LumpKind::MapData) => "Map lumps",
        Some(LumpKind::Flat) => "Flats",
        Some(LumpKind::Patch) => "Patches",
        Some(LumpKind::Sprite) => "Sprites",
        Some(LumpKind::Music) => "Music",
        Some(LumpKind::Sound) => "Sounds",
        Some(LumpKind::Textures) => "Textures",
        Some(LumpKind::Palette) => "Palette",
        Some(LumpKind::Colourmap) => "Colourmap",
        Some(LumpKind::Text) => "Text",
        Some(LumpKind::Other) => "Other",
    }
}

pub(super) fn rows(wad: &WadData) -> Vec<LumpRow> {
    let mut namespace = None;
    wad.lumps()
        .iter()
        .map(|lump| {
            let name = lump.name.as_str();
            let kind = match name {
                "PLAYPAL" => LumpKind::Palette,
                "COLORMAP" => LumpKind::Colourmap,
                "TEXTURE1" | "TEXTURE2" => LumpKind::Textures,
                "F_START" | "FF_START" => {
                    namespace = Some(LumpKind::Flat);
                    LumpKind::Other
                }
                "P_START" | "PP_START" | "P1_START" | "P2_START" | "P3_START" => {
                    namespace = Some(LumpKind::Patch);
                    LumpKind::Other
                }
                "S_START" | "SS_START" => {
                    namespace = Some(LumpKind::Sprite);
                    LumpKind::Other
                }
                "F_END" | "FF_END" | "P_END" | "PP_END" | "P1_END" | "P2_END" | "P3_END"
                | "S_END" | "SS_END" => {
                    namespace = None;
                    LumpKind::Other
                }
                "THINGS" | "LINEDEFS" | "SIDEDEFS" | "VERTEXES" | "SEGS" | "SSECTORS" | "NODES"
                | "SECTORS" | "REJECT" | "BLOCKMAP" | "BEHAVIOR" => LumpKind::MapData,
                _ if is_map_marker(name) => LumpKind::Map,
                _ if namespace.is_some() => namespace.unwrap_or(LumpKind::Other),
                _ if name.starts_with("D_") && lump.data.starts_with(b"MUS\x1a") => LumpKind::Music,
                _ if (name.starts_with("DS") && lump.data.starts_with(&[3, 0]))
                    || name.starts_with("DP") =>
                {
                    LumpKind::Sound
                }
                _ if !lump.data.is_empty()
                    && lump
                        .data
                        .iter()
                        .all(|byte| byte.is_ascii_graphic() || byte.is_ascii_whitespace()) =>
                {
                    LumpKind::Text
                }
                _ => LumpKind::Other,
            };
            LumpRow {
                name: name.to_owned(),
                size: lump.data.len(),
                kind,
            }
        })
        .collect()
}

/// A whole `E#M#` or `MAP##` name; a longer name such as `MAP01TXT` is not a map.
fn is_map_marker(name: &str) -> bool {
    let bytes = name.as_bytes();
    (bytes.len() == 4
        && bytes[0] == b'E'
        && bytes[1].is_ascii_digit()
        && bytes[2] == b'M'
        && bytes[3].is_ascii_digit())
        || (bytes.len() == 5
            && &bytes[..3] == b"MAP"
            && bytes[3].is_ascii_digit()
            && bytes[4].is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use std::env;
    use std::fs;
    use std::path::PathBuf;
    use std::process;

    use wad::WadData;

    use super::{LumpKind, rows};

    /// A PWAD file holding `lumps`, laid out by the WAD format: header, lump data, then the directory.
    fn pwad_file(lumps: &[(&str, &[u8])]) -> PathBuf {
        let data: Vec<u8> = lumps
            .iter()
            .flat_map(|(_, data)| data.iter().copied())
            .collect();
        let count = i32::try_from(lumps.len()).expect("a handful of lumps");
        let directory = 12 + i32::try_from(data.len()).expect("a few bytes of data");
        let mut bytes = b"PWAD".to_vec();
        bytes.extend(count.to_le_bytes());
        bytes.extend(directory.to_le_bytes());
        bytes.extend(&data);
        let mut offset: i32 = 12;
        for (name, data) in lumps {
            let size = i32::try_from(data.len()).expect("a few bytes of data");
            bytes.extend(offset.to_le_bytes());
            bytes.extend(size.to_le_bytes());
            let mut padded = [0u8; 8];
            padded[..name.len()].copy_from_slice(name.as_bytes());
            bytes.extend(padded);
            offset += size;
        }
        let path = env::temp_dir().join(format!("room4doom-lump-kinds-{}.wad", process::id()));
        fs::write(&path, bytes).expect("write the scratch PWAD");
        path
    }

    #[test]
    fn map_markers_are_whole_names_only() {
        let path = pwad_file(&[
            ("E1M1", b""),
            ("THINGS", b"\x01\x02"),
            ("MAP01", b""),
            ("P_START", b""),
            ("MAP01TXT", b"\x01\x02\x03"),
            ("P_END", b""),
        ]);
        let wad = WadData::try_new(&path).expect("the scratch PWAD reads back");
        fs::remove_file(&path).expect("remove the scratch PWAD");

        let kinds: Vec<(String, LumpKind)> = rows(&wad)
            .into_iter()
            .map(|row| (row.name, row.kind))
            .collect();
        let expected = [
            ("E1M1", LumpKind::Map),
            ("THINGS", LumpKind::MapData),
            ("MAP01", LumpKind::Map),
            ("P_START", LumpKind::Other),
            ("MAP01TXT", LumpKind::Patch),
            ("P_END", LumpKind::Other),
        ]
        .map(|(name, kind)| (name.to_owned(), kind));
        assert_eq!(
            kinds, expected,
            "MAP01TXT inside P_START is a patch, not a map"
        );
    }
}
