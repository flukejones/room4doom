# BSP viewer

Run the GPUI viewer after materializing the patched dependencies:

```sh
just setup-vendor
cargo run -p bsp-viewer --locked -- --iwad data/doom1.wad --map E1M1
```

The `stats`, `sectors`, `diag`, and `dump` commands provide CLI diagnostics
without opening a window.

## Viewer

The GPUI module contains the window, controls, events, clipboard access and image
upload. The map model, layer drawing, selection, diagnostics, camera and moving
sectors live in `src/viewer/`. The tiny-skia 2D canvas and Software3D renderer
produce opaque RGBA frames. Texture uploads are cached until a frame changes,
and replaced images are explicitly evicted from GPUI's GPU atlas.

## Controls

- Drag to pan in 2D or look in 3D; scroll to zoom in 2D.
- Click a subsector to pin or unpin its selection.
- Cmd/Ctrl+click queries a sector. Cmd/Ctrl+drag probes a line;
  Cmd/Ctrl+Shift+drag queries a rectangle. Queries print and copy to the clipboard.
- In 3D, WASD moves, Q/E moves down/up, Shift moves faster, and clicking activates
  doors or lifts.
- The Help box above the map can expand or minimize.

## Appearance

The shared `ui-common` crate supplies the editor's named light/dark theme colours,
system appearance switching, standard Zed widgets and SVG icons. On macOS the
themed titlebar retains the native window buttons. Cmd+Q quits (Ctrl+Q elsewhere).

## Dependencies

GPUI and `gpui_platform` come from crates.io at 0.3.0, pinned in the workspace
manifest. Run `just setup-vendor` once after cloning, before any Cargo command;
it materializes the patched crates `[patch.crates-io]` points at.
