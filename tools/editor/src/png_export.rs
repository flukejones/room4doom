//! Whole-map PNG export via the GPU pipeline.

use std::error::Error;
use std::fmt;
use std::fs::{self, File};
use std::io::{self, BufWriter};
use std::path::Path;

use colorous::Gradient;
use ui_common::appearance::CanvasColors;

use crate::level_editor::{LevelEditorState, map_bounds};
use crate::render::cache::MapRender;
use crate::render::export_camera;
use crate::render::pipeline::render_offscreen;
use crate::render::scene::FrameUniforms;
use crate::render::sync;
use crate::render::view::WorldRect;

pub const PNG_MARGIN_UNITS: f32 = 64.0;
pub const PNG_MAX_DIM: u32 = 16384;

#[derive(Debug)]
pub enum PngExportError {
    EmptyMap,
    TooLarge {
        width: u32,
        height: u32,
    },
    /// The map scene has not been built yet.
    NotRendered,
    /// The headless device or offscreen render failed.
    Gpu(String),
    Encode(png::EncodingError),
    Io(io::Error),
}

impl fmt::Display for PngExportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyMap => write!(f, "map has no geometry to render"),
            Self::TooLarge {
                width,
                height,
            } => {
                write!(f, "{width}x{height} exceeds the {PNG_MAX_DIM}px limit")
            }
            Self::NotRendered => write!(f, "map scene not built yet"),
            Self::Gpu(e) => write!(f, "map render error: {e}"),
            Self::Encode(e) => write!(f, "png encode error: {e}"),
            Self::Io(e) => write!(f, "png io error: {e}"),
        }
    }
}

impl Error for PngExportError {}

impl From<io::Error> for PngExportError {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}

impl From<png::EncodingError> for PngExportError {
    fn from(e: png::EncodingError) -> Self {
        Self::Encode(e)
    }
}

/// Map image dimensions at `scale`, including margin.
#[expect(
    clippy::cast_possible_truncation,
    reason = "map and viewport coordinates deliberately use float precision; GPU and image records retain their packed widths"
)]
pub fn image_size(bounds: WorldRect, scale: f32) -> (u32, u32) {
    let w = ((bounds.max_x - bounds.min_x + 2.0 * PNG_MARGIN_UNITS) * scale).ceil() as u32;
    let h = ((bounds.max_y - bounds.min_y + 2.0 * PNG_MARGIN_UNITS) * scale).ceil() as u32;
    (w.max(1), h.max(1))
}

/// Render the whole synced map top-down at `scale` in print colours on a headless device.
#[expect(
    clippy::cast_precision_loss,
    reason = "map and viewport coordinates deliberately use float precision; GPU and image records retain their packed widths"
)]
pub(crate) fn render_map_rgba(
    editor: &LevelEditorState,
    render: &MapRender,
    gradient: Gradient,
    scale: f32,
) -> Result<(Vec<u8>, u32, u32), PngExportError> {
    let map = editor.map.as_ref().ok_or(PngExportError::EmptyMap)?;
    let bounds = map_bounds(map).ok_or(PngExportError::EmptyMap)?;
    let (width, height) = image_size(bounds, scale);
    if width > PNG_MAX_DIM || height > PNG_MAX_DIM {
        return Err(PngExportError::TooLarge {
            width,
            height,
        });
    }
    let scene = sync::export_scene(editor, render, &CanvasColors::PRINT, gradient)
        .ok_or(PngExportError::NotRendered)?;

    let centre = [
        bounds.min_x.midpoint(bounds.max_x),
        bounds.min_y.midpoint(bounds.max_y),
    ];
    let frame = FrameUniforms {
        camera: export_camera(centre, scale, height as f32),
        viewport: [width as f32, height as f32],
        grid_on_top: false,
        ..sync::frame_uniforms(editor, &CanvasColors::PRINT)
    };
    let rgba = render_offscreen(&scene, &frame, [width, height]).map_err(PngExportError::Gpu)?;
    Ok((rgba, width, height))
}

/// Encode `rgba` and write it to `path` (temp + rename). CPU-only, worker-safe.
pub fn write_png(path: &Path, width: u32, height: u32, rgba: &[u8]) -> Result<(), PngExportError> {
    let tmp = path.with_extension("png.tmp");
    let file = File::create(&tmp)?;
    let mut encoder = png::Encoder::new(BufWriter::new(file), width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header()?;
    writer.write_image_data(rgba)?;
    writer.finish()?;
    fs::rename(&tmp, path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::{env, process};

    use editor_core::import_wad_map;
    use wad::WadData;

    use super::*;
    use crate::app::preferences::EditorPreferences;
    use crate::app::session::Session;
    use crate::level_editor::state::{Damage, SectorFill};
    use crate::render::sync::apply_damage;

    #[test]
    #[expect(
        clippy::cast_possible_truncation,
        reason = "map and viewport coordinates deliberately use float precision; GPU and image records retain their packed widths"
    )]
    fn image_size_includes_margin_and_scales() {
        let wad = WadData::new(&test_utils::doom1_wad_path());
        let map = import_wad_map(&wad, "E1M1").expect("E1M1 imports");
        let bounds = map_bounds(&map).expect("non-empty");
        let (w1, h1) = image_size(bounds, 1.0);
        let (w2, h2) = image_size(bounds, 2.0);
        assert!(w2 >= w1 * 2 - 1 && w2 <= w1 * 2 + 1);
        assert!(h2 >= h1 * 2 - 1 && h2 <= h1 * 2 + 1);
        let span = (bounds.max_x - bounds.min_x).ceil() as u32;
        assert!(w1 > span);
    }

    #[test]
    fn export_renders_decodable_nonblank_png() {
        let wad = WadData::new(&test_utils::doom1_wad_path());
        let mut editor = LevelEditorState::new();
        editor.load_map(import_wad_map(&wad, "E1M1").expect("E1M1 imports"), "E1M1");
        editor.sector_fill = SectorFill::Texture;
        let mut render = MapRender::default();
        let mut session = Session::new(
            Some(test_utils::doom1_wad_path()),
            EditorPreferences::default(),
        );
        apply_damage(
            &mut editor,
            &mut render,
            &mut session,
            &CanvasColors::PRINT,
            Damage::Restyle,
            1.0,
        );
        let (rgba, w, h) =
            render_map_rgba(&editor, &render, colorous::PLASMA, 0.25).expect("the map exports");
        assert_eq!(rgba.len(), (w * h * 4) as usize);

        let path = env::temp_dir().join(format!("editor-export-{}.png", process::id()));
        write_png(&path, w, h, &rgba).expect("the png writes");
        let size = {
            let decoder = png::Decoder::new(File::open(&path).expect("open"));
            let reader = decoder.read_info().expect("valid png");
            (reader.info().width, reader.info().height)
        };
        fs::remove_file(&path).expect("the temp png is removed");
        assert_eq!(size, (w, h));

        let non_bg = rgba
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[0] < 250 || p[1] < 250 || p[2] < 250)
            .count();
        assert!(non_bg > (w * h / 20) as usize, "exported map is not blank");
    }
}
