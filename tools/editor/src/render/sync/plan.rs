//! What a reconcile must redo, derived purely from the last-synced and current maps.

use std::collections::HashSet;

use editor_core::{
    Arena, ArenaKey, EditorMap, LineDef, LineKey, Name8, SectorKey, SideDef, ThingKey, VertKey,
};

use crate::render::cache::MapLinks;

/// The work a reconcile must apply.
#[derive(Debug, Default, PartialEq)]
pub(super) struct ReconcilePlan {
    /// Sectors whose XY outline changed — re-triangulate, then re-emit.
    pub retri: Vec<SectorKey>,
    /// Sectors whose fill span re-emits (outline or floor/ceil height changed).
    pub respan_sectors: Vec<SectorKey>,
    /// Lines whose wall span re-emits.
    pub rewall: Vec<LineKey>,
    pub sectors_removed: Vec<SectorKey>,
    pub lines_removed: Vec<LineKey>,
    pub verts_removed: Vec<VertKey>,
    pub things_removed: Vec<ThingKey>,
    /// Keys new or edited since the snapshot; each needs instance or storage patches.
    pub lines_changed: Vec<LineKey>,
    pub verts_changed: Vec<VertKey>,
    pub things_changed: Vec<ThingKey>,
    pub sectors_changed: Vec<SectorKey>,
    /// The line set or its endpoints/sector assignments changed (edge map rebuild).
    pub lines_structural: bool,
    /// A sector's floor/ceil flat name changed (atlas gate).
    pub flats_changed: bool,
    /// A side's texture name changed (atlas gate).
    pub wall_tex_changed: bool,
    /// A thing's kind changed (sprite cache + atlas gate).
    pub thing_kinds_changed: bool,
}

impl ReconcilePlan {
    /// Derive the dirty sets from a keyed diff; `links` is the incidence of `old`.
    #[expect(
        clippy::too_many_lines,
        reason = "one pass over the diff, each dirty set built from the ones before it"
    )]
    pub(super) fn new(old: &EditorMap, new: &EditorMap, links: &MapLinks) -> Self {
        let (verts_changed, verts_removed) = diff_arena(&old.vertices, &new.vertices);
        let (lines_changed, lines_removed) = diff_arena(&old.lines, &new.lines);
        let (sectors_changed, sectors_removed) = diff_arena(&old.sectors, &new.sectors);
        let (things_changed, things_removed) = diff_arena(&old.things, &new.things);

        let dirty_verts: HashSet<VertKey> = verts_changed
            .iter()
            .chain(&verts_removed)
            .copied()
            .collect();

        let mut rewall: HashSet<LineKey> = lines_changed.iter().copied().collect();
        let mut retri: HashSet<SectorKey> = HashSet::new();
        let mut lines_structural = !lines_removed.is_empty();

        for &k in &lines_changed {
            let n = &new.lines[k];
            match old.lines.get(k) {
                None => {
                    lines_structural = true;
                    retri.extend(line_sectors(n));
                }
                Some(o) => {
                    if line_structural(o, n) {
                        lines_structural = true;
                        retri.extend(line_sectors(o));
                        retri.extend(line_sectors(n));
                    }
                }
            }
        }
        for &k in &lines_removed {
            retri.extend(line_sectors(&old.lines[k]));
        }

        // A moved vertex shifts every touching line's walls and both bordering fills.
        for vertex in verts_changed.iter().chain(&verts_removed) {
            for &key in links.vertices.get(vertex).into_iter().flatten() {
                if let Some(line) = new
                    .lines
                    .get(key)
                    .filter(|line| dirty_verts.contains(&line.v1) || dirty_verts.contains(&line.v2))
                {
                    rewall.insert(key);
                    retri.extend(line_sectors(line));
                }
            }
        }

        // New sectors need a fresh tris-cache entry even with no line churn.
        for &s in &sectors_changed {
            if !old.sectors.contains(s) {
                retri.insert(s);
            }
        }
        retri.retain(|&s| new.sectors.contains(s));

        // Height changes re-emit the fill at the new Z and every border line's walls.
        let mut respan: HashSet<SectorKey> = retri.clone();
        for &s in &sectors_changed {
            let n = &new.sectors[s];
            let same_heights = old.sectors.get(s).is_some_and(|o| {
                o.floor_height == n.floor_height && o.ceil_height == n.ceil_height
            });
            if !same_heights {
                respan.insert(s);
                for &key in links.sectors.get(&s).into_iter().flatten() {
                    if new.lines.contains(key) {
                        rewall.insert(key);
                    }
                }
            }
        }

        let flats_changed = !sectors_removed.is_empty()
            || sectors_changed.iter().any(|&s| {
                let n = &new.sectors[s];
                old.sectors
                    .get(s)
                    .is_none_or(|o| o.floor_flat != n.floor_flat || o.ceil_flat != n.ceil_flat)
            });
        let wall_tex_changed = !lines_removed.is_empty()
            || lines_changed.iter().any(|&k| {
                let n = &new.lines[k];
                old.lines.get(k).is_none_or(|o| {
                    side_tex(&o.front) != side_tex(&n.front)
                        || o.back.as_ref().map(side_tex) != n.back.as_ref().map(side_tex)
                })
            });
        let thing_kinds_changed = !things_removed.is_empty()
            || things_changed.iter().any(|&k| {
                let n = &new.things[k];
                old.things.get(k).is_none_or(|o| o.kind != n.kind)
            });

        Self {
            retri: sorted(retri),
            respan_sectors: sorted(respan),
            rewall: sorted(rewall),
            sectors_removed,
            lines_removed,
            verts_removed,
            things_removed,
            lines_changed,
            verts_changed,
            things_changed,
            sectors_changed,
            lines_structural,
            flats_changed,
            wall_tex_changed,
            thing_kinds_changed,
        }
    }

    /// Vertices whose wireframe floor Z and posts can move: endpoints of rewall lines before and after the edit, of removed lines, and of removed sectors' border lines; `links` is the incidence of `old`.
    pub(super) fn wire_z_verts(
        &self,
        map: &EditorMap,
        old: &EditorMap,
        links: &MapLinks,
    ) -> HashSet<VertKey> {
        let mut verts: HashSet<VertKey> = HashSet::new();
        for &l in &self.rewall {
            for line in [map.lines.get(l), old.lines.get(l)].into_iter().flatten() {
                verts.insert(line.v1);
                verts.insert(line.v2);
            }
        }
        let removed = self.lines_removed.iter().copied().chain(
            self.sectors_removed
                .iter()
                .flat_map(|sector| links.sectors.get(sector).into_iter().flatten().copied()),
        );
        for line in removed.filter_map(|l| old.lines.get(l)) {
            verts.insert(line.v1);
            verts.insert(line.v2);
        }
        verts
    }
}

fn sorted<K: Ord>(set: HashSet<K>) -> Vec<K> {
    let mut v: Vec<K> = set.into_iter().collect();
    v.sort_unstable();
    v
}

/// Keys new or edited, and keys removed, between two arenas.
fn diff_arena<K: ArenaKey + Ord, T: PartialEq>(
    old: &Arena<K, T>,
    new: &Arena<K, T>,
) -> (Vec<K>, Vec<K>) {
    if let Some(slots) = new.changed_slots_since(old) {
        let mut changed = Vec::new();
        let mut removed = Vec::new();
        for &slot in slots {
            let before = old.key_at_slot(slot);
            let after = new.key_at_slot(slot);
            if before != after {
                removed.extend(before);
                changed.extend(after);
            } else if let Some(key) = after
                && old.get(key) != new.get(key)
            {
                changed.push(key);
            }
        }
        changed.sort_unstable();
        removed.sort_unstable();
        return (changed, removed);
    }
    let changed = new
        .iter()
        .filter(|&(k, v)| old.get(k) != Some(v))
        .map(|(k, _)| k)
        .collect();
    let removed = old.keys().filter(|&k| !new.contains(k)).collect();
    (changed, removed)
}

/// A line change that can alter sector outlines (not just wall appearance).
fn line_structural(a: &LineDef, b: &LineDef) -> bool {
    a.v1 != b.v1
        || a.v2 != b.v2
        || a.front.sector != b.front.sector
        || a.back.as_ref().and_then(|s| s.sector) != b.back.as_ref().and_then(|s| s.sector)
        || a.back.is_some() != b.back.is_some()
}

fn line_sectors(l: &LineDef) -> impl Iterator<Item = SectorKey> {
    l.sides().filter_map(|s| s.sector)
}

fn side_tex(s: &SideDef) -> (Name8, Name8, Name8) {
    (s.top_tex, s.middle_tex, s.bottom_tex)
}

#[cfg(test)]
mod tests {
    use std::hint::black_box;
    use std::time::Instant;

    use editor_core::geom::split_line_at;
    use wad::WadData;

    use super::*;
    use crate::render::sync::sync_map_snapshot;
    use crate::render::sync::tests::e1m1;
    use crate::undo::{EditAction, UndoStack};

    /// The plan from fresh incidence, as a load would build it.
    fn plan(old: &EditorMap, new: &EditorMap) -> ReconcilePlan {
        ReconcilePlan::new(old, new, &MapLinks::build(old))
    }

    #[test]
    fn tracked_reconciliation_matches_full_diffs_across_edits_and_undo() {
        fn check(snapshot: &mut EditorMap, map: &mut EditorMap, links: &mut MapLinks) {
            let tracked = ReconcilePlan::new(snapshot, map, links);
            // Independent copies discard mutation logs and rebuild incidence.
            assert_eq!(tracked, plan(&snapshot.clone(), &map.clone()));
            links.update(
                snapshot,
                map,
                &tracked.lines_changed,
                &tracked.lines_removed,
            );
            sync_map_snapshot(snapshot, map);
            assert_eq!(snapshot, map);
        }

        let mut map = e1m1();
        let mut snapshot = EditorMap::default();
        sync_map_snapshot(&mut snapshot, &mut map);
        let mut links = MapLinks::build(&snapshot);
        let mut undo = UndoStack::new();
        let line = map.lines.keys().next().unwrap();
        let vertex = map.lines[line].v1;
        let sector = map.sectors.keys().next().unwrap();
        let thing = map.things.keys().next().unwrap();

        undo.record(EditAction::MoveSelection, &map);
        map.vertices[vertex].x += 8.;
        map.sectors[sector].floor_height += 8;
        check(&mut snapshot, &mut map, &mut links);

        undo.record(EditAction::SplitLines, &map);
        let edge = map.lines[line];
        let a = map.vertices[edge.v1];
        let b = map.vertices[edge.v2];
        split_line_at(
            &mut map,
            line,
            [f32::midpoint(a.x, b.x), f32::midpoint(a.y, b.y)],
        );
        check(&mut snapshot, &mut map, &mut links);

        undo.record(EditAction::DeleteSelection, &map);
        let mut replacement = map.things.remove(thing).unwrap();
        replacement.kind = 3004;
        map.things.insert(replacement);
        check(&mut snapshot, &mut map, &mut links);

        for _ in 0..3 {
            undo.undo(&mut map).unwrap();
            check(&mut snapshot, &mut map, &mut links);
        }
        for _ in 0..3 {
            undo.redo(&mut map).unwrap();
            check(&mut snapshot, &mut map, &mut links);
        }
        // Mutable iteration may expose unchanged values; these are not edits.
        for _ in map.lines.values_mut() {}
        assert_eq!(
            ReconcilePlan::new(&snapshot, &map, &links),
            ReconcilePlan::default()
        );
    }

    /// CPU planning and snapshot traffic, with identical incidence caches in both paths.
    #[test]
    #[ignore = "manual optimized profiling workload"]
    fn profile_reconciliation() {
        let wad = WadData::new(&test_utils::doom1_wad_path());
        for name in ["E1M1", "E1M8"] {
            let fixture = editor_core::import_wad_map(&wad, name).unwrap();
            for tracked in [false, true] {
                let mut map = fixture.clone();
                let mut snapshot = map.clone();
                if tracked {
                    sync_map_snapshot(&mut snapshot, &mut map);
                }
                let mut links = MapLinks::build(&snapshot);
                let vertex = map.vertices.keys().next().unwrap();
                let sector = map.sectors.keys().next().unwrap();
                let line = map.lines.keys().next().unwrap();
                let thing = map.things.keys().next().unwrap();
                let started = Instant::now();
                for step in 0..10000 {
                    let delta: i16 = if step % 8 < 4 { 1 } else { -1 };
                    match step % 4 {
                        0 => map.vertices[vertex].x += f32::from(delta),
                        1 => map.sectors[sector].floor_height += i32::from(delta),
                        2 => map.lines[line].special ^= 1,
                        _ => map.things[thing].angle ^= 1,
                    }
                    let plan = ReconcilePlan::new(&snapshot, &map, &links);
                    links.update(&snapshot, &map, &plan.lines_changed, &plan.lines_removed);
                    if tracked {
                        sync_map_snapshot(&mut snapshot, &mut map);
                    } else {
                        snapshot = map.clone();
                    }
                    black_box(&plan);
                }
                println!(
                    "EDITOR_RECONCILE: {name}, tracked={tracked}, 10000 edits: {:?}",
                    started.elapsed()
                );
                assert_eq!(snapshot, map);
            }
        }
    }

    /// Nudging one vertex dirties exactly its incident sectors and touching lines.
    #[test]
    fn vertex_nudge_plans_only_incident_work() {
        let old = e1m1();
        let mut new = old.clone();
        let vk = new.vertices.keys().next().expect("has vertices");
        new.vertices[vk].x += 8.0;

        let plan = plan(&old, &new);

        let touching: Vec<LineKey> = new
            .lines
            .iter()
            .filter(|(_, l)| l.v1 == vk || l.v2 == vk)
            .map(|(k, _)| k)
            .collect();
        let incident: HashSet<SectorKey> = touching
            .iter()
            .flat_map(|&k| line_sectors(&new.lines[k]))
            .collect();

        assert_eq!(plan.verts_changed, vec![vk]);
        assert_eq!(
            plan.rewall.len(),
            touching.len(),
            "only touching lines re-emit"
        );
        assert_eq!(
            plan.retri.iter().copied().collect::<HashSet<_>>(),
            incident,
            "only incident sectors re-triangulate"
        );
        assert_eq!(plan.respan_sectors.len(), plan.retri.len());
        assert!(plan.lines_removed.is_empty() && plan.sectors_removed.is_empty());
        assert!(!plan.lines_structural, "a move is not structural");
        assert!(plan.lines_changed.is_empty(), "no line record changed");
        assert!(
            !plan.flats_changed && !plan.wall_tex_changed && !plan.thing_kinds_changed,
            "a move never dirties the atlas"
        );
    }

    /// A height spin re-emits that sector's span and its border lines' walls only.
    #[test]
    fn height_spin_plans_sector_and_border_walls() {
        let old = e1m1();
        let mut new = old.clone();
        let sk = new.sectors.keys().next().expect("has sectors");
        new.sectors[sk].floor_height += 8;

        let plan = plan(&old, &new);

        let borders: HashSet<LineKey> = new
            .lines
            .iter()
            .filter(|(_, l)| line_sectors(l).any(|s| s == sk))
            .map(|(k, _)| k)
            .collect();

        assert_eq!(plan.sectors_changed, vec![sk]);
        assert_eq!(plan.respan_sectors, vec![sk]);
        assert!(plan.retri.is_empty(), "heights never re-triangulate");
        assert_eq!(plan.rewall.iter().copied().collect::<HashSet<_>>(), borders);
        assert!(!plan.lines_structural);
    }

    /// Wireframe vertex markers ride floor Z: a height spin must repatch every border vertex.
    #[test]
    fn height_spin_repatches_wire_vertex_markers() {
        let old = e1m1();
        let mut new = old.clone();
        let sk = new.sectors.keys().next().expect("has sectors");
        new.sectors[sk].floor_height += 8;

        let patched = plan(&old, &new).wire_z_verts(&new, &old, &MapLinks::build(&old));

        let border_verts: HashSet<VertKey> = new
            .lines
            .values()
            .filter(|l| line_sectors(l).any(|s| s == sk))
            .flat_map(|l| [l.v1, l.v2])
            .collect();
        assert!(!border_verts.is_empty());
        assert!(
            border_verts.is_subset(&patched),
            "every vertex bordering the edited sector repatches"
        );
    }

    /// A texture-only wall edit re-emits that wall span; no triangulation, no fills.
    #[test]
    fn texture_swap_plans_wall_only() {
        let old = e1m1();
        let mut new = old.clone();
        let lk = new
            .lines
            .iter()
            .find(|(_, l)| l.back.is_none())
            .map(|(k, _)| k)
            .expect("a one-sided line");
        new.lines[lk].front.middle_tex = Name8::new("STARTAN3").expect("name");

        let plan = plan(&old, &new);
        assert_eq!(plan.rewall, vec![lk]);
        assert!(plan.retri.is_empty(), "texture edits never re-triangulate");
        assert!(plan.respan_sectors.is_empty());
        assert!(!plan.lines_structural, "texture edits are not structural");
        assert!(plan.wall_tex_changed, "texture edits open the atlas gate");
    }

    /// Deleting a line frees its span and re-triangulates its old sectors.
    #[test]
    fn line_delete_plans_removal_and_sector_retri() {
        let old = e1m1();
        let mut new = old.clone();
        let lk = new.lines.keys().next().expect("has lines");
        let old_sectors: Vec<SectorKey> = line_sectors(&new.lines[lk]).collect();
        new.lines.remove(lk);

        let plan = plan(&old, &new);
        assert_eq!(plan.lines_removed, vec![lk]);
        assert!(plan.lines_structural);
        assert!(
            old_sectors.iter().all(|s| plan.retri.contains(s)),
            "every old bordering sector re-triangulates"
        );
    }

    /// Undo restores the pre-delete map exactly, so the line reappears at its old key — no special path.
    #[test]
    fn undo_of_delete_reconciles_as_reinsertion() {
        let restored = e1m1();
        let mut deleted = restored.clone();
        let lk = deleted.lines.keys().next().expect("has lines");
        deleted.lines.remove(lk);

        let plan = plan(&deleted, &restored);
        assert!(
            plan.lines_changed.contains(&lk),
            "line reappears at its original key"
        );
        assert!(plan.rewall.contains(&lk), "its wall span re-emits");
        assert!(plan.lines_structural, "edge map rebuilds");
        assert!(plan.lines_removed.is_empty());
    }

    /// Flat and thing-kind edits open the atlas gate; an identical map leaves it shut.
    #[test]
    fn atlas_gate_tracks_flat_and_kind_changes() {
        let old = e1m1();
        assert_eq!(plan(&old, &old), ReconcilePlan::default());

        let mut new = old.clone();
        let sk = new.sectors.keys().next().expect("has sectors");
        new.sectors[sk].floor_flat = Name8::new("ZZNEWFLT").expect("name");
        let flat = plan(&old, &new);
        assert!(flat.flats_changed);
        assert!(flat.retri.is_empty(), "a flat swap never re-triangulates");

        let mut new = old.clone();
        let tk = new.things.keys().next().expect("has things");
        new.things[tk].kind += 1000;
        assert!(plan(&old, &new).thing_kinds_changed);
    }
}
