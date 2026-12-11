//! CPU map scene the reconciler writes and the pipeline uploads page by page, plus frame uniforms and canvas identity.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use bytemuck::{Pod, Zeroable};

use crate::level_editor::state::SectorFill;
use crate::render::atlas::AtlasData;
use crate::render::camera3d::Camera;
use crate::render::frame3d::Vert3D;
use crate::render::paged::{PagedVec, next_revision};

/// Monotonic canvas id source.
static NEXT_OWNER: AtomicU64 = AtomicU64::new(1);

/// Per-sector flat attributes indexed by sector; `tile[0] < 0` = no flat → use `fallback`. 16-byte aligned for std430.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct SectorAttr {
    /// Atlas tile origin in texels.
    pub tile: [f32; 2],
    pub _pad: [f32; 2],
    pub fallback: [f32; 4],
}

/// One thing instance: icon quad (`centre` ± `half`), sprite UV rect (`uv0.x < 0` ⇒ colour square), body `radius` for the ring. Fixed stride.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Default)]
pub struct ThingInst {
    pub centre: [f32; 2],
    pub half: [f32; 2],
    pub uv0: [f32; 2],
    pub uv1: [f32; 2],
    pub rgba: [f32; 4],
    pub radius: f32,
    /// World Z the billboard's base sits at (sector floor height in 3D, else 0).
    pub z: f32,
    pub _pad: [f32; 2],
}

/// One line instance: world endpoints, device-pixel half-width, colour; the VS expands a shared 6-vertex quad to constant thickness. Fixed stride.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Default)]
pub struct LineInst {
    pub a: [f32; 2],
    pub b: [f32; 2],
    pub half_px: f32,
    /// World Z of endpoint `a` (the grid/editing plane, or a wall edge height).
    pub az: f32,
    /// World Z of `b`. Equals `az` for flat lines; spans floor→ceil for wireframe verticals.
    pub bz: f32,
    /// Preview dash and gap length in device pixels; zero keeps the stroke solid.
    pub dash_px: f32,
    /// Screen-space tick length at `a`'s depth; zero uses the world endpoints.
    pub length_px: f32,
    pub rgba: [f32; 4],
}

/// One vertex marker instance: world centre, device-pixel half-size, colour; expanded from the base quad in the shader. Fixed stride.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Default)]
pub struct MarkerInst {
    pub centre: [f32; 2],
    pub half_px: f32,
    /// World Z (editing plane).
    pub z: f32,
    pub rgba: [f32; 4],
}

/// Per-sector 3D attributes: floor/ceil heights + flat tiles. std430 stride 32 bytes.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct Sector3D {
    pub floor_h: f32,
    pub ceil_h: f32,
    /// Floor flat tile origin in atlas texels.
    pub floor_tile: [f32; 2],
    /// Ceil flat tile origin in atlas texels.
    pub ceil_tile: [f32; 2],
    /// 1.0 when the sector is selected (the surface shader tints its floor).
    pub selected: f32,
    pub _pad: f32,
}

/// Grid appearance (theme colours, snap/tile spacings, fade cutoff, line width).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GridStyle {
    pub snap: f32,
    pub tile: f32,
    pub grid_rgba: [f32; 4],
    pub tile_rgba: [f32; 4],
    pub min_px: f32,
    pub half_px: f32,
}

/// Per-frame canvas inputs that never touch the scene pages.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct FrameUniforms {
    pub(crate) camera: Camera,
    /// Logical editor viewport; its aspect matches the picking camera.
    pub(crate) viewport: [f32; 2],
    pub(crate) grid_z: f32,
    pub(crate) clear: [u8; 4],
    /// Selection tint blended over selected sectors' floors.
    pub(crate) selected: [u8; 4],
    pub(crate) fill: SectorFill,
    /// An edit gesture is active: the grid overdraws geometry.
    pub(crate) grid_on_top: bool,
    /// Hides grid, lines and markers (wireframe keeps lines).
    pub(crate) overlays_visible: bool,
}

/// Identity of one canvas; the pipeline frees its GPU entry once every handle drops.
#[derive(Debug)]
pub(crate) struct CanvasOwner {
    id: u64,
}

/// Whole-map scene: slot-addressed layers patched in place, plus the transient overlay.
#[derive(Clone, Default)]
pub(crate) struct MapScene {
    /// Span-addressed surface mesh (floors/ceilings/walls).
    pub(crate) surface: PagedVec<Vert3D>,
    /// Span-addressed wireframe extras for None fill: wall band outlines + vertex posts.
    pub(crate) wire: PagedVec<LineInst>,
    /// Line instances by line slot (free slots hold zeroed records).
    pub(crate) lines: PagedVec<LineInst>,
    /// Front-normal ticks, parallel to `lines`.
    pub(crate) normals: PagedVec<LineInst>,
    /// Vertex markers by vertex slot.
    pub(crate) verts: PagedVec<MarkerInst>,
    /// Thing instances by thing slot.
    pub(crate) things: PagedVec<ThingInst>,
    pub(crate) sector_attr: PagedVec<SectorAttr>,
    pub(crate) sector_3d: PagedVec<Sector3D>,
    /// Per-sector-slot light scalar (0..1), animated in Texture fill.
    pub(crate) brightness: PagedVec<f32>,
    /// Edit preview, transform handles or BSP replay, drawn over everything.
    pub(crate) overlay_lines: Arc<Vec<LineInst>>,
    pub(crate) overlay_markers: Arc<Vec<MarkerInst>>,
    /// `None` until the resources pack; surfaces and things draw only with atlases.
    pub(crate) atlases: Option<Arc<AtlasData>>,
    /// Changes whenever `atlases` is replaced.
    pub(crate) atlas_revision: u64,
    pub(crate) grid: GridStyle,
    /// Changes on every write; an unchanged revision means nothing to upload.
    pub(crate) revision: u64,
}

impl Default for GridStyle {
    fn default() -> Self {
        Self {
            snap: 8.0,
            tile: 64.0,
            grid_rgba: [0.0; 4],
            tile_rgba: [0.0; 4],
            min_px: 4.0,
            half_px: 1.0,
        }
    }
}

impl MapScene {
    /// The scene for writing; a new revision tells the pipeline to compare its pages.
    pub(crate) fn edit(scene: &mut Arc<Self>) -> &mut Self {
        let scene = Arc::make_mut(scene);
        scene.revision = next_revision();
        scene
    }
}

impl CanvasOwner {
    pub(crate) fn new() -> Arc<Self> {
        Arc::new(Self {
            id: NEXT_OWNER.fetch_add(1, Ordering::Relaxed),
        })
    }

    pub(crate) fn id(&self) -> u64 {
        self.id
    }
}
