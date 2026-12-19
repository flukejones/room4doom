//! A pressable thumbnail over a title and an optional caption.

use iced::advanced::layout::{Layout, Limits};
use iced::advanced::renderer::{self, Quad};
use iced::advanced::text::{Ellipsis, Wrapping};
use iced::advanced::widget::{Meta, Operation, Tree, tree};
use iced::advanced::{Renderer as _, Shell, Widget};
use iced::widget::button::{self, Status};
use iced::widget::image::{FilterMethod, Handle};
use iced::widget::text::{self, IntoFragment};
use iced::widget::{Image, Text};
use iced::{
    Background, Color, ContentFit, Event, Length, Rectangle, Renderer, Size, Theme, Vector, mouse,
    touch, window,
};

use crate::metrics::LINE_HEIGHT;

const THUMB: f32 = 128.;
const FOOT: f32 = 8.;
/// The size of a tile with a caption; one without is a text line shorter.
pub const TILE_SIZE: Size = Size::new(THUMB, THUMB + 2. * LINE_HEIGHT + FOOT);

pub struct Tile<'a, M> {
    thumb: Option<Image<Handle>>,
    title: Text<'a>,
    caption: Option<Text<'a>>,
    selected: bool,
    on_press: Option<M>,
    status: Option<Status>,
}

#[derive(Default)]
struct State {
    pressed: bool,
}

impl<'a, M> Tile<'a, M> {
    /// `thumb` is fitted whole and unsmoothed; `None` leaves its square empty.
    pub fn new(thumb: Option<&Handle>, title: impl IntoFragment<'a>) -> Self {
        Self {
            thumb: thumb.map(|handle| {
                Image::new(handle.clone())
                    .width(THUMB)
                    .height(THUMB)
                    .content_fit(ContentFit::Contain)
                    .filter_method(FilterMethod::Nearest)
            }),
            title: Text::new(title)
                .wrapping(Wrapping::None)
                .ellipsis(Ellipsis::End),
            caption: None,
            selected: false,
            on_press: None,
            status: None,
        }
    }

    #[must_use]
    pub fn caption(mut self, caption: impl IntoFragment<'a>) -> Self {
        self.caption = Some(
            Text::new(caption)
                .wrapping(Wrapping::None)
                .style(text::secondary),
        );
        self
    }

    #[must_use]
    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    #[must_use]
    pub fn on_press(mut self, message: M) -> Self {
        self.on_press = Some(message);
        self
    }

    fn height(&self) -> f32 {
        if self.caption.is_some() {
            TILE_SIZE.height
        } else {
            TILE_SIZE.height - LINE_HEIGHT
        }
    }
}

impl<M> Meta for Tile<'_, M> {}

impl<M: Clone> Widget<M, Theme, Renderer> for Tile<'_, M> {
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fixed(THUMB), Length::Fixed(self.height()))
    }

    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn diff(&mut self, tree: &mut Tree) {
        tree.children.resize_with(3, Tree::empty);
        tree.children[0].diff::<M, Theme, Renderer>(&mut self.thumb);
        tree.children[1].diff::<M, Theme, Renderer>(&mut self.title);
        tree.children[2].diff::<M, Theme, Renderer>(&mut self.caption);
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &Limits) {
        let [thumb, title, caption] = &mut tree.children[..] else {
            return;
        };
        Widget::<M, Theme, Renderer>::layout(
            &mut self.thumb,
            thumb,
            renderer,
            &Limits::new(Size::ZERO, Size::new(THUMB, THUMB)),
        );
        thumb.translation = Vector::ZERO;
        let line = Limits::new(Size::ZERO, Size::new(THUMB, LINE_HEIGHT));
        Widget::<M, Theme, Renderer>::layout(&mut self.title, title, renderer, &line);
        title.translation = Vector::new(0., THUMB);
        Widget::<M, Theme, Renderer>::layout(&mut self.caption, caption, renderer, &line);
        caption.translation = Vector::new(0., THUMB + LINE_HEIGHT);
        tree.size = limits.resolve(THUMB, self.height(), Size::ZERO);
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout,
        viewport: &Rectangle,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        operation.container(None, layout.bounds(), viewport);
        operation.traverse(&mut |operation| {
            let mut children = layout.iter_mut(&mut tree.children).skip(1);
            if let Some((layout, tree)) = children.next() {
                Widget::<M, Theme, Renderer>::operate(
                    &mut self.title,
                    tree,
                    layout,
                    viewport,
                    renderer,
                    operation,
                );
            }
            if let Some((layout, tree)) = children.next()
                && self.caption.is_some()
            {
                Widget::<M, Theme, Renderer>::operate(
                    &mut self.caption,
                    tree,
                    layout,
                    viewport,
                    renderer,
                    operation,
                );
            }
        });
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout,
        cursor: mouse::Cursor,
        _: &Renderer,
        shell: &mut Shell<'_, M>,
        _: &Rectangle,
    ) {
        let state = tree.state.downcast_mut::<State>();
        let over = cursor.is_over(layout.bounds());
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
            | Event::Touch(touch::Event::FingerPressed {
                ..
            }) if self.on_press.is_some() && over && !shell.is_event_captured() => {
                state.pressed = true;
                shell.capture_event();
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
            | Event::Touch(touch::Event::FingerLifted {
                ..
            }) => {
                if state.pressed
                    && over
                    && let Some(message) = &self.on_press
                {
                    shell.publish(message.clone());
                }
                state.pressed = false;
            }
            Event::Touch(touch::Event::FingerLost {
                ..
            }) => state.pressed = false,
            _ => {}
        }
        let status = if self.on_press.is_none() || !over {
            Status::Active
        } else if state.pressed {
            Status::Pressed
        } else {
            Status::Hovered
        };
        if let Event::Window(window::Event::RedrawRequested(_)) = event {
            self.status = Some(status);
        } else if self.status.is_some_and(|last| last != status) {
            shell.request_redraw();
        }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        _: &renderer::Style,
        layout: Layout,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let status = self.status.unwrap_or(Status::Active);
        let style = if self.selected {
            button::primary(theme, status)
        } else {
            button::text(theme, status)
        };
        if style.background.is_some() {
            renderer.fill_quad(
                Quad {
                    bounds: layout.bounds(),
                    border: style.border,
                    shadow: style.shadow,
                    snap: style.snap,
                },
                style
                    .background
                    .unwrap_or(Background::Color(Color::TRANSPARENT)),
            );
        }
        let defaults = renderer::Style {
            text_color: style.text_color,
        };
        let mut children = layout.iter(&tree.children);
        if let Some((layout, tree)) = children.next() {
            Widget::<M, Theme, Renderer>::draw(
                &self.thumb,
                tree,
                renderer,
                theme,
                &defaults,
                layout,
                cursor,
                viewport,
            );
        }
        if let Some((layout, tree)) = children.next() {
            Widget::<M, Theme, Renderer>::draw(
                &self.title,
                tree,
                renderer,
                theme,
                &defaults,
                layout,
                cursor,
                viewport,
            );
        }
        if let Some((layout, tree)) = children.next() {
            Widget::<M, Theme, Renderer>::draw(
                &self.caption,
                tree,
                renderer,
                theme,
                &defaults,
                layout,
                cursor,
                viewport,
            );
        }
    }

    fn mouse_interaction(
        &self,
        _: &Tree,
        layout: Layout,
        cursor: mouse::Cursor,
        _: &Rectangle,
        _: &Renderer,
    ) -> mouse::Interaction {
        if self.on_press.is_some() && cursor.is_over(layout.bounds()) {
            mouse::Interaction::Pointer
        } else {
            mouse::Interaction::None
        }
    }
}
