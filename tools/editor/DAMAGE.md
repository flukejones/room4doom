# Canvas damage system

The editor canvas is **push-driven**, not polled. Every input op (click, drag,
edit, pan, theme change) returns a `Damage` describing *what kind of thing
changed*; the glue hands it to `apply_damage`, which does the least work that
covers it. There is no render loop.

## The canvas path

1. `MapTab::apply` hands a `Damage` to `render_sync::apply_damage`, which calls
   `render::sync::apply_damage`.
2. That regrids or reconciles into the `MapScene` held by `MapRender::scene`,
   writing through `MapScene::edit` (copy-on-write, new scene revision); a full
   sync replaces `MapRender::scene` with a fresh `MapScene` at a new revision.
3. Scene layers are `PagedVec`s of 1024-record pages. A write gives each page
   it touches a new revision; untouched pages stay shared.
4. The canvas widget's `draw` hands Iced a `MapPrimitive`: the tab's
   `CanvasOwner`, the scene `Arc` and the `FrameUniforms` from
   `sync::frame_uniforms`.
5. `MapPrimitive::prepare` runs against the `MapPipeline`. An unchanged scene
   revision skips every upload; otherwise each paged layer uploads only the
   pages whose revision differs from its last upload, the overlay lists
   re-upload whole when replaced, and the atlases when `atlas_revision` moved.
   It then renders every layer into the canvas texture (`Rgba8Unorm` colour,
   `Depth32Float` depth, at the widget's physical size) in its own submitted
   pass, only when the scene revision or the uniforms differ from what the
   texture holds or the texture was resized.
6. `MapPrimitive::draw` blits that texture into Iced's render pass at the
   widget's rounded physical origin.

A camera move that leaves the grid style and overlay unchanged moves only the
uniforms: no upload, one canvas pass.

## The pieces

- `Damage` (`level_editor/state.rs`) — the change kind a map operation reports.
- Map tab (`tabs/map_editor/render_sync.rs::apply_damage`) — skips `None`,
  clears BSP playback, derives the pixel ratio from the viewport width rounded
  to whole device pixels, calls the scene damage below, then (except for
  `Overlay`) runs `refresh_light_anim` (which re-reads the effect set when the
  scene damage reports it may have changed) and arms the light and camera-ease
  deadlines.
- Scene damage (`render/sync/mod.rs::apply_damage`) — matches on `Damage` and
  updates the scene and cached geometry. It takes the editor state,
  `MapRender`, `Session`, canvas colours and pixel ratio, and imports nothing
  from Iced.
- The reconciler (`render/sync/mod.rs::reconcile` → `ReconcilePlan::new` in
  `plan.rs` + `apply_reconcile` in `apply.rs`) — figures out *which elements*
  changed by diffing, so ops never have to say. `lights.rs` owns the light
  animation and brightness layer; `resources.rs` the atlases, thing sprites and
  missing-resource list.
- `MapScene` (`render/scene.rs`) — the CPU scene: paged surface, wire, line,
  normal, vertex, thing and sector layers, the overlay lists, atlases, grid
  style and a revision.
- `SpanTable` (`render/spans.rs`) — keyed spans over one paged layer; the
  surface and wire layers are addressed through it.
- `MapPipeline` (`render/pipeline.rs`) — the Iced shader pipeline. It holds one
  GPU canvas per `CanvasOwner`; `trim` drops a canvas once its owner is gone.
  Each `MapTab` holds one owner and takes a new one per document.
- Map commands (`tabs/map_editor/commands.rs`) — `MapTab::run` mutates the
  document for one `MapCommand` and returns damage plus an `Action` for the
  shell. `MapTab::dispatch` combines a command list's damage and applies it
  once. Tests call `MapTab::run` and `render_sync` directly, without a window.

It is a return-value contract, not a pub/sub bus: an op *returns* a `Damage`,
the glue *passes* it to `apply_damage`. Ops do **not** classify what they
touched. An edit is `Edited`; the reconciler derives the affected set itself.

## The variants, cheapest → most expensive

| `Damage`  | Means                                                                                | `apply_damage` does                                         |
|-----------|--------------------------------------------------------------------------------------|-------------------------------------------------------------|
| `None`    | nothing changed                                                                      | returns immediately                                         |
| `Overlay` | in-progress preview moved                                                            | overlay only; no grid, layers or light set                  |
| `View`    | camera moved                                                                         | `regrid`; layers reused                                     |
| `Repaint` | view-wide redraw (grid spacing, tool or pixel-ratio change)                          | `regrid`; layers reused; light set re-read                  |
| `Edited`  | the map or selection changed                                                         | reconcile: diff → rewrite only the affected slots and spans |
| `Restyle` | baked colours or resources went stale (theme, gradient, document or resource change) | drop `last_synced`, reconcile → `full_sync`                 |

Every variant but `None` then rebuilds the edit-preview overlay
(`upload_edit_preview`).

`combine` folds multiple results: `None` is the identity, `Restyle` then
`Edited` dominate, any other pair widens to `Repaint`. `apply_damage` owns one
more escalation: a `View`/`Repaint` arriving while the grid plane or pixel ratio
differs from the last sync routes to reconcile (the plane-riding instance layers
or physical marker sizes are stale) —
ops that move the plane combine `Damage::View` in; they never decide the tier
themselves.

## Reconciliation (the `Edited` path)

`MapRender::last_synced` holds a keyed snapshot of the map as last written to
the scene, alongside `last_selection`, `last_highlighted`, `last_grid_z`,
`last_fill`, `last_pixel_ratio`, `last_asset_gen` and
`last_resource_generation`. `MapRender` lives in `render/cache.rs`; each
`MapTab` owns one beside its `LevelEditorState` and replaces it per document.
On `Edited`, `reconcile`:

1. **Diffs** each arena (`vertices`/`lines`/`sectors`/`things`) against
   `last_synced` (`diff_arena`). The arena's change log names the slots exposed
   for mutation since the snapshot synced, and only those are compared; an
   arena without a usable log (a clone, a deserialized map) falls back to a
   per-key equality scan. Undo/redo/paste/delete need no special path:
   snapshots preserve keys, so an undone delete diffs as the line reappearing
   at its old key.
2. **Derives dirty sets** (`ReconcilePlan::new`, pure, over the
   last-synced map's vertex→line and sector→line incidence in `MapLinks`):
   - re-triangulate (`retri`): sectors whose XY outline changed — structural
     line changes (endpoints, sector assignment, add/remove), moved vertices
     and new sectors.
   - re-emit fill spans (`respan_sectors`): `retri` ∪ height-changed sectors.
     Height changes re-emit at the new Z **without** re-triangulating.
   - re-emit wall spans (`rewall`): changed lines ∪ lines touching moved
     vertices ∪ border lines of height-changed sectors.
   - instance/storage patches (`apply_reconcile`): changed/removed elements,
     plus selection and sector-tint diffs (selection is diffed too, not
     reported by ops). Line segment + normal instances follow `rewall`, not the
     line-record diff — they derive from vertex positions and sector heights.
3. **Gates the atlas work**: `flats_changed`/`wall_tex_changed`/
   `thing_kinds_changed` plus `assets_changed` (resource or asset generation
   moved since the last pack, which covers texture-editor edits) decide whether
   `refresh_atlases` runs at all — a vertex nudge or height spin skips every
   atlas pass. `refresh_atlases` repacks only when the atlas content key moved;
   on a hit it remaps tiles for the changed and removed sectors only. A repack
   folds "re-emit all wall spans" into the plan's `rewall`.
4. **Applies** (`apply_reconcile`):
   - `retriangulate_sectors` for `retri`; removed sectors leave the tris cache.
   - Surface spans: freed for removed sectors/lines, rewritten for
     `respan_sectors` and `rewall` through `surface_slots` into the editor's
     `surface_mesh`. The scene's `surface` is a clone of that `PagedVec`, so
     picking and the GPU share its pages.
   - Instance layers (`lines`/`normals`/`verts`/`things`) are rewritten by
     arena slot; removed slots take zeroed records. Sector storage
     (`sector_attr`/`sector_3d`/`brightness`) is patched by slot.
   - Wire spans (None fill only): removed lines' spans freed; touched and
     newly (de)selected lines' outlines and their endpoints' posts rewritten.
     The wire layer is laid out afresh only on entering None fill or on a
     pixel-ratio change, and cleared on leaving None fill.
   - In None fill, `vertex_floor_z` is recomputed for the whole map when
     vertices, walls, line structure or fills moved, or on entering None fill.
   - BVH `refit` (thing payloads only refreshed when things changed or the
     atlases repacked; `covers`/rebuild checked only then or when the surface
     span table grew); `edge_lines` re-keyed only on structural line change.
5. **Snapshots** the map into `last_synced`, copying only the touched slots
   when the change log allows, and records the selection, highlights, grid Z,
   fill and pixel ratio.

Resource replacement moves the session's `resource_generation`; local asset
edit counters restart when WADs reload. The generation is folded into the
atlas content key, and decoded thing icons are dropped when it moves, so
replacement palettes and sprites cannot reuse old atlases. A repack stores the
atlases under a new `atlas_revision`, which makes the pipeline rebuild its
atlas textures. Repacks re-patch every sector's tile origins and every thing
instance and refresh the BVH's thing leaves, without re-triangulating sectors.

A grid-plane, fill-mode or pixel-ratio change (tracked via `last_grid_z`/
`last_fill`/`last_pixel_ratio`) rebuilds the four instance layers
(`lines`/`normals`/`verts`/`things`) whole; still no surface re-emission.

**The only full builds** are map load and `Damage::Restyle`. Both reach
`full_sync` with `last_synced == None`, which logs `full map build` and
replaces every layer; `apply_damage` drops `last_synced` itself for `Restyle`,
call sites never touch it. Edits never take a full build. A layer that outgrows
its GPU buffer gets a new buffer at the next power of two and re-uploads every
page of that layer from the CPU scene, with no re-emission.

## Span-addressed layers (`render/spans.rs`)

The surface and wire layers are addressed through a `SpanTable`: a key maps to
a `Span` (`offset`, `len`, `cap`) in one `PagedVec`.

- `update` rewrites a key's records in place, padded to its capacity, when they
  fit. A span that outgrows its capacity is tombstoned and relocates to the
  layer tail with capacity `len + len / 4`, rounded up to the record stride.
- `free` tombstones a span and forgets its key.
- Surface spans (`MapRender::surface_slots`) are keyed by
  `SurfaceKey::Sector`/`SurfaceKey::Line` over `Vert3D` (stride 3; tombstones
  and padding are zero-area triangles).
- Wire spans (`MapRender::wire_slots`) are keyed by
  `WireKey::Line`/`WireKey::Post` over `LineInst` (stride 1; tombstones and
  padding draw nothing). The table is empty outside None fill.

An in-place rewrite touches only the pages under its span, so only those pages
take new revisions and re-upload; a relocation also grows the layer tail.

## Scene helpers (`render/sync/mod.rs`)

- `upload_edit_preview` (every non-`None` damage) — rebuild the edit-preview
  and transform-handle instances at the camera's `grid_z`.
  `MapRender::set_overlay` leaves the scene revision alone when the contents
  are unchanged.
- `regrid` (`View`/`Repaint`, camera-ease ticks) — write the scene's grid style
  when it differs.
- `reconcile` (`Edited`, `Restyle`, escalated `View`/`Repaint`) — as above;
  runs `full_sync` when nothing is synced yet.
- `frame_uniforms` — the per-frame camera, viewport, grid plane, clear and
  selection colours, fill and overlay flags. They never touch scene pages.

## Cross-cutting effects

- **Texture-editor changes** are detected after every app update while the Map
  tab shows: `MapTab::sync_assets` applies `Edited` only when
  `sync::assets_changed` sees a moved resource or asset generation. PNG export
  runs the same check first.
- **Build-anim overlay** is cleared by `render_sync::apply_damage` on
  non-`None` damage.
- **Light animation** has two owners: the renderer reconciles light inputs and
  patches brightness; `MapTab` owns the 35 Hz deadline. Only changed light
  inputs, `Repaint` or `Restyle` rebuild the effect set. Camera movement keeps
  the existing flicker phases.
- **Inspector drafts** refresh from the editor after `Edited` or `Restyle`
  damage so inspectors re-read changed values. They are tab state, separate
  from `MapRender`'s caches.
- **Animation ownership** is local to `MapTab`: hover previews, camera easing,
  light effects and BSP playback each hold a deadline. While any deadline or
  deferred damage is pending the app subscribes to `window::frames()`; each
  frame runs `MapTab::tick`, which applies deferred damage and advances the
  deadlines that have passed.

## Adding an op

1. Mutate the model via a kernel op; record undo first.
2. Return the *cheapest* `Damage` that covers the change — `Edited` for any map
   or selection mutation, a view variant for camera-only, `None` if nothing
   observable moved.
3. The caller passes the damage to `MapTab::apply` (`MapTab::dispatch`
   combines a command batch's damage first); ops never write the `MapScene` or
   call `render::sync` themselves.
4. Do **not** try to describe what changed — the reconciler diffs it out. If a
   new op class dirties something the dirty-set derivation misses, extend
   `ReconcilePlan::new` (and the tests in `render/sync/plan.rs`), never add a
   whole-map rebuild.
