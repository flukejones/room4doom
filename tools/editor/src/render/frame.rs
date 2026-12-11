//! CPU geometry stage: writes the map's instance and storage layers into a [`MapScene`] from the map + view state. Geometry is in map world units (Y-up); lines, markers, and ticks carry a device-pixel size, the VS expands them to constant screen size so zoom is camera-only.

use std::collections::HashMap;

use bytemuck::Zeroable as _;
use colorous::Gradient;
use editor_core::{
    ArenaKey as _, EditorMap, LineKey, Name8, Sector, SectorKey, Thing, ThingKey, VertKey,
};
use ui_common::appearance::CanvasColors;

use crate::level_editor::selection::{SelItem, Selection};
use crate::level_editor::state::{Overlay, SectorFill};
use crate::level_editor::transform::TransformHandles;
use crate::render::atlas::AtlasMaps;
use crate::render::cache::MapLinks;
use crate::render::editor_camera::CameraMode;
use crate::render::frame3d::{SurfaceKey, build_surface, wall_bands};
use crate::render::paged::PagedVec;
use crate::render::scene::{
    GridStyle, LineInst, MapScene, MarkerInst, Sector3D, SectorAttr, ThingInst,
};
use crate::render::spans::{SpanRecord, SpanTable};
use crate::render::sprites::ThingSpriteCache;
use crate::render::style::{MIN_GRID_SPACING_PX, NORMAL_TICK_PX, TILE_GRID, VERTEX_DRAW_PX};
use crate::render::triangulate::SectorTris;
use crate::render::{FNV_OFFSET, fnv_fold};

const LINE_THICKNESS_PX: f32 = 2.0;
/// Transform handle knob size (device px).
const HANDLE_DRAW_PX: f32 = 9.0;
const SELECTED_THICKNESS_PX: f32 = 4.0;
const SELECTED_VERTEX_BONUS_PX: f32 = 4.0;
pub(crate) const SELECTED_SECTOR_ALPHA: u8 = 64;
/// Grid alpha over fills (blended so geometry shows through).
const GRID_BLEND_ALPHA: u8 = 72;
const ALIGN_GRID_BLEND_ALPHA: u8 = 110;
/// World units per sprite pixel; calibrated so the smallest pickup fits its ring.
const SPRITE_WORLD_PER_PX: f32 = 1.25;
const FALLBACK_THING_HALF_EXTENT: f32 = 20.0;

/// Flat-tile sentinels: `NONE` = no flat (discard); `MISSING` = unresolved (magenta), injected into the shader.
const FLAT_TILE_NONE: [f32; 2] = [-1.0, -1.0];
pub(crate) const FLAT_TILE_MISSING: [f32; 2] = [-2.0, -2.0];

/// Key of one wire span: a line's band outlines or a vertex's merged posts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WireKey {
    Line(LineKey),
    Post(VertKey),
}

/// World [half-width, half-height] a thing draws at (sprite-pixel scaled, aspect kept); pick and render share it. Sprite-less kinds use a `radius` square.
#[expect(
    clippy::cast_precision_loss,
    reason = "map and viewport coordinates deliberately use float precision; GPU and image records retain their packed widths"
)]
pub(crate) fn thing_world_half_extent(
    sprites: Option<&ThingSpriteCache>,
    kind: i32,
    radius: f32,
) -> [f32; 2] {
    if let Some(sprite) = sprites.and_then(|s| s.get(kind))
        && sprite.width > 0
        && sprite.height > 0
    {
        let half = SPRITE_WORLD_PER_PX * 0.5;
        [sprite.width as f32 * half, sprite.height as f32 * half]
    } else {
        [radius, radius]
    }
}

/// All inputs the frame builder reads for one canvas frame.
pub struct FrameInput<'a> {
    pub map: &'a EditorMap,
    pub tris: &'a SectorTris,
    /// Device/logical pixel ratio (HiDPI). Multiplied into screen-px sizes.
    pub pixel_ratio: f32,
    pub colours: &'a CanvasColors,
    pub selection: &'a Selection,
    pub fill: SectorFill,
    pub selected_sectors: &'a [SectorKey],
    pub thing_visible: &'a dyn Fn(&Thing) -> bool,
    /// Per thing kind; shared with pick.
    pub thing_extents: &'a HashMap<i32, [f32; 2]>,
    pub thing_colors: &'a HashMap<i32, [u8; 4]>,
    pub atlas: &'a AtlasMaps,
    pub thing_radius: &'a dyn Fn(i32) -> f32,
    pub sector_gradient: Gradient,
    pub highlight_unenclosed: bool,
    pub grid_z: f32,
    /// Per-vertex floor Z; read only in wireframe fill, other modes ride `grid_z`.
    pub vert_z: &'a [f32],
}

/// A thing icon's normalised UV rect within the sprite atlas.
#[derive(Clone, Copy)]
pub struct SpriteSlot {
    pub u0: f32,
    pub v0: f32,
    pub u1: f32,
    pub v1: f32,
}

impl SpanRecord for LineInst {
    const STRIDE: u32 = 1;

    /// Zero width and alpha: draws nothing.
    fn tombstone() -> Self {
        Self::default()
    }

    /// Repeating an instance would draw it twice.
    fn pad(_: &Self) -> Self {
        Self::default()
    }
}

/// Whole-map layers + span tables: written once on load, patched per slot/span thereafter.
pub(crate) fn build_map_geometry(
    input: &FrameInput<'_>,
    links: &MapLinks,
    scene: &mut MapScene,
) -> (SpanTable<SurfaceKey>, SpanTable<WireKey>) {
    let (mesh, surface_slots) = build_surface(input.map, input.tris, &input.atlas.wall_rects);
    scene.surface = mesh;
    scene.sector_attr = PagedVec::from_vec(build_sector_attrs(input));
    scene.sector_3d = PagedVec::from_vec(build_sector_3d(input));
    let (lines, normals) = build_line_instances(input);
    scene.lines = PagedVec::from_vec(lines);
    scene.normals = PagedVec::from_vec(normals);
    let wire_slots = if input.fill == SectorFill::None {
        let (wire, slots) = build_wire(input, links);
        scene.wire = wire;
        slots
    } else {
        scene.wire = PagedVec::new();
        SpanTable::default()
    };
    scene.verts = PagedVec::from_vec(build_vert_instances(input));
    scene.things = PagedVec::from_vec(build_thing_instances(input));
    (surface_slots, wire_slots)
}

/// None-fill wireframe extras: every line's band outlines, then every vertex's merged posts, a span each; `links` indexes `input.map`.
pub(crate) fn build_wire(
    input: &FrameInput<'_>,
    links: &MapLinks,
) -> (PagedVec<LineInst>, SpanTable<WireKey>) {
    let mut wire = PagedVec::new();
    let mut slots = SpanTable::default();
    for key in input.map.lines.keys() {
        slots.update(&mut wire, WireKey::Line(key), wire_outlines(input, key));
    }
    for key in input.map.vertices.keys() {
        slots.update(&mut wire, WireKey::Post(key), wire_posts(input, links, key));
    }
    (wire, slots)
}

/// A line's outlines at the visible bottom and top of each wall band, in its 2D colour.
pub(crate) fn wire_outlines(input: &FrameInput<'_>, key: LineKey) -> Vec<LineInst> {
    let Some(line) = input.map.lines.get(key) else {
        return Vec::new();
    };
    let (seg, _) = line_instances(input, key);
    wall_bands(input.map, line, &input.atlas.wall_rects)
        .iter()
        .flat_map(|band| [at_height(seg, band.vis_bot), at_height(seg, band.vis_top)])
        .collect()
}

fn at_height(mut inst: LineInst, z: f32) -> LineInst {
    inst.az = z;
    inst.bz = z;
    inst
}

/// A vertex's posts: its incident lines' band heights merged, coloured by a selected line, else the last line in slot order; `links` indexes `input.map`.
pub(crate) fn wire_posts(input: &FrameInput<'_>, links: &MapLinks, key: VertKey) -> Vec<LineInst> {
    let Some(vertex) = input.map.vertices.get(key) else {
        return Vec::new();
    };
    let mut incident: Vec<LineKey> = links
        .vertices
        .get(&key)
        .into_iter()
        .flatten()
        .copied()
        .collect();
    incident.sort_unstable_by_key(|line| line.slot());
    let selected = rgba_f32(input.colours.selected);
    let mut colour = None;
    let mut intervals = Vec::new();
    for line_key in incident {
        let Some(line) = input.map.lines.get(line_key) else {
            continue;
        };
        let bands = wall_bands(input.map, line, &input.atlas.wall_rects);
        if bands.is_empty() {
            continue;
        }
        if colour != Some(selected) {
            colour = Some(line_instances(input, line_key).0.rgba);
        }
        for band in &bands {
            for end in [band.a_vert, band.b_vert] {
                if end == key {
                    intervals.push((band.vis_bot, band.vis_top));
                }
            }
        }
    }
    let Some(rgba) = colour else {
        return Vec::new();
    };
    let pen = LINE_THICKNESS_PX * input.pixel_ratio;
    merge_intervals(&mut intervals)
        .into_iter()
        .map(|(lo, hi)| vertical([vertex.x, vertex.y], lo, hi, pen, rgba))
        .collect()
}

/// Sort and union overlapping `(lo, hi)` intervals.
fn merge_intervals(intervals: &mut [(f32, f32)]) -> Vec<(f32, f32)> {
    intervals.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut merged: Vec<(f32, f32)> = Vec::new();
    for &(lo, hi) in intervals.iter() {
        match merged.last_mut() {
            Some(last) if lo <= last.1 => last.1 = last.1.max(hi),
            _ => merged.push((lo, hi)),
        }
    }
    merged
}

fn vertical(p: [f32; 2], z0: f32, z1: f32, pen: f32, rgba: [f32; 4]) -> LineInst {
    LineInst {
        a: p,
        b: p,
        half_px: pen * 0.5,
        az: z0,
        bz: z1,
        dash_px: 0.0,
        length_px: 0.0,
        rgba,
    }
}

/// Gradient swatch for colour mode and the textured-but-missing fallback.
fn sector_colour(gradient: Gradient, map: &EditorMap, sector: SectorKey) -> [u8; 4] {
    match map.sectors.get(sector) {
        Some(s) => record_colour(gradient, s),
        None => [0, 0, 0, 0xff],
    }
}

/// FNV hash of the full sector record → gradient position. Stable across renumbering.
#[expect(
    clippy::cast_precision_loss,
    reason = "map and viewport coordinates deliberately use float precision; GPU and image records retain their packed widths"
)]
fn record_colour(gradient: Gradient, s: &Sector) -> [u8; 4] {
    let mut seed = FNV_OFFSET;
    let mut mix = |v: u64| seed = fnv_fold(seed, v);
    for byte in s.floor_flat.to_wad_bytes() {
        mix(byte as u64);
    }
    for byte in s.ceil_flat.to_wad_bytes() {
        mix(byte as u64);
    }
    for v in [
        s.floor_height,
        s.ceil_height,
        s.light_level,
        s.special,
        s.tag,
    ] {
        mix(v as u64);
    }
    let c = gradient.eval_continuous(seed as f64 / u64::MAX as f64);
    [c.r, c.g, c.b, 0xff]
}

/// Per-sector flat attrs by sector slot (free slots default). A property edit patches one slot.
pub fn build_sector_attrs(input: &FrameInput<'_>) -> Vec<SectorAttr> {
    let mut out = vec![SectorAttr::zeroed(); input.map.sectors.slot_count()];
    for key in input.map.sectors.keys() {
        out[key.slot() as usize] = sector_attr(input, key);
    }
    out
}

/// Per-sector 3D attrs (heights, flat tiles, selection) by sector slot.
pub fn build_sector_3d(input: &FrameInput<'_>) -> Vec<Sector3D> {
    let mut out = vec![Sector3D::zeroed(); input.map.sectors.slot_count()];
    for key in input.map.sectors.keys() {
        out[key.slot() as usize] = sector_3d(input, key);
    }
    out
}

/// One sector's 3D attrs: resolved flat → atlas tile, empty name → `[-1,-1]` (discarded), missing → `[-2,-2]` (magenta); selected → surface shader tints the floor.
#[expect(
    clippy::cast_precision_loss,
    reason = "map and viewport coordinates deliberately use float precision; GPU and image records retain their packed widths"
)]
pub fn sector_3d(input: &FrameInput<'_>, sector: SectorKey) -> Sector3D {
    let Some(s) = input.map.sectors.get(sector) else {
        return Sector3D::zeroed();
    };
    let floor_tile = flat_tile(&s.floor_flat, &input.atlas.sector_tile, sector);
    let ceil_tile = flat_tile(&s.ceil_flat, &input.atlas.sector_ceil_tile, sector);
    Sector3D {
        floor_h: s.floor_height as f32,
        ceil_h: s.ceil_height as f32,
        floor_tile,
        ceil_tile,
        selected: if input.selected_sectors.contains(&sector) {
            1.0
        } else {
            0.0
        },
        _pad: 0.0,
    }
}

/// Resolve flat → atlas tile; empty → [`FLAT_TILE_NONE`]; missing → [`FLAT_TILE_MISSING`].
fn flat_tile(name: &Name8, tiles: &HashMap<SectorKey, [f32; 2]>, key: SectorKey) -> [f32; 2] {
    if name.is_empty() {
        return FLAT_TILE_NONE;
    }
    tiles.get(&key).copied().unwrap_or(FLAT_TILE_MISSING)
}

/// One sector's flat attrs: atlas tile + colour-mode fallback tint.
pub(crate) fn sector_attr(input: &FrameInput<'_>, sector: SectorKey) -> SectorAttr {
    let Some(s) = input.map.sectors.get(sector) else {
        return SectorAttr::zeroed();
    };
    let tile = flat_tile(&s.floor_flat, &input.atlas.sector_tile, sector);
    SectorAttr {
        tile,
        _pad: [0.0, 0.0],
        fallback: rgba_f32(sector_colour(input.sector_gradient, input.map, sector)),
    }
}

/// Grid appearance for the procedural GPU grid: spacings, colours (alpha reduced over fills in 3D), zoom cutoff, and line half-width.
#[expect(
    clippy::cast_precision_loss,
    reason = "map and viewport coordinates deliberately use float precision; GPU and image records retain their packed widths"
)]
pub(crate) fn grid_style(
    colours: &CanvasColors,
    grid: i32,
    mode: CameraMode,
    fill: SectorFill,
    pixel_ratio: f32,
) -> GridStyle {
    let tilted = mode != CameraMode::TopDown;
    let blend = tilted || fill != SectorFill::None;
    let colour = |base: [u8; 4], alpha: u8| -> [f32; 4] {
        if blend {
            rgba_f32([base[0], base[1], base[2], alpha])
        } else {
            rgba_f32(base)
        }
    };
    GridStyle {
        snap: grid.max(1) as f32,
        tile: TILE_GRID as f32,
        grid_rgba: colour(colours.grid, GRID_BLEND_ALPHA),
        tile_rgba: colour(colours.tile, ALIGN_GRID_BLEND_ALPHA),
        min_px: MIN_GRID_SPACING_PX * pixel_ratio,
        half_px: (LINE_THICKNESS_PX * 0.5 * pixel_ratio).max(0.5),
    }
}

/// All line + normal instances by slot (full build and fill/DPI/plane re-emit).
pub fn build_line_instances(input: &FrameInput<'_>) -> (Vec<LineInst>, Vec<LineInst>) {
    let mut lines = vec![LineInst::default(); input.map.lines.slot_count()];
    let mut normals = vec![LineInst::default(); input.map.lines.slot_count()];
    for key in input.map.lines.keys() {
        let (seg, normal) = line_instances(input, key);
        lines[key.slot() as usize] = seg;
        normals[key.slot() as usize] = normal;
    }
    (lines, normals)
}

/// Segment + front-normal instances for a line; rides the front floor in wireframe, else the grid plane.
#[expect(
    clippy::cast_precision_loss,
    reason = "map and viewport coordinates deliberately use float precision; GPU and image records retain their packed widths"
)]
pub(crate) fn line_instances(input: &FrameInput<'_>, key: LineKey) -> (LineInst, LineInst) {
    let Some(line) = input.map.lines.get(key) else {
        return (LineInst::default(), LineInst::default());
    };
    let pr = input.pixel_ratio;
    let (Some(p1), Some(p2)) = (
        input.map.vertices.get(line.v1),
        input.map.vertices.get(line.v2),
    ) else {
        return (LineInst::default(), LineInst::default());
    };
    let selected = input.selection.contains(&SelItem::Line(key));
    let unenclosed = line.front.sector.is_none() || line.back.is_some_and(|b| b.sector.is_none());
    let colour = if selected {
        input.colours.selected
    } else if input.highlight_unenclosed && unenclosed {
        input.colours.warning
    } else if line.special != 0 {
        input.colours.special
    } else if line.back.is_some() {
        input.colours.two_sided
    } else {
        input.colours.one_sided
    };
    let c = rgba_f32(colour);
    let pen = if selected {
        SELECTED_THICKNESS_PX
    } else {
        LINE_THICKNESS_PX
    } * pr;
    let a = [p1.x, p1.y];
    let b = [p2.x, p2.y];
    let z = if input.fill == SectorFill::None {
        line.front
            .sector
            .and_then(|s| input.map.sectors.get(s))
            .map_or(0.0, |s| s.floor_height as f32)
    } else {
        input.grid_z
    };
    let seg = line_at(a, b, pen, c, z);

    // Front normal: midpoint → right of v1→v2, i.e. (dy,-dx). The shader sizes the tick.
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let len = (dx * dx + dy * dy).sqrt();
    let normal = if len > 1.0 {
        let (nx, ny) = (dy / len, -dx / len);
        let mid = [f32::midpoint(a[0], b[0]), f32::midpoint(a[1], b[1])];
        let mut normal = line_at(
            mid,
            [mid[0] + nx, mid[1] + ny],
            LINE_THICKNESS_PX * pr,
            c,
            z,
        );
        normal.length_px = NORMAL_TICK_PX * pr;
        normal
    } else {
        LineInst::default()
    };
    (seg, normal)
}

/// All vertex markers by slot (full build and fill/DPI/plane re-emit).
pub fn build_vert_instances(input: &FrameInput<'_>) -> Vec<MarkerInst> {
    let mut verts = vec![MarkerInst::default(); input.map.vertices.slot_count()];
    for key in input.map.vertices.keys() {
        verts[key.slot() as usize] = vert_instance(input, key);
    }
    verts
}

/// Per-vertex-slot floor Z for wireframe mode: lowest front-sector floor among touching lines; vertices on no sectored line → 0. Stale/empty in Colour/Texture mode.
#[expect(
    clippy::cast_precision_loss,
    reason = "map and viewport coordinates deliberately use float precision; GPU and image records retain their packed widths"
)]
pub fn build_vertex_floor_z(map: &EditorMap) -> Vec<f32> {
    let mut z = vec![f32::INFINITY; map.vertices.slot_count()];
    for line in map.lines.values() {
        let floor = line
            .front
            .sector
            .and_then(|s| map.sectors.get(s))
            .map(|s| s.floor_height as f32);
        if let Some(f) = floor {
            for vk in [line.v1, line.v2] {
                let slot = &mut z[vk.slot() as usize];
                *slot = slot.min(f);
            }
        }
    }
    for v in &mut z {
        if v.is_infinite() {
            *v = 0.0;
        }
    }
    z
}

/// The marker instance for a vertex (used by build + patch).
pub(crate) fn vert_instance(input: &FrameInput<'_>, key: VertKey) -> MarkerInst {
    let Some(v) = input.map.vertices.get(key) else {
        return MarkerInst::default();
    };
    let selected = input.selection.contains(&SelItem::Vertex(key));
    let colour = if selected {
        input.colours.selected
    } else {
        input.colours.point
    };
    let edge = if selected {
        VERTEX_DRAW_PX + SELECTED_VERTEX_BONUS_PX
    } else {
        VERTEX_DRAW_PX
    };
    let z = if input.fill == SectorFill::None {
        input
            .vert_z
            .get(key.slot() as usize)
            .copied()
            .unwrap_or(input.grid_z)
    } else {
        input.grid_z
    };
    MarkerInst {
        centre: [v.x, v.y],
        half_px: edge * input.pixel_ratio * 0.5,
        z,
        rgba: rgba_f32(colour),
    }
}

/// All thing instances by slot (full build and fill/DPI/plane re-emit).
pub fn build_thing_instances(input: &FrameInput<'_>) -> Vec<ThingInst> {
    let mut things = vec![ThingInst::default(); input.map.things.slot_count()];
    for key in input.map.things.keys() {
        things[key.slot() as usize] = thing_instance(input, key);
    }
    things
}

/// The instance for a thing; removed or skill-filtered-out things emit a zero-size slot.
#[expect(
    clippy::cast_precision_loss,
    reason = "map and viewport coordinates deliberately use float precision; GPU and image records retain their packed widths"
)]
pub(crate) fn thing_instance(input: &FrameInput<'_>, key: ThingKey) -> ThingInst {
    let Some(thing) = input.map.things.get(key) else {
        return ThingInst::default();
    };
    if !(input.thing_visible)(thing) {
        return ThingInst::default();
    }
    let centre = [thing.x as f32, thing.y as f32];
    let [hw, hh] = input
        .thing_extents
        .get(&thing.kind)
        .copied()
        .unwrap_or([FALLBACK_THING_HALF_EXTENT, FALLBACK_THING_HALF_EXTENT]);
    let radius = (input.thing_radius)(thing.kind);
    let z = thing.z as f32;
    if let Some(slot) = input.atlas.sprite_slots.get(&thing.kind) {
        return ThingInst {
            centre,
            half: [hw, hh],
            uv0: [slot.u0, slot.v0],
            uv1: [slot.u1, slot.v1],
            rgba: [0.0; 4],
            radius,
            z,
            _pad: [0.0; 2],
        };
    }
    // No sprite: colour square (uv0.x < 0 signals the shader).
    let colour = if input.selection.contains(&SelItem::Thing(key)) {
        input.colours.selected
    } else {
        input
            .thing_colors
            .get(&thing.kind)
            .copied()
            .unwrap_or(input.colours.thing)
    };
    ThingInst {
        centre,
        half: [radius, radius],
        uv0: [-1.0, -1.0],
        uv1: [-1.0, -1.0],
        rgba: rgba_f32(colour),
        radius,
        z,
        _pad: [0.0; 2],
    }
}

pub(crate) fn line_inst(a: [f32; 2], b: [f32; 2], pen: f32, rgba: [f32; 4]) -> LineInst {
    line_at(a, b, pen, rgba, 0.0)
}

/// Line instance on the plane at height `z`.
pub(crate) fn line_at(a: [f32; 2], b: [f32; 2], pen: f32, rgba: [f32; 4], z: f32) -> LineInst {
    LineInst {
        a,
        b,
        half_px: pen * 0.5,
        az: z,
        bz: z,
        dash_px: 0.0,
        length_px: 0.0,
        rgba,
    }
}

pub(crate) fn push_line(
    buf: &mut Vec<LineInst>,
    a: [f32; 2],
    b: [f32; 2],
    pen: f32,
    rgba: [f32; 4],
) {
    buf.push(line_inst(a, b, pen, rgba));
}

pub(crate) fn push_marker(buf: &mut Vec<MarkerInst>, c: [f32; 2], half_px: f32, rgba: [f32; 4]) {
    buf.push(MarkerInst {
        centre: c,
        half_px,
        z: 0.0,
        rgba,
    });
}

/// Build edit previews at their resolved world positions; only selection rubber uses the grid plane.
#[expect(clippy::cast_precision_loss, reason = "GPU world coordinates use f32")]
pub(crate) fn build_preview(
    lines: &mut Vec<LineInst>,
    markers: &mut Vec<MarkerInst>,
    overlay: &Overlay,
    colours: &CanvasColors,
    pixel_ratio: f32,
    z: f32,
) {
    lines.clear();
    markers.clear();
    let pen = LINE_THICKNESS_PX * pixel_ratio;
    let accent = rgba_f32(colours.selected);
    let mut polyline = |pts: &[[f32; 2]], close: bool, z: f32| {
        for w in pts.windows(2) {
            lines.push(line_at(w[0], w[1], pen, accent, z));
        }
        if close && pts.len() >= 3 {
            lines.push(line_at(pts[pts.len() - 1], pts[0], pen, accent, z));
        }
    };
    match overlay {
        Overlay::None => {}
        Overlay::Rubber {
            a,
            b,
        } => {
            let box_pts = [*a, [b[0], a[1]], *b, [a[0], b[1]]];
            polyline(&box_pts, true, z);
        }
        Overlay::Poly {
            pts,
            z,
        } => polyline(pts, true, *z as f32),
        Overlay::Chain {
            pts,
            rubber,
            z,
        } => {
            polyline(pts, false, *z as f32);
            if let (Some(last), Some(r)) = (pts.last(), rubber) {
                lines.push(line_at(*last, *r, pen, accent, *z as f32));
            }
        }
        Overlay::Move {
            segments,
            points,
        } => {
            let foreground = rgba_f32(colours.point);
            let width = 3.0 * pixel_ratio;
            lines.reserve(segments.len().saturating_mul(2));
            for (width, colour) in [
                (width + 2.0 * pixel_ratio, rgba_f32(colours.back)),
                (width, foreground),
            ] {
                for [a, b] in segments {
                    let mut line = line_at([a[0], a[1]], [b[0], b[1]], width, colour, a[2]);
                    line.bz = b[2];
                    line.dash_px = 6.0 * pixel_ratio;
                    lines.push(line);
                }
            }
            let half = VERTEX_DRAW_PX * pixel_ratio * 0.5;
            markers.reserve(points.len());
            for p in points {
                markers.push(MarkerInst {
                    centre: [p[0], p[1]],
                    half_px: half,
                    z: p[2],
                    rgba: foreground,
                });
            }
        }
    }
}

/// Transform-handle chrome: bbox outline, corner scale markers, rotate stem + knob.
pub(crate) fn push_handles(
    lines: &mut Vec<LineInst>,
    markers: &mut Vec<MarkerInst>,
    h: &TransformHandles,
    colours: &CanvasColors,
    pixel_ratio: f32,
    z: f32,
) {
    let pen = LINE_THICKNESS_PX * pixel_ratio;
    let accent = rgba_f32(colours.point);
    let corners = h.corners;
    let stem = [
        corners[2][0].midpoint(corners[3][0]),
        corners[2][1].midpoint(corners[3][1]),
    ];
    // Theme foreground with a background halo stays distinct from the selected line.
    for (width, colour) in [
        (pen + 2.0 * pixel_ratio, rgba_f32(colours.back)),
        (pen, accent),
    ] {
        for i in 0..4 {
            lines.push(line_at(corners[i], corners[(i + 1) % 4], width, colour, z));
        }
        lines.push(line_at(stem, h.rotate, width, colour, z));
    }
    let half = HANDLE_DRAW_PX * pixel_ratio * 0.5;
    for c in corners.into_iter().chain([h.rotate]) {
        markers.push(MarkerInst {
            centre: c,
            half_px: half,
            z,
            rgba: accent,
        });
    }
}

/// RGBA8 → normalised f32.
pub fn rgba_f32(c: [u8; 4]) -> [f32; 4] {
    [
        c[0] as f32 / 255.0,
        c[1] as f32 / 255.0,
        c[2] as f32 / 255.0,
        c[3] as f32 / 255.0,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::defaults;
    use crate::render::triangulate::build_sector_tris;

    #[allow(clippy::too_many_arguments)]
    fn input<'a>(
        map: &'a EditorMap,
        tris: &'a SectorTris,
        colours: &'a CanvasColors,
        sel: &'a Selection,
        atlas: &'a AtlasMaps,
        extents: &'a HashMap<i32, [f32; 2]>,
        colors: &'a HashMap<i32, [u8; 4]>,
        fill: SectorFill,
    ) -> FrameInput<'a> {
        FrameInput {
            map,
            tris,
            pixel_ratio: 1.0,
            colours,
            selection: sel,
            fill,
            selected_sectors: &[],
            thing_visible: &|_| true,
            thing_extents: extents,
            thing_colors: colors,
            atlas,
            thing_radius: &defaults::thing_radius,
            sector_gradient: colorous::PLASMA,
            highlight_unenclosed: false,
            grid_z: 0.0,
            vert_z: &[],
        }
    }

    #[test]
    fn e1m1_frame_has_lines_grid_and_vertices() {
        let wad = wad::WadData::new(&test_utils::doom1_wad_path());
        let map = editor_core::import_wad_map(&wad, "E1M1").expect("E1M1 imports");
        let tris = build_sector_tris(&map);
        let colours = CanvasColors::PRINT;
        let (sel, atlas, extents, colors) = (
            Selection::default(),
            AtlasMaps::default(),
            HashMap::new(),
            HashMap::new(),
        );
        let inp = input(
            &map,
            &tris,
            &colours,
            &sel,
            &atlas,
            &extents,
            &colors,
            SectorFill::None,
        );
        let mut scene = MapScene::default();
        let (surface, wire) = build_map_geometry(&inp, &MapLinks::build(&map), &mut scene);
        let grid = grid_style(&colours, 8, CameraMode::TopDown, SectorFill::None, 1.0);

        assert_eq!(scene.lines.len(), map.lines.len(), "one slot per line");
        assert_eq!(scene.normals.len(), map.lines.len(), "one normal per line");
        assert_eq!(
            scene.verts.len(),
            map.vertices.slot_count(),
            "one marker per vertex slot (import pruning leaves free slots)"
        );
        assert!(grid.snap >= 1.0 && grid.tile == 64.0, "grid spacings set");
        assert_eq!(scene.sector_attr.len(), map.sectors.len());
        assert!(
            map.sectors
                .keys()
                .all(|key| surface.span(SurfaceKey::Sector(key)).is_some())
                && map
                    .lines
                    .keys()
                    .all(|key| surface.span(SurfaceKey::Line(key)).is_some()),
            "a surface span per sector and line"
        );
        assert_eq!(surface.used as usize, scene.surface.len());
        assert!(scene.wire.len() > 0, "None mode builds the 3D wireframe");
        assert!(
            map.lines
                .keys()
                .all(|key| wire.span(WireKey::Line(key)).is_some())
                && map
                    .vertices
                    .keys()
                    .all(|key| wire.span(WireKey::Post(key)).is_some()),
            "a wire span per line and vertex"
        );
        assert_eq!(wire.used as usize, scene.wire.len());
    }

    #[test]
    #[expect(
        clippy::cast_precision_loss,
        reason = "map and viewport coordinates deliberately use float precision; GPU and image records retain their packed widths"
    )]
    fn vertex_floor_z_is_lowest_bordering_floor() {
        let wad = wad::WadData::new(&test_utils::doom1_wad_path());
        let map = editor_core::import_wad_map(&wad, "E1M1").expect("E1M1 imports");
        let z = build_vertex_floor_z(&map);
        assert_eq!(z.len(), map.vertices.slot_count(), "one Z per vertex slot");

        let keys: Vec<VertKey> = map.vertices.keys().collect();
        for &vk in &[keys[0], keys[keys.len() / 2], keys[keys.len() - 1]] {
            let want = map
                .lines
                .values()
                .filter(|l| l.v1 == vk || l.v2 == vk)
                .filter_map(|l| map.sectors.get(l.front.sector?))
                .map(|s| s.floor_height as f32)
                .fold(f32::INFINITY, f32::min);
            let want = if want.is_infinite() { 0.0 } else { want };
            assert_eq!(
                z[vk.slot() as usize],
                want,
                "vertex {vk:?} sits on its lowest bordering floor"
            );
        }
    }
}
