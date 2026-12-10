//! Texture editing: the tab owns selection, field drafts, patch drag and undo; the session owns assets.

mod actions;
mod import;
mod preview;
mod view;

#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::collections::btree_map::Entry;
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};

use editor_core::{AnimDef, Name8, PatchPlacement};
use iced::widget;
use iced::widget::image::Handle;
use iced::widget::scrollable::Viewport;
use ui_common::draft::{Draft, NumberField};
use ui_common::virtual_list::ListScroll;

use crate::app::action::Action;
use crate::app::commands::AppCommand;
use crate::app::session::Session;
use crate::assets::AssetGen;
use crate::assets::texture::TextureHistory;
use crate::dialogs::DialogRequest;
use crate::dialogs::asset_picker::actions::TexBrowseTarget;
use crate::gfx::compose_texture_highlight;

const TEXTURE_SIZES: RangeInclusive<i32> = 1..=4096;
// TEXTURE lumps store patch origins as 16-bit values.
const PATCH_OFFSETS: RangeInclusive<i32> = -32768..=32767;
const PATCH_NAME_FIELD: widget::Id = widget::Id::new("texture-patch-name");
const TEXTURE_LIST: widget::Id = widget::Id::new("texture-list");

#[derive(Clone, Copy, Debug)]
pub(crate) enum EditAction {
    Undo,
    Redo,
    Copy,
    Cut,
    Paste,
}

/// A number field of the current texture.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Field {
    Width,
    Height,
    PatchX(usize),
    PatchY(usize),
}

#[derive(Clone, Debug)]
pub(crate) enum Message {
    /// A texture set, by its source WAD and `TEXTURE<n>` lump.
    OpenSet {
        wad: String,
        lump: Name8,
    },
    Select(usize),
    TexturesScrolled(Viewport),
    NewTexture,
    DuplicateTexture,
    DeleteTexture,
    Animations,
    Save,
    Edit(EditAction),
    Colormap(Option<usize>),
    Number(Field, String),
    Step(Field, i32),
    Submit(Field),
    PatchNameInput(String),
    PatchNameSubmit,
    AddPatch,
    BrowsePatches,
    ImportPng,
    /// A PNG the import picker chose.
    Import(PathBuf),
    /// A patch the asset picker chose.
    ChoosePatch(String),
    ApplyAnimations(Vec<AnimDef>),
    SelectPatch(usize),
    DeletePatch(usize),
    /// A press on the preview, in texture texels.
    PreviewPress([i32; 2]),
    PreviewDrag([i32; 2]),
    PreviewRelease,
    Nudge {
        x: i32,
        y: i32,
    },
    DraftUndo {
        id: widget::Id,
    },
    DraftRedo {
        id: widget::Id,
    },
    DraftStep {
        id: widget::Id,
        delta: i32,
    },
}

struct PatchDrag {
    patch: usize,
    grab: [i32; 2],
    recorded: bool,
}

/// A number field over one texture value, last aligned to `model`.
struct NumberDraft {
    model: i32,
    field: NumberField,
}

/// What the preview image was composed from.
#[derive(Clone, Copy, PartialEq, Eq)]
struct PreviewKey {
    resources: u64,
    assets: AssetGen,
    texture: usize,
    highlight: Option<usize>,
    colormap: Option<usize>,
}

/// The composed preview of the current texture.
struct Composite {
    key: PreviewKey,
    image: Handle,
    /// Texture size in texels.
    size: [u32; 2],
}

pub(crate) struct TextureTab {
    /// The asset texture group the selection and history belong to.
    group: Option<usize>,
    current: Option<usize>,
    selected_patch: Option<usize>,
    history: TextureHistory,
    clipboard: Vec<PatchPlacement>,
    drag: Option<PatchDrag>,
    colormap: Option<usize>,
    numbers: BTreeMap<Field, NumberDraft>,
    patch_name: Draft,
    status: String,
    preview: Option<Composite>,
    texture_scroll: ListScroll,
}

impl Field {
    pub(crate) fn id(self) -> widget::Id {
        match self {
            Self::Width => widget::Id::new("texture-width"),
            Self::Height => widget::Id::new("texture-height"),
            Self::PatchX(index) => widget::Id::from(format!("texture-patch-x-{index}")),
            Self::PatchY(index) => widget::Id::from(format!("texture-patch-y-{index}")),
        }
    }

    fn range(self) -> RangeInclusive<i32> {
        match self {
            Self::Width | Self::Height => TEXTURE_SIZES,
            Self::PatchX(_) | Self::PatchY(_) => PATCH_OFFSETS,
        }
    }
}

impl Message {
    /// Whether pending field text commits before this message acts; a step acts on its own field alone.
    fn commits_fields(&self) -> bool {
        !matches!(
            self,
            Self::Number(..)
                | Self::Step(..)
                | Self::DraftStep { .. }
                | Self::PatchNameInput(_)
                | Self::TexturesScrolled(_)
                | Self::PreviewDrag(_)
                | Self::PreviewRelease
                | Self::DraftUndo { .. }
                | Self::DraftRedo { .. }
        )
    }
}

impl NumberDraft {
    fn new(model: i32, field: Field) -> Self {
        Self {
            model,
            field: NumberField::new(model, field.range()),
        }
    }

    /// Typed text that differs from the texture value.
    fn pending(&self) -> bool {
        self.field.text().trim().parse::<i32>() != Ok(self.model)
    }
}

impl TextureTab {
    pub(crate) fn new() -> Self {
        Self {
            group: None,
            current: None,
            selected_patch: None,
            history: TextureHistory::default(),
            clipboard: Vec::new(),
            drag: None,
            colormap: None,
            numbers: BTreeMap::new(),
            patch_name: Draft::new(String::new()),
            status: String::new(),
            preview: None,
            texture_scroll: ListScroll::default(),
        }
    }

    /// Load the session's assets and select within the active texture group.
    pub(crate) fn activate(&mut self, session: &mut Session) {
        session.ensure_assets();
        let Some(assets) = session.assets.as_ref() else {
            self.current = None;
            self.settle(session);
            return;
        };
        let (group, count) = (assets.active_group(), assets.textures().len());
        if self.group != Some(group) {
            self.group = Some(group);
            self.history.clear();
            self.current = None;
            self.numbers.clear();
        }
        let current = self.current.unwrap_or(0);
        self.select(count.checked_sub(1).map(|last| current.min(last)));
        self.settle(session);
    }

    /// A new project or WAD replaces the asset working set and its edit history.
    pub(crate) fn close_resources(&mut self) {
        self.group = None;
        self.current = None;
        self.selected_patch = None;
        self.history.clear();
        self.clipboard.clear();
        self.drag = None;
        self.numbers.clear();
        self.patch_name = Draft::new(String::new());
        self.status.clear();
        self.preview = None;
    }

    pub(crate) fn cancel_drag(&mut self) {
        self.drag = None;
    }

    pub(crate) fn commit_draft(&mut self, session: &mut Session) {
        self.commit_numbers(session);
        self.settle(session);
    }

    pub(crate) fn update(&mut self, session: &mut Session, message: Message) -> Action {
        if message.commits_fields() {
            self.commit_numbers(session);
        }
        let action = self.handle(session, message);
        self.settle(session);
        action
    }

    fn handle(&mut self, session: &mut Session, message: Message) -> Action {
        match message {
            Message::OpenSet {
                wad,
                lump,
            } => self.open_set(session, &wad, &lump),
            Message::Select(index) => self.select(Some(index)),
            Message::TexturesScrolled(viewport) => self.texture_scroll.on_scroll(viewport),
            Message::NewTexture => self.new_texture(session, false),
            Message::DuplicateTexture => self.new_texture(session, true),
            Message::DeleteTexture => self.delete_texture(session),
            Message::Animations => return Action::Dialog(DialogRequest::Animations),
            Message::Save => return Action::Command(AppCommand::Save),
            Message::Edit(action) => self.edit_action(session, action),
            Message::Colormap(level) => self.colormap = level,
            Message::Number(field, text) => {
                if let Some(draft) = self.numbers.get_mut(&field) {
                    draft.field.input(text);
                }
            }
            Message::Step(field, delta) => self.step_number(session, field, delta),
            Message::Submit(field) => {
                self.commit_number(session, field);
                return Action::Unfocus;
            }
            Message::PatchNameInput(text) => self.patch_name.edit(text),
            Message::PatchNameSubmit => {
                if self.patch_name.is_changed() {
                    let name = self.patch_name.take();
                    self.add_patch(session, &name);
                }
                return Action::Unfocus;
            }
            Message::AddPatch => {
                let name = self.patch_name.take();
                self.add_patch(session, &name);
            }
            Message::BrowsePatches => {
                return Action::Dialog(DialogRequest::AssetPicker {
                    target: TexBrowseTarget::Patch,
                    current: None,
                });
            }
            Message::ImportPng => return Action::Command(AppCommand::ImportPatch),
            Message::Import(path) => self.import(session, &path),
            Message::ChoosePatch(name) => {
                self.add_patch(session, &name);
                self.patch_name = Draft::new(name);
            }
            Message::ApplyAnimations(definitions) => self.apply_animations(session, definitions),
            Message::SelectPatch(index) => self.selected_patch = Some(index),
            Message::DeletePatch(index) => self.delete_patch(session, index),
            Message::PreviewPress(texel) => self.preview_press(session, texel),
            Message::PreviewDrag(texel) => self.preview_drag(session, texel),
            Message::PreviewRelease => self.drag = None,
            Message::Nudge {
                x,
                y,
            } => return self.nudge(session, x, y),
            Message::DraftUndo {
                id,
            } => self.draft_undo(&id),
            Message::DraftRedo {
                id,
            } => {
                if id == PATCH_NAME_FIELD {
                    self.patch_name.redo();
                }
            }
            Message::DraftStep {
                id,
                delta,
            } => {
                if let Some(field) = self.field(&id) {
                    self.step_number(session, field, delta);
                }
            }
        }
        Action::None
    }

    fn open_set(&mut self, session: &mut Session, wad: &str, lump: &Name8) {
        session.ensure_assets();
        let Some(assets) = session.assets.as_mut() else {
            self.status = "No WAD loaded".to_owned();
            return;
        };
        let Some(index) = assets.texture_group_index(wad, lump) else {
            self.status = format!("{wad} has no texture set {}", lump.as_str());
            return;
        };
        assets.set_active_group(index);
        self.activate(session);
    }

    fn import(&mut self, session: &mut Session, path: &Path) {
        self.status = import::import_png(session, path).unwrap_or_else(str::to_owned);
    }

    fn draft_undo(&mut self, id: &widget::Id) {
        if *id == PATCH_NAME_FIELD {
            self.patch_name.undo();
        } else if let Some(draft) = self
            .field(id)
            .and_then(|field| self.numbers.get_mut(&field))
        {
            draft.field.undo();
        }
    }

    /// The number field a focused widget id names.
    fn field(&self, id: &widget::Id) -> Option<Field> {
        self.numbers.keys().copied().find(|field| field.id() == *id)
    }

    /// Align the field drafts and the preview with the texture they show.
    fn settle(&mut self, session: &Session) {
        self.sync_numbers(session);
        self.refresh_preview(session);
    }

    fn sync_numbers(&mut self, session: &Session) {
        let def = self
            .current
            .and_then(|index| session.assets.as_ref()?.textures().get(index));
        let Some(def) = def else {
            self.numbers.clear();
            return;
        };
        let count = def.patches.len();
        self.numbers.retain(|field, _| match field {
            Field::Width | Field::Height => true,
            Field::PatchX(index) | Field::PatchY(index) => *index < count,
        });
        let sizes = [(Field::Width, def.width), (Field::Height, def.height)];
        let origins = def.patches.iter().enumerate().flat_map(|(index, patch)| {
            [
                (Field::PatchX(index), patch.origin_x),
                (Field::PatchY(index), patch.origin_y),
            ]
        });
        for (field, value) in sizes.into_iter().chain(origins) {
            match self.numbers.entry(field) {
                Entry::Vacant(slot) => {
                    slot.insert(NumberDraft::new(value, field));
                }
                Entry::Occupied(mut slot) => {
                    let draft = slot.get_mut();
                    if draft.model != value && !draft.pending() {
                        *draft = NumberDraft::new(value, field);
                    }
                }
            }
        }
    }

    /// Recompose the preview only when what it shows changed.
    fn refresh_preview(&mut self, session: &Session) {
        let (Some(assets), Some(wad), Some(texture)) = (
            session.assets.as_ref(),
            session.wad_data.as_ref(),
            self.current,
        ) else {
            self.preview = None;
            return;
        };
        let Some(def) = assets.textures().get(texture) else {
            self.preview = None;
            return;
        };
        let key = PreviewKey {
            resources: session.resource_generation,
            assets: assets.generation(),
            texture,
            highlight: self.selected_patch,
            colormap: self.colormap,
        };
        if self.preview.as_ref().is_some_and(|shown| shown.key == key) {
            return;
        }
        let colormap = self
            .colormap
            .and_then(|level| assets.colormap(level))
            .map(|table| table.as_slice());
        let image = compose_texture_highlight(
            def,
            assets.imported_patches(),
            wad,
            assets.palette(),
            self.selected_patch,
            colormap,
        );
        self.preview = Some(Composite {
            key,
            image,
            size: [def.width, def.height].map(|side| side.max(1).unsigned_abs()),
        });
    }
}
