//! A container that offers keyboard events to a router before its content sees them.

use iced::advanced::layout::{Layout, Limits};
use iced::advanced::overlay;
use iced::advanced::renderer;
use iced::advanced::widget::{Meta, Operation, Tree, tree};
use iced::advanced::{Shell, Widget};
use iced::widget::Widget as _;
use iced::{Element, Event, Length, Rectangle, Renderer, Size, Theme, Vector, keyboard, mouse};

type Route<'a, M> = Box<dyn Fn(&keyboard::Event) -> Option<M> + 'a>;

struct Intercept<'a, M> {
    content: Element<'a, M>,
    route: Route<'a, M>,
}

/// `route` sees each keyboard event first; an event it maps is published, captured and withheld.
pub fn intercept_keys<'a, M: 'a>(
    content: impl Into<Element<'a, M>>,
    route: impl Fn(&keyboard::Event) -> Option<M> + 'a,
) -> Element<'a, M> {
    Intercept {
        content: content.into(),
        route: Box::new(route),
    }
    .boxed()
}

impl<M> Meta for Intercept<'_, M> {}

// Shares the content's tree node, so ids, focus and widget state are those of the content.
impl<M> Widget<M, Theme, Renderer> for Intercept<'_, M> {
    fn size(&self) -> Size<Length> {
        self.content.size()
    }

    fn tag(&self) -> tree::Tag {
        self.content.tag()
    }

    fn state(&self) -> tree::State {
        self.content.state()
    }

    fn diff(&mut self, tree: &mut Tree) {
        self.content.diff(tree);
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &Limits) {
        self.content.layout(tree, renderer, limits);
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        self.content
            .draw(tree, renderer, theme, style, layout, cursor, viewport);
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout,
        viewport: &Rectangle,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        self.content
            .operate(tree, layout, viewport, renderer, operation);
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
        if let Event::Keyboard(key) = event
            && let Some(message) = (self.route)(key)
        {
            shell.publish(message);
            shell.capture_event();
            return;
        }
        self.content
            .update(tree, event, layout, cursor, renderer, shell, viewport);
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.content
            .mouse_interaction(tree, layout, cursor, viewport, renderer)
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
        self.content
            .overlay(tree, layout, renderer, viewport, translation, window)
    }
}

#[cfg(test)]
mod tests {
    use iced::event;
    use iced::keyboard::key::{NativeCode, Physical};
    use iced::keyboard::{Key, Location, Modifiers};
    use iced::widget;
    use iced_test::selector::Target;
    use iced_test::simulator;

    use super::*;
    use crate::widgets::text_field;

    const FIELD: widget::Id = widget::Id::new("intercepted-field");

    #[derive(Clone, Debug, PartialEq)]
    enum Msg {
        Input(String),
        Undo,
    }

    fn undo(event: &keyboard::Event) -> Option<Msg> {
        let keyboard::Event::KeyPressed {
            key,
            modifiers,
            ..
        } = event
        else {
            return None;
        };
        (matches!(key.as_ref(), Key::Character("z")) && modifiers.command()).then_some(Msg::Undo)
    }

    #[test]
    fn routed_chords_never_reach_the_focused_text_input() {
        let field = text_field(FIELD, "", "").on_input(Msg::Input);
        let mut ui = simulator(intercept_keys(field.boxed(), undo));
        ui.click(FIELD).expect("the field is on screen");
        ui.typewrite("ab");
        let chord = Event::Keyboard(keyboard::Event::KeyPressed {
            key: Key::Character("z".into()),
            modified_key: Key::Character("z".into()),
            physical_key: Physical::Unidentified(NativeCode::Unidentified),
            location: Location::Standard,
            modifiers: Modifiers::COMMAND,
            text: None,
            repeat: false,
        });

        assert_eq!(ui.simulate([chord]), [event::Status::Captured]);
        let Target::TextInput {
            content,
            ..
        } = ui.find(FIELD).expect("the field is on screen")
        else {
            panic!("the field is found as a text input");
        };
        assert_eq!(content, "ab", "the input's own undo did not run");
        assert_eq!(
            ui.into_messages().collect::<Vec<_>>(),
            [
                Msg::Input("a".to_owned()),
                Msg::Input("ab".to_owned()),
                Msg::Undo
            ]
        );
    }
}
