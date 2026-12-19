//! Editor behaviour, theme and appearance preferences on a Settings tab, and a Controls reference.

pub(crate) mod actions;

use std::rc::Rc;

use editor_core::NodesFormat;
use iced::alignment::Vertical;
use iced::widget::{
    self, Column, PickList, Row, Scrollable, Text, TextInput, Widget as _, radio, text, toggler,
};
use iced::{Length, Theme};
use ui_common::Element;
use ui_common::appearance::{ThemeMode, named, themes};
use ui_common::draft::Draft;
use ui_common::metrics::{
    CHECKBOX_SIZE, CHECKBOX_SPACING, CONTROL_PADDING, FIELD_PADDING, GAP, SCROLLBAR_SPACING,
};
use ui_common::widgets::{Button, Field, Section};

use super::form::{Cx, Form, Reply};
use super::{Control, DialogKind, Message as DialogMessage, NODES_FORMATS, PathField};
use crate::app::action::Action;
use crate::app::preferences::{
    BspAnimPref, Look, PreviewMode, SectorGradient, ToolbarPositionPref,
};
use crate::app::session::Session;
use crate::level_editor::state::Damage;

const SETTINGS: widget::Id = widget::Id::new("dialog-prefs-settings");
const CONTROLS: widget::Id = widget::Id::new("dialog-prefs-controls");
const TEXTS: [PrefsField; 7] = [
    PrefsField::Engine,
    PrefsField::Iwad,
    PrefsField::HoverDelay,
    PrefsField::PreviewMinWidth,
    PrefsField::PreviewMinHeight,
    PrefsField::PreviewMaxWidth,
    PrefsField::PreviewMaxHeight,
];
const WALL_PREVIEW: [PrefsField; 4] = [
    PrefsField::PreviewMinWidth,
    PrefsField::PreviewMinHeight,
    PrefsField::PreviewMaxWidth,
    PrefsField::PreviewMaxHeight,
];
const BSP_ANIMS: [(BspAnimPref, &str); 3] = [
    (BspAnimPref::Off, "Off"),
    (BspAnimPref::Instant, "Instant"),
    (BspAnimPref::Timed, "Timed"),
];
const TOOLBARS: [(ToolbarPositionPref, &str); 2] = [
    (ToolbarPositionPref::Top, "Top"),
    (ToolbarPositionPref::Left, "Left"),
];
const PREVIEWS: [(PreviewMode, &str); 3] = [
    (PreviewMode::HoverDelayed, "Hover (delayed)"),
    (PreviewMode::OnClick, "On click"),
    (PreviewMode::PinnedCorner, "Pinned corner"),
];
const THEME_MODES: [(ThemeMode, &str); 3] = [
    (ThemeMode::Auto, "Auto (system)"),
    (ThemeMode::Light, "Light"),
    (ThemeMode::Dark, "Dark"),
];
const KEYS_WIDTH: f32 = 200.;
const MOUSE: [(&str, &str); 9] = [
    ("Use the current tool", "Left click"),
    ("Add / remove selection", "Cmd/Ctrl + click"),
    ("Drag with the current tool", "Left drag"),
    ("Edit a wall or sector", "Double-click"),
    ("Context menu", "Right click"),
    ("Pan", "Middle / Alt + drag"),
    ("Pan", "Two-finger scroll"),
    ("Orbit", "Shift + drag / scroll"),
    ("Zoom", "Wheel / Ctrl + scroll / pinch"),
];
const MAP_KEYS: [(&str, &str); 13] = [
    ("Raise / lower selected surface", "↑ / ↓"),
    ("Raise / lower opposing surface", "Shift + ↑ / ↓"),
    ("Toggle overlays", "Space"),
    ("Cycle grid size", "G"),
    ("Flip selected lines", "F"),
    ("Split intersections", "I"),
    ("Pick brush from selection", "B"),
    ("Zoom in / out", "+ or = / −"),
    ("Reset view", "3"),
    ("Commit drawing or drag choice", "Enter"),
    ("Cancel / clear selection", "Escape"),
    ("Delete selection", "Delete / Backspace"),
    ("Choose Move or Extrude", "↑ / ↓ in drag choice"),
];
const TEXTURE_KEYS: [(&str, &str); 3] = [
    ("Move selected patch by 1 unit", "Arrow keys"),
    ("Move selected patch by 10 units", "Shift + arrows"),
    ("Previous / next texture", "↑ / ↓ without a selected patch"),
];
const WALL_KEYS: [(&str, &str); 2] = [
    ("Adjust texture offsets", "Arrow keys"),
    ("Adjust offsets with a larger step", "Shift + arrows"),
];
const APP_KEYS: [(&str, &str); 12] = [
    ("New project", "N"),
    ("New map", "Shift + N"),
    ("Open WAD", "O"),
    ("Open project", "Shift + O"),
    ("Save project", "S"),
    ("Close project", "W"),
    ("Preferences", ","),
    ("Project / Map / Texture Editor", "1 / 2 / 3"),
    ("Undo", "Z"),
    ("Redo", "Shift + Z / Y"),
    ("Copy / cut / paste", "C / X / V"),
    ("Quit", "Q"),
];
const FIELD_KEYS: [(&str, &str); 3] = [
    ("Accept field", "Enter"),
    ("Next / previous control", "Tab / Shift + Tab"),
    ("Close dialog", "Escape"),
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum PreferencesTab {
    #[default]
    Settings,
    Controls,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PrefsField {
    Engine,
    Iwad,
    HoverDelay,
    PreviewMinWidth,
    PreviewMinHeight,
    PreviewMaxWidth,
    PreviewMaxHeight,
}

#[derive(Clone, Debug)]
pub(crate) enum Message {
    Tab(PreferencesTab),
    Text(PrefsField, String),
    LaunchType(i32),
    Grid(i32),
    Nodes(NodesFormat),
    BspAnim(BspAnimPref),
    LightAnim(bool),
    Toolbar(ToolbarPositionPref),
    Preview(PreviewMode),
    ThemeMode(ThemeMode),
    LightTheme(Theme),
    DarkTheme(Theme),
    Gradient(SectorGradient),
}

pub(crate) struct PrefsTexts {
    engine: Draft,
    iwad: Draft,
    hover_delay: Draft,
    min_width: Draft,
    min_height: Draft,
    max_width: Draft,
    max_height: Draft,
}

pub(crate) struct PreferencesDraft {
    pub(crate) tab: PreferencesTab,
    pub(crate) texts: PrefsTexts,
    pub(crate) launch_type: i32,
    pub(crate) grid: i32,
    pub(crate) nodes_format: NodesFormat,
    pub(crate) bsp_anim: BspAnimPref,
    pub(crate) light_anim: bool,
    pub(crate) toolbar_position: ToolbarPositionPref,
    pub(crate) preview_mode: PreviewMode,
    pub(crate) look: Look,
    pub(crate) launch_choices: Rc<[(i32, String)]>,
    pub(crate) grid_choices: Rc<[(i32, String)]>,
}

impl From<Message> for DialogMessage {
    fn from(message: Message) -> Self {
        Self::Control(Control::Prefs(message))
    }
}

impl PrefsField {
    pub(crate) fn id(self) -> widget::Id {
        widget::Id::new(match self {
            Self::Engine => "dialog-prefs-engine",
            Self::Iwad => "dialog-prefs-iwad",
            Self::HoverDelay => "dialog-prefs-hover-delay",
            Self::PreviewMinWidth => "dialog-prefs-preview-min-width",
            Self::PreviewMinHeight => "dialog-prefs-preview-min-height",
            Self::PreviewMaxWidth => "dialog-prefs-preview-max-width",
            Self::PreviewMaxHeight => "dialog-prefs-preview-max-height",
        })
    }

    fn from_id(id: &widget::Id) -> Option<Self> {
        TEXTS.into_iter().find(|field| field.id() == *id)
    }

    fn label(self) -> &'static str {
        match self {
            Self::Engine => "Engine",
            Self::Iwad => "IWAD",
            Self::HoverDelay => "Hover delay ms",
            Self::PreviewMinWidth => "Minimum width",
            Self::PreviewMinHeight => "Minimum height",
            Self::PreviewMaxWidth => "Maximum width",
            Self::PreviewMaxHeight => "Maximum height",
        }
    }
}

impl PrefsTexts {
    fn get(&self, field: PrefsField) -> &Draft {
        match field {
            PrefsField::Engine => &self.engine,
            PrefsField::Iwad => &self.iwad,
            PrefsField::HoverDelay => &self.hover_delay,
            PrefsField::PreviewMinWidth => &self.min_width,
            PrefsField::PreviewMinHeight => &self.min_height,
            PrefsField::PreviewMaxWidth => &self.max_width,
            PrefsField::PreviewMaxHeight => &self.max_height,
        }
    }

    fn get_mut(&mut self, field: PrefsField) -> &mut Draft {
        match field {
            PrefsField::Engine => &mut self.engine,
            PrefsField::Iwad => &mut self.iwad,
            PrefsField::HoverDelay => &mut self.hover_delay,
            PrefsField::PreviewMinWidth => &mut self.min_width,
            PrefsField::PreviewMinHeight => &mut self.min_height,
            PrefsField::PreviewMaxWidth => &mut self.max_width,
            PrefsField::PreviewMaxHeight => &mut self.max_height,
        }
    }
}

impl PreferencesDraft {
    pub(super) fn open(session: &Session) -> Self {
        actions::open(session)
    }
}

impl Form for PreferencesDraft {
    fn kind(&self) -> DialogKind {
        DialogKind::Prefs
    }

    fn title(&self) -> String {
        "Preferences".to_owned()
    }

    fn view(&self) -> Element<'_, DialogMessage> {
        view(self)
    }

    fn update(&mut self, cx: &mut Cx<'_>, control: Control) -> Reply {
        match control {
            Control::Prefs(message) => {
                Reply::Edited(actions::update(self, cx.session, message), Action::None)
            }
            Control::Browse(field @ (PathField::Engine | PathField::Iwad)) => Reply::Browse(field),
            _ => Reply::None,
        }
    }

    fn has_apply(&self) -> bool {
        true
    }

    fn close(&mut self, cx: &mut Cx<'_>, _: bool) -> Damage {
        actions::close(cx.session)
    }

    fn apply(&mut self, cx: &mut Cx<'_>) -> Option<(Damage, Action)> {
        Some((
            actions::apply(self, cx.session, &mut cx.map.editor),
            Action::None,
        ))
    }

    fn text_draft(&mut self, id: &widget::Id) -> Option<&mut Draft> {
        PrefsField::from_id(id).map(|field| self.texts.get_mut(field))
    }

    fn picked(&mut self, field: PathField, path: String) {
        let field = match field {
            PathField::Engine => PrefsField::Engine,
            PathField::Iwad => PrefsField::Iwad,
            PathField::ProjectIwad => return,
        };
        self.texts.get_mut(field).edit(path);
    }

    fn outlives_document(&self) -> bool {
        true
    }
}

fn view(draft: &PreferencesDraft) -> Element<'_, DialogMessage> {
    let tabs = [
        (PreferencesTab::Settings, "Settings"),
        (PreferencesTab::Controls, "Controls"),
    ]
    .map(|(tab, name)| {
        Button::tool(name, draft.tab == tab)
            .on_press(DialogMessage::from(Message::Tab(tab)))
            .boxed()
    });
    let tabs = Row::with_children(tabs).spacing(GAP);
    let (id, content) = match draft.tab {
        PreferencesTab::Settings => (SETTINGS, settings(draft)),
        PreferencesTab::Controls => (CONTROLS, controls()),
    };
    let panel = Scrollable::new(content)
        .spacing(SCROLLBAR_SPACING)
        .id(id)
        .width(Length::Fill)
        .height(Length::Fill);
    Column::with_children([tabs.boxed(), panel.boxed()])
        .spacing(GAP)
        .height(Length::Fill)
        .boxed()
}

fn settings(draft: &PreferencesDraft) -> Element<'_, DialogMessage> {
    let wall_preview = WALL_PREVIEW.map(|field| {
        let input = TextInput::new("", draft.texts.get(field).text())
            .id(field.id())
            .padding(FIELD_PADDING)
            .on_input(move |text| DialogMessage::from(Message::Text(field, text)));
        Field::new(field.label(), input.boxed()).boxed()
    });
    Column::with_children([
        behaviour(draft),
        Section::new("Wall preview size", wall_preview).boxed(),
        Section::new("Appearance", appearance(draft)).boxed(),
    ])
    .spacing(GAP)
    .boxed()
}

fn behaviour(draft: &PreferencesDraft) -> Element<'_, DialogMessage> {
    let paths = [
        (PrefsField::Engine, PathField::Engine),
        (PrefsField::Iwad, PathField::Iwad),
    ]
    .map(|(field, path)| {
        let input = TextInput::new("", draft.texts.get(field).text())
            .id(field.id())
            .padding(FIELD_PADDING)
            .on_input(move |text| DialogMessage::from(Message::Text(field, text)));
        let browse = Button::new("Browse…").on_press(DialogMessage::Control(Control::Browse(path)));
        let row = Row::with_children([input.boxed(), browse.boxed()])
            .spacing(GAP)
            .align_y(Vertical::Center);
        Field::new(field.label(), row.boxed()).boxed()
    });
    let light_anim =
        toggler(draft.light_anim).on_toggle(|on| DialogMessage::from(Message::LightAnim(on)));
    let hover_delay = TextInput::new("", draft.texts.get(PrefsField::HoverDelay).text())
        .id(PrefsField::HoverDelay.id())
        .padding(FIELD_PADDING)
        .on_input(|text| DialogMessage::from(Message::Text(PrefsField::HoverDelay, text)));
    Column::with_children(paths.into_iter().chain([
        listed(
            "Launch type",
            &draft.launch_choices,
            &draft.launch_type,
            Message::LaunchType,
        ),
        listed("Grid", &draft.grid_choices, &draft.grid, Message::Grid),
        choice("Nodes", NODES_FORMATS, draft.nodes_format, Message::Nodes),
        choice(
            "Build animation",
            BSP_ANIMS,
            draft.bsp_anim,
            Message::BspAnim,
        ),
        Field::new("Animate lights", light_anim.boxed()).boxed(),
        choice(
            "Toolbar",
            TOOLBARS,
            draft.toolbar_position,
            Message::Toolbar,
        ),
        choice("Preview", PREVIEWS, draft.preview_mode, Message::Preview),
        Field::new(PrefsField::HoverDelay.label(), hover_delay.boxed()).boxed(),
    ]))
    .spacing(GAP)
    .boxed()
}

fn appearance(draft: &PreferencesDraft) -> Vec<Element<'_, DialogMessage>> {
    let look = &draft.look;
    let modes = THEME_MODES.map(|(mode, name)| {
        radio(name, mode, Some(look.theme_mode), |mode| {
            DialogMessage::from(Message::ThemeMode(mode))
        })
        .size(CHECKBOX_SIZE)
        .spacing(CHECKBOX_SPACING)
        .boxed()
    });
    vec![
        Field::new("Theme mode", Row::with_children(modes).spacing(GAP).boxed()).boxed(),
        theme_choice("Light theme", &look.light_theme, false, Message::LightTheme),
        theme_choice("Dark theme", &look.dark_theme, true, Message::DarkTheme),
        choice(
            "Sector colours",
            SectorGradient::ALL.map(|gradient| (gradient, gradient.label())),
            look.sector_gradient,
            Message::Gradient,
        ),
    ]
}

fn choice<T, const N: usize>(
    name: &'static str,
    options: [(T, &'static str); N],
    selected: T,
    on_select: fn(T) -> Message,
) -> Element<'static, DialogMessage>
where
    T: Copy + PartialEq + 'static,
{
    let current = options
        .iter()
        .find(|(value, _)| *value == selected)
        .copied();
    let list = PickList::new(current, options, |(_, shown): &(T, &str)| {
        (*shown).to_owned()
    })
    .on_select(move |(value, _)| DialogMessage::from(on_select(value)))
    .padding(CONTROL_PADDING)
    .width(Length::Fill);
    Field::new(name, list.boxed()).boxed()
}

/// A pick list over loaded `options`, labelled by their second part.
fn listed<'a, V>(
    name: &'static str,
    options: &'a [(V, String)],
    selected: &V,
    on_select: fn(V) -> Message,
) -> Element<'a, DialogMessage>
where
    V: Clone + PartialEq + 'a,
{
    let current = options.iter().find(|(value, _)| value == selected);
    let list = PickList::new(current, options, |(_, shown): &(V, String)| shown.clone())
        .on_select(move |(value, _)| DialogMessage::from(on_select(value)))
        .padding(CONTROL_PADDING)
        .width(Length::Fill);
    Field::new(name, list.boxed()).boxed()
}

/// Iced's built-in themes of one darkness; an unknown saved name shows as Iced's Light or Dark.
fn theme_choice(
    name: &'static str,
    selected: &str,
    dark: bool,
    on_select: fn(Theme) -> Message,
) -> Element<'static, DialogMessage> {
    let list = PickList::new(Some(named(selected, dark)), themes(dark), Theme::to_string)
        .on_select(move |theme| DialogMessage::from(on_select(theme)))
        .padding(CONTROL_PADDING)
        .width(Length::Fill);
    Field::new(name, list.boxed()).boxed()
}

fn controls() -> Element<'static, DialogMessage> {
    Column::with_children([
        controls_section("Mouse", &MOUSE, false),
        controls_section("Map keyboard", &MAP_KEYS, false),
        controls_section("Texture editor", &TEXTURE_KEYS, false),
        controls_section("Wall editor", &WALL_KEYS, false),
        controls_section("Application", &APP_KEYS, true),
        controls_section("Fields and dialogs", &FIELD_KEYS, false),
    ])
    .spacing(GAP)
    .boxed()
}

fn controls_section(
    title: &'static str,
    bindings: &'static [(&'static str, &'static str)],
    primary_modifier: bool,
) -> Element<'static, DialogMessage> {
    let modifier = if cfg!(target_os = "macos") {
        "Cmd + "
    } else {
        "Ctrl + "
    };
    let rows = bindings.iter().map(|(action, keys)| {
        let keys = if primary_modifier {
            Text::new(format!("{modifier}{keys}"))
        } else {
            Text::new(*keys)
        };
        Row::with_children([
            Text::new(*action).width(Length::Fill).boxed(),
            keys.style(text::secondary).width(KEYS_WIDTH).boxed(),
        ])
        .spacing(GAP)
        .boxed()
    });
    Section::new(title, rows).boxed()
}

#[cfg(test)]
mod tests {
    use iced::Size;
    use iced_test::selector::Target;

    use super::*;
    use crate::dialogs::DialogRequest;
    use crate::dialogs::tests::Fixture;

    const SIZE: Size = Size::new(640., 640.);

    /// The tab buttons lie above the scrolling `panel`, so scrolling it never moves them.
    fn assert_tabs_outside(fixture: &Fixture, panel: widget::Id) {
        let (tabs, scrolled) = fixture.simulate(SIZE, |mut ui| {
            let settings = ui
                .find("Settings")
                .expect("the Settings tab lays out")
                .bounds();
            let controls = ui
                .find("Controls")
                .expect("the Controls tab lays out")
                .bounds();
            let scrolled = ui.find(panel).expect("the tab's panel scrolls").bounds();
            (settings.union(&controls), scrolled)
        });
        assert!(
            tabs.y + tabs.height <= scrolled.y,
            "tabs {tabs:?} must sit outside the scrolling panel {scrolled:?}"
        );
    }

    #[test]
    fn tabs_preserve_drafts_and_keep_navigation_outside_the_scrolling_list() {
        let mut fixture = Fixture::blank();
        let saved = fixture.session.prefs.engine_path.clone();
        let typed = "room4doom-test";
        assert_ne!(
            saved, typed,
            "the typed path must differ from the saved one"
        );
        fixture.open(DialogRequest::Preferences);

        let edit = Message::Text(PrefsField::Engine, typed.to_owned());
        fixture.send(DialogMessage::from(edit));
        fixture.send(DialogMessage::from(Message::Tab(PreferencesTab::Controls)));
        assert_tabs_outside(&fixture, CONTROLS);
        fixture.send(DialogMessage::from(Message::Tab(PreferencesTab::Settings)));
        assert_tabs_outside(&fixture, SETTINGS);

        let shown = fixture.simulate(SIZE, |mut ui| match ui.find(PrefsField::Engine.id()) {
            Ok(Target::TextInput {
                content,
                ..
            }) => content,
            other => panic!("the engine path lays out as a text input, found {other:?}"),
        });
        assert_eq!(shown, typed, "the typed path survives the tab switch");
        assert_eq!(
            fixture.session.prefs.engine_path, saved,
            "switching tabs applies nothing"
        );
    }
}
