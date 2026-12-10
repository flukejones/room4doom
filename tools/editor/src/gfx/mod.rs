//! Lazily memoised asset thumbnails over [`EditorAssets`]; `WallPic`: column-major, `FlatPic`: row-major 64×64, `u16::MAX` = transparent.

pub mod patch;
pub mod sprite;
pub mod wall;

use std::collections::HashMap;

use iced::widget::image::Handle;
use wad::WadData;
use wad::types::WadPalette;

use crate::assets::palette::wad_color_to_rgba;
use crate::assets::{AssetGen, EditorAssets, FlatPic, decode_patch, resolve_patch_lump};

pub use patch::compose_texture_highlight;
pub use sprite::{SpriteSource, ensure_thing_sprite, sprite_present};
pub use wall::{WallBand, render_flat_square, render_wall};

pub(super) use crate::assets::texture_compose::{
    MISSING_PATCH_INDEX, MISSING_PATCH_RGBA, TRANSPARENT_INDEX,
};

/// Write one palette-indexed texel as RGBA8. [`TRANSPARENT_INDEX`] → clear; [`MISSING_PATCH_INDEX`] → magenta.
pub(super) fn put_palette_color(out: &mut [u8], palette: &WadPalette, index: u16) {
    if index == TRANSPARENT_INDEX {
        out.copy_from_slice(&[0, 0, 0, 0]);
    } else if index == MISSING_PATCH_INDEX {
        out.copy_from_slice(&MISSING_PATCH_RGBA);
    } else {
        out.copy_from_slice(&wad_color_to_rgba(palette.0[index as usize & 0xff]));
    }
}

/// Row-major palette indices as RGBA8 bytes.
fn indices_to_rgba(indices: &[u16], palette: &WadPalette) -> Vec<u8> {
    let mut bytes = vec![0; indices.len() * 4];
    for (texel, &index) in bytes.as_chunks_mut::<4>().0.iter_mut().zip(indices) {
        put_palette_color(texel, palette, index);
    }
    bytes
}

/// Row-major 64×64 flat to RGBA8.
fn flat_to_rgba(pic: &FlatPic, palette: &WadPalette) -> Vec<u8> {
    indices_to_rgba(&pic.data, palette)
}

/// A renderer handle over `width`×`height` RGBA8 `bytes`.
#[expect(
    clippy::cast_possible_truncation,
    reason = "asset images are at most a few thousand texels on a side"
)]
fn rgba_handle(width: usize, height: usize, bytes: Vec<u8>) -> Handle {
    Handle::from_rgba(width as u32, height as u32, bytes)
}

/// Memoised thumbnails over [`EditorAssets`].
pub struct GfxCache {
    tex_thumbs: Vec<Option<Handle>>,
    flat_thumbs: Vec<Option<Handle>>,
    patch_names: Vec<String>,
    patch_decoded: HashMap<String, Option<(Handle, u32, u32)>>,
    built_gen: AssetGen,
}

impl GfxCache {
    pub fn new(assets: &EditorAssets) -> Self {
        Self {
            tex_thumbs: vec![None; assets.textures().len()],
            flat_thumbs: vec![None; assets.iwad_flats().len()],
            patch_names: Vec::new(),
            patch_decoded: HashMap::new(),
            built_gen: assets.generation(),
        }
    }

    fn sync(&mut self, assets: &EditorAssets) {
        let now = assets.generation();
        if now.textures != self.built_gen.textures {
            // Texture edits and group switches change the count as well as the art.
            self.tex_thumbs.clear();
            self.tex_thumbs.resize(assets.textures().len(), None);
        }
        if now.patches != self.built_gen.patches {
            self.patch_decoded.clear();
        }
        self.built_gen = now;
    }

    /// PNAMES patch names; loaded once on first call.
    pub fn patch_names(&mut self, wad: &WadData) -> &[String] {
        if self.patch_names.is_empty() {
            self.patch_names = wad.pnames_iter().collect();
        }
        &self.patch_names
    }

    /// Decoded patch image (imported before WAD); `None` if missing or undecodable.
    pub fn patch_image(
        &mut self,
        assets: &EditorAssets,
        wad: &WadData,
        name: &str,
    ) -> Option<Handle> {
        self.ensure_patch(assets, wad, name)
            .map(|(image, _, _)| image)
    }

    /// Decoded dims of a patch.
    pub fn patch_size(
        &mut self,
        assets: &EditorAssets,
        wad: &WadData,
        name: &str,
    ) -> Option<(u32, u32)> {
        self.ensure_patch(assets, wad, name).map(|(_, w, h)| (w, h))
    }

    #[expect(
        clippy::cast_possible_truncation,
        reason = "patch dimensions come from 16-bit lump header fields"
    )]
    fn ensure_patch(
        &mut self,
        assets: &EditorAssets,
        wad: &WadData,
        name: &str,
    ) -> Option<(Handle, u32, u32)> {
        self.sync(assets);
        if !self.patch_decoded.contains_key(name) {
            let palette = assets.palette();
            let decoded = resolve_patch_lump(name, assets.imported_patches(), wad)
                .and_then(decode_patch)
                .map(|patch| {
                    let bytes = indices_to_rgba(&patch.data, palette);
                    (
                        rgba_handle(patch.width, patch.height, bytes),
                        patch.width as u32,
                        patch.height as u32,
                    )
                });
            self.patch_decoded.insert(name.to_owned(), decoded);
        }
        self.patch_decoded.get(name).cloned().flatten()
    }

    /// Composed thumbnail for the `num`th texture (memoised).
    pub fn texture_image(&mut self, assets: &EditorAssets, wad: &WadData, num: usize) -> Handle {
        self.sync(assets);
        self.tex_thumbs[num]
            .get_or_insert_with(|| {
                compose_texture_highlight(
                    &assets.textures()[num],
                    assets.imported_patches(),
                    wad,
                    assets.palette(),
                    None,
                    None,
                )
            })
            .clone()
    }

    /// Rendered thumbnail for the `num`th flat (memoised).
    pub fn flat_image(&mut self, assets: &EditorAssets, num: usize) -> Handle {
        self.sync(assets);
        self.flat_thumbs[num]
            .get_or_insert_with(|| {
                let pic = &assets.iwad_flats()[num].flat;
                rgba_handle(pic.width, pic.height, flat_to_rgba(pic, assets.palette()))
            })
            .clone()
    }
}

#[cfg(test)]
mod tests;
