//! A drag handle that resizes the pane beside it.

use iced::widget::canvas::{self, Canvas, Frame, Geometry};
use iced::widget::{Widget as _, rule};
use iced::{Element, Event, Length, Point, Rectangle, Renderer, Theme, mouse};

use crate::metrics::SPLITTER_WIDTH;

/// The side of the handle the resized pane sits on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pane {
    Before,
    After,
}

/// Drags publish the pane width that keeps the handle under the pointer.
struct Splitter<F, M> {
    width: f32,
    pane: Pane,
    on_resize: F,
    on_release: Option<M>,
}

/// Pointer x and pane width when the drag began.
#[derive(Default)]
struct State {
    start: Option<(f32, f32)>,
}

pub fn splitter<'a, M: Clone + 'a>(
    width: f32,
    pane: Pane,
    on_resize: impl Fn(f32) -> M + 'a,
    on_release: Option<M>,
) -> Element<'a, M> {
    Canvas::new(Splitter {
        width,
        pane,
        on_resize,
        on_release,
    })
    .width(SPLITTER_WIDTH)
    .height(Length::Fill)
    .boxed()
}

impl<F: Fn(f32) -> M, M: Clone> canvas::Program<M, Theme, Renderer> for Splitter<F, M> {
    type State = State;

    fn update(
        &self,
        state: &mut State,
        event: &Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<canvas::Action<M>> {
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let at = cursor.position_over(bounds)?;
                state.start = Some((at.x, self.width));
                Some(canvas::Action::capture())
            }
            Event::Mouse(mouse::Event::CursorMoved {
                position,
            }) => {
                let (x, width) = state.start?;
                let moved = position.x - x;
                let resized = match self.pane {
                    Pane::Before => width + moved,
                    Pane::After => width - moved,
                };
                Some(canvas::Action::publish((self.on_resize)(resized)).and_capture())
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                state.start.take()?;
                Some(
                    self.on_release
                        .clone()
                        .map_or_else(canvas::Action::capture, |released| {
                            canvas::Action::publish(released).and_capture()
                        }),
                )
            }
            _ => None,
        }
    }

    fn draw(
        &self,
        _: &State,
        renderer: &Renderer,
        theme: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        frame.fill_rectangle(Point::ORIGIN, bounds.size(), rule::default(theme).color);
        vec![frame.into_geometry()]
    }

    fn mouse_interaction(
        &self,
        state: &State,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> mouse::Interaction {
        if state.start.is_some() || cursor.is_over(bounds) {
            mouse::Interaction::ResizingHorizontally
        } else {
            mouse::Interaction::None
        }
    }
}
