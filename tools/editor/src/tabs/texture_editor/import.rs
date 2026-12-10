//! PNG decode and palette quantization for patch import.

use std::fs::File;
use std::path::Path;

use editor_core::{ImportedPatch, Name8};
use png::{ColorType, Decoder, DecodingError, Transformations};
use wad::types::WadPalette;

use crate::app::session::Session;
use crate::assets::encode_patch;
use crate::assets::palette::nearest_palette_index;

/// Import a PNG as a patch named after its file; returns the status line to show.
pub(super) fn import_png(session: &mut Session, path: &Path) -> Result<String, &'static str> {
    let stem = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .ok_or("PNG name is not valid text")?;
    let name = Name8::new(stem).map_err(|_| "PNG name is not a valid 8-char patch name")?;
    let (width, height, rgba) = decode_png_rgba8(path).map_err(|error| {
        log::warn!("PNG import {}: {error}", path.display());
        "Could not decode PNG"
    })?;
    if !session.ensure_assets() {
        return Err("No WAD palette to quantize against");
    }
    if session
        .wad_data
        .as_ref()
        .and_then(|wad| wad.get_lump(name.as_str()))
        .is_some()
    {
        log::warn!("Imported patch {name:?} shadows an IWAD lump");
    }
    let assets = session
        .assets
        .as_mut()
        .ok_or("No WAD loaded to import against")?;
    let indices = quantize_to_indices(&rgba, assets.palette());
    assets.import_patch(ImportedPatch {
        name,
        lump: encode_patch(width, height, &indices),
    })?;
    session.assets_dirty = true;
    Ok(format!("Imported {} ({width}x{height})", name.as_str()))
}

fn decode_png_rgba8(path: &Path) -> Result<(usize, usize, Vec<u8>), DecodingError> {
    let mut decoder = Decoder::new(File::open(path)?);
    decoder.set_transformations(Transformations::normalize_to_color8());
    let mut reader = decoder.read_info()?;
    let mut buf = vec![0u8; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf)?;
    let (width, height) = (info.width as usize, info.height as usize);
    let channels = info.color_type.samples();
    buf.truncate(info.buffer_size());
    let mut rgba = vec![0u8; width * height * 4];
    for (pixel, src) in buf.chunks_exact(channels).enumerate() {
        let at = pixel * 4;
        match info.color_type {
            ColorType::Grayscale | ColorType::Indexed => {
                rgba[at..at + 3].fill(src[0]);
                rgba[at + 3] = 0xff;
            }
            ColorType::GrayscaleAlpha => {
                rgba[at..at + 3].fill(src[0]);
                rgba[at + 3] = src[1];
            }
            ColorType::Rgb => {
                rgba[at..at + 3].copy_from_slice(&src[..3]);
                rgba[at + 3] = 0xff;
            }
            ColorType::Rgba => rgba[at..at + 4].copy_from_slice(&src[..4]),
        }
    }
    Ok((width, height, rgba))
}

fn quantize_to_indices(rgba: &[u8], palette: &WadPalette) -> Vec<u16> {
    rgba.as_chunks::<4>()
        .0
        .iter()
        .map(|pixel| {
            if pixel[3] == 0 {
                return u16::MAX;
            }
            let colour = 0xff00_0000
                | (u32::from(pixel[0]) << 16)
                | (u32::from(pixel[1]) << 8)
                | u32::from(pixel[2]);
            u16::from(nearest_palette_index(colour, &palette.0))
        })
        .collect()
}
