//! A whole-number text field between a minus and a plus button.

use iced::advanced::layout::{Layout, Limits};
use iced::advanced::renderer;
use iced::advanced::widget::{Meta, Operation, Tree};
use iced::advanced::{Shell, Widget, overlay};
use iced::widget::{TextInput, Widget as _};
use iced::{Element, Event, Length, Rectangle, Renderer, Size, Theme, Vector, mouse};

use super::button::Button;
use crate::draft::{NumberEvent, NumberField};
use crate::metrics::{FIELD_PADDING, NUMBER_FIELD_WIDTH, STEP_BUTTON_WIDTH, STEPPER_SPACING};

const INPUT_WIDTH: f32 = NUMBER_FIELD_WIDTH - 2. * (STEP_BUTTON_WIDTH + STEPPER_SPACING);
const WIDTHS: [f32; 3] = [STEP_BUTTON_WIDTH, INPUT_WIDTH, STEP_BUTTON_WIDTH];

/// A step button is disabled while the typed number is at or past that end of the field's range.
pub struct NumberInput<'a, M> {
    parts: [Element<'a, M>; 3],
}

impl<'a, M: Clone + 'a> NumberInput<'a, M> {
    pub fn new(field: &'a NumberField, on_event: impl Fn(NumberEvent) -> M + 'a) -> Self {
        let decrease = Button::new("\u{2212}")
            .width(STEP_BUTTON_WIDTH)
            .on_press_maybe(
                field
                    .can_decrease()
                    .then(|| on_event(NumberEvent::Step(-1))),
            );
        let increase = Button::new("+")
            .width(STEP_BUTTON_WIDTH)
            .on_press_maybe(field.can_increase().then(|| on_event(NumberEvent::Step(1))));
        let input = TextInput::new("", field.text())
            .id(field.id().clone())
            .padding(FIELD_PADDING)
            .on_submit(on_event(NumberEvent::Submit))
            .on_input(move |text| on_event(NumberEvent::Input(text)));
        Self {
            parts: [decrease.boxed(), input.boxed(), increase.boxed()],
        }
    }
}

impl<M> Meta for NumberInput<'_, M> {}

impl<M> Widget<M, Theme, Renderer> for NumberInput<'_, M> {
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fixed(NUMBER_FIELD_WIDTH), Length::Fit)
    }

    fn diff(&mut self, tree: &mut Tree) {
        tree.children.resize_with(self.parts.len(), Tree::empty);
        for (tree, part) in tree.children.iter_mut().zip(&mut self.parts) {
            tree.diff(part);
        }
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &Limits) {
        let parts = self.parts.iter_mut().zip(&mut tree.children).zip(WIDTHS);
        for ((part, tree), width) in parts {
            part.layout(tree, renderer, &limits.loose().width(width));
        }
        let height = tree
            .children
            .iter()
            .fold(0., |height: f32, part| height.max(part.size.height));
        let mut x = 0.;
        for (part, width) in tree.children.iter_mut().zip(WIDTHS) {
            part.translation = Vector::new(x, (height - part.size.height) / 2.);
            x += width + STEPPER_SPACING;
        }
        tree.size = Size::new(NUMBER_FIELD_WIDTH, height);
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
            let children = layout.iter_mut(&mut tree.children);
            for (part, (layout, tree)) in self.parts.iter_mut().zip(children) {
                part.operate(tree, layout, viewport, renderer, operation);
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
        let children = layout.iter_mut(&mut tree.children);
        for (part, (layout, tree)) in self.parts.iter_mut().zip(children) {
            part.update(tree, event, layout, cursor, renderer, shell, viewport);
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
        for (part, (layout, tree)) in self.parts.iter().zip(layout.iter(&tree.children)) {
            part.draw(tree, renderer, theme, defaults, layout, cursor, viewport);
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
        self.parts
            .iter()
            .zip(layout.iter(&tree.children))
            .map(|(part, (layout, tree))| {
                part.mouse_interaction(tree, layout, cursor, viewport, renderer)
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
        self.parts
            .iter_mut()
            .zip(layout.iter_mut(&mut tree.children))
            .flat_map(|(part, (layout, tree))| {
                part.overlay(tree, layout, renderer, viewport, translation, window)
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use iced::keyboard::key::Named;
    use iced_test::Simulator;

    use super::*;
    use crate::window::app_settings;

    #[test]
    fn each_part_publishes_its_own_event_and_a_bound_disables_its_step() {
        let mut field = NumberField::new(31, 3..=32);
        let events = |field: &NumberField| {
            let input = NumberInput::new(field, |event| event);
            let mut ui = Simulator::with_settings(app_settings(), input);
            ui.click("\u{2212}").expect("the minus button lays out");
            ui.click("+").expect("the plus button lays out");
            ui.click(field.id().clone()).expect("the input lays out");
            ui.typewrite("7");
            ui.tap_key(Named::Enter);
            ui.into_messages().collect::<Vec<_>>()
        };
        assert_eq!(
            events(&field),
            [
                NumberEvent::Step(-1),
                NumberEvent::Step(1),
                NumberEvent::Input("317".into()),
                NumberEvent::Submit,
            ]
        );
        field.update(NumberEvent::Step(1));
        assert_eq!(
            events(&field),
            [
                NumberEvent::Step(-1),
                NumberEvent::Input("327".into()),
                NumberEvent::Submit,
            ],
            "at the top of the range the plus button publishes nothing"
        );
    }
}
