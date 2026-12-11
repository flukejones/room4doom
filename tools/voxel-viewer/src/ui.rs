//! Iced window, controls and bounded frame presentation.

use crate::renderer::{H, Scene, W};
use iced::alignment::Vertical;
use iced::keyboard::key::Named;
use iced::keyboard::{self, Key};
use iced::mouse::{self, ScrollDelta};
use iced::theme::Base as _;
use iced::widget::image::{FilterMethod, Handle};
use iced::widget::{
    Column, Container, Image, Row, Widget as _, container, mouse_area, space, text,
};
use iced::{
    ContentFit, Event, Length, Point, Settings, Size, Subscription, Task, Theme, event, system,
    theme, window,
};
use std::cell::Cell;
use std::sync::mpsc::{self, Receiver, Sender, SyncSender, TryRecvError};
use std::thread::{self, JoinHandle};
use ui_common::Element;
use ui_common::appearance::CanvasColors;
use ui_common::icons::{Icon, icon};
use ui_common::metrics::{CHECKBOX_SPACING, CONTROL_HEIGHT, GAP, LINE_HEIGHT};
use ui_common::widgets::{label, tool_button};
use ui_common::window::settings as window_settings;

const HINT: &str = "Drag: rotate · Scroll: zoom / slice · Arrows: pan · S/W/D/R: modes";
const DEFAULT_TITLE: &str = "Voxel Viewer";
const PIXEL_SCROLL: f32 = 0.01;
const BAR_HEIGHT: f32 = CONTROL_HEIGHT + 2. * GAP;
const HINT_HEIGHT: f32 = LINE_HEIGHT + 2. * GAP;
// Iced uploads RGBA images of 2 MiB or more off-thread, so a new handle every frame would draw blank.
const _: () = assert!(
    W * H * 4 < 2 * 1024 * 1024,
    "the voxel frame must stay under Iced's synchronous image upload size"
);

#[derive(Debug, Clone, Copy)]
enum Message {
    Key(&'static str),
    Scroll(f32),
    DragStart,
    DragMoved(Point),
    DragEnd,
    Tick,
    Focus(bool),
    SystemTheme(theme::Mode),
    Close,
}

#[derive(Clone, Copy)]
enum Input {
    Key(&'static str),
    Drag(f32, f32),
    Scroll(f32),
    Background([u8; 4]),
    Present,
    Quit,
}

#[derive(Clone, Copy)]
enum Drag {
    Idle,
    // The pinned mouse_area reports no position at press; the first move sets the baseline.
    Armed,
    Held(Point),
}

enum RenderSource {
    Inline(Box<Scene>),
    Benchmark(Worker),
}

struct Worker {
    inputs: Sender<Input>,
    frames: Receiver<(Vec<u8>, Option<String>)>,
    pending: bool,
    thread: Option<JoinHandle<()>>,
}

struct Viewer {
    source: RenderSource,
    frame: Option<Handle>,
    title: String,
    drag: Drag,
    focused: bool,
}

impl Input {
    fn apply(self, scene: &mut Scene) {
        match self {
            Self::Key(key) => scene.key(key),
            Self::Drag(dx, dy) => scene.drag(dx, dy),
            Self::Scroll(delta) => scene.scroll(delta),
            Self::Background(colour) => scene.background(colour),
            Self::Present | Self::Quit => {}
        }
    }
}

fn changed_title(scene: &Scene, known: &str) -> Option<String> {
    (scene.title() != known).then(|| scene.title().to_owned())
}

// A single outstanding request keeps the bounded send from ever blocking.
fn run_worker(
    mut scene: Scene,
    inputs: &Receiver<Input>,
    output: &SyncSender<(Vec<u8>, Option<String>)>,
) {
    let mut known = String::new();
    loop {
        let mut present = false;
        loop {
            match inputs.try_recv() {
                Ok(Input::Quit) | Err(TryRecvError::Disconnected) => return,
                Ok(Input::Present) => present = true,
                Ok(input) => input.apply(&mut scene),
                Err(TryRecvError::Empty) => break,
            }
        }
        scene.render();
        if present {
            let title = changed_title(&scene, &known);
            if let Some(title) = &title {
                known.clone_from(title);
            }
            if output.send((scene.rgba(), title)).is_err() {
                return;
            }
        }
    }
}

impl RenderSource {
    fn new(scene: Scene, benchmark: bool) -> Self {
        if !benchmark {
            return Self::Inline(Box::new(scene));
        }
        let (inputs, receive) = mpsc::channel();
        let (output, frames) = mpsc::sync_channel(1);
        let thread = thread::spawn(move || run_worker(scene, &receive, &output));
        Self::Benchmark(Worker {
            inputs,
            frames,
            pending: false,
            thread: Some(thread),
        })
    }

    fn animating(&self) -> bool {
        match self {
            Self::Inline(scene) => scene.animating(),
            Self::Benchmark(_) => true,
        }
    }

    fn input(&mut self, input: Input) {
        match self {
            Self::Inline(scene) => input.apply(scene),
            Self::Benchmark(worker) => {
                if worker.inputs.send(input).is_err() {
                    log::warn!("voxel worker is gone; input dropped");
                }
            }
        }
    }

    // Returns RGBA pixels and the scene title when it differs from `title`.
    fn present(&mut self, title: &str) -> Option<(Vec<u8>, Option<String>)> {
        match self {
            Self::Inline(scene) => {
                if !scene.needs_frame() {
                    return None;
                }
                scene.render();
                Some((scene.rgba(), changed_title(scene, title)))
            }
            Self::Benchmark(worker) => {
                let frame = worker.frames.try_recv().ok();
                if frame.is_some() {
                    worker.pending = false;
                }
                if !worker.pending {
                    worker.pending = worker.inputs.send(Input::Present).is_ok();
                }
                frame
            }
        }
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        if self.inputs.send(Input::Quit).is_err() {
            log::warn!("voxel worker exited before shutdown");
        }
        if let Some(thread) = self.thread.take()
            && thread.join().is_err()
        {
            log::error!("voxel worker panicked");
        }
    }
}

// The window sets no theme, so Iced shows its default for the system mode.
fn background(mode: theme::Mode) -> [u8; 4] {
    CanvasColors::from_theme(&Theme::default(mode)).back
}

impl Viewer {
    fn new(mut scene: Scene, benchmark: bool) -> (Self, Task<Message>) {
        scene.background(background(theme::Mode::default()));
        let mut viewer = Self {
            source: RenderSource::new(scene, benchmark),
            frame: None,
            title: DEFAULT_TITLE.to_owned(),
            drag: Drag::Idle,
            focused: false,
        };
        viewer.refresh();
        let boot = Task::batch([
            system::theme().map(Message::SystemTheme),
            window::oldest().and_then(window::gain_focus),
        ]);
        (viewer, boot)
    }

    fn refresh(&mut self) {
        let Some((rgba, title)) = self.source.present(&self.title) else {
            return;
        };
        if let Some(title) = title {
            self.title = title;
        }
        self.frame = Some(Handle::from_rgba(W, H, rgba));
    }

    fn drag_moved(&mut self, position: Point) {
        if let Drag::Held(last) = self.drag {
            self.source
                .input(Input::Drag(position.x - last.x, position.y - last.y));
        }
        if !matches!(self.drag, Drag::Idle) {
            self.drag = Drag::Held(position);
        }
    }
}

fn update(viewer: &mut Viewer, message: Message) -> Task<Message> {
    match message {
        Message::Key(key) => viewer.source.input(Input::Key(key)),
        Message::Scroll(delta) => viewer.source.input(Input::Scroll(delta)),
        Message::DragStart => {
            viewer.drag = Drag::Armed;
            viewer.source.input(Input::Key("pause-rotate"));
        }
        Message::DragMoved(position) => viewer.drag_moved(position),
        Message::DragEnd => viewer.drag = Drag::Idle,
        Message::Tick => {}
        Message::Focus(focused) => {
            viewer.focused = focused;
            if !focused {
                viewer.drag = Drag::Idle;
            }
        }
        Message::SystemTheme(mode) => viewer.source.input(Input::Background(background(mode))),
        Message::Close => return iced::exit(),
    }
    viewer.refresh();
    Task::none()
}

fn scene_key(key: &Key) -> Option<&'static str> {
    Some(match key.as_ref() {
        Key::Named(Named::ArrowLeft) => "left",
        Key::Named(Named::ArrowRight) => "right",
        Key::Named(Named::ArrowUp) => "up",
        Key::Named(Named::ArrowDown) => "down",
        Key::Character("s") => "s",
        Key::Character("w") => "w",
        Key::Character("d") => "d",
        Key::Character("r") => "r",
        Key::Character("=") => "=",
        Key::Character("+") => "+",
        Key::Character("-") => "-",
        _ => return None,
    })
}

fn key_message(event: &keyboard::Event) -> Option<Message> {
    let keyboard::Event::KeyPressed {
        key,
        ..
    } = event
    else {
        return None;
    };
    if *key == Key::Named(Named::Escape) {
        return Some(Message::Close);
    }
    scene_key(key).map(Message::Key)
}

// The release listener is unconditional: a tap delivers press and release in one batch.
fn window_message(event: &Event) -> Option<Message> {
    match event {
        Event::Window(window::Event::Focused) => Some(Message::Focus(true)),
        Event::Window(window::Event::Unfocused) => Some(Message::Focus(false)),
        Event::Window(window::Event::CloseRequested) => Some(Message::Close),
        Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => Some(Message::DragEnd),
        _ => None,
    }
}

fn drag_message(event: &Event) -> Option<Message> {
    match event {
        Event::Mouse(mouse::Event::CursorMoved {
            position,
        }) => Some(Message::DragMoved(*position)),
        _ => None,
    }
}

fn subscription(viewer: &Viewer) -> Subscription<Message> {
    let mut subscriptions = vec![
        keyboard::listen().filter_map(|event| key_message(&event)),
        event::listen_with(|event, _, _| window_message(&event)),
        system::theme_changes().map(Message::SystemTheme),
    ];
    if viewer.focused && viewer.source.animating() {
        subscriptions.push(window::frames().map(|_| Message::Tick));
    }
    if !matches!(viewer.drag, Drag::Idle) {
        subscriptions.push(event::listen_with(|event, _, _| drag_message(&event)));
    }
    Subscription::batch(subscriptions)
}

fn scroll_amount(delta: ScrollDelta) -> f32 {
    match delta {
        ScrollDelta::Lines {
            y,
            ..
        } => y,
        ScrollDelta::Pixels {
            y,
            ..
        } => y * PIXEL_SCROLL,
    }
}

#[expect(
    clippy::cast_precision_loss,
    reason = "the fixed frame dimensions are exactly representable in f32"
)]
fn frame_size() -> Size {
    Size::new(W as f32, H as f32)
}

fn window_size() -> Size {
    let frame = frame_size();
    Size::new(frame.width, frame.height + BAR_HEIGHT + HINT_HEIGHT)
}

fn mode_button<'a>(glyph: Icon, name: &'a str, key: &'static str) -> Element<'a, Message> {
    let content =
        Row::with_children([icon(glyph, LINE_HEIGHT, text::default), label(name).boxed()])
            .spacing(CHECKBOX_SPACING)
            .align_y(Vertical::Center);
    tool_button(content.boxed(), false)
        .on_press(Message::Key(key))
        .boxed()
}

fn controls<'a>() -> Element<'a, Message> {
    let buttons = Row::with_children([
        mode_button(Icon::Box, "Slices / Direct", "s"),
        mode_button(Icon::Wireframe, "Wireframe", "w"),
        mode_button(Icon::Image, "Single slice", "d"),
        mode_button(Icon::RotateCw, "Auto rotate", "r"),
    ])
    .spacing(GAP);
    Container::new(buttons.boxed())
        .padding(GAP)
        .width(Length::Fill)
        .style(container::rounded_box)
        .boxed()
}

fn hint<'a>() -> Element<'a, Message> {
    Container::new(label(HINT).style(text::secondary))
        .padding(GAP)
        .width(Length::Fill)
        .style(container::rounded_box)
        .boxed()
}

fn frame(handle: Option<&Handle>) -> Element<'_, Message> {
    match handle {
        Some(handle) => Image::<Handle>::new(handle)
            .width(Length::Fill)
            .height(Length::Fill)
            .content_fit(ContentFit::Contain)
            .filter_method(FilterMethod::Nearest)
            .boxed(),
        None => space().width(Length::Fill).height(Length::Fill).boxed(),
    }
}

fn view(viewer: &Viewer) -> Element<'_, Message> {
    let canvas = mouse_area(frame(viewer.frame.as_ref()))
        .on_press(Message::DragStart)
        .on_scroll(|delta| Message::Scroll(scroll_amount(delta)));
    Column::with_children([controls(), canvas.boxed(), hint()])
        .width(Length::Fill)
        .height(Length::Fill)
        .boxed()
}

pub(crate) fn run(scene: Scene, benchmark: bool) -> iced::Result {
    let scene = Cell::new(Some(scene));
    iced::application(
        move || Viewer::new(scene.take().expect("boot runs once"), benchmark),
        update,
        view,
    )
    .settings(Settings {
        vsync: !benchmark,
        ..Settings::default()
    })
    .window(window_settings(window_size(), None))
    .title(|viewer: &Viewer| viewer.title.clone())
    .subscription(subscription)
    .run()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::renderer::tests::test_scene;
    use std::time::Duration;

    #[test]
    fn benchmark_worker_presents_only_requested_frames() {
        let mut source = RenderSource::new(test_scene(), true);
        let RenderSource::Benchmark(worker) = &source else {
            panic!("benchmark mode spawns a worker");
        };
        thread::sleep(Duration::from_millis(100));
        assert!(
            worker.frames.try_recv().is_err(),
            "nothing is presented before a request"
        );

        assert!(source.present("").is_none(), "the first poll only requests");
        let RenderSource::Benchmark(worker) = &source else {
            panic!("source is still a benchmark worker");
        };
        let (rgba, title) = worker
            .frames
            .recv_timeout(Duration::from_secs(5))
            .expect("the requested frame is presented");
        assert_eq!(rgba.len(), (W * H * 4) as usize);
        assert_eq!(title.as_deref(), Some("Voxel Viewer [SLICES]"));
        thread::sleep(Duration::from_millis(100));
        assert!(
            worker.frames.try_recv().is_err(),
            "a worker that keeps rendering presents no frame without a request"
        );

        let (done, dropped) = mpsc::channel();
        thread::spawn(move || {
            drop(source);
            done.send(()).expect("test thread waits for the drop");
        });
        dropped
            .recv_timeout(Duration::from_secs(1))
            .expect("dropping the source does not hang");
    }

    #[test]
    fn at_most_one_frame_request_is_outstanding() {
        let (inputs, requests) = mpsc::channel();
        let (output, frames) = mpsc::sync_channel(1);
        let mut source = RenderSource::Benchmark(Worker {
            inputs,
            frames,
            pending: false,
            thread: None,
        });

        assert!(source.present("").is_none());
        assert!(source.present("").is_none());
        let sent: Vec<Input> = requests.try_iter().collect();
        assert!(
            matches!(sent.as_slice(), [Input::Present]),
            "two polls with no frame request once, got {} inputs",
            sent.len()
        );

        output
            .send((vec![1, 2, 3, 4], None))
            .expect("the frame queue has room");
        let (rgba, title) = source.present("").expect("the queued frame is returned");
        assert_eq!((rgba, title), (vec![1, 2, 3, 4], None));
        let sent: Vec<Input> = requests.try_iter().collect();
        assert!(
            matches!(sent.as_slice(), [Input::Present]),
            "taking a frame requests exactly one more, got {} inputs",
            sent.len()
        );
    }
}
