//! Theme choice over Iced's built-in themes, window backgrounds over glass, and canvas colours drawn from a theme.

use std::fmt;

use iced::futures::{Stream, StreamExt as _};
use iced::theme::{self, Base as _, Mode};
use iced::widget::container;
use iced::{Color, Subscription, Theme};
use mundy::{ColorScheme, Interest, Preferences};
use serde::{Deserialize, Serialize};

/// Opacity of the theme background laid over a window's glass.
const GLASS_TINT: f32 = 0.5;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ThemeMode {
    #[default]
    Auto,
    Light,
    Dark,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CanvasColors {
    pub back: [u8; 4],
    pub grid: [u8; 4],
    pub tile: [u8; 4],
    pub selected: [u8; 4],
    pub point: [u8; 4],
    pub one_sided: [u8; 4],
    pub two_sided: [u8; 4],
    pub special: [u8; 4],
    pub thing: [u8; 4],
    /// Lines with a void-facing side, when the un-enclosed highlight is on.
    pub warning: [u8; 4],
}

impl ThemeMode {
    pub const ALL: [Self; 3] = [Self::Auto, Self::Light, Self::Dark];

    pub fn is_dark(self, system_dark: bool) -> bool {
        match self {
            Self::Auto => system_dark,
            Self::Light => false,
            Self::Dark => true,
        }
    }
}

impl fmt::Display for ThemeMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Auto => "Auto (system)",
            Self::Light => "Light",
            Self::Dark => "Dark",
        })
    }
}

impl CanvasColors {
    /// PNG export palette, fixed so exports do not follow the UI theme.
    pub const PRINT: Self = Self {
        back: [0xff, 0xff, 0xff, 0xff],
        grid: [0xec, 0xec, 0xec, 0xff],
        tile: [0xd0, 0xd0, 0xd0, 0xff],
        selected: [0xe0, 0x20, 0x20, 0xff],
        point: [0x20, 0x20, 0x20, 0xff],
        one_sided: [0x00, 0x00, 0x00, 0xff],
        two_sided: [0x90, 0x90, 0x90, 0xff],
        special: [0x00, 0xa0, 0x00, 0xff],
        thing: [0x80, 0x30, 0xa0, 0xff],
        warning: [0xe0, 0x80, 0x00, 0xff],
    };

    pub fn from_theme(theme: &Theme) -> Self {
        let palette = theme.palette();
        Self {
            back: palette.background.base.color.into_rgba8(),
            grid: palette.background.weak.color.into_rgba8(),
            tile: palette.background.strong.color.into_rgba8(),
            selected: palette.danger.base.color.into_rgba8(),
            point: palette.background.base.text.into_rgba8(),
            one_sided: palette.background.base.text.into_rgba8(),
            two_sided: palette.primary.base.color.into_rgba8(),
            special: palette.success.base.color.into_rgba8(),
            thing: palette.secondary.strong.color.into_rgba8(),
            warning: palette.warning.base.color.into_rgba8(),
        }
    }

    /// One of these byte colours, for drawing on an Iced canvas.
    pub fn color(rgba: [u8; 4]) -> Color {
        Color::from_rgba8(rgba[0], rgba[1], rgba[2], f32::from(rgba[3]) / 255.)
    }
}

/// The theme a window shows: the dark name when `mode` resolves dark under `system`, else the light name.
pub fn theme(light: &str, dark: &str, mode: ThemeMode, system: Mode) -> Theme {
    if mode.is_dark(system == Mode::Dark) {
        named(dark, true)
    } else {
        named(light, false)
    }
}

/// A transparent clear for every window; each window's root paints its background with [`backdrop`].
pub fn clear_style(theme: &Theme) -> theme::Style {
    theme::Style {
        background_color: Color::TRANSPARENT,
        text_color: theme.base().text_color,
    }
}

/// A window root's background: the theme's, translucent when the window has glass behind it.
pub fn backdrop(theme: &Theme, glass: bool) -> container::Style {
    let mut color = theme.palette().background.base.color;
    if glass {
        color.a = GLASS_TINT;
    }
    container::Style::default().background(color)
}

/// The system light or dark mode, its current value first.
pub fn system_modes() -> Subscription<Mode> {
    Subscription::run(color_schemes)
}

// Iced's system theme events stop once a window has a theme; mundy watches the app-wide appearance.
fn color_schemes() -> impl Stream<Item = Mode> {
    Preferences::stream(Interest::ColorScheme).map(|preferences| match preferences.color_scheme {
        ColorScheme::NoPreference => Mode::None,
        ColorScheme::Light => Mode::Light,
        ColorScheme::Dark => Mode::Dark,
    })
}

/// The built-in theme with this display name, else Iced's default Light or Dark.
pub fn named(name: &str, dark: bool) -> Theme {
    Theme::ALL
        .iter()
        .find(|theme| theme.name() == name)
        .cloned()
        .unwrap_or(if dark { Theme::Dark } else { Theme::Light })
}

pub fn themes(dark: bool) -> Vec<Theme> {
    Theme::ALL
        .iter()
        .filter(|theme| theme.palette().is_dark == dark)
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_mode_picks_the_name_matching_the_system_and_fixed_modes_ignore_it() {
        let shown = |mode, system| theme("Solarized Light", "Dracula", mode, system);
        assert_eq!(shown(ThemeMode::Auto, Mode::Dark), Theme::Dracula);
        assert_eq!(shown(ThemeMode::Auto, Mode::Light), Theme::SolarizedLight);
        assert_eq!(shown(ThemeMode::Auto, Mode::None), Theme::SolarizedLight);
        assert_eq!(shown(ThemeMode::Light, Mode::Dark), Theme::SolarizedLight);
        assert_eq!(shown(ThemeMode::Dark, Mode::Light), Theme::Dracula);
    }

    #[test]
    fn named_matches_display_names_and_falls_back_by_darkness() {
        assert_eq!(named("Catppuccin Frappé", false), Theme::CatppuccinFrappe);
        assert_eq!(named("one-dark", true), Theme::Dark);
        assert_eq!(named("one-light", false), Theme::Light);
    }

    #[test]
    fn themes_split_by_palette_darkness() {
        let dark = themes(true);
        let light = themes(false);
        assert!(dark.iter().all(|theme| theme.palette().is_dark));
        assert!(dark.contains(&Theme::Dark) && !dark.contains(&Theme::Light));
        assert!(light.contains(&Theme::Light) && !light.contains(&Theme::Dark));
    }
}
