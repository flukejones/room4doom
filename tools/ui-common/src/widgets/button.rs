//! A press target holding an icon, a label or both.

use iced::advanced::layout::{Layout, Limits};
use iced::advanced::renderer::{self, Quad};
use iced::advanced::widget::{Meta, Operation, Tree, tree};
use iced::advanced::{Renderer as _, Shell, Widget};
use iced::widget::Text;
use iced::widget::button::{self, Status, Style};
use iced::widget::text::IntoFragment;
use iced::{
    Background, Color, Event, Length, Padding, Rectangle, Renderer, Size, Theme, Vector, mouse,
    touch, window,
};

use super::glyph::{Glyph, Icon};
use crate::metrics::{CONTROL_HEIGHT, CONTROL_PADDING, ICON_SPACING};

/// Disabled until it has an `on_press` message.
pub struct Button<'a, M> {
    icon: Option<Glyph>,
    label: Option<Text<'a>>,
    style: fn(&Theme, Status) -> Style,
    width: Length,
    on_press: Option<M>,
    status: Option<Status>,
}

#[derive(Default)]
struct State {
    pressed: bool,
}

impl<'a, M> Button<'a, M> {
    pub fn new(label: impl IntoFragment<'a>) -> Self {
        Self {
            icon: None,
            label: Some(Text::new(label)),
            style: button::secondary,
            width: Length::Fit,
            on_press: None,
            status: None,
        }
    }

    /// Borderless until `selected`, then filled in the primary colour.
    pub fn tool(label: impl IntoFragment<'a>, selected: bool) -> Self {
        Self {
            style: if selected {
                button::primary
            } else {
                button::text
            },
            ..Self::new(label)
        }
    }

    /// A borderless icon in the secondary text colour.
    pub fn glyph(icon: Icon) -> Self {
        Self {
            icon: Some(Glyph::new(icon).secondary()),
            label: None,
            style: button::text,
            width: Length::Fit,
            on_press: None,
            status: None,
        }
    }

    /// Lead the label with `icon`.
    #[must_use]
    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(Glyph::new(icon));
        self
    }

    #[must_use]
    pub fn primary(mut self) -> Self {
        self.style = button::primary;
        self
    }

    /// The content centres in a button wider than it.
    #[must_use]
    pub fn width(mut self, width: impl Into<Length>) -> Self {
        self.width = width.into();
        self
    }

    #[must_use]
    pub fn on_press(mut self, message: M) -> Self {
        self.on_press = Some(message);
        self
    }

    #[must_use]
    pub fn on_press_maybe(mut self, message: Option<M>) -> Self {
        self.on_press = message;
        self
    }
}

impl<M> Meta for Button<'_, M> {}

impl<M: Clone> Widget<M, Theme, Renderer> for Button<'_, M> {
    fn size(&self) -> Size<Length> {
        Size::new(self.width, Length::Fixed(CONTROL_HEIGHT))
    }

    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn diff(&mut self, tree: &mut Tree) {
        tree.children.resize_with(2, Tree::empty);
        tree.children[0].diff::<M, Theme, Renderer>(&mut self.icon);
        tree.children[1].diff::<M, Theme, Renderer>(&mut self.label);
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &Limits) {
        let padding = Padding::from(CONTROL_PADDING);
        let limits = limits.width(self.width).height(CONTROL_HEIGHT);
        let inner = limits.shrink(padding).loose();
        let (icon, label) = tree.children.split_at_mut(1);
        let (icon, label) = (&mut icon[0], &mut label[0]);
        Widget::<M, Theme, Renderer>::layout(&mut self.icon, icon, renderer, &inner);
        let gap = if self.icon.is_some() && self.label.is_some() {
            ICON_SPACING
        } else {
            0.
        };
        let lead = icon.size.width + gap;
        Widget::<M, Theme, Renderer>::layout(
            &mut self.label,
            label,
            renderer,
            &inner.shrink(Size::new(lead, 0.)),
        );
        let content = Size::new(
            lead + label.size.width,
            icon.size.height.max(label.size.height),
        );
        let size = limits.resolve(self.width, CONTROL_HEIGHT, content.expand(padding));
        let left = ((size.width - content.width) / 2.).max(padding.left);
        icon.translation = Vector::new(left, (size.height - icon.size.height) / 2.);
        label.translation = Vector::new(left + lead, (size.height - label.size.height) / 2.);
        tree.size = size;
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
            let mut children = layout.iter_mut(&mut tree.children);
            if let Some((layout, tree)) = children.next() {
                Widget::<M, Theme, Renderer>::operate(
                    &mut self.icon,
                    tree,
                    layout,
                    viewport,
                    renderer,
                    operation,
                );
            }
            if let Some((layout, tree)) = children.next() {
                Widget::<M, Theme, Renderer>::operate(
                    &mut self.label,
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
        let status = if self.on_press.is_none() {
            Status::Disabled
        } else if !over {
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
        let style = (self.style)(theme, self.status.unwrap_or(Status::Disabled));
        if style.background.is_some() || style.border.width > 0. {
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
                &self.icon, tree, renderer, theme, &defaults, layout, cursor, viewport,
            );
        }
        if let Some((layout, tree)) = children.next() {
            Widget::<M, Theme, Renderer>::draw(
                &self.label,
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

#[cfg(test)]
mod tests {
    use iced::widget::{Row, Widget as _};
    use iced_test::Simulator;

    use super::*;
    use crate::window::app_settings;

    #[derive(Clone, Debug, PartialEq)]
    enum Msg {
        Apply,
    }

    #[test]
    fn only_a_button_with_a_message_publishes_on_click() {
        let row = Row::with_children([
            Button::new("Apply").on_press(Msg::Apply).boxed(),
            Button::new("Idle").boxed(),
        ]);
        let mut ui = Simulator::with_size(app_settings(), (300., 100.), row);
        ui.click("Idle").expect("the idle button lays out");
        ui.click("Apply").expect("the apply button lays out");
        assert_eq!(ui.into_messages().collect::<Vec<_>>(), [Msg::Apply]);
    }
}
