//! Iced window, sidebar, help panel and map frame presentation.

use crate::viewer::{Control, HoverKey, Layer, MapViewerApp, MouseButton, Render3DMode};
use glam::Vec2;
use iced::alignment::Vertical;
use iced::keyboard::{self, Key, Modifiers};
use iced::mouse::{self, ScrollDelta};
use iced::theme::Base as _;
use iced::time::Instant;
use iced::widget::text::LineHeight;
use iced::widget::{
    Canvas, Column, Container, Row, Scrollable, Stack, Widget as _, container, mouse_area, opaque,
    sensor, text,
};
use iced::{
    Event, Length, Point, Size, Subscription, Task, Theme, Vector, clipboard, event, system, theme,
    window,
};
use log::error;
use std::cell::Cell;
use std::iter;
use std::sync::Arc;
use ui_common::Element;
use ui_common::appearance::CanvasColors;
use ui_common::form::section;
use ui_common::frame_view::{Frame, FrameId, frame_view};
use ui_common::icons::{Icon, icon};
use ui_common::metrics::{CHECKBOX_SPACING, DIALOG_TITLE_SIZE, GAP, LINE_HEIGHT};
use ui_common::widgets::{button, checkbox, label, pick_list, scrollbar, tool_button};
use ui_common::window::settings as window_settings;

const HELP: &str = "Drag: pan/look · Scroll: zoom\nWASD: move · QE: up/down · Shift: fast\nCmd/Ctrl+drag: line probe\nCmd/Ctrl+Shift+drag: rectangle query\nCmd/Ctrl+click: sector query\nQueries print and copy to clipboard.";
const WINDOW_SIZE: Size = Size::new(1280., 800.);
const SIDEBAR_WIDTH: f32 = 240.;
const FOOTER_HEIGHT: f32 = 84.;
const HELP_PANEL_WIDTH: f32 = 320.;
const PIXELS_PER_LINE: f32 = 40.;
// Window positions reach the canvas past the sidebar laid out before it.
const CANVAS_ORIGIN: Vector = Vector::new(SIDEBAR_WIDTH, 0.);

#[derive(Debug, Clone, Copy)]
enum Pointer {
    // Canvas-local, from the mouse area.
    Hovered(Point),
    Exited,
    // Window position, only while a drag runs.
    CursorMoved(Point),
    Pressed(MouseButton),
    Released(MouseButton),
    Scrolled(ScrollDelta),
}

#[derive(Debug, Clone)]
enum Message {
    Pointer(Pointer),
    Key(&'static str, bool),
    Modifiers(Modifiers),
    Control(Control),
    Theme(Option<Theme>),
    ToggleHelp,
    Resized(Size),
    Rescaled(f32),
    Tick(Instant),
    Focus(bool),
    SystemTheme(theme::Mode),
    Close,
}

struct Viewer {
    app: MapViewerApp,
    frame: Arc<Frame>,
    frame_id: FrameId,
    title: String,
    summary: String,
    hover: String,
    hover_key: HoverKey,
    selection: String,
    selection_key: Option<usize>,
    // `None` follows the system with Iced's default Light or Dark.
    theme: Option<Theme>,
    system: theme::Mode,
    themes: Vec<Option<Theme>>,
    // Logical size; a 3D frame renders at this times `scale`.
    canvas: Option<Size>,
    scale: f32,
    // Canvas-local, logical.
    cursor: Vec2,
    hovered: bool,
    modifiers: Modifiers,
    focused: bool,
    last_tick: Instant,
    help: bool,
}

fn scroll_amount(delta: ScrollDelta) -> f32 {
    match delta {
        ScrollDelta::Lines {
            y,
            ..
        } => y * PIXELS_PER_LINE,
        ScrollDelta::Pixels {
            y,
            ..
        } => y,
    }
}

impl Viewer {
    fn new(app: MapViewerApp) -> (Self, Task<Message>) {
        let mut viewer = Self {
            frame: Arc::new(Frame::default()),
            frame_id: FrameId::unique(),
            title: format!("bsp-viewer · {}", app.data.map_name),
            summary: app.summary(),
            hover: app.hover_info(),
            hover_key: app.hover_key(),
            selection: app.selection_info(),
            selection_key: app.selection_key(),
            theme: None,
            system: theme::Mode::default(),
            themes: iter::once(None)
                .chain(Theme::ALL.iter().cloned().map(Some))
                .collect(),
            canvas: None,
            scale: 1.,
            cursor: Vec2::ZERO,
            hovered: false,
            modifiers: Modifiers::default(),
            focused: false,
            last_tick: Instant::now(),
            help: true,
            app,
        };
        viewer.restyle();
        let boot = Task::batch([
            system::theme().map(Message::SystemTheme),
            window::oldest()
                .and_then(window::scale_factor)
                .map(Message::Rescaled),
            window::oldest().and_then(window::gain_focus),
        ]);
        (viewer, boot)
    }

    fn refresh(&mut self) {
        if let Some(canvas) = self.canvas
            && let Some(frame) = self
                .app
                .redraw(Vec2::new(canvas.width, canvas.height), self.scale)
        {
            self.frame = frame;
        }
        let hover_key = self.app.hover_key();
        if hover_key != self.hover_key {
            self.hover_key = hover_key;
            self.hover = self.app.hover_info();
        }
        let selection_key = self.app.selection_key();
        if selection_key != self.selection_key {
            self.selection_key = selection_key;
            self.selection = self.app.selection_info();
        }
    }

    fn ticking(&self) -> bool {
        self.focused && self.app.animating()
    }

    fn restyle(&mut self) {
        let shown = self
            .theme
            .clone()
            .unwrap_or_else(|| Theme::default(self.system));
        self.app.set_style(CanvasColors::from_theme(&shown));
    }

    // Returns the query text a click or completed probe produced.
    fn pointer(&mut self, pointer: Pointer) -> Option<String> {
        match pointer {
            Pointer::Hovered(position) => {
                self.hovered = true;
                self.cursor = Vec2::new(position.x, position.y);
                self.app.pointer_move(Some(self.cursor));
            }
            Pointer::Exited => {
                self.hovered = false;
                if !self.app.interacting() {
                    self.app.pointer_move(None);
                }
            }
            Pointer::CursorMoved(position) => {
                if !self.hovered && self.app.interacting() {
                    let position = position - CANVAS_ORIGIN;
                    self.cursor = Vec2::new(position.x, position.y);
                    self.app.pointer_move(Some(self.cursor));
                }
            }
            Pointer::Pressed(button) => {
                let command = button == MouseButton::Primary
                    && (self.modifiers.logo() || self.modifiers.control());
                self.app
                    .pointer_down(button, self.cursor, command, self.modifiers.shift());
            }
            Pointer::Released(button) => {
                let query = self.app.pointer_up(button, self.cursor);
                if !self.hovered {
                    self.app.pointer_move(None);
                }
                return query;
            }
            Pointer::Scrolled(delta) => self.app.scroll(self.cursor, scroll_amount(delta)),
        }
        None
    }
}

fn copied(result: Result<(), clipboard::Error>) -> Task<Message> {
    if let Err(error) = result {
        error!("copying the query failed: {error:?}");
    }
    Task::none()
}

fn update(viewer: &mut Viewer, message: Message) -> Task<Message> {
    let ticking = viewer.ticking();
    let mut task = Task::none();
    match message {
        Message::Pointer(pointer) => {
            if let Some(query) = viewer.pointer(pointer) {
                task = clipboard::write(query).then(copied);
            }
        }
        Message::Key(key, down) => viewer.app.key(key, down),
        Message::Modifiers(modifiers) => {
            viewer.modifiers = modifiers;
            viewer.app.key("shift", modifiers.shift());
        }
        Message::Control(control) => viewer.app.control(control),
        Message::Theme(choice) => {
            // A pinned theme stops system theme reports, so the stored mode may be stale.
            if choice.is_none() {
                task = system::theme().map(Message::SystemTheme);
            }
            viewer.theme = choice;
            viewer.restyle();
        }
        Message::ToggleHelp => viewer.help = !viewer.help,
        Message::Resized(size) => viewer.canvas = Some(size),
        Message::Rescaled(scale) => viewer.scale = scale,
        Message::Tick(now) => {
            viewer.app.advance(
                now.saturating_duration_since(viewer.last_tick)
                    .as_secs_f32(),
            );
            viewer.last_tick = now;
        }
        Message::Focus(focused) => {
            viewer.focused = focused;
            if !focused {
                viewer.modifiers = Modifiers::default();
                viewer.app.release_input();
            }
        }
        Message::SystemTheme(mode) => {
            viewer.system = mode;
            viewer.restyle();
        }
        Message::Close => return iced::exit(),
    }
    if !ticking && viewer.ticking() {
        viewer.last_tick = Instant::now();
    }
    viewer.refresh();
    task
}

fn fly_key(key: &Key) -> Option<&'static str> {
    let Key::Character(character) = key.as_ref() else {
        return None;
    };
    Some(match character {
        "w" | "W" => "w",
        "s" | "S" => "s",
        "a" | "A" => "a",
        "d" | "D" => "d",
        "q" | "Q" => "q",
        "e" | "E" => "e",
        _ => return None,
    })
}

fn key_message(event: &keyboard::Event) -> Option<Message> {
    match event {
        keyboard::Event::KeyPressed {
            key,
            ..
        } => fly_key(key).map(|name| Message::Key(name, true)),
        keyboard::Event::KeyReleased {
            key,
            ..
        } => fly_key(key).map(|name| Message::Key(name, false)),
        keyboard::Event::ModifiersChanged(modifiers) => Some(Message::Modifiers(*modifiers)),
    }
}

// The release listener is unconditional: a tap delivers press and release in one batch.
fn window_message(event: &Event) -> Option<Message> {
    match event {
        Event::Window(window::Event::Focused) => Some(Message::Focus(true)),
        Event::Window(window::Event::Unfocused) => Some(Message::Focus(false)),
        Event::Window(window::Event::Rescaled(scale)) => Some(Message::Rescaled(*scale)),
        Event::Window(window::Event::CloseRequested) => Some(Message::Close),
        Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
            Some(Message::Pointer(Pointer::Released(MouseButton::Primary)))
        }
        Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Middle)) => {
            Some(Message::Pointer(Pointer::Released(MouseButton::Middle)))
        }
        _ => None,
    }
}

fn cursor_message(event: &Event) -> Option<Message> {
    match event {
        Event::Mouse(mouse::Event::CursorMoved {
            position,
        }) => Some(Message::Pointer(Pointer::CursorMoved(*position))),
        _ => None,
    }
}

fn subscription(viewer: &Viewer) -> Subscription<Message> {
    let mut subscriptions = vec![
        keyboard::listen().filter_map(|event| key_message(&event)),
        event::listen_with(|event, _, _| window_message(&event)),
        system::theme_changes().map(Message::SystemTheme),
    ];
    if viewer.app.interacting() {
        subscriptions.push(event::listen_with(|event, _, _| cursor_message(&event)));
    }
    if viewer.ticking() {
        subscriptions.push(window::frames().map(Message::Tick));
    }
    Subscription::batch(subscriptions)
}

fn theme_picker(viewer: &Viewer) -> Element<'_, Message> {
    pick_list(
        viewer.themes.as_slice(),
        Some(&viewer.theme),
        |choice: &Option<Theme>| {
            choice
                .as_ref()
                .map_or_else(|| "System".to_owned(), Theme::to_string)
        },
        Message::Theme,
    )
    .width(Length::Fill)
    .boxed()
}

fn sidebar(viewer: &Viewer) -> Element<'_, Message> {
    let app = &viewer.app;
    let mut rows: Vec<Element<'_, Message>> = vec![
        label(app.data.map_name.as_str())
            .size(DIALOG_TITLE_SIZE)
            .line_height(LineHeight::default())
            .boxed(),
        label(viewer.summary.as_str()).boxed(),
        checkbox("3D view", app.is_3d())
            .on_toggle(|_| Message::Control(Control::View3D))
            .boxed(),
    ];
    if app.is_3d() {
        rows.extend(Render3DMode::ALL.map(|mode| {
            tool_button(label(mode.label()).boxed(), app.render_mode() == mode)
                .width(Length::Fill)
                .on_press(Message::Control(Control::RenderMode(mode)))
                .boxed()
        }));
    }
    rows.push(section(
        "Layers",
        Layer::ALL.map(|layer| {
            checkbox(layer.label(), app.layer_enabled(layer))
                .on_toggle(move |_| Message::Control(Control::Layer(layer)))
                .boxed()
        }),
    ));
    rows.push(
        button("Fit map")
            .on_press(Message::Control(Control::Fit))
            .boxed(),
    );
    rows.push(section("Theme", [theme_picker(viewer)]));
    let mut selected = Vec::new();
    if app.pinned() {
        selected.push(
            button("Unpin selection")
                .on_press(Message::Control(Control::Unpin))
                .boxed(),
        );
    }
    selected.push(label(viewer.selection.as_str()).boxed());
    rows.push(section(
        if app.pinned() {
            "Selected (pinned)"
        } else {
            "Selected"
        },
        selected,
    ));
    let content = Column::with_children(rows)
        .spacing(GAP)
        .padding(GAP)
        .width(Length::Fill);
    let scroll: Scrollable<'_, Message, Column<Element<'_, Message>>, Theme> =
        Scrollable::with_direction(content, scrollbar())
            .width(Length::Fill)
            .height(Length::Fill);
    Container::new(scroll.boxed())
        .width(SIDEBAR_WIDTH)
        .height(Length::Fill)
        .style(container::rounded_box)
        .boxed()
}

fn help(expanded: bool) -> Element<'static, Message> {
    let chevron = if expanded {
        Icon::ChevronDown
    } else {
        Icon::ChevronRight
    };
    let toggle = Row::with_children([
        icon(chevron, LINE_HEIGHT, text::default),
        label("Help").boxed(),
    ])
    .spacing(CHECKBOX_SPACING)
    .align_y(Vertical::Center);
    let mut rows = vec![
        tool_button(toggle.boxed(), false)
            .on_press(Message::ToggleHelp)
            .boxed(),
    ];
    if expanded {
        let text: Scrollable<'static, Message, Element<'static, Message>, Theme> =
            Scrollable::with_direction(label(HELP).boxed(), scrollbar());
        rows.push(text.boxed());
    }
    let panel: Container<'static, Column<Element<'static, Message>>, Theme> =
        Container::new(Column::with_children(rows).spacing(GAP))
            .padding(GAP)
            .width(if expanded {
                Length::Fixed(HELP_PANEL_WIDTH)
            } else {
                Length::Shrink
            })
            .style(container::rounded_box);
    Container::new(opaque(panel).capture_scroll(true))
        .padding(GAP)
        .align_right(Length::Fill)
        .align_top(Length::Fill)
        .boxed()
}

fn map_canvas(viewer: &Viewer) -> Element<'_, Message> {
    let map: Element<'_, Message> = if viewer.app.is_3d() {
        frame_view(viewer.frame_id, Arc::clone(&viewer.frame))
    } else {
        Canvas::new(&viewer.app)
            .width(Length::Fill)
            .height(Length::Fill)
            .boxed()
    };
    let frame = mouse_area(map)
        .on_move(|position| Message::Pointer(Pointer::Hovered(position)))
        .on_exit(Message::Pointer(Pointer::Exited))
        .on_press(Message::Pointer(Pointer::Pressed(MouseButton::Primary)))
        .on_middle_press(Message::Pointer(Pointer::Pressed(MouseButton::Middle)))
        .on_scroll(|delta| Message::Pointer(Pointer::Scrolled(delta)));
    let frame = sensor(frame).on_resize(Message::Resized);
    Stack::with_children([frame.boxed(), help(viewer.help)])
        .width(Length::Fill)
        .height(Length::Fill)
        .boxed()
}

fn footer(hover: &str) -> Element<'_, Message> {
    Container::new(label(hover.trim_end()))
        .padding([GAP / 2., GAP])
        .width(Length::Fill)
        .height(FOOTER_HEIGHT)
        .clip(true)
        .boxed()
}

fn view(viewer: &Viewer) -> Element<'_, Message> {
    let main = Column::with_children([map_canvas(viewer), footer(&viewer.hover)])
        .width(Length::Fill)
        .height(Length::Fill);
    Row::with_children([sidebar(viewer), main.boxed()])
        .width(Length::Fill)
        .height(Length::Fill)
        .boxed()
}

pub fn run(app: MapViewerApp) -> iced::Result {
    let app = Cell::new(Some(app));
    iced::application(
        move || Viewer::new(app.take().expect("boot runs once")),
        update,
        view,
    )
    .window(window_settings(WINDOW_SIZE, None))
    .title(|viewer: &Viewer| viewer.title.clone())
    .subscription(subscription)
    .theme(|viewer: &Viewer| viewer.theme.clone())
    .run()
}

#[cfg(test)]
mod tests {
    use iced::clipboard::Content;
    use iced_test::futures::futures::StreamExt as _;
    use iced_test::runtime::{Action, clipboard, task};
    use math::FixedT;
    use std::task::{Context, Poll, Waker};
    use test_utils::{doom1_wad_path, load_map};
    use wad::WadData;

    use super::*;
    use crate::viewer::{Camera3D, extract_viewer_data};

    #[test]
    fn query_result_is_copied_and_hover_text_tracks_pointer() {
        let wad = WadData::new(&doom1_wad_path());
        let mut level = load_map(&doom1_wad_path(), "E1M1");
        let start = level
            .things()
            .iter()
            .find(|thing| thing.kind == 1)
            .copied()
            .expect("E1M1 has a player 1 start");
        let at = |coordinate: i16| FixedT::from_f32(f32::from(coordinate));
        let sector = level
            .point_in_subsector(at(start.x), at(start.y))
            .sector
            .num;
        let sector = usize::try_from(sector).expect("sector numbers are non-negative");
        let data = extract_viewer_data("E1M1", &level, &wad);
        let (mut viewer, _) = Viewer::new(MapViewerApp::new(data, None, None, Camera3D::default()));
        let _ = update(&mut viewer, Message::Resized(Size::new(160., 120.)));
        let in_sector = |app: &MapViewerApp| {
            app.selection_key()
                .is_some_and(|subsector| app.data.subsectors[subsector].sector_id == sector)
        };
        let point = (0_u16..120)
            .step_by(2)
            .flat_map(|y| {
                (0_u16..160)
                    .step_by(2)
                    .map(move |x| Point::new(f32::from(x), f32::from(y)))
            })
            .find(|point| {
                viewer.app.pointer_move(Some(Vec2::new(point.x, point.y)));
                in_sector(&viewer.app)
            })
            .expect("a canvas point hovers the player start sector");
        viewer.app.pointer_move(None);

        let hovered = format!("  Sector: {sector}  ");
        let selected = format!("\nSector: {sector}\n");
        let _ = update(&mut viewer, Message::Pointer(Pointer::Exited));
        assert!(viewer.hover.is_empty(), "{}", viewer.hover);
        let _ = update(&mut viewer, Message::Pointer(Pointer::Hovered(point)));
        assert!(viewer.hover.contains(&hovered), "{}", viewer.hover);
        assert!(viewer.selection.contains(&selected), "{}", viewer.selection);

        let _ = update(&mut viewer, Message::Modifiers(Modifiers::COMMAND));
        let _ = update(
            &mut viewer,
            Message::Pointer(Pointer::Pressed(MouseButton::Primary)),
        );
        let copy = update(
            &mut viewer,
            Message::Pointer(Pointer::Released(MouseButton::Primary)),
        );
        let mut actions = task::into_stream(copy).expect("the query starts a clipboard task");
        let Poll::Ready(Some(Action::Clipboard(clipboard::Action::Write {
            content: Content::Text(text),
            ..
        }))) = actions.poll_next_unpin(&mut Context::from_waker(Waker::noop()))
        else {
            panic!("the first action writes text to the clipboard");
        };
        assert_eq!(
            text,
            viewer.app.output_query(&viewer.app.query_sector(sector))
        );
        assert!(viewer.selection.contains(&selected), "{}", viewer.selection);

        let _ = update(&mut viewer, Message::Pointer(Pointer::Exited));
        assert!(viewer.hover.is_empty(), "{}", viewer.hover);
    }
}
