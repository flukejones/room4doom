//! Doom map editor with incremental GPU rendering and background export jobs.

mod app;
mod assets;
mod bsp_anim;
mod defaults;
mod dialogs;
mod gfx;
mod launch;
mod level_editor;
mod light_anim;
mod png_export;
mod render;
mod tabs;
mod thing_info;
mod undo;

use std::path::PathBuf;

use argh::FromArgs;
use simplelog::{ColorChoice, Config, LevelFilter, TermLogger, TerminalMode};
use ui_common::appearance::clear_style;
use ui_common::window::app_settings;

use crate::app::EditorApp;

/// ReDoomEd-style Doom map editor.
#[derive(FromArgs, Clone)]
struct Options {
    /// IWAD to open maps from
    #[argh(option)]
    iwad: Option<PathBuf>,
    /// PWAD to load alongside the IWAD (repeatable); appended after the IWAD so its lumps override (engine load order)
    #[argh(option)]
    pwad: Vec<PathBuf>,
    /// map name to open (e.g. E1M1); with --iwad
    #[argh(option)]
    map: Option<String>,
    /// open a DoomEd project (.dpr) for things/specials/textures
    #[argh(option)]
    project: Option<PathBuf>,
}

fn main() -> iced::Result {
    TermLogger::init(
        LevelFilter::Info,
        Config::default(),
        TerminalMode::Mixed,
        ColorChoice::Auto,
    )
    .expect("logger initializes once");
    let options: Options = argh::from_env();
    iced::daemon(
        move || EditorApp::boot(options.clone()),
        EditorApp::update,
        EditorApp::view,
    )
    .settings(app_settings())
    .title(EditorApp::title)
    .theme(|app: &EditorApp, _| app.theme())
    .style(|_, theme| clear_style(theme))
    .subscription(EditorApp::subscription)
    .run()
}
