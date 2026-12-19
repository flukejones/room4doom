//! A titled stack of rows under a separator line.

use iced::advanced::layout::flex::{self, Axis};
use iced::advanced::layout::{Layout, Limits};
use iced::advanced::renderer::{self, Quad};
use iced::advanced::widget::{Meta, Operation, Tree, tree};
use iced::advanced::{Renderer as _, Shell, Widget, overlay};
use iced::widget::text::IntoFragment;
use iced::widget::{Text, rule};
use iced::{
    Alignment, Element, Event, Length, Padding, Rectangle, Renderer, Size, Theme, Vector, mouse,
};

use crate::metrics::{GAP, SEPARATOR_THICKNESS};

/// As tall as its rows need; it fills the height when a row does.
pub struct Section<'a, M> {
    title: Text<'a>,
    rows: Vec<Element<'a, M>>,
    height: Length,
}

impl<'a, M> Section<'a, M> {
    pub fn new(
        title: impl IntoFragment<'a>,
        rows: impl IntoIterator<Item = Element<'a, M>>,
    ) -> Self {
        Self {
            title: Text::new(title),
            rows: rows.into_iter().collect(),
            height: Length::Fit,
        }
    }
}

impl<M> Meta for Section<'_, M> {}

impl<M> Widget<M, Theme, Renderer> for Section<'_, M> {
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, self.height)
    }

    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<flex::Cache>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(flex::Cache::default())
    }

    fn diff(&mut self, tree: &mut Tree) {
        tree.children.resize_with(1 + self.rows.len(), Tree::empty);
        let (title, rows) = tree.children.split_at_mut(1);
        title[0].diff::<M, Theme, Renderer>(&mut self.title);
        for (tree, row) in rows.iter_mut().zip(&mut self.rows) {
            tree.diff(row);
            self.height = self.height.stack(row.size().height);
        }
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &Limits) {
        let limits = limits.width(Length::Fill).height(self.height);
        let Tree {
            state,
            children,
            ..
        } = tree;
        let (title, rows) = children.split_at_mut(1);
        let title = &mut title[0];
        Widget::<M, Theme, Renderer>::layout(&mut self.title, title, renderer, &limits.loose());
        title.translation = Vector::ZERO;
        let header = title.size.height + GAP + SEPARATOR_THICKNESS + GAP;
        let body = flex::resolve(
            Axis::Vertical,
            renderer,
            &limits.shrink(Size::new(0., header)),
            Length::Fill,
            self.height,
            Padding::ZERO,
            GAP,
            Alignment::Start,
            rows,
            &mut self.rows,
            state.downcast_mut::<flex::Cache>(),
        );
        for row in rows {
            row.translation.y += header;
        }
        tree.size = Size::new(body.width, header + body.height);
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
                    &mut self.title,
                    tree,
                    layout,
                    viewport,
                    renderer,
                    operation,
                );
            }
            for (row, (layout, tree)) in self.rows.iter_mut().zip(children) {
                row.operate(tree, layout, viewport, renderer, operation);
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
        let children = layout.iter_mut(&mut tree.children).skip(1);
        for (row, (layout, tree)) in self.rows.iter_mut().zip(children) {
            row.update(tree, event, layout, cursor, renderer, shell, viewport);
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
        let bounds = layout.bounds();
        let mut children = layout.iter(&tree.children);
        if let Some((layout, tree)) = children.next() {
            Widget::<M, Theme, Renderer>::draw(
                &self.title,
                tree,
                renderer,
                theme,
                defaults,
                layout,
                cursor,
                viewport,
            );
            renderer.fill_quad(
                Quad {
                    bounds: Rectangle {
                        y: layout.bounds().y + layout.bounds().height + GAP,
                        height: SEPARATOR_THICKNESS,
                        ..bounds
                    },
                    ..Quad::default()
                },
                rule::default(theme).color,
            );
        }
        for (row, (layout, tree)) in self.rows.iter().zip(children) {
            row.draw(tree, renderer, theme, defaults, layout, cursor, viewport);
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
        self.rows
            .iter()
            .zip(layout.iter(&tree.children).skip(1))
            .map(|(row, (layout, tree))| {
                row.mouse_interaction(tree, layout, cursor, viewport, renderer)
            })
            .max()
            .unwrap_or_default()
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
        self.rows
            .iter_mut()
            .zip(layout.iter_mut(&mut tree.children).skip(1))
            .flat_map(|(row, (layout, tree))| {
                row.overlay(tree, layout, renderer, viewport, translation, window)
            })
            .collect()
    }
}
