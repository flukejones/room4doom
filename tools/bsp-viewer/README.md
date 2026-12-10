# BSP viewer

```sh
cargo run -p bsp-viewer --locked -- --iwad data/doom1.wad --map E1M1
```

The `stats`, `sectors`, `diag`, and `dump` commands provide CLI diagnostics
without opening a window.

## Viewer

`src/ui.rs` contains the Iced window, sidebar controls, help panel, input events
and clipboard writes. The map model, layer drawing, selection and diagnostics
live in `src/viewer/`.

`MapViewerApp` is an Iced canvas program. The map layers and the hover,
selection and drag marks draw into two geometry caches, and
`MapViewerApp::redraw` clears only the caches a change touched. A map redraw
builds paths only for the subsectors, linedefs, segments and vertices whose
bounds meet the viewport, found through the same spatial indices hover uses,
and fills each sector's visible subsectors as one path. Points that are not
finite and polygons with fewer than three corners are skipped before paths are
built.

## Controls

The view bindings match the map editor's.

- Middle-drag, Alt+drag or a two-finger scroll pans.
- The mouse wheel, Ctrl+scroll or a trackpad pinch zooms about the pointer.
- Drag to query a rectangle; click a subsector to pin or unpin its selection.
- Cmd/Ctrl+drag probes a line; Cmd/Ctrl+click queries a sector. Queries print
  and copy to the clipboard.
- The Help box in the map's top-right corner expands or collapses.

## Appearance

The sidebar's Theme list picks one of Iced's built-in themes, or System to follow
the system light/dark mode with Iced's default Light and Dark. Widgets use Iced's
built-in styles through the shared `ui-common` widgets and vector icons, and the
map colours come from the shown theme's palette. On macOS the window keeps its
native buttons over a transparent titlebar that a themed titlebar row fills.
