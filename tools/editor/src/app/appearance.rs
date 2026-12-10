//! Window theme resolved from the preferred themes, the theme mode and the system mode, and its canvas colours.

use iced::Theme;
use iced::theme::Mode;
use ui_common::appearance::{self, CanvasColors, ThemeMode};

use crate::app::preferences::Look;

/// Everything the theme and its canvas colours depend on.
struct Inputs {
    light: String,
    dark: String,
    mode: ThemeMode,
    system: Mode,
}

pub(crate) struct Appearance {
    /// The theme every window shows.
    pub(crate) theme: Theme,
    colours: CanvasColors,
    inputs: Inputs,
}

impl Inputs {
    fn read(look: &Look, system: Mode) -> Self {
        Self {
            light: look.light_theme.clone(),
            dark: look.dark_theme.clone(),
            mode: look.theme_mode,
            system,
        }
    }

    fn matches(&self, look: &Look, system: Mode) -> bool {
        self.light == look.light_theme
            && self.dark == look.dark_theme
            && self.mode == look.theme_mode
            && self.system == system
    }

    fn theme(&self) -> Theme {
        appearance::theme(&self.light, &self.dark, self.mode, self.system)
    }
}

impl Appearance {
    pub(crate) fn new(look: &Look, system: Mode) -> Self {
        let inputs = Inputs::read(look, system);
        let theme = inputs.theme();
        Self {
            colours: CanvasColors::from_theme(&theme),
            theme,
            inputs,
        }
    }

    /// Re-resolve after a preference or system change; `true` when the canvas colours changed.
    pub(crate) fn refresh(&mut self, look: &Look, system: Mode) -> bool {
        if self.inputs.matches(look, system) {
            return false;
        }
        self.inputs = Inputs::read(look, system);
        self.theme = self.inputs.theme();
        let colours = CanvasColors::from_theme(&self.theme);
        let changed = colours != self.colours;
        self.colours = colours;
        changed
    }

    pub(crate) fn system(&self) -> Mode {
        self.inputs.system
    }

    pub(crate) fn colours(&self) -> &CanvasColors {
        &self.colours
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn look(mode: ThemeMode) -> Look {
        Look {
            theme_mode: mode,
            light_theme: Theme::SolarizedLight.to_string(),
            dark_theme: Theme::Dracula.to_string(),
            ..Look::default()
        }
    }

    #[test]
    fn auto_follows_the_system_between_the_named_themes_and_fixed_modes_ignore_it() {
        let mut shown = Appearance::new(&look(ThemeMode::Auto), Mode::Dark);
        assert_eq!(
            shown.theme,
            Theme::Dracula,
            "a dark system shows the dark pick"
        );
        assert_eq!(*shown.colours(), CanvasColors::from_theme(&Theme::Dracula));

        assert!(
            shown.refresh(&look(ThemeMode::Auto), Mode::Light),
            "a system change recolours Auto"
        );
        assert_eq!(shown.theme, Theme::SolarizedLight);
        assert_eq!(
            *shown.colours(),
            CanvasColors::from_theme(&Theme::SolarizedLight)
        );

        assert!(shown.refresh(&look(ThemeMode::Dark), Mode::Light));
        assert_eq!(shown.theme, Theme::Dracula);
        assert!(
            !shown.refresh(&look(ThemeMode::Dark), Mode::Dark),
            "a fixed mode ignores the system"
        );
        assert_eq!(shown.theme, Theme::Dracula);
    }
}
