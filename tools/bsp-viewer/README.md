# BSP viewer

```sh
cargo run -p bsp-viewer --locked -- --iwad data/doom1.wad --map E1M1
```

The `stats`, `sectors`, `diag`, and `dump` commands provide CLI diagnostics
without opening a window.

## Viewer

`src/ui.rs` contains the Iced window, sidebar controls, help panel, input events
and clipboard writes. The map model, layer drawing, selection, diagnostics,
camera and moving sectors live in `src/viewer/`.

In 2D, `MapViewerApp` is an Iced canvas program. The map layers and the hover,
selection and drag marks draw into two geometry caches, and
`MapViewerApp::redraw` clears only the caches a change touched. Points that are
not finite and polygons with fewer than three corners are skipped before paths
are built.

In 3D, `redraw` renders the Software3D frame at the window's scale factor,
capped so neither side exceeds `MAX_FRAME_SIDE` pixels, and returns nothing while
the view is unchanged. Its `0xAARRGGBB` pixels are written out little-endian as
BGRA bytes into an `Arc<ui_common::frame_view::Frame>` with the next revision
number. The `frame_view` shader widget shows it and writes its texture only when
the revision or the frame size changes. Frames do not use an Iced image: Iced
uploads RGBA images over 2 MiB off-thread, and a window-sized frame exceeds that.

## Controls

- Drag to pan in 2D or look in 3D; scroll to zoom in 2D.
- Click a subsector to pin or unpin its selection.
- Cmd/Ctrl+click queries a sector. Cmd/Ctrl+drag probes a line;
  Cmd/Ctrl+Shift+drag queries a rectangle. Queries print and copy to the clipboard.
- In 3D, WASD moves, Q/E moves down/up, Shift moves faster, and clicking activates
  doors or lifts.
- The Help box in the map's top-right corner expands or collapses.

## Appearance

The sidebar's Theme list picks one of Iced's built-in themes, or System to follow
the system light/dark mode with Iced's default Light and Dark. Widgets use Iced's
built-in styles through the shared `ui-common` widgets and vector icons, and the
map colours come from the shown theme's palette. On macOS the window keeps its
native buttons over a transparent titlebar that a themed titlebar row fills.
