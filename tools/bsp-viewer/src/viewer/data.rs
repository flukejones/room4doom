use std::collections::HashMap;
use std::mem;

use glam::{Vec2, Vec3};
use iced::Color;
use level::special_encode::encode_sector;
use level::{BSP3D, LevelData, Node3D, is_leaf, leaf_index};
use log::warn;
use wad::WadData;
use wad::types::WadPalette;

const BRIGHTNESS_REF_RANGE: f32 = 1024.0;
const BRIGHTNESS_MIN: f32 = 0.2;
const BRIGHTNESS_MAX: f32 = 1.0;
const BRIGHTNESS_CENTER: f32 = 0.5;

pub struct ViewerData {
    pub map_name: String,
    pub min: Vec2,
    pub max: Vec2,
    pub linedefs: Vec<ViewLinedef>,
    pub segments: Vec<ViewSegment>,
    pub sectors: Vec<ViewSector>,
    pub subsectors: Vec<ViewSubsector>,
    pub divlines: Vec<ViewDivline>,
    pub vertices: Vec<ViewVertex>,
    pub ss_divline_path: Vec<Vec<usize>>,
    /// Per sector: its floor flat's average colour, brightened by floor height.
    pub sector_fill: Vec<Color>,
}

pub struct ViewLinedef {
    pub index: usize,
    pub v1: Vec2,
    pub v2: Vec2,
    pub is_two_sided: bool,
    pub front_sector_id: usize,
    pub back_sector_id: Option<usize>,
    pub special: u32,
    pub tag: i16,
}

pub struct ViewSegment {
    pub index: usize,
    pub v1: Vec2,
    pub v2: Vec2,
    pub linedef_id: usize,
    pub front_sector_id: usize,
    pub back_sector_id: Option<usize>,
    pub subsector: usize,
}

pub struct ViewSector {
    pub floor_height: f32,
    pub ceiling_height: f32,
    pub light_level: usize,
    pub special: u32,
    pub tag: i16,
}

pub struct ViewSubsector {
    pub index: usize,
    pub sector_id: usize,
    pub vertices: Vec<Vec2>,
    pub polygons: Vec<ViewPolygon>,
    pub aabb_min: Vec2,
    pub aabb_max: Vec2,
}

pub struct ViewPolygon {
    pub kind: String,
    pub vertices: Vec<Vec3>,
}

pub struct ViewDivline {
    pub index: usize,
    pub origin: Vec2,
    pub dir: Vec2,
}

pub struct ViewVertex {
    pub index: usize,
    pub pos: Vec2,
    pub linedef_ids: Vec<usize>,
}

pub fn extract_viewer_data(map_name: &str, level_data: &LevelData, wad: &WadData) -> ViewerData {
    let extents = level_data.get_map_extents();
    let linedefs = linedefs(level_data);
    let vertices = vertices(level_data, &linedefs);
    let sectors: Vec<ViewSector> = level_data
        .sectors
        .iter()
        .map(|s| ViewSector {
            floor_height: s.floorheight.to_f32(),
            ceiling_height: s.ceilingheight.to_f32(),
            light_level: s.lightlevel,
            special: encode_sector(s.special),
            tag: s.tag,
        })
        .collect();
    let sector_fill = sector_fill(level_data, wad, &sectors);

    let mut divlines = Vec::new();
    let mut ss_divline_path = vec![Vec::new(); level_data.subsectors.len()];
    collect_divline_paths(
        level_data.bsp_3d.root_node(),
        level_data.bsp_3d.nodes(),
        &mut divlines,
        &mut Vec::new(),
        &mut ss_divline_path,
    );

    ViewerData {
        map_name: map_name.to_owned(),
        min: extents.min_vertex,
        max: extents.max_vertex,
        linedefs,
        segments: segments(level_data),
        sectors,
        subsectors: subsectors(&level_data.bsp_3d),
        divlines,
        vertices,
        ss_divline_path,
        sector_fill,
    }
}

fn linedefs(level_data: &LevelData) -> Vec<ViewLinedef> {
    level_data
        .linedefs
        .iter()
        .enumerate()
        .map(|(i, ld)| ViewLinedef {
            index: i,
            v1: ld.v1.pos,
            v2: ld.v2.pos,
            is_two_sided: ld.backsector.is_some(),
            front_sector_id: ld.frontsector.num as usize,
            back_sector_id: ld.backsector.as_ref().map(|bs| bs.num as usize),
            special: ld.default_special,
            tag: ld.tag,
        })
        .collect()
}

/// Map vertices with the linedefs ending on each, matched by exact position.
fn vertices(level_data: &LevelData, linedefs: &[ViewLinedef]) -> Vec<ViewVertex> {
    let pos_key = |v: Vec2| -> (u32, u32) { (v.x.to_bits(), v.y.to_bits()) };
    let pos_to_vidx: HashMap<(u32, u32), usize> = level_data
        .vertexes
        .iter()
        .enumerate()
        .map(|(i, &v)| (pos_key(v.pos), i))
        .collect();
    let mut vert_ld_ids: Vec<Vec<usize>> = vec![Vec::new(); level_data.vertexes.len()];
    for ld in linedefs {
        for end in [ld.v1, ld.v2] {
            if let Some(&vi) = pos_to_vidx.get(&pos_key(end)) {
                vert_ld_ids[vi].push(ld.index);
            }
        }
    }
    level_data
        .vertexes
        .iter()
        .enumerate()
        .map(|(i, &v)| ViewVertex {
            index: i,
            pos: v.pos,
            linedef_ids: mem::take(&mut vert_ld_ids[i]),
        })
        .collect()
}

/// Each sector's floor flat averaged to one colour, its peak channel set by floor height.
fn sector_fill(level_data: &LevelData, wad: &WadData, sectors: &[ViewSector]) -> Vec<Color> {
    let (min_h, max_h) = sectors.iter().fold((f32::MAX, f32::MIN), |(lo, hi), s| {
        (lo.min(s.floor_height), hi.max(s.floor_height))
    });
    let range = max_h - min_h;
    let half_band = (BRIGHTNESS_MAX - BRIGHTNESS_MIN) * 0.5 * (range / BRIGHTNESS_REF_RANGE);
    let brightness = |floor_height: f32| {
        if range <= 0.0 {
            BRIGHTNESS_CENTER
        } else {
            let t = (floor_height - min_h) / range;
            (BRIGHTNESS_CENTER - half_band + t * 2.0 * half_band)
                .clamp(BRIGHTNESS_MIN, BRIGHTNESS_MAX)
        }
    };
    let palette = wad
        .lump_iter::<WadPalette>("PLAYPAL")
        .next()
        .expect("a WAD carries PLAYPAL");
    let flats: Vec<_> = wad.flats_iter().collect();
    level_data
        .sectors
        .iter()
        .zip(sectors)
        .map(|(s, view)| {
            let base = match flats.get(s.floorpic) {
                Some(f) if !f.data.is_empty() => {
                    let mut sum = [0_u64; 3];
                    for &pi in &f.data {
                        let c = palette.0[pi as usize];
                        sum[0] += u64::from((c >> 16) & 0xFF);
                        sum[1] += u64::from((c >> 8) & 0xFF);
                        sum[2] += u64::from(c & 0xFF);
                    }
                    let count = f.data.len() as u64;
                    let [r, g, b] = sum.map(|channel| {
                        u8::try_from(channel / count).expect("an average of bytes fits a byte")
                    });
                    Color::from_rgb8(r, g, b)
                }
                _ => Color::from_rgb8(128, 128, 128),
            };
            let peak = base.r.max(base.g).max(base.b).max(1. / 255.);
            let scale = brightness(view.floor_height) / peak;
            Color::from_rgb(
                (base.r * scale).min(1.),
                (base.g * scale).min(1.),
                (base.b * scale).min(1.),
            )
        })
        .collect()
}

fn segments(level_data: &LevelData) -> Vec<ViewSegment> {
    level_data
        .segments
        .iter()
        .enumerate()
        .map(|(i, seg)| ViewSegment {
            index: i,
            v1: seg.v1.pos,
            v2: seg.v2.pos,
            linedef_id: seg.linedef.num,
            front_sector_id: seg.frontsector.num as usize,
            back_sector_id: seg.backsector.as_ref().map(|s| s.num as usize),
            subsector: seg.subsector,
        })
        .collect()
}

fn subsectors(bsp: &BSP3D) -> Vec<ViewSubsector> {
    (0..bsp.leaves.len())
        .map(|i| {
            let leaf = &bsp.leaves[i];
            let sector_id = leaf.sector.num as usize;
            let verts = subsector_floor_outline(bsp, i);
            if verts.len() >= 3 {
                validate_polygon(i, sector_id, &verts);
            }
            ViewSubsector {
                index: i,
                sector_id,
                vertices: verts,
                polygons: bsp
                    .leaf_poly_indices(i)
                    .map(|gi| view_polygon(bsp, gi))
                    .collect(),
                aabb_min: leaf.aabb.min.truncate(),
                aabb_max: leaf.aabb.max.truncate(),
            }
        })
        .collect()
}

fn view_polygon(bsp: &BSP3D, gi: usize) -> ViewPolygon {
    let p = &bsp.polygons[gi];
    let kind = match &p.linedef {
        Some(ld) => format!("{:?} ld={}", bsp.wall_slot(gi).expect("wall"), ld.num),
        None if p.normal.z > 0.0 => "floor".into(),
        None => "ceiling".into(),
    };
    ViewPolygon {
        kind,
        vertices: bsp
            .poly_vert_indices(gi)
            .iter()
            .map(|&vi| bsp.vertices[vi])
            .collect(),
    }
}

fn collect_divline_paths(
    node_id: u32,
    nodes: &[Node3D],
    divlines: &mut Vec<ViewDivline>,
    path: &mut Vec<usize>,
    ss_paths: &mut [Vec<usize>],
) {
    if is_leaf(node_id) {
        let ss_id = leaf_index(node_id);
        if ss_id < ss_paths.len() {
            ss_paths[ss_id] = path.clone();
        }
        return;
    }
    let Some(node) = nodes.get(node_id as usize) else {
        return;
    };
    let divline_idx = divlines.len();
    divlines.push(ViewDivline {
        index: node_id as usize,
        origin: Vec2::new(node.xy_fp[0].to_f32(), node.xy_fp[1].to_f32()),
        dir: Vec2::new(node.delta_fp[0].to_f32(), node.delta_fp[1].to_f32()),
    });
    path.push(divline_idx);
    collect_divline_paths(node.children[0], nodes, divlines, path, ss_paths);
    collect_divline_paths(node.children[1], nodes, divlines, path, ss_paths);
    path.pop();
}

/// A subsector's floor polygon projected to XY; empty when the leaf has no floor polygon (sky floor or degenerate subsector).
pub fn subsector_floor_outline(bsp3d: &BSP3D, subsector_id: usize) -> Vec<Vec2> {
    bsp3d
        .leaf_floor_polys(subsector_id)
        .next()
        .map(|fi| {
            bsp3d
                .poly_vert_indices(fi)
                .iter()
                .map(|&vi| {
                    let v = bsp3d.vertices[vi];
                    Vec2::new(v.x, v.y)
                })
                .collect()
        })
        .unwrap_or_default()
}

fn validate_polygon(subsector_id: usize, sector_id: usize, verts: &[Vec2]) {
    let n = verts.len();

    for (i, v) in verts.iter().enumerate() {
        if !v.x.is_finite() || !v.y.is_finite() {
            warn!(
                "ss{subsector_id} (sector {sector_id}): vertex {i}/{n} non-finite ({}, {})",
                v.x, v.y
            );
            return;
        }
    }

    let mut area = 0.0_f32;
    for i in 0..n {
        let j = (i + 1) % n;
        area += verts[i].x * verts[j].y;
        area -= verts[j].x * verts[i].y;
    }
    area *= 0.5;

    if area.abs() < 0.5 {
        let mut dupes = Vec::new();
        for i in 0..n {
            for j in (i + 1)..n {
                if (verts[i] - verts[j]).length() < 0.01 {
                    dupes.push((i, j));
                }
            }
        }

        let seg_info: Vec<String> = verts
            .iter()
            .map(|v| format!("({:.1},{:.1})", v.x, v.y))
            .collect();
        warn!(
            "ss{subsector_id} (sector {sector_id}): degenerate polygon, {n} verts, area={area:.4}, \
             verts=[{}]{}",
            seg_info.join(", "),
            if dupes.is_empty() {
                String::new()
            } else {
                format!(", duplicate pairs: {dupes:?}")
            }
        );
    }
}
