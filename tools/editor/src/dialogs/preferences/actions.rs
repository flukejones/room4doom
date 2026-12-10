//! Preferences commands: fill the draft, preview appearance live, then apply or drop the preview.

use ui_common::draft::Draft;

use super::{Message, PreferencesDraft, PreferencesTab, PrefsField};
use crate::app::preferences::SectorGradient;
use crate::app::session::Session;
use crate::defaults::launch_type_choices;
use crate::level_editor::LevelEditorState;
use crate::level_editor::state::Damage;

const GRIDS: [i32; 7] = [1, 2, 4, 8, 16, 32, 64];

pub(crate) fn begin(draft: &mut PreferencesDraft, session: &Session) {
    let prefs = &session.prefs;
    draft.tab = PreferencesTab::Settings;
    for (field, value) in [
        (PrefsField::Engine, prefs.engine_path.clone()),
        (PrefsField::Iwad, prefs.iwad.display().to_string()),
        (
            PrefsField::HoverDelay,
            prefs.preview_hover_delay_ms.to_string(),
        ),
        (
            PrefsField::PreviewMinWidth,
            prefs.wall_preview_min_w.to_string(),
        ),
        (
            PrefsField::PreviewMinHeight,
            prefs.wall_preview_min_h.to_string(),
        ),
        (
            PrefsField::PreviewMaxWidth,
            prefs.wall_preview_max_w.to_string(),
        ),
        (
            PrefsField::PreviewMaxHeight,
            prefs.wall_preview_max_h.to_string(),
        ),
    ] {
        *draft.texts.get_mut(field) = Draft::new(value);
    }
    draft.launch_type = prefs.launch_type;
    draft.launch_choices = launch_type_choices(prefs.launch_type);
    draft.grid = prefs.grid;
    draft.grid_choices = GRIDS
        .into_iter()
        .chain((!GRIDS.contains(&prefs.grid)).then_some(prefs.grid))
        .map(|grid| (grid, grid.to_string()))
        .collect();
    draft.nodes_format = prefs.nodes_format;
    draft.bsp_anim = prefs.bsp_anim;
    draft.light_anim = prefs.light_anim;
    draft.toolbar_position = prefs.toolbar_position;
    draft.preview_mode = prefs.preview_mode;
    draft.look = prefs.look();
}

/// The sector colours to re-render after a change; the shell restyles theme changes itself.
pub(crate) fn update(
    draft: &mut PreferencesDraft,
    session: &mut Session,
    message: Message,
) -> Damage {
    match message {
        Message::Tab(tab) => draft.tab = tab,
        Message::Text(field, text) => draft.texts.get_mut(field).edit(text),
        Message::LaunchType(kind) => draft.launch_type = kind,
        Message::Grid(grid) => draft.grid = grid,
        Message::Nodes(format) => draft.nodes_format = format,
        Message::BspAnim(anim) => draft.bsp_anim = anim,
        Message::LightAnim(on) => draft.light_anim = on,
        Message::Toolbar(position) => draft.toolbar_position = position,
        Message::Preview(mode) => draft.preview_mode = mode,
        Message::ThemeMode(mode) => {
            draft.look.theme_mode = mode;
            return preview(draft, session);
        }
        Message::LightTheme(theme) => {
            draft.look.light_theme = theme.to_string();
            return preview(draft, session);
        }
        Message::DarkTheme(theme) => {
            draft.look.dark_theme = theme.to_string();
            return preview(draft, session);
        }
        Message::Gradient(gradient) => {
            draft.look.sector_gradient = gradient;
            return preview(draft, session);
        }
    }
    Damage::None
}

/// Appearance shows before Apply without touching the applied preferences.
fn preview(draft: &PreferencesDraft, session: &mut Session) -> Damage {
    let before = session.sector_gradient();
    session.preview = Some(draft.look.clone());
    restyle(before, session.sector_gradient())
}

fn restyle(before: SectorGradient, after: SectorGradient) -> Damage {
    if before == after {
        Damage::None
    } else {
        Damage::Restyle
    }
}

pub(crate) fn set_path(draft: &mut PreferencesDraft, field: PrefsField, path: String) {
    draft.texts.get_mut(field).edit(path);
}

pub(crate) fn apply(
    draft: &PreferencesDraft,
    session: &mut Session,
    editor: &mut LevelEditorState,
) -> Damage {
    let texts = &draft.texts;
    let prefs = &mut session.prefs;
    prefs.engine_path = texts.get(PrefsField::Engine).text().to_owned();
    prefs.iwad = texts.get(PrefsField::Iwad).text().into();
    prefs.launch_type = draft.launch_type;
    prefs.grid = draft.grid;
    prefs.nodes_format = draft.nodes_format;
    prefs.bsp_anim = draft.bsp_anim;
    prefs.light_anim = draft.light_anim;
    prefs.toolbar_position = draft.toolbar_position;
    prefs.preview_mode = draft.preview_mode;
    let number = |field: PrefsField, fallback: f32| {
        texts.get(field).text().trim().parse().unwrap_or(fallback)
    };
    prefs.preview_hover_delay_ms = number(PrefsField::HoverDelay, prefs.preview_hover_delay_ms);
    prefs.wall_preview_min_w = number(PrefsField::PreviewMinWidth, prefs.wall_preview_min_w);
    prefs.wall_preview_min_h = number(PrefsField::PreviewMinHeight, prefs.wall_preview_min_h);
    prefs.wall_preview_max_w = number(PrefsField::PreviewMaxWidth, prefs.wall_preview_max_w);
    prefs.wall_preview_max_h = number(PrefsField::PreviewMaxHeight, prefs.wall_preview_max_h);
    prefs.set_look(draft.look.clone());
    session.preview = None;
    editor.grid = session.prefs.grid.max(1);
    session.save_prefs();
    Damage::Restyle
}

pub(crate) fn close(session: &mut Session) -> Damage {
    let before = session.sector_gradient();
    session.preview = None;
    restyle(before, session.sector_gradient())
}
