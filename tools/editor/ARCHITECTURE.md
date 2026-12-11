# Editor architecture

## Directory map

```text
tools/editor/src/
├── main.rs               Startup
├── app/                  Shell, menus, appearance, project I/O and jobs
├── tabs/
│   ├── wad_browser/      WAD tree, lump list and previews
│   ├── map_editor/       Canvas, toolbar, status, inspectors and commands;
│   │                     document.rs holds the per-map state
│   └── texture_editor/   Textures, patches and asset undo/redo
├── dialogs/              Preferences, project settings, wall/sector edits,
│                         animations, asset picker, remap, audit and BSP build;
│                         each open dialog is a `Form` (form.rs)
├── level_editor/         Tools (tool.rs), selection (selection.rs) and
│                         editing operations
├── undo.rs               Undo/redo stack
├── render/               wgpu canvas, camera, picking and GPU caches;
│                         sync/ reconciles damage, export.rs serves PNG export
├── assets/               WAD assets and working texture data
└── gfx/                  Thumbnail and preview composition
```

## Dependencies

Selected crate dependencies; arrows mean “depends on”.

```mermaid
flowchart TD
    editor --> core["editor-core"]
    editor --> ui["ui-common"]
    editor --> rbsp
    core --> parser["doomed-parser"]
    core --> kernel["geom-kernel"]
    core --> rbsp
    parser --> kernel
```

Rendering details: [DAMAGE.md](DAMAGE.md).
