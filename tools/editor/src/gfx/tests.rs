use editor_core::Name8;
use iced::widget::image::Handle;
use wad::WadData;
use wad::types::{BLACK, WadPalette};

use super::GfxCache;
use super::flat_to_rgba;
use crate::assets::{EditorAssets, FlatPic};

fn test_palette() -> WadPalette {
    let mut pal = WadPalette([BLACK; 256]);
    pal.0[1] = 0xff_aa_bb_cc;
    pal.0[2] = 0xff_11_22_33;
    pal
}

fn size(handle: &Handle) -> (u32, u32) {
    let Handle::Rgba {
        width,
        height,
        ..
    } = handle
    else {
        panic!("gfx produces RGBA handles, got {handle:?}");
    };
    (*width, *height)
}

#[test]
fn flat_is_row_major_passthrough() {
    let mut data = [1u16; 64 * 64];
    data[64] = 2; // first pixel of row 1
    let pic = FlatPic {
        data,
        width: 64,
        height: 64,
    };
    let bytes = flat_to_rgba(&pic, &test_palette());
    assert_eq!(&bytes[0..4], &[0xaa, 0xbb, 0xcc, 0xff]);
    assert_eq!(&bytes[64 * 4..64 * 4 + 4], &[0x11, 0x22, 0x33, 0xff]);
}

#[test]
fn cache_serves_doom1_assets() {
    let wad = WadData::new(&test_utils::doom1_wad_path());
    let assets = EditorAssets::load(&[test_utils::doom1_wad_path()], &wad, None);
    let mut cache = GfxCache::new(&assets);
    assert!(assets.textures().len() > 100);
    assert!(assets.iwad_flats().len() > 30);

    let startan = assets
        .textures()
        .iter()
        .position(|t| t.name.as_str() == "STARTAN3")
        .expect("shareware has STARTAN3");
    let img = cache.texture_image(&assets, &wad, startan);
    assert!(size(&img).0 > 0);

    let floor = assets
        .iwad_flat_num(&Name8::new("FLOOR4_8").expect("valid name"))
        .expect("shareware has FLOOR4_8");
    let img = cache.flat_image(&assets, floor);
    assert_eq!(size(&img), (64, 64));
}

#[test]
fn thumbnails_follow_a_texture_set_that_grows() {
    let wad = WadData::new(&test_utils::doom1_wad_path());
    let mut assets = EditorAssets::load(&[test_utils::doom1_wad_path()], &wad, None);
    let mut cache = GfxCache::new(&assets);
    let first = cache.texture_image(&assets, &wad, 0);

    let mut added = assets.textures()[0].clone();
    added.name = Name8::new("ADDED").expect("valid name");
    assets.textures_vec_mut().push(added);
    assets.refresh_texture_index();
    let last = assets.textures().len() - 1;

    let image = cache.texture_image(&assets, &wad, last);
    assert_eq!(
        size(&image),
        size(&first),
        "the added copy composes at its source's size"
    );
}
