//! Patch the scene from a [`ReconcilePlan`]: only the slots and spans it dirtied, then the pick structures and the snapshot.

use std::collections::{HashMap, HashSet};

use bytemuck::Zeroable as _;
use colorous::Gradient;
use editor_core::{ArenaKey, EditorMap, LineKey, SectorKey, Thing, ThingKey, VertKey};
use ui_common::appearance::CanvasColors;

use super::lights::sector_brightness;
use super::plan::ReconcilePlan;
use super::{put, sync_map_snapshot};
use crate::defaults;
use crate::level_editor::bvh::MeshBvh;
use crate::level_editor::selection::{SelItem, Selection};
use crate::level_editor::state::SectorFill;
use crate::level_editor::view::vert_pair;
use crate::level_editor::{LevelEditorState, thing_leaves};
use crate::light_anim::SectorLight;
use crate::render::cache::{MapLinks, MapRender};
use crate::render::frame::{self, FrameInput, WireKey};
use crate::render::frame3d::{SurfaceKey, Vert3D, line_wall_verts, sector_surface_verts};
use crate::render::paged::PagedVec;
use crate::render::scene::{LineInst, MapScene, MarkerInst, Sector3D, SectorAttr, ThingInst};
use crate::render::spans::SpanTable;
use crate::render::triangulate::retriangulate_sectors;

/// Live instance and storage slots to rewrite, beyond what the plan names.
struct Patches {
    lines: Vec<LineKey>,
    verts: Vec<VertKey>,
    things: Vec<ThingKey>,
    sectors: Vec<SectorKey>,
    /// Lines whose selection flipped; their wire outlines re-emit.
    selected_lines: Vec<LineKey>,
    selection_changed: bool,
    highlights_changed: bool,
}

/// Wire-layer work: live only in None fill; entering it or a DPI change lays it out afresh.
struct WireWork {
    live: bool,
    rebuild: bool,
    clear: bool,
    lines: Vec<LineKey>,
    posts: Vec<VertKey>,
}

/// Re-triangulate dirty sectors, rewrite spans and slots, storage, wire, BVH, then snapshot.
pub(super) fn apply_reconcile(
    editor: &mut LevelEditorState,
    render: &mut MapRender,
    colours: &CanvasColors,
    gradient: Gradient,
    pixel_ratio: f32,
    plan: &ReconcilePlan,
    atlas_repacked: bool,
) {
    refresh_derived(editor, render, plan);
    let highlighted = editor.highlighted_sectors();
    let skill = editor.skill_filter;
    let fill = editor.sector_fill;
    let Some(map) = editor.map.as_ref() else {
        return;
    };
    let old = render
        .last_synced
        .as_ref()
        .expect("reconcile diffed this snapshot");
    let wire_verts = advance_links(&mut render.links, plan, old, map, fill);

    let visible = move |t: &Thing| skill.allows(t.options);
    let input = FrameInput {
        map,
        tris: &render.sector_tris,
        pixel_ratio,
        colours,
        selection: &editor.selection,
        fill,
        selected_sectors: &highlighted,
        thing_visible: &visible,
        thing_extents: &editor.thing_extents,
        thing_colors: &editor.thing_colors,
        atlas: &render.atlas_maps,
        thing_radius: &defaults::thing_radius,
        sector_gradient: gradient,
        highlight_unenclosed: editor.highlight_unenclosed,
        grid_z: editor.camera.grid_z(),
        vert_z: &render.vertex_floor_z,
    };

    let used_before = render.surface_slots.used;
    let surface_dirty = write_surfaces(
        &input,
        plan,
        &mut render.surface_slots,
        &mut editor.surface_mesh,
    );
    let patches = Patches::new(
        plan,
        &input,
        &render.last_selection,
        &render.last_highlighted,
        &wire_verts,
        atlas_repacked,
    );
    let ratio_changed = (pixel_ratio - render.last_pixel_ratio).abs() > f32::EPSILON;
    // Grid-plane, fill-mode, and DPI changes reshape every instance: re-emit the layers.
    let view_changed = fill != render.last_fill
        || (editor.camera.grid_z() - render.last_grid_z).abs() > f32::EPSILON
        || ratio_changed;
    let wire = WireWork::new(
        plan,
        map,
        fill,
        render.last_fill,
        ratio_changed,
        wire_verts,
        &patches.selected_lines,
    );
    let grid_style = frame::grid_style(
        colours,
        editor.grid,
        editor.camera.mode(),
        fill,
        pixel_ratio,
    );
    if surface_dirty
        || view_changed
        || patches.dirty(plan)
        || wire.dirty(plan)
        || render.scene.grid != grid_style
    {
        let scene = MapScene::edit(&mut render.scene);
        if surface_dirty {
            scene.surface = editor.surface_mesh.clone();
        }
        write_instances(scene, &input, plan, &patches, view_changed);
        write_sectors(scene, &input, plan, &patches.sectors, &render.light_anim);
        let links = &render.links;
        write_wire(scene, &mut render.wire_slots, &input, links, plan, &wire);
        scene.grid = grid_style;
    }

    let leaves_moved = atlas_repacked
        || !plan.things_changed.is_empty()
        || !plan.things_removed.is_empty()
        || render.surface_slots.used != used_before;
    let (mesh, extents) = (&editor.surface_mesh, &editor.thing_extents);
    refit_bvh(
        &mut editor.bvh,
        mesh,
        map,
        extents,
        leaves_moved,
        surface_dirty,
    );
    if plan.lines_structural {
        relink_edges(&mut editor.edge_lines, plan, old, map, &render.links);
    }
    record_synced(editor, render, highlighted, &patches, pixel_ratio);
}

/// Re-triangulate dirty sectors and drop the caches the plan invalidates.
fn refresh_derived(editor: &mut LevelEditorState, render: &mut MapRender, plan: &ReconcilePlan) {
    let Some(map) = editor.map.as_ref() else {
        return;
    };
    retriangulate_sectors(map, &plan.retri, &mut render.sector_tris);
    for s in &plan.sectors_removed {
        render.sector_tris.sector.remove(s);
    }
    let fill = editor.sector_fill;
    let verts_moved = !plan.verts_changed.is_empty() || !plan.verts_removed.is_empty();
    let lines_moved = !plan.lines_changed.is_empty() || !plan.lines_removed.is_empty();
    // Snap buckets hold positions; any vertex/line change invalidates them.
    if verts_moved || lines_moved {
        editor.snap_index = None;
    }
    // Wireframe marker Z only: rebuild when its inputs move or when entering wireframe fill.
    let wire_z_dirty = verts_moved
        || !plan.rewall.is_empty()
        || plan.lines_structural
        || !plan.respan_sectors.is_empty();
    if fill == SectorFill::None && (wire_z_dirty || render.last_fill != SectorFill::None) {
        render.vertex_floor_z = frame::build_vertex_floor_z(map);
    }
    // Fill transitions count: the light list is built only in Texture fill.
    render.light_set_dirty |= !plan.sectors_changed.is_empty()
        || !plan.sectors_removed.is_empty()
        || lines_moved
        || fill != render.last_fill;
}

/// Wireframe vertices whose Z can shift, read from `old`'s incidence before `links` is brought to `map`.
fn advance_links(
    links: &mut MapLinks,
    plan: &ReconcilePlan,
    old: &EditorMap,
    map: &EditorMap,
    fill: SectorFill,
) -> HashSet<VertKey> {
    let wire_verts = if fill == SectorFill::None {
        plan.wire_z_verts(map, old, links)
    } else {
        HashSet::new()
    };
    links.update(old, map, &plan.lines_changed, &plan.lines_removed);
    wire_verts
}

/// Snapshot the map and the view inputs the next reconcile diffs against.
fn record_synced(
    editor: &mut LevelEditorState,
    render: &mut MapRender,
    highlighted: Vec<SectorKey>,
    patches: &Patches,
    pixel_ratio: f32,
) {
    let (Some(map), Some(snapshot)) = (editor.map.as_mut(), render.last_synced.as_mut()) else {
        return;
    };
    sync_map_snapshot(snapshot, map);
    if patches.selection_changed {
        render.last_selection = editor.selection.clone();
    }
    if patches.highlights_changed {
        render.last_highlighted = highlighted;
    }
    render.last_grid_z = editor.camera.grid_z();
    render.last_fill = editor.sector_fill;
    render.last_pixel_ratio = pixel_ratio;
}

/// Free removed spans and rewrite dirty ones; true when the mesh changed.
fn write_surfaces(
    input: &FrameInput<'_>,
    plan: &ReconcilePlan,
    slots: &mut SpanTable<SurfaceKey>,
    mesh: &mut PagedVec<Vert3D>,
) -> bool {
    for &s in &plan.sectors_removed {
        slots.free(mesh, SurfaceKey::Sector(s));
    }
    for &l in &plan.lines_removed {
        slots.free(mesh, SurfaceKey::Line(l));
    }
    for &s in &plan.respan_sectors {
        let verts = sector_surface_verts(input.map, input.tris, s);
        slots.update(mesh, SurfaceKey::Sector(s), verts);
    }
    for &l in &plan.rewall {
        let verts = line_wall_verts(input.map, l, &input.atlas.wall_rects);
        slots.update(mesh, SurfaceKey::Line(l), verts);
    }
    !plan.sectors_removed.is_empty()
        || !plan.lines_removed.is_empty()
        || !plan.respan_sectors.is_empty()
        || !plan.rewall.is_empty()
}

impl Patches {
    fn new(
        plan: &ReconcilePlan,
        input: &FrameInput<'_>,
        last_selection: &Selection,
        last_highlighted: &[SectorKey],
        wire_verts: &HashSet<VertKey>,
        atlas_repacked: bool,
    ) -> Self {
        let map = input.map;
        // Line instances derive from vertex positions + heights → follow `rewall`, not the record diff.
        let mut lines: HashSet<LineKey> = plan.rewall.iter().copied().collect();
        let mut verts: HashSet<VertKey> = plan.verts_changed.iter().copied().collect();
        verts.extend(wire_verts);
        let mut things: HashSet<ThingKey> = plan.things_changed.iter().copied().collect();
        let mut sectors: HashSet<SectorKey> = plan.sectors_changed.iter().copied().collect();
        if atlas_repacked {
            // Tile origins, sprite UVs and sprite extents may change without editing the map.
            things.extend(map.things.keys());
            sectors.extend(map.sectors.keys());
        }
        let selection_changed = last_selection != input.selection;
        let mut selected_lines = Vec::new();
        if selection_changed {
            let before: HashSet<SelItem> = last_selection.items().iter().copied().collect();
            let after: HashSet<SelItem> = input.selection.items().iter().copied().collect();
            for item in before.symmetric_difference(&after) {
                match *item {
                    SelItem::Line(k) => {
                        lines.insert(k);
                        selected_lines.push(k);
                    }
                    SelItem::Vertex(k) => {
                        verts.insert(k);
                    }
                    SelItem::Thing(k) => {
                        things.insert(k);
                    }
                    SelItem::Sector(k) => {
                        sectors.insert(k);
                    }
                }
            }
        }
        let highlights_changed = last_highlighted != input.selected_sectors;
        if highlights_changed {
            let before: HashSet<SectorKey> = last_highlighted.iter().copied().collect();
            let after: HashSet<SectorKey> = input.selected_sectors.iter().copied().collect();
            sectors.extend(before.symmetric_difference(&after));
        }
        Self {
            lines: live_sorted(lines, |k| map.lines.contains(k)),
            verts: live_sorted(verts, |k| map.vertices.contains(k)),
            things: live_sorted(things, |k| map.things.contains(k)),
            sectors: live_sorted(sectors, |k| map.sectors.contains(k)),
            selected_lines,
            selection_changed,
            highlights_changed,
        }
    }

    /// Instance or sector storage slots need writing.
    fn dirty(&self, plan: &ReconcilePlan) -> bool {
        !plan.lines_removed.is_empty()
            || !plan.verts_removed.is_empty()
            || !plan.things_removed.is_empty()
            || !plan.sectors_removed.is_empty()
            || !self.lines.is_empty()
            || !self.verts.is_empty()
            || !self.things.is_empty()
            || !self.sectors.is_empty()
    }
}

fn live_sorted<K: ArenaKey + Ord>(set: HashSet<K>, live: impl Fn(K) -> bool) -> Vec<K> {
    let mut v: Vec<K> = set.into_iter().filter(|&k| live(k)).collect();
    v.sort_unstable();
    v
}

impl WireWork {
    fn new(
        plan: &ReconcilePlan,
        map: &EditorMap,
        fill: SectorFill,
        last_fill: SectorFill,
        ratio_changed: bool,
        wire_verts: HashSet<VertKey>,
        selected_lines: &[LineKey],
    ) -> Self {
        let live = fill == SectorFill::None;
        let rebuild = live && (last_fill != SectorFill::None || ratio_changed);
        let clear = !live && last_fill == SectorFill::None;
        if !live || rebuild {
            return Self {
                live,
                rebuild,
                clear,
                lines: Vec::new(),
                posts: Vec::new(),
            };
        }
        let mut posts = wire_verts;
        posts.extend(&plan.verts_removed);
        for line in selected_lines.iter().filter_map(|&l| map.lines.get(l)) {
            posts.insert(line.v1);
            posts.insert(line.v2);
        }
        let mut posts: Vec<VertKey> = posts.into_iter().collect();
        posts.sort_unstable();
        let lines: HashSet<LineKey> = plan.rewall.iter().chain(selected_lines).copied().collect();
        Self {
            live,
            rebuild,
            clear,
            lines: live_sorted(lines, |k| map.lines.contains(k)),
            posts,
        }
    }

    fn dirty(&self, plan: &ReconcilePlan) -> bool {
        self.rebuild
            || self.clear
            || (self.live
                && !(self.lines.is_empty()
                    && self.posts.is_empty()
                    && plan.lines_removed.is_empty()))
    }
}

/// Re-emit every instance layer on a view change, else tombstone removed slots and rewrite patched ones.
fn write_instances(
    scene: &mut MapScene,
    input: &FrameInput<'_>,
    plan: &ReconcilePlan,
    patches: &Patches,
    view_changed: bool,
) {
    if view_changed {
        let (lines, normals) = frame::build_line_instances(input);
        scene.lines = PagedVec::from_vec(lines);
        scene.normals = PagedVec::from_vec(normals);
        scene.verts = PagedVec::from_vec(frame::build_vert_instances(input));
        scene.things = PagedVec::from_vec(frame::build_thing_instances(input));
        return;
    }
    for l in &plan.lines_removed {
        put(&mut scene.lines, l.slot(), LineInst::default());
        put(&mut scene.normals, l.slot(), LineInst::default());
    }
    for v in &plan.verts_removed {
        put(&mut scene.verts, v.slot(), MarkerInst::default());
    }
    for t in &plan.things_removed {
        put(&mut scene.things, t.slot(), ThingInst::default());
    }
    for &l in &patches.lines {
        let (seg, normal) = frame::line_instances(input, l);
        put(&mut scene.lines, l.slot(), seg);
        put(&mut scene.normals, l.slot(), normal);
    }
    for &v in &patches.verts {
        put(&mut scene.verts, v.slot(), frame::vert_instance(input, v));
    }
    for &t in &patches.things {
        put(&mut scene.things, t.slot(), frame::thing_instance(input, t));
    }
}

/// Sector storage by slot; removed slots read zero.
fn write_sectors(
    scene: &mut MapScene,
    input: &FrameInput<'_>,
    plan: &ReconcilePlan,
    patched: &[SectorKey],
    lights: &[SectorLight],
) {
    for s in &plan.sectors_removed {
        put(&mut scene.sector_attr, s.slot(), SectorAttr::zeroed());
        put(&mut scene.sector_3d, s.slot(), Sector3D::zeroed());
    }
    for &s in patched {
        put(
            &mut scene.sector_attr,
            s.slot(),
            frame::sector_attr(input, s),
        );
        put(&mut scene.sector_3d, s.slot(), frame::sector_3d(input, s));
    }
    for &s in plan.sectors_removed.iter().chain(patched) {
        let value = sector_brightness(input.map, s, input.fill, lights);
        put(&mut scene.brightness, s.slot(), value);
    }
}

fn write_wire(
    scene: &mut MapScene,
    slots: &mut SpanTable<WireKey>,
    input: &FrameInput<'_>,
    links: &MapLinks,
    plan: &ReconcilePlan,
    work: &WireWork,
) {
    if work.rebuild {
        (scene.wire, *slots) = frame::build_wire(input, links);
    } else if work.clear {
        scene.wire = PagedVec::new();
        *slots = SpanTable::default();
    } else if work.live {
        for &l in &plan.lines_removed {
            slots.free(&mut scene.wire, WireKey::Line(l));
        }
        for &l in &work.lines {
            let outlines = frame::wire_outlines(input, l);
            slots.update(&mut scene.wire, WireKey::Line(l), outlines);
        }
        for &v in &work.posts {
            if input.map.vertices.contains(v) {
                let posts = frame::wire_posts(input, links, v);
                slots.update(&mut scene.wire, WireKey::Post(v), posts);
            } else {
                slots.free(&mut scene.wire, WireKey::Post(v));
            }
        }
    }
}

/// Refit for value edits; check the leaf set only when things or the mesh length moved.
fn refit_bvh(
    bvh: &mut MeshBvh,
    mesh: &PagedVec<Vert3D>,
    map: &EditorMap,
    thing_extents: &HashMap<i32, [f32; 2]>,
    leaves_moved: bool,
    surface_dirty: bool,
) {
    if leaves_moved {
        let things = thing_leaves(map, thing_extents);
        if bvh.covers(mesh, &things) {
            bvh.refit(mesh, &things);
        } else {
            *bvh = MeshBvh::build(mesh, &things);
        }
    } else if surface_dirty {
        // Thing payloads are still valid; refresh triangle bounds only.
        bvh.refit(mesh, &[]);
    }
}

/// Pick's `{v1,v2}` → line index for the plan's line edits; `old` is the map before them.
fn relink_edges(
    edge_lines: &mut HashMap<(VertKey, VertKey), LineKey>,
    plan: &ReconcilePlan,
    old: &EditorMap,
    map: &EditorMap,
    links: &MapLinks,
) {
    // Drop stale pairs (keyed by OLD endpoints) before inserting the new ones.
    let mut orphaned: HashSet<(VertKey, VertKey)> = HashSet::new();
    for &k in plan.lines_removed.iter().chain(&plan.lines_changed) {
        if let Some(l) = old.lines.get(k) {
            let pair = vert_pair(l.v1, l.v2);
            if edge_lines.get(&pair) == Some(&k) {
                edge_lines.remove(&pair);
                orphaned.insert(pair);
            }
        }
    }
    for &k in &plan.lines_changed {
        if let Some(l) = map.lines.get(k) {
            let pair = vert_pair(l.v1, l.v2);
            edge_lines.insert(pair, k);
            orphaned.remove(&pair);
        }
    }
    // A surviving coincident twin (imported maps allow duplicates) re-registers its pair.
    for key in plan.lines_removed.iter().chain(&plan.lines_changed) {
        let Some(line) = old.lines.get(*key) else {
            continue;
        };
        let pair = vert_pair(line.v1, line.v2);
        if !orphaned.remove(&pair) {
            continue;
        }
        let twin = links
            .vertices
            .get(&pair.0)
            .into_iter()
            .flatten()
            .copied()
            .filter(|&key| {
                map.lines
                    .get(key)
                    .is_some_and(|line| vert_pair(line.v1, line.v2) == pair)
            })
            .max();
        if let Some(key) = twin {
            edge_lines.insert(pair, key);
        }
    }
}
