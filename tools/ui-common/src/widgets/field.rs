//! A form row: a name in a fixed column, then its control.

use iced::advanced::layout::{Layout, Limits};
use iced::advanced::renderer;
use iced::advanced::widget::{Meta, Operation, Tree};
use iced::advanced::{Shell, Widget, overlay};
use iced::widget::Text;
use iced::widget::text::IntoFragment;
use iced::{Element, Event, Length, Rectangle, Renderer, Size, Theme, Vector, mouse};

use crate::metrics::{GAP, LABEL_WIDTH, ROW_MIN};

pub struct Field<'a, M> {
    name: Text<'a>,
    control: Element<'a, M>,
}

impl<'a, M> Field<'a, M> {
    pub fn new(name: impl IntoFragment<'a>, control: Element<'a, M>) -> Self {
        Self {
            name: Text::new(name).width(LABEL_WIDTH),
            control,
        }
    }
}

impl<M> Meta for Field<'_, M> {}

impl<M> Widget<M, Theme, Renderer> for Field<'_, M> {
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fit)
    }

    fn diff(&mut self, tree: &mut Tree) {
        tree.children.resize_with(2, Tree::empty);
        tree.children[0].diff::<M, Theme, Renderer>(&mut self.name);
        tree.children[1].diff(&mut self.control);
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &Limits) {
        let inner = limits.loose();
        let (name, control) = tree.children.split_at_mut(1);
        let (name, control) = (&mut name[0], &mut control[0]);
        Widget::<M, Theme, Renderer>::layout(&mut self.name, name, renderer, &inner);
        let lead = LABEL_WIDTH + GAP;
        self.control
            .layout(control, renderer, &inner.shrink(Size::new(lead, 0.)));
        let height = ROW_MIN.max(name.size.height).max(control.size.height);
        name.translation = Vector::new(0., (height - name.size.height) / 2.);
        control.translation = Vector::new(lead, (height - control.size.height) / 2.);
        tree.size = limits.resolve(
            Length::Fill,
            Length::Fit,
            Size::new(lead + control.size.width, height),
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
            let mut children = layout.iter_mut(&mut tree.children);
            if let Some((layout, tree)) = children.next() {
                Widget::<M, Theme, Renderer>::operate(
                    &mut self.name,
                    tree,
                    layout,
                    viewport,
                    renderer,
                    operation,
                );
            }
            if let Some((layout, tree)) = children.next() {
                self.control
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
        if let Some((layout, tree)) = layout.iter_mut(&mut tree.children).nth(1) {
            self.control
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
        let mut children = layout.iter(&tree.children);
        if let Some((layout, tree)) = children.next() {
            Widget::<M, Theme, Renderer>::draw(
                &self.name, tree, renderer, theme, defaults, layout, cursor, viewport,
            );
        }
        if let Some((layout, tree)) = children.next() {
            self.control
                .draw(tree, renderer, theme, defaults, layout, cursor, viewport);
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
            .nth(1)
            .map_or(mouse::Interaction::None, |(layout, tree)| {
                self.control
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
        match layout.iter_mut(&mut tree.children).nth(1) {
            Some((layout, tree)) => {
                self.control
                    .overlay(tree, layout, renderer, viewport, translation, window)
            }
            None => Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use iced::widget::{Text, Widget as _};
    use iced_test::Simulator;

    use super::*;
    use crate::window::app_settings;

    #[test]
    fn the_control_sits_right_of_the_name_column_on_one_centre_line() {
        let control: Element<'_, ()> = Text::new("value").boxed();
        let field = Field::new("Name", control);
        let mut ui = Simulator::with_size(app_settings(), (400., 100.), field);
        let name = ui.find("Name").expect("the name lays out").bounds();
        let value = ui.find("value").expect("the control lays out").bounds();
        assert!(
            (value.x - name.x - 140.).abs() < 0.5,
            "the control starts a 128 px column and a 12 px gap in: {name:?} {value:?}"
        );
        assert!(
            (name.center_y() - value.center_y()).abs() < 0.5,
            "both centre on the row: {name:?} {value:?}"
        );
        assert!(
            (name.center_y() - 12.).abs() < 0.5,
            "the row is 24 px tall: {name:?}"
        );
    }
}
