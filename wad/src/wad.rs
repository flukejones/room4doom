use std::collections::hash_map::DefaultHasher;
use std::fmt::Display;
use std::hash::{Hash as _, Hasher as _};
use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::{fmt, fs, io, str};

use crate::types::{GameMission, GameMode, WadBlockMap};

const FRACUNIT: f32 = 65_536.0;

/// Index used to find a specific lump.
///
/// Typically combined with an offset: find the index for lump "E1M1" in
/// `self.wad_dirs`, then add a `LumpIndex` variant to reach a specific lump.
#[allow(
    dead_code,
    reason = "complete WAD map-lump enum; not every variant is referenced yet"
)]
#[derive(Debug, Clone, Copy)]
pub enum MapLump {
    /// Position and angle for all monster, powerup and spawn location
    Things = 1,
    /// An array of lines referencing two vertices (Two vertexes are connected
    /// by one `LineDef`). This is a direct
    /// translation of the lines used in DoomED. Also points to one or two
    /// `SideDef` depending on if this line is a wall or a portal
    LineDefs,
    /// Defines upper, lower, and middle textures. Also defines texture
    /// horizontal and vertical offsets. This is information for a `LineDef`
    SideDefs,
    /// An array of signed short X, Y pairs (`Vertex`). All coordinates in this
    /// level block are indexes into this array
    Vertexes,
    /// Portions of lines cut due to Binary Space Partitioning (see page
    /// 202 in Fabien Sanglard's Game Engine Black Book - DOOM).
    /// Each `SubSectors`'s geometry is defined by the `Segs` which it contains
    Segs,
    /// Set of segments of a `LineDef` representing a convex subspace
    SubSectors,
    /// BSP with segs, nodes and sub-sector leaves
    Nodes,
    /// Area surrounded by lines, with set ceiling and floor textures/heights
    /// with light level
    Sectors,
    /// Sector-to-sector visibility matrix to speed-up line of sight
    /// calculations
    Reject,
    /// 128x128 grid partition of the level LINEDEFS to accelerate collision
    /// detection
    Blockmap,
    Count,
}

impl Display for MapLump {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Things => write!(f, "THINGS"),
            Self::LineDefs => write!(f, "LINEDEFS"),
            Self::SideDefs => write!(f, "SIDEDEFS"),
            Self::Vertexes => write!(f, "VERTEXES"),
            Self::Segs => write!(f, "SEGS"),
            Self::SubSectors => write!(f, "SSECTORS"),
            Self::Nodes => write!(f, "NODES"),
            Self::Sectors => write!(f, "SECTORS"),
            Self::Reject => write!(f, "REJECT"),
            Self::Blockmap => write!(f, "BLOCKMAP"),
            Self::Count => write!(f, "COUNT"),
        }
    }
}

/// Header which tells us the WAD type and where the data is
///
/// The header structure in the WAD is as follows:
///
/// | Field Size | Data Type    | Content                                              |
/// |------------|--------------|------------------------------------------------------|
/// | 0x00-0x03  | 4 ASCII char | *Must* be an ASCII string (either "IWAD" or "PWAD")  |
/// | 0x04-0x07  | unsigned int | The number entries in the directory                  |
/// | 0x08-0x0b  | unsigned int | Offset in bytes to the directory in the WAD file     |
pub struct WadHeader {
    /// Will be either `IWAD` for game-exe, or `PWAD` for patch
    wad_type: [u8; 4],
    /// The count of "lumps" of data
    dir_count: u32,
    /// Offset in bytes that the lump data starts at
    dir_offset: u32,
}

impl WadHeader {
    /// The 4-byte WAD identifier (`IWAD`/`PWAD`).
    pub fn wad_type(&self) -> &str {
        str::from_utf8(&self.wad_type).unwrap_or("????")
    }
}

impl fmt::Debug for WadHeader {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(
            f,
            "\nWadHeader {{\n  wad_type: {},\n  dir_count: {},\n  dir_offset: {},\n}}",
            self.wad_type(),
            self.dir_count,
            self.dir_offset
        )
    }
}

/// Contains the details for a lump of data: where it starts, the size of it,
/// and the name
///
/// The directory structure in the WAD is as follows:
///
/// | Field Size | Data Type    | Content                                                    |
/// |------------|--------------|------------------------------------------------------------|
/// | 0x00-0x03  | unsigned int | Offset value to the start of the lump data in the WAD file |
/// | 0x04-0x07  | unsigned int | The size of the lump in bytes                              |
/// | 0x08-0x0f  | 8 ASCII char | ASCII holding the name of the lump                         |
#[derive(Clone)]
pub struct Lump {
    /// Name for the lump data
    pub name: String,
    pub data: LumpData,
}

/// One lump's bytes: a range of a buffer every lump read from the same file shares.
#[derive(Clone)]
pub struct LumpData {
    buffer: Arc<[u8]>,
    start: usize,
    end: usize,
}

impl LumpData {
    /// `buffer[start..end]`; panics when the range is outside `buffer`.
    fn slice(buffer: &Arc<[u8]>, start: usize, end: usize) -> Self {
        assert!(
            start <= end && end <= buffer.len(),
            "lump range {start}..{end} overruns a {} byte WAD",
            buffer.len()
        );
        Self {
            buffer: Arc::clone(buffer),
            start,
            end,
        }
    }
}

impl Deref for LumpData {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        &self.buffer[self.start..self.end]
    }
}

impl AsRef<[u8]> for LumpData {
    fn as_ref(&self) -> &[u8] {
        self
    }
}

impl From<Vec<u8>> for LumpData {
    fn from(bytes: Vec<u8>) -> Self {
        let end = bytes.len();
        Self {
            buffer: bytes.into(),
            start: 0,
            end,
        }
    }
}

impl Lump {
    /// A lump built in memory rather than read from a WAD.
    pub fn new(name: impl Into<String>, data: Vec<u8>) -> Self {
        Self {
            name: name.into(),
            data: data.into(),
        }
    }

    pub fn read_i16(&self, offset: usize) -> i16 {
        i16::from_le_bytes([self.data[offset], self.data[offset + 1]])
    }

    pub fn read_u16(&self, offset: usize) -> u16 {
        u16::from_le_bytes([self.data[offset], self.data[offset + 1]])
    }

    pub fn read_i32(&self, offset: usize) -> i32 {
        i32::from_le_bytes([
            self.data[offset],
            self.data[offset + 1],
            self.data[offset + 2],
            self.data[offset + 3],
        ])
    }

    pub fn read_u32(&self, offset: usize) -> u32 {
        u32::from_le_bytes([
            self.data[offset],
            self.data[offset + 1],
            self.data[offset + 2],
            self.data[offset + 3],
        ])
    }

    #[expect(
        clippy::cast_precision_loss,
        reason = "16.16 WAD coordinates intentionally round to f32 geometry"
    )]
    pub fn read_u32_to_f32(&self, offset: usize) -> f32 {
        i32::from_le_bytes([
            self.data[offset],
            self.data[offset + 1],
            self.data[offset + 2],
            self.data[offset + 3],
        ]) as f32
            / FRACUNIT
    }
}

impl fmt::Debug for Lump {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(
            f,
            "\nWadDirectory {{\n  lump_name: {},\n  lump_size: {},\n}}",
            self.name,
            self.data.len()
        )
    }
}

/// "Where's All (the) Data": contains the WAD in memory, plus an array of
/// directories telling us where each data lump starts. Clones share the lump bytes.
#[derive(Clone)]
pub struct WadData {
    pub(super) lumps: Vec<Lump>,
    file_path: PathBuf,
}

impl fmt::Debug for WadData {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "\nWadLoader {{\n lumps: {:?},\n}}", self.lumps)
    }
}

impl WadData {
    /// Load and cache all lumps from a WAD file at `file_path`.
    /// Panics on read failure — use [`WadData::try_new`] for user-supplied paths.
    pub fn new(file_path: &Path) -> Self {
        Self::try_new(file_path)
            .unwrap_or_else(|e| panic!("Could not read wad file {file_path:?}: {e}"))
    }

    /// Fallible [`WadData::new`]: errors instead of panicking on an unreadable file.
    pub fn try_new(file_path: &Path) -> io::Result<Self> {
        let mut wad = Self {
            lumps: Vec::new(),
            file_path: file_path.into(),
        };
        wad.cache_lumps(&fs::read(file_path)?.into());
        Ok(wad)
    }

    /// One lump list over `wads` in order, so later lumps override earlier ones; named after the first.
    pub fn merge(wads: &[Self]) -> Option<Self> {
        let (first, rest) = wads.split_first()?;
        let mut merged = first.clone();
        for wad in rest {
            merged.lumps.extend_from_slice(&wad.lumps);
        }
        Some(merged)
    }

    /// The file this WAD was read from; for a merge, the first file.
    pub fn path(&self) -> &Path {
        &self.file_path
    }

    /// The 4-byte WAD identifier (`"IWAD"` or `"PWAD"`) of the file at `path`,
    /// read from its header without loading the lumps. `None` if the file cannot
    /// be read or is too short to hold a header.
    ///
    /// ```
    /// use wad::WadData;
    /// let path = std::env::temp_dir().join("wad_file_type_doctest.wad");
    /// // A 12-byte WAD header: "PWAD" id, zero lumps, directory at offset 12.
    /// std::fs::write(&path, b"PWAD\0\0\0\0\x0c\0\0\0").unwrap();
    /// assert_eq!(WadData::file_wad_type(&path).as_deref(), Some("PWAD"));
    /// std::fs::remove_file(&path).ok();
    /// ```
    pub fn file_wad_type(path: &Path) -> Option<String> {
        let bytes = fs::read(path).ok()?;
        let id = bytes.get(0..4)?;
        Some(str::from_utf8(id).ok()?.to_owned())
    }

    /// Append lumps from an additional WAD file (PWAD). Later lumps override
    /// earlier ones with the same name.
    /// Panics on read failure — use [`WadData::try_add_file`] for user-supplied paths.
    #[expect(
        clippy::needless_pass_by_value,
        reason = "preserve the owned-path convenience API; try_add_file already provides the borrowed API"
    )]
    pub fn add_file(&mut self, file_path: PathBuf) {
        self.try_add_file(&file_path)
            .unwrap_or_else(|e| panic!("Could not read {file_path:?}: {e}"));
    }

    /// Fallible [`WadData::add_file`]: errors instead of panicking on an unreadable file.
    pub fn try_add_file(&mut self, file_path: &Path) -> io::Result<()> {
        self.cache_lumps(&fs::read(file_path)?.into());
        Ok(())
    }

    /// Parse the 12-byte WAD header (type + directory count + offset).
    fn read_header(file: &[u8]) -> WadHeader {
        let mut t = [0u8; 4];
        t[0] = file[0];
        t[1] = file[1];
        t[2] = file[2];
        t[3] = file[3];

        WadHeader {
            wad_type: t,
            dir_count: u32::from_le_bytes([file[4], file[5], file[6], file[7]]),
            dir_offset: u32::from_le_bytes([file[8], file[9], file[10], file[11]]),
        }
    }

    /// Read a single 16-byte directory entry at `ofs` and extract the lump
    /// data it points to.
    fn read_dir_data(ofs: usize, file: &Arc<[u8]>) -> Lump {
        let mut n = [b'\n'; 8]; // length is 8 slots total
        for (i, slot) in n.iter_mut().enumerate() {
            *slot = file[ofs + 8 + i];
        }

        let size = i32::from_le_bytes([file[ofs + 4], file[ofs + 5], file[ofs + 6], file[ofs + 7]])
            as usize;
        let offset =
            i32::from_le_bytes([file[ofs], file[ofs + 1], file[ofs + 2], file[ofs + 3]]) as usize;

        Lump {
            data: LumpData::slice(file, offset, offset + size),
            name: str::from_utf8(&n)
                .expect("Invalid lump name")
                .trim_end_matches('\u{0}')
                .trim_end()
                .to_ascii_uppercase(), /* better to address this early to
                                        * avoid many casts later */
        }
    }

    /// Read the directory and cache every lump's data into `self.lumps`.
    fn cache_lumps(&mut self, file: &Arc<[u8]>) {
        let header = Self::read_header(file);
        self.lumps.reserve_exact(header.dir_count as usize);

        for i in 0..(header.dir_count) {
            let dir = Self::read_dir_data((header.dir_offset + i * 16) as usize, file);
            self.lumps.push(dir);
        }
    }

    /// Find a general lump by name
    pub fn get_lump(&self, name: &str) -> Option<&Lump> {
        self.lumps
            .iter()
            .rev()
            .find(|lump| lump.name == name.to_ascii_uppercase())
    }

    /// Find a lump by name, panicking if absent.
    pub(super) fn find_lump_or_panic(&self, name: &str) -> &Lump {
        for info in self.lumps.iter().rev() {
            if info.name == name.to_ascii_uppercase() {
                return info;
            }
        }
        panic!("Could not find lump {name}");
    }

    /// Find a map marker by name and return the lump at the given offset.
    /// Searches in reverse so the last loaded WAD wins.
    pub(super) fn find_lump_for_map_or_panic(&self, map_name: &str, lump: MapLump) -> &Lump {
        let name = map_name.to_ascii_uppercase();
        for (idx, info) in self.lumps.iter().enumerate().rev() {
            if info.name == name {
                return self.lumps.get(idx + lump as usize).unwrap_or_else(|| {
                    panic!("Map {map_name} is missing lump {lump:?} (truncated lump list)")
                });
            }
        }
        panic!("Could not find map marker {map_name}");
    }

    pub(super) fn find_lump_for_map(&self, map_name: &str, lump: MapLump) -> Option<&Lump> {
        let name = map_name.to_ascii_uppercase();
        for (idx, info) in self.lumps.iter().enumerate().rev() {
            if info.name == name {
                return self.lumps.get(idx + lump as usize);
            }
        }
        None
    }

    /// Identify the IWAD flavor from its map marker lumps. Returns
    /// `(GameMode::Indetermined, GameMission::None)` when neither MAP01 nor
    /// E1M1 exists — callers decide whether that is fatal. TNT and Plutonia
    /// both present MAP01 and identify as plain Doom2.
    pub fn game_mode(&self) -> (GameMode, GameMission) {
        if self.lump_exists("MAP01") {
            return (GameMode::Commercial, GameMission::Doom2);
        }
        if !self.lump_exists("E1M1") {
            return (GameMode::Indetermined, GameMission::None);
        }
        let mode = if self.lump_exists("E4M1") {
            GameMode::Retail
        } else if self.lump_exists("E3M1") {
            GameMode::Registered
        } else {
            GameMode::Shareware
        };
        (mode, GameMission::Doom)
    }

    pub fn lump_exists(&self, lump_name: &str) -> bool {
        for lump in self.lumps.iter().rev() {
            if lump.name == lump_name.to_ascii_uppercase() {
                return true;
            }
        }
        false
    }

    /// The `TEXTMAP` lump bytes for a UDMF map, or `None` for a classic map.
    /// UDMF maps store `TEXTMAP` immediately after the map marker.
    pub fn read_textmap(&self, map_name: &str) -> Option<&[u8]> {
        let lump = self.find_lump_for_map(map_name, MapLump::Things)?;
        (lump.name == "TEXTMAP").then_some(&*lump.data)
    }

    /// Parse the UMAPINFO lump if present.
    pub fn umapinfo(&self) -> Option<crate::umapinfo::UMapInfo> {
        let lump = self.get_lump("UMAPINFO")?;
        let text = str::from_utf8(&lump.data).ok()?;
        match crate::umapinfo::parse(text) {
            Ok(info) => Some(info),
            Err(e) => {
                log::warn!("Failed to parse UMAPINFO: {e}");
                None
            }
        }
    }

    /// Parse the MAPINFO lump if present.
    pub fn mapinfo(&self) -> Option<crate::umapinfo::UMapInfo> {
        let lump = self.get_lump("MAPINFO")?;
        let text = str::from_utf8(&lump.data).ok()?;
        match crate::umapinfo::parse_mapinfo(text) {
            Ok(info) => Some(info),
            Err(e) => {
                log::warn!("Failed to parse MAPINFO: {e}");
                None
            }
        }
    }

    /// Parse the ZMAPINFO lump if present.
    pub fn zmapinfo(&self) -> Option<crate::umapinfo::UMapInfo> {
        let lump = self.get_lump("ZMAPINFO")?;
        let text = str::from_utf8(&lump.data).ok()?;
        match crate::umapinfo::parse(text) {
            Ok(info) => Some(info),
            Err(e) => {
                log::warn!("Failed to parse ZMAPINFO: {e}");
                None
            }
        }
    }

    /// Returns UMAPINFO if present, then ZMAPINFO, then MAPINFO.
    pub fn map_info(&self) -> Option<crate::umapinfo::UMapInfo> {
        self.umapinfo()
            .or_else(|| self.zmapinfo())
            .or_else(|| self.mapinfo())
    }

    pub fn lumps(&self) -> &[Lump] {
        &self.lumps
    }

    pub fn wad_name(&self) -> &str {
        self.file_path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("unknown")
    }

    /// Parse the BLOCKMAP lump for `map_name` into a grid of linedef groups.
    pub fn read_blockmap(&self, map_name: &str) -> Option<WadBlockMap> {
        if let Some(info) = self.find_lump_for_map(map_name, MapLump::Blockmap) {
            if info.data.is_empty() {
                return None;
            }

            let w = info.read_i16(4) as usize;
            let h = info.read_i16(6) as usize;
            let word_len = 2;
            let ofs = 8; //info.offset;
            let len = ofs + w * h * word_len;
            let mut line_groups = Vec::with_capacity(info.data.len() / word_len);
            for i in (ofs..len).step_by(2) {
                // Blockmap offsets are unsigned words; large maps exceed i16::MAX
                // (vanilla's blockmap limit) and a signed read would go negative.
                let mut start =
                    u16::from_le_bytes([info.data[i], info.data[i + 1]]) as usize * word_len;
                while start + 1 < info.data.len() {
                    let line = i16::from_le_bytes([info.data[start], info.data[start + 1]]);
                    line_groups.push(line);
                    if line == -1 {
                        break;
                    }
                    start += word_len;
                }
            }

            return Some(WadBlockMap::new(
                info.read_i16(0),
                info.read_i16(2),
                info.read_i16(4),
                info.read_i16(6),
                line_groups,
            ));
        }
        None
    }

    /// Return a copy of the REJECT lump for `map_name`, if present and
    /// non-empty.
    pub fn read_rejects(&self, map_name: &str) -> Option<Vec<u8>> {
        if let Some(info) = self.find_lump_for_map(map_name, MapLump::Reject) {
            if info.data.is_empty() {
                return None;
            }
            return Some(info.data.to_vec());
        }
        None
    }

    /// Compute a hash of the BSP geometry lumps (NODES + SEGS + SSECTORS)
    /// for cache invalidation.
    pub fn map_bsp_hash(&self, map_name: &str) -> Option<u64> {
        let nodes = self.find_lump_for_map(map_name, MapLump::Nodes)?;
        let segs = self.find_lump_for_map(map_name, MapLump::Segs)?;
        let subs = self.find_lump_for_map(map_name, MapLump::SubSectors)?;

        let mut hasher = DefaultHasher::new();
        nodes.data.hash(&mut hasher);
        segs.data.hash(&mut hasher);
        subs.data.hash(&mut hasher);

        Some(hasher.finish())
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;
    use std::sync::Arc;

    use test_utils::doom1_wad_path;

    use crate::types::{GameMission, GameMode};
    use crate::wad::WadData;

    fn read_file(file_path: impl AsRef<Path>) -> Arc<[u8]> {
        fs::read(file_path)
            .expect("the committed doom1.wad fixture is readable")
            .into()
    }

    #[test]
    fn read_header() {
        let wad = read_file(doom1_wad_path());
        let header = WadData::read_header(&wad);
        assert_eq!(header.wad_type(), "IWAD");
    }

    #[test]
    fn read_single_dir() {
        let wad = read_file(doom1_wad_path());
        let header = WadData::read_header(&wad);
        let dir = WadData::read_dir_data(header.dir_offset as usize, &wad);
        assert!(!dir.name.is_empty());
    }

    #[test]
    fn read_all_dirs() {
        let wad = WadData::new(&doom1_wad_path());
        let file = read_file(doom1_wad_path());
        let header = WadData::read_header(&file);
        assert_eq!(wad.lumps.len(), header.dir_count as usize);
    }

    #[test]
    fn shareware_iwad_identifies() {
        let wad = WadData::new(&doom1_wad_path());
        assert_eq!(wad.game_mode(), (GameMode::Shareware, GameMission::Doom));
    }
}
