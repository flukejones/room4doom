//! A padded box that sets its content apart.

use std::slice;

use iced::advanced::layout::{self, Layout, Limits};
use iced::advanced::renderer::{self, Quad};
use iced::advanced::widget::{Meta, Operation, Tree};
use iced::advanced::{Renderer as _, Shell, Widget, overlay};
use iced::widget::container::{self, Style};
use iced::{
    Background, Color, Element, Event, Length, Rectangle, Renderer, Size, Theme, Vector, mouse,
};

use crate::metrics::{FRAMED_INSET, GAP};

pub struct Panel<'a, M> {
    content: Element<'a, M>,
    style: fn(&Theme) -> Style,
    padding: f32,
    width: Length,
    height: Length,
}

impl<'a, M> Panel<'a, M> {
    /// A bordered pane.
    pub fn new(content: Element<'a, M>) -> Self {
        Self {
            content,
            style: container::bordered_box,
            padding: GAP,
            width: Length::Fit,
            height: Length::Fit,
        }
    }

    /// A raised surface that floats over other content.
    pub fn card(content: Element<'a, M>) -> Self {
        Self {
            style: container::rounded_box,
            ..Self::new(content)
        }
    }

    /// A thin border around controls that belong together.
    pub fn group(content: Element<'a, M>) -> Self {
        Self {
            padding: FRAMED_INSET,
            ..Self::new(content)
        }
    }

    #[must_use]
    pub fn width(mut self, width: impl Into<Length>) -> Self {
        self.width = width.into();
        self
    }

    #[must_use]
    pub fn height(mut self, height: impl Into<Length>) -> Self {
        self.height = height.into();
        self
    }
}

impl<M> Meta for Panel<'_, M> {}

impl<M> Widget<M, Theme, Renderer> for Panel<'_, M> {
    fn size(&self) -> Size<Length> {
        Size::new(self.width, self.height)
    }

    fn diff(&mut self, tree: &mut Tree) {
        tree.diff_children(slice::from_mut(&mut self.content));
        let size = self.content.size();
        self.width = self.width.stack(size.width);
        self.height = self.height.stack(size.height);
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &Limits) {
        layout::padded(
            tree,
            limits,
            self.width,
            self.height,
            self.padding,
            |tree, limits| {
                self.content.layout(tree, renderer, limits);
                tree.size
            },
        );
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
            if let Some((layout, tree)) = layout.iter_mut(&mut tree.children).next() {
                self.content
                    .operate(tree, layout, viewport, renderer, operation);
            }
        });
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        shell: &mut Shell<'_, M>,
        viewport: &Rectangle,
    ) {
        if let Some((layout, tree)) = layout.iter_mut(&mut tree.children).next() {
            self.content
                .update(tree, event, layout, cursor, renderer, shell, viewport);
        }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        defaults: &renderer::Style,
        layout: Layout,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let style = (self.style)(theme);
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
        let defaults = renderer::Style {
            text_color: style.text_color.unwrap_or(defaults.text_color),
        };
        if let Some((layout, tree)) = layout.iter(&tree.children).next() {
            self.content
                .draw(tree, renderer, theme, &defaults, layout, cursor, viewport);
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        layout
            .iter(&tree.children)
            .next()
            .map_or(mouse::Interaction::None, |(layout, tree)| {
                self.content
                    .mouse_interaction(tree, layout, cursor, viewport, renderer)
            })
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
        window: Size,
    ) -> Vec<overlay::Element<'b, M, Theme, Renderer>> {
        match layout.iter_mut(&mut tree.children).next() {
            Some((layout, tree)) => {
                self.content
                    .overlay(tree, layout, renderer, viewport, translation, window)
            }
            None => Vec::new(),
        }
    }
}
