# Voxel viewer

```sh
cargo run -p voxel-viewer --release -- model.kvx --slices
```

In slice mode the window uses the same Software3D voxel collection and
rasterization paths as the game; direct mode splats each voxel with the viewer's
own projection. Tool buttons switch direct/slice rendering, wireframe,
single-slice inspection and auto-rotation. Drag rotates, arrows pan, and
scrolling zooms or steps through individual slices. S/W/D/R switch the same
modes from the keyboard and +/- zoom. Escape quits.

The window follows the system light/dark mode with Iced's default Light and Dark
themes, clears the scene to that theme's background, and keeps the native macOS
titlebar buttons.

`Scene` renders a fixed 640×480 buffer of `0xAARRGGBB` pixels and writes it out
as RGBA bytes. Each presented frame becomes an Iced image handle, shown with
`ContentFit::Contain` and nearest filtering between the tool bar and the hint
row. The frame stays under Iced's 2 MiB limit for synchronous RGBA uploads, so
each new handle draws in the frame it arrives. Without `--no-vsync`, a frame is
rendered only when the scene has changed or auto-rotation is on.

`--no-vsync` turns vsync off and runs the software renderer continuously on a
worker thread for profiling. The worker hands over a frame only when the window
has requested one, with at most one request outstanding. The `hprof` and
`render_stats` features are available.
