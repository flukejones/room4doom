//! Undo/redo via bincode whole-map snapshots: exact (f32 bit-preserving), no inverse-operation logic. Not `.dwd` — that format is lossy for WAD-imported maps.

use std::collections::VecDeque;
use std::mem;

use editor_core::EditorMap;

pub const UNDO_DEPTH: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditAction {
    MoveSelection,
    DrawLine,
    PlaceThing,
    DeleteSelection,
    EditLine,
    EditSector,
    EditThing,
    RemapApply,
    Paste,
    SplitLines,
    FlipLines,
    DissolveVertices,
    Fillet,
    Chamfer,
    Extrude,
    Heal,
    Transform,
}

/// A live editor's run of edits, which write through with no history of their own.
struct Run {
    action: EditAction,
    /// The map before the run's first write.
    snapshot: Vec<u8>,
    was_dirty: bool,
}

/// What `settle` did with the live run: none, ended an unchanged one, or pushed a changed one as the newest step.
enum Settled {
    NoRun,
    Unchanged(Run),
    Stepped { was_dirty: bool },
}

/// What the last `record` displaced, for `discard_last` to put back.
struct Recorded {
    run: Settled,
    dirty: bool,
    redo: Vec<(EditAction, Vec<u8>)>,
}

/// Snapshot stacks, the live run, and the dirty flag a run's end restores; record once at drag start to coalesce a gesture into one step. Deque so depth-cap eviction is O(1).
pub struct UndoStack {
    undo: VecDeque<(EditAction, Vec<u8>)>,
    redo: Vec<(EditAction, Vec<u8>)>,
    run: Option<Run>,
    dirty: bool,
    recorded: Option<Recorded>,
}

impl Default for UndoStack {
    fn default() -> Self {
        Self::new()
    }
}

impl UndoStack {
    pub fn new() -> Self {
        Self {
            undo: VecDeque::with_capacity(UNDO_DEPTH),
            redo: Vec::with_capacity(UNDO_DEPTH),
            run: None,
            dirty: false,
            recorded: None,
        }
    }

    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    pub fn mark_dirty(&mut self) {
        self.dirty = true;
    }

    /// The file now holds `map`, so a live run's start is unsaved unless it is that map.
    pub fn mark_saved(&mut self, map: Option<&EditorMap>) {
        self.keep_recorded();
        self.dirty = false;
        if let Some(run) = &mut self.run {
            run.was_dirty = map.is_none_or(|saved| {
                bincode::serialize(saved).expect("EditorMap always serializes") != run.snapshot
            });
        }
    }

    /// Snapshot map before mutation. Clears redo.
    pub fn record(&mut self, action: EditAction, map: &EditorMap) {
        self.keep_recorded();
        let bytes = bincode::serialize(map).expect("EditorMap always serializes");
        let dirty = self.dirty;
        let redo = mem::take(&mut self.redo);
        let run = self.settle(&bytes);
        self.push(action, bytes);
        self.recorded = Some(Recorded {
            run,
            dirty,
            redo,
        });
    }

    /// Take back the last `record`, its step, the redo it cleared and the run it settled; a no-op once another history call came between.
    pub fn discard_last(&mut self) {
        let Some(recorded) = self.recorded.take() else {
            return;
        };
        self.undo.pop_back();
        self.run = match recorded.run {
            Settled::NoRun => None,
            Settled::Unchanged(run) => Some(run),
            Settled::Stepped {
                was_dirty,
            } => self.undo.pop_back().map(|(action, snapshot)| Run {
                action,
                snapshot,
                was_dirty,
            }),
        };
        self.dirty = recorded.dirty;
        self.redo = recorded.redo;
    }

    /// Restore latest snapshot; pushes current to redo.
    pub fn undo(&mut self, map: &mut EditorMap) -> Option<EditAction> {
        self.keep_recorded();
        if self.undo.is_empty() && self.run.is_none() {
            return None;
        }
        let current = bincode::serialize(map).expect("EditorMap always serializes");
        self.settle(&current);
        let (action, bytes) = self.undo.pop_back()?;
        self.redo.push((action, current));
        *map = bincode::deserialize(&bytes).expect("snapshots round-trip");
        self.dirty = true;
        Some(action)
    }

    /// Re-apply latest undone state; pushes current back to undo. A live changed run is a newer edit, so it leaves nothing to redo.
    pub fn redo(&mut self, map: &mut EditorMap) -> Option<EditAction> {
        self.keep_recorded();
        if self.redo.is_empty() {
            return None;
        }
        let current = bincode::serialize(map).expect("EditorMap always serializes");
        if self.run.as_ref().is_some_and(|run| run.snapshot != current) {
            return None;
        }
        self.settle(&current);
        let (action, bytes) = self.redo.pop()?;
        self.undo.push_back((action, current));
        *map = bincode::deserialize(&bytes).expect("snapshots round-trip");
        self.dirty = true;
        Some(action)
    }

    /// Start a run on `map` before its first write, unless one is live.
    pub fn begin_run(&mut self, action: EditAction, map: &EditorMap) {
        self.keep_recorded();
        if self.run.is_none() {
            self.run = Some(Run {
                action,
                snapshot: bincode::serialize(map).expect("EditorMap always serializes"),
                was_dirty: self.dirty,
            });
        }
    }

    /// End the run as one undo step, or as none when `map` is back where the run began.
    pub fn commit_run(&mut self, map: &EditorMap) {
        self.keep_recorded();
        if self.run.is_some() {
            self.settle(&bincode::serialize(map).expect("EditorMap always serializes"));
        }
    }

    /// End the run with no history; returns the map it began on.
    pub fn cancel_run(&mut self) -> Option<EditorMap> {
        self.keep_recorded();
        let run = self.run.take()?;
        self.dirty = run.was_dirty;
        Some(bincode::deserialize(&run.snapshot).expect("snapshots round-trip"))
    }

    /// End a live run: a changed map makes it one step; an unchanged one gets back the run's dirty flag.
    fn settle(&mut self, current: &[u8]) -> Settled {
        let Some(run) = self.run.take() else {
            return Settled::NoRun;
        };
        if run.snapshot == current {
            self.dirty = run.was_dirty;
            Settled::Unchanged(run)
        } else {
            let was_dirty = run.was_dirty;
            self.push(run.action, run.snapshot);
            Settled::Stepped {
                was_dirty,
            }
        }
    }

    /// Clears redo.
    fn push(&mut self, action: EditAction, bytes: Vec<u8>) {
        self.undo.push_back((action, bytes));
        self.redo.clear();
    }

    /// Any history call but `discard_last` keeps the last record; the depth cap waits until here so a discard evicts no step.
    fn keep_recorded(&mut self) {
        self.recorded = None;
        while self.undo.len() > UNDO_DEPTH {
            self.undo.pop_front();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use editor_core::{Thing, ThingFlags, import_wad_map};

    fn e1m1() -> EditorMap {
        let wad = wad::WadData::new(&test_utils::doom1_wad_path());
        import_wad_map(&wad, "E1M1").expect("E1M1 imports")
    }

    fn thing() -> Thing {
        Thing {
            x: 0,
            y: 0,
            z: 0,
            angle: 0,
            kind: 1,
            options: ThingFlags::from_bits_retain(7),
        }
    }

    #[test]
    fn undo_restores_exact_state() {
        let mut map = e1m1();
        let before = bincode::serialize(&map).expect("serializes");
        let mut stack = UndoStack::new();

        stack.record(EditAction::PlaceThing, &map);
        map.things.insert(thing());

        assert_eq!(stack.undo(&mut map), Some(EditAction::PlaceThing));
        assert_eq!(bincode::serialize(&map).expect("serializes"), before);
        assert_eq!(stack.undo(&mut map), None);
    }

    #[test]
    fn redo_after_undo_then_new_edit_clears_redo() {
        let mut map = e1m1();
        let mut stack = UndoStack::new();

        stack.record(EditAction::PlaceThing, &map);
        map.things.insert(thing());
        let after = bincode::serialize(&map).expect("serializes");

        stack.undo(&mut map);
        assert_eq!(stack.redo(&mut map), Some(EditAction::PlaceThing));
        assert_eq!(bincode::serialize(&map).expect("serializes"), after);

        stack.undo(&mut map);
        stack.record(EditAction::DrawLine, &map);
        assert_eq!(stack.redo(&mut map), None, "new edit clears redo");
    }

    #[test]
    #[expect(
        clippy::cast_possible_truncation,
        reason = "map and viewport coordinates deliberately use float precision; GPU and image records retain their packed widths"
    )]
    fn depth_cap_evicts_oldest() {
        let mut map = EditorMap::default();
        let mut stack = UndoStack::new();
        for i in 0..(UNDO_DEPTH + 10) {
            stack.record(EditAction::PlaceThing, &map);
            map.things.insert(Thing {
                x: i as i32,
                ..thing()
            });
        }
        let mut count = 0;
        while stack.undo(&mut map).is_some() {
            count += 1;
        }
        assert_eq!(count, UNDO_DEPTH);
        assert_eq!(map.things.len(), 10, "oldest ten edits are baked in");
    }

    #[test]
    fn a_record_keeps_a_live_runs_change_as_its_own_step_first() {
        let mut map = e1m1();
        let before = bincode::serialize(&map).expect("serializes");
        let mut stack = UndoStack::new();

        stack.begin_run(EditAction::EditLine, &map);
        map.things.insert(thing());
        let run = bincode::serialize(&map).expect("serializes");
        stack.record(EditAction::PlaceThing, &map);
        map.things.insert(Thing {
            x: 64,
            ..thing()
        });

        assert_eq!(stack.undo(&mut map), Some(EditAction::PlaceThing));
        assert_eq!(
            bincode::serialize(&map).expect("serializes"),
            run,
            "the record's own step comes off first"
        );
        assert_eq!(stack.undo(&mut map), Some(EditAction::EditLine));
        assert_eq!(
            bincode::serialize(&map).expect("serializes"),
            before,
            "then the run's"
        );
        assert_eq!(stack.undo(&mut map), None);
        assert!(stack.cancel_run().is_none(), "the record ended the run");
    }

    #[test]
    fn a_save_during_a_run_leaves_the_runs_start_unsaved() {
        let mut map = e1m1();
        let start = map.clone();
        let key = map.things.keys().next().expect("E1M1 has things");
        let mut stack = UndoStack::new();

        stack.begin_run(EditAction::EditThing, &map);
        map.things[key].x += 8;
        stack.mark_dirty();
        stack.mark_saved(Some(&map));

        assert_eq!(stack.cancel_run(), Some(start));
        assert!(stack.is_dirty(), "the file holds the edit Cancel took back");
    }

    #[test]
    fn a_save_of_the_runs_start_lets_cancel_end_clean() {
        let mut map = e1m1();
        let start = map.clone();
        let key = map.things.keys().next().expect("E1M1 has things");
        let mut stack = UndoStack::new();

        stack.begin_run(EditAction::EditThing, &map);
        map.things[key].x += 8;
        stack.mark_dirty();
        map.things[key].x -= 8;
        stack.mark_saved(Some(&map));
        map.things[key].x += 8;
        stack.mark_dirty();

        assert_eq!(stack.cancel_run(), Some(start));
        assert!(!stack.is_dirty(), "the file holds the map Cancel restored");
    }

    #[test]
    fn a_discarded_record_leaves_the_live_run_to_cancel() {
        let mut map = e1m1();
        let start = map.clone();
        let key = map.things.keys().next().expect("E1M1 has things");
        let mut stack = UndoStack::new();

        stack.begin_run(EditAction::EditThing, &map);
        map.things[key].x += 8;
        stack.mark_dirty();
        stack.record(EditAction::Heal, &map);
        stack.discard_last();

        assert_eq!(stack.cancel_run(), Some(start));
        assert!(!stack.is_dirty(), "Cancel restores the run's starting flag");
        assert_eq!(
            stack.undo(&mut map),
            None,
            "neither the record nor the run left a step"
        );
    }

    #[test]
    fn a_discarded_record_keeps_the_redo_step() {
        let mut map = EditorMap::default();
        let mut stack = UndoStack::new();
        stack.record(EditAction::PlaceThing, &map);
        map.things.insert(thing());
        let placed = map.clone();
        stack.undo(&mut map);

        stack.record(EditAction::Heal, &map);
        stack.discard_last();

        assert_eq!(stack.redo(&mut map), Some(EditAction::PlaceThing));
        assert_eq!(map, placed);
    }

    #[test]
    fn a_discarded_record_at_full_depth_evicts_no_step() {
        let mut map = EditorMap::default();
        let mut stack = UndoStack::new();
        for _ in 0..UNDO_DEPTH {
            stack.record(EditAction::PlaceThing, &map);
            map.things.insert(thing());
        }

        stack.record(EditAction::Heal, &map);
        stack.discard_last();

        let mut count = 0;
        while stack.undo(&mut map).is_some() {
            count += 1;
        }
        assert_eq!(count, UNDO_DEPTH);
        assert!(
            map.things.is_empty(),
            "the oldest step survived the discard"
        );
    }

    #[test]
    fn redo_leaves_a_live_changed_run_and_the_redo_step_alone() {
        let mut map = e1m1();
        let key = map.things.keys().next().expect("E1M1 has things");
        let mut stack = UndoStack::new();
        stack.record(EditAction::PlaceThing, &map);
        map.things.insert(thing());
        let placed = map.clone();
        stack.undo(&mut map);
        let start = map.clone();

        stack.begin_run(EditAction::EditThing, &map);
        map.things[key].x += 8;
        stack.mark_dirty();

        assert_eq!(
            stack.redo(&mut map),
            None,
            "the run's pending edit leaves nothing to redo"
        );
        assert_eq!(
            stack.cancel_run(),
            Some(start.clone()),
            "the run is still live"
        );
        map = start;
        assert_eq!(
            stack.redo(&mut map),
            Some(EditAction::PlaceThing),
            "the redo step is still there"
        );
        assert_eq!(map, placed);
    }
}
