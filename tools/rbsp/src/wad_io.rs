//! WAD file I/O: read input via the `wad` crate, write output as PWAD.
//!
//! Reads geometry from WAD maps, runs `build_bsp`, and writes traditional
//! Doom-format lumps plus an RBSP lump per level.

use std::f64::consts::PI;
use std::fmt;
use std::fs::File;
use std::io::{self, Write as _};
use std::path::Path;
use std::str::FromStr;

use wad::WadData;
use wad::wad::MapLump;

use crate::blockmap::create_blockmap;
use crate::bsp3d::{Bsp3dBuilder, Bsp3dInput};
use crate::rbsp_lump::write_rbsp_lump;
use crate::types::{
    BBox, BspInput, BspOptions, Side, Vertex, WadLineDef, WadSector, WadSideDef, WadVertex,
};
use crate::{BspOutput, build_bsp};

const PWAD_MAGIC: &[u8; 4] = b"PWAD";

const LUMP_ORDER: &[&str] = &[
    "THINGS", "LINEDEFS", "SIDEDEFS", "VERTEXES", "SEGS", "SSECTORS", "NODES", "SECTORS", "REJECT",
    "BLOCKMAP", "RBSP",
];

struct OutputLump {
    name: [u8; 8],
    data: Vec<u8>,
}

impl OutputLump {
    fn new(name: &str, data: Vec<u8>) -> Self {
        let mut n = [0u8; 8];
        let len = name.len().min(8);
        n[..len].copy_from_slice(&name.as_bytes()[..len]);
        Self {
            name: n,
            data,
        }
    }

    fn marker(name: &str) -> Self {
        Self::new(name, Vec::new())
    }
}

/// Find all map marker names in a WAD.
pub fn find_maps(wad: &WadData) -> Vec<String> {
    let mut maps = Vec::new();
    for lump in wad.lumps() {
        if is_map_marker(&lump.name) {
            maps.push(lump.name.clone());
        }
    }
    maps
}

/// Load BSP input geometry from a WAD map.
pub fn load_input(
    wad: &WadData,
    map_name: &str,
) -> BspInput<WadVertex, WadLineDef, WadSideDef, WadSector> {
    BspInput {
        vertices: wad.map_iter(map_name, MapLump::Vertexes).collect(),
        linedefs: wad.map_iter(map_name, MapLump::LineDefs).collect(),
        sidedefs: wad.map_iter(map_name, MapLump::SideDefs).collect(),
        sectors: wad.map_iter(map_name, MapLump::Sectors).collect(),
    }
}

/// Which node data an exported map carries.
///
/// room4doom walks the BSP3D tree carried in the RBSP lump; vanilla engines
/// walk the classic SEGS/SSECTORS/NODES lumps. Choose by target engine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NodesFormat {
    /// room4doom-native: VERTEXES + the RBSP lump (3D tree, no classic node
    /// section), no vanilla node lumps. Smallest; room4doom only.
    #[default]
    Room4Doom,
    /// Vanilla only: VERTEXES + SEGS/SSECTORS/NODES, no RBSP lump. Plays in
    /// vanilla and other source ports; room4doom rebuilds its 3D tree.
    Classic,
    /// Both: the vanilla node lumps PLUS the RBSP lump (with its embedded
    /// classic 2D node section). Plays everywhere; largest.
    Both,
}

impl NodesFormat {
    pub const ALL: [Self; 3] = [Self::Room4Doom, Self::Classic, Self::Both];

    /// Canonical lowercase token used in config files and on the CLI.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Room4Doom => "room4doom",
            Self::Classic => "classic",
            Self::Both => "both",
        }
    }
}

impl fmt::Display for NodesFormat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Room4Doom => "Room4Doom",
            Self::Classic => "Classic",
            Self::Both => "Both",
        })
    }
}

impl FromStr for NodesFormat {
    type Err = ParseNodesFormatError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.to_ascii_lowercase().as_str() {
            "room4doom" => Ok(Self::Room4Doom),
            "classic" => Ok(Self::Classic),
            "both" => Ok(Self::Both),
            _ => Err(ParseNodesFormatError),
        }
    }
}

/// Returned when a string is not a valid [`NodesFormat`] token.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ParseNodesFormatError;

impl fmt::Display for ParseNodesFormatError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("expected one of: room4doom, classic, both")
    }
}

impl std::error::Error for ParseNodesFormatError {}

/// All BSP-derived lumps for one map, ready for PWAD assembly. `rbsp` is
/// `None` for [`NodesFormat::Classic`].
pub struct NodeLumps {
    pub vertexes: Vec<u8>,
    pub segs: Vec<u8>,
    pub ssectors: Vec<u8>,
    pub nodes: Vec<u8>,
    pub reject: Vec<u8>,
    pub blockmap: Vec<u8>,
    pub rbsp: Option<Vec<u8>>,
}

/// Build every BSP-derived lump from a build result.
///
/// `num_sectors` sizes the zero-filled REJECT lump; it may differ from
/// `input.sectors.len()` when the caller re-splits sectors after the BSP
/// build. VERTEXES is always written — linedefs reference it regardless of
/// node format. The vanilla node lumps are written for [`NodesFormat::Classic`]
/// and [`NodesFormat::Both`]; the RBSP lump for [`NodesFormat::Room4Doom`] and
/// [`NodesFormat::Both`] (with the embedded classic 2D section only for
/// `Both`).
pub fn build_node_lumps(
    input: &BspInput<WadVertex, WadLineDef, WadSideDef, WadSector>,
    output: &BspOutput,
    format: NodesFormat,
    sky_flat: Option<&str>,
    num_sectors: usize,
) -> NodeLumps {
    let write_vanilla = format != NodesFormat::Room4Doom;
    let rbsp = if format == NodesFormat::Classic {
        None
    } else {
        let bsp3d_input = Bsp3dInput::new(
            &input.linedefs,
            &input.sidedefs,
            &input.sectors,
            output,
            sky_flat,
            sky_flat.is_some(),
        );
        let bsp3d = Bsp3dBuilder::build(&bsp3d_input, &output.nodes);
        // Embed the classic 2D node section only when vanilla lumps ship too.
        let classic_nodes = format == NodesFormat::Both;
        Some(write_rbsp_lump(output, &bsp3d, classic_nodes))
    };

    let bounds = linedef_bounds(&input.linedefs, &output.vertices);
    NodeLumps {
        vertexes: write_vertexes(output),
        segs: if write_vanilla {
            write_segs(output)
        } else {
            Vec::new()
        },
        ssectors: if write_vanilla {
            write_ssectors(output)
        } else {
            Vec::new()
        },
        nodes: if write_vanilla {
            write_nodes(output)
        } else {
            Vec::new()
        },
        reject: write_reject(num_sectors),
        blockmap: create_blockmap(&input.linedefs, &output.vertices, &bounds),
        rbsp,
    }
}

/// Bounding box over all linedef endpoints (original WAD vertex indices).
fn linedef_bounds(linedefs: &[WadLineDef], vertices: &[Vertex]) -> BBox {
    let mut bounds = BBox::EMPTY;
    for ld in linedefs {
        for idx in [ld.start_vertex, ld.end_vertex] {
            let v = &vertices[idx as usize];
            bounds.min_x = bounds.min_x.min(v.x);
            bounds.min_y = bounds.min_y.min(v.y);
            bounds.max_x = bounds.max_x.max(v.x);
            bounds.max_y = bounds.max_y.max(v.y);
        }
    }
    bounds
}

/// Process all maps in a WAD and write a PWAD with rebuilt BSP data.
/// `sky_flat` marks sky surfaces for the 3D geometry (typically `F_SKY1`).
pub fn process_wad(
    input_path: &Path,
    output_path: &Path,
    options: &BspOptions,
    sky_flat: Option<&str>,
) -> io::Result<()> {
    let wad = WadData::new(input_path);
    let maps = find_maps(&wad);

    if maps.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "No maps found in WAD",
        ));
    }

    let mut all_lumps: Vec<OutputLump> = Vec::new();

    for map_name in &maps {
        log::info!("Processing {map_name}");

        let input = load_input(&wad, map_name);
        let num_sectors = input.sectors.len();
        let output = build_bsp(&input, options);
        let bsp3d_input = Bsp3dInput::new(
            &input.linedefs,
            &input.sidedefs,
            &input.sectors,
            &output,
            sky_flat,
            sky_flat.is_some(),
        );
        let bsp3d = Bsp3dBuilder::build(&bsp3d_input, &output.nodes);

        // Level marker.
        all_lumps.push(OutputLump::marker(map_name));

        // Pass through unchanged lumps.
        for &lump_name in &["THINGS", "LINEDEFS", "SIDEDEFS", "SECTORS"] {
            if let Some(data) = find_map_lump_data(&wad, map_name, lump_name) {
                all_lumps.push(OutputLump::new(lump_name, data));
            }
        }

        // Write rebuilt BSP lumps.
        all_lumps.push(OutputLump::new("VERTEXES", write_vertexes(&output)));
        all_lumps.push(OutputLump::new("SEGS", write_segs(&output)));
        all_lumps.push(OutputLump::new("SSECTORS", write_ssectors(&output)));
        all_lumps.push(OutputLump::new("NODES", write_nodes(&output)));
        all_lumps.push(OutputLump::new("REJECT", write_reject(num_sectors)));
        // TODO: BLOCKMAP from blockmap.rs
        all_lumps.push(OutputLump::new("BLOCKMAP", Vec::new()));
        all_lumps.push(OutputLump::new(
            "RBSP",
            write_rbsp_lump(&output, &bsp3d, options.classic_nodes),
        ));
    }

    // Sort lumps within each level to standard order.
    sort_level_lumps(&mut all_lumps);

    write_pwad(output_path, &all_lumps)
}

/// Find raw lump data for a named lump within a map.
fn find_map_lump_data(wad: &WadData, map_name: &str, lump_name: &str) -> Option<Vec<u8>> {
    let lumps = wad.lumps();
    let marker_idx = lumps.iter().rposition(|l| l.name == map_name)?;
    for lump in lumps.iter().skip(marker_idx + 1) {
        if is_map_marker(&lump.name) {
            break;
        }
        if lump.name == lump_name {
            return Some(lump.data.to_vec());
        }
    }
    None
}

fn is_map_marker(name: &str) -> bool {
    let b = name.as_bytes();
    // E#M# (Doom 1)
    if b.len() >= 4
        && b[0] == b'E'
        && b[1].is_ascii_digit()
        && b[2] == b'M'
        && b[3].is_ascii_digit()
    {
        return true;
    }
    // MAP## (Doom 2)
    if b.len() >= 5
        && b[0] == b'M'
        && b[1] == b'A'
        && b[2] == b'P'
        && b[3].is_ascii_digit()
        && b[4].is_ascii_digit()
    {
        return true;
    }
    false
}

// --- Traditional Doom format writers ---

#[expect(
    clippy::cast_possible_truncation,
    reason = "BSP geometry deliberately quantizes coordinates and stores indices in the established on-disk widths"
)]
fn write_vertexes(output: &BspOutput) -> Vec<u8> {
    let mut buf = Vec::with_capacity(output.vertices.len() * 4);
    for v in &output.vertices {
        buf.extend_from_slice(&(v.x as i16).to_le_bytes());
        buf.extend_from_slice(&(v.y as i16).to_le_bytes());
    }
    buf
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "BSP geometry deliberately quantizes coordinates and stores indices in the established on-disk widths"
)]
fn write_segs(output: &BspOutput) -> Vec<u8> {
    let mut buf = Vec::with_capacity(output.segs.len() * 12);
    for seg in &output.segs {
        buf.extend_from_slice(&(seg.start as i16).to_le_bytes());
        buf.extend_from_slice(&(seg.end as i16).to_le_bytes());
        #[cfg(feature = "f32")]
        let angle = ((seg.angle as f64 * 65536.0 / (2.0 * PI)) as i32) as i16;
        #[cfg(not(feature = "f32"))]
        let angle = ((seg.angle * 65536.0 / (2.0 * PI)) as i32) as i16;
        buf.extend_from_slice(&angle.to_le_bytes());
        buf.extend_from_slice(&(seg.linedef as i16).to_le_bytes());
        let side: i16 = match seg.side {
            Side::Front => 0,
            Side::Back => 1,
        };
        buf.extend_from_slice(&side.to_le_bytes());
        buf.extend_from_slice(&(seg.offset as i16).to_le_bytes());
    }
    buf
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "BSP geometry deliberately quantizes coordinates and stores indices in the established on-disk widths"
)]
fn write_ssectors(output: &BspOutput) -> Vec<u8> {
    let mut buf = Vec::with_capacity(output.subsectors.len() * 4);
    for ss in &output.subsectors {
        buf.extend_from_slice(&(ss.num_segs as i16).to_le_bytes());
        buf.extend_from_slice(&(ss.first_seg as i16).to_le_bytes());
    }
    buf
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "BSP geometry deliberately quantizes coordinates and stores indices in the established on-disk widths"
)]
fn write_nodes(output: &BspOutput) -> Vec<u8> {
    let mut buf = Vec::with_capacity(output.nodes.len() * 28);
    for node in &output.nodes {
        buf.extend_from_slice(&(node.x as i16).to_le_bytes());
        buf.extend_from_slice(&(node.y as i16).to_le_bytes());
        buf.extend_from_slice(&(node.dx as i16).to_le_bytes());
        buf.extend_from_slice(&(node.dy as i16).to_le_bytes());
        // Right bbox: top, bottom, left, right
        write_bbox_i16(&mut buf, &node.bbox_right);
        // Left bbox
        write_bbox_i16(&mut buf, &node.bbox_left);
        buf.extend_from_slice(&(node.child_right as u16).to_le_bytes());
        buf.extend_from_slice(&(node.child_left as u16).to_le_bytes());
    }
    buf
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "BSP geometry deliberately quantizes coordinates and stores indices in the established on-disk widths"
)]
fn write_bbox_i16(buf: &mut Vec<u8>, bbox: &BBox) {
    buf.extend_from_slice(&(bbox.max_y as i16).to_le_bytes()); // top
    buf.extend_from_slice(&(bbox.min_y as i16).to_le_bytes()); // bottom
    buf.extend_from_slice(&(bbox.min_x as i16).to_le_bytes()); // left
    buf.extend_from_slice(&(bbox.max_x as i16).to_le_bytes()); // right
}

fn write_reject(num_sectors: usize) -> Vec<u8> {
    let bits = num_sectors * num_sectors;
    let bytes = bits.div_ceil(8);
    vec![0u8; bytes]
}

fn sort_level_lumps(lumps: &mut [OutputLump]) {
    let mut i = 0;
    while i < lumps.len() {
        let name = std::str::from_utf8(&lumps[i].name)
            .unwrap_or("")
            .trim_end_matches('\0');
        if is_map_marker(name) {
            let start = i + 1;
            let mut end = start;
            while end < lumps.len() {
                let n = std::str::from_utf8(&lumps[end].name)
                    .unwrap_or("")
                    .trim_end_matches('\0');
                if is_map_marker(n) {
                    break;
                }
                end += 1;
            }
            lumps[start..end].sort_by(|a, b| {
                let an = std::str::from_utf8(&a.name)
                    .unwrap_or("")
                    .trim_end_matches('\0');
                let bn = std::str::from_utf8(&b.name)
                    .unwrap_or("")
                    .trim_end_matches('\0');
                let ao = LUMP_ORDER.iter().position(|&n| n == an).unwrap_or(99);
                let bo = LUMP_ORDER.iter().position(|&n| n == bn).unwrap_or(99);
                ao.cmp(&bo)
            });
            i = end;
        } else {
            i += 1;
        }
    }
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "BSP geometry deliberately quantizes coordinates and stores indices in the established on-disk widths"
)]
fn write_pwad(path: &Path, lumps: &[OutputLump]) -> io::Result<()> {
    let mut file = File::create(path)?;

    // Calculate directory offset (after header + all lump data).
    let mut data_size: u32 = 0;
    for lump in lumps {
        data_size += lump.data.len() as u32;
    }
    let dir_offset = 12 + data_size;

    // Header.
    file.write_all(PWAD_MAGIC)?;
    file.write_all(&(lumps.len() as i32).to_le_bytes())?;
    file.write_all(&(dir_offset as i32).to_le_bytes())?;

    // Lump data.
    for lump in lumps {
        if !lump.data.is_empty() {
            file.write_all(&lump.data)?;
        }
    }

    // Directory.
    let mut offset: u32 = 12;
    for lump in lumps {
        file.write_all(&(offset as i32).to_le_bytes())?;
        file.write_all(&(lump.data.len() as i32).to_le_bytes())?;
        file.write_all(&lump.name)?;
        offset += lump.data.len() as u32;
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn is_map_marker_detects_formats() {
        assert!(is_map_marker("E1M1"));
        assert!(is_map_marker("E4M9"));
        assert!(is_map_marker("MAP01"));
        assert!(is_map_marker("MAP32"));
        assert!(!is_map_marker("THINGS"));
        assert!(!is_map_marker("SEGS"));
        assert!(!is_map_marker(""));
        assert!(!is_map_marker("MAP"));
    }

    #[test]
    fn write_reject_size() {
        let r = write_reject(10);
        assert_eq!(r.len(), 13); // ceil(100/8) = 13
        assert!(r.iter().all(|&b| b == 0));

        let r = write_reject(1);
        assert_eq!(r.len(), 1);
    }

    #[test]
    fn write_vertexes_roundtrip() {
        let output = BspOutput {
            vertices: vec![
                Vertex {
                    x: 100.0,
                    y: -200.0,
                },
                Vertex {
                    x: 32767.0,
                    y: -32768.0,
                },
            ],
            num_original_verts: 2,
            segs: vec![],
            subsectors: vec![],
            nodes: vec![],
            root: 0,
            poly_indices: vec![],
        };
        let buf = write_vertexes(&output);
        assert_eq!(buf.len(), 8);
        assert_eq!(i16::from_le_bytes([buf[0], buf[1]]), 100);
        assert_eq!(i16::from_le_bytes([buf[2], buf[3]]), -200);
    }

    #[test]
    fn pwad_header_structure() {
        let lumps = vec![
            OutputLump::marker("E1M1"),
            OutputLump::new("THINGS", vec![1, 2, 3, 4]),
        ];
        let path = std::env::temp_dir().join("rbsp_test.wad");
        write_pwad(&path, &lumps).unwrap();

        let data = std::fs::read(&path).unwrap();
        assert_eq!(&data[0..4], b"PWAD");
        let num_lumps = i32::from_le_bytes(data[4..8].try_into().unwrap());
        assert_eq!(num_lumps, 2);
        let dir_offset = i32::from_le_bytes(data[8..12].try_into().unwrap());
        assert_eq!(dir_offset, 16); // 12 header + 4 bytes data

        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn lump_ordering() {
        let mut lumps = vec![
            OutputLump::marker("E1M1"),
            OutputLump::new("RBSP", vec![]),
            OutputLump::new("NODES", vec![]),
            OutputLump::new("THINGS", vec![]),
            OutputLump::new("VERTEXES", vec![]),
        ];
        sort_level_lumps(&mut lumps);

        let names: Vec<&str> = lumps
            .iter()
            .map(|l| std::str::from_utf8(&l.name).unwrap().trim_end_matches('\0'))
            .collect();
        assert_eq!(names, vec!["E1M1", "THINGS", "VERTEXES", "NODES", "RBSP"]);
    }
}
