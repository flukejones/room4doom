//! Overlays floating over a widget: dropdowns, context menus and anchored panels share placement and outside-press handling.

use iced::advanced::layout::{Layout, Limits};
use iced::advanced::overlay::{self, Overlay};
use iced::advanced::renderer;
use iced::advanced::widget::{Meta, Operation, Tree};
use iced::advanced::{Renderer as _, Shell, Widget};
use iced::widget::Widget as _;
use iced::{Element, Event, Length, Point, Rectangle, Renderer, Size, Theme, Vector, mouse, touch};

use crate::menu::MenuEntry;
use crate::menu::list::menu_list;

/// Where an anchored overlay sits over the widget it floats on.
#[derive(Clone, Copy, Debug)]
pub enum Anchor {
    /// Top-left corner at this point, relative to the widget's top-left.
    At(Point),
    /// Top-right corner, inset this far from the widget's top-right.
    TopRight(f32),
}

#[derive(Clone, Copy)]
enum Kind {
    Dropdown,
    Anchored(Anchor),
}

#[derive(Clone, Copy)]
enum Outside {
    // Presses dismiss and still reach the widgets beneath, so a menu bar can switch titles.
    Dropdown { trigger: Rectangle },
    Modal,
}

struct Host<'a, M> {
    content: Element<'a, M>,
    popup: Option<(Kind, Element<'a, M>)>,
    on_dismiss: M,
}

/// Content laid out at a window position and drawn on its own layer; overlays wrap it with their event policy.
pub(crate) struct Placed<'b, W> {
    content: W,
    tree: &'b mut Tree,
    layout: Layout,
    viewport: Rectangle,
}

struct Popup<'a, 'b, M> {
    placed: Placed<'b, &'b mut Element<'a, M>>,
    outside: Outside,
    on_dismiss: M,
}

pub fn dropdown<'a, A: Clone + 'a, M: Clone + 'a>(
    trigger: impl Into<Element<'a, M>>,
    open: bool,
    entries: &'a [MenuEntry<A>],
    on_select: impl Fn(A) -> M + 'a,
    on_dismiss: M,
) -> Element<'a, M> {
    let popup = open.then(|| {
        (
            Kind::Dropdown,
            menu_list(entries, on_select, on_dismiss.clone()),
        )
    });
    Host {
        content: trigger.into(),
        popup,
        on_dismiss,
    }
    .boxed()
}

pub fn context_menu<'a, A: Clone + 'a, M: Clone + 'a>(
    content: impl Into<Element<'a, M>>,
    at: Option<Point>,
    entries: &'a [MenuEntry<A>],
    on_select: impl Fn(A) -> M + 'a,
    on_dismiss: M,
) -> Element<'a, M> {
    let popup = at.map(|at| {
        (
            Kind::Anchored(Anchor::At(at)),
            menu_list(entries, on_select, on_dismiss.clone()),
        )
    });
    Host {
        content: content.into(),
        popup,
        on_dismiss,
    }
    .boxed()
}

/// `content` with `popup` floating at `anchor`; a mouse or touch press outside the popup publishes `on_dismiss` and reaches nothing else.
pub fn anchored<'a, M: Clone + 'a>(
    content: impl Into<Element<'a, M>>,
    popup: Option<Element<'a, M>>,
    anchor: Anchor,
    on_dismiss: M,
) -> Element<'a, M> {
    Host {
        content: content.into(),
        popup: popup.map(|popup| (Kind::Anchored(anchor), popup)),
        on_dismiss,
    }
    .boxed()
}

impl<M> Meta for Host<'_, M> {}

impl<M: Clone> Widget<M, Theme, Renderer> for Host<'_, M> {
    fn size(&self) -> Size<Length> {
        self.content.size()
    }

    fn diff(&mut self, tree: &mut Tree) {
        let mut popup = self.popup.as_mut().map(|(_, popup)| popup);
        if tree.children.len() != 2 {
            tree.children = vec![Tree::new(&self.content), Tree::new(&popup)];
        }
        tree.children[0].diff(&mut self.content);
        tree.children[1].diff(&mut popup);
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &Limits) {
        self.content.layout(&mut tree.children[0], renderer, limits);
        if let Some((_, popup)) = &mut self.popup {
            popup.layout(
                &mut tree.children[1],
                renderer,
                &Limits::new(Size::ZERO, Size::INFINITE),
            );
        }
        tree.size = tree.children[0].size;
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
        self.content.draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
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
        self.content
            .operate(&mut tree.children[0], layout, viewport, renderer, operation);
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
        self.content.update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            shell,
            viewport,
        );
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
            .mouse_interaction(&tree.children[0], layout, cursor, viewport, renderer)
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
        let [content_tree, popup_tree] = tree.children.as_mut_slice() else {
            return Vec::new();
        };
        let mut overlays = self.content.overlay(
            content_tree,
            layout,
            renderer,
            viewport,
            translation,
            window,
        );
        if let Some((kind, popup)) = &mut self.popup {
            let bounds = layout.bounds() + translation;
            let size = popup_tree.size;
            let (origin, outside) = match *kind {
                Kind::Dropdown => (
                    Point::new(bounds.x, bounds.y + bounds.height),
                    Outside::Dropdown {
                        trigger: bounds,
                    },
                ),
                Kind::Anchored(Anchor::At(at)) => {
                    (Point::new(bounds.x + at.x, bounds.y + at.y), Outside::Modal)
                }
                Kind::Anchored(Anchor::TopRight(inset)) => (
                    Point::new(
                        bounds.x + bounds.width - inset - size.width,
                        bounds.y + inset,
                    ),
                    Outside::Modal,
                ),
            };
            let position = Point::new(
                origin.x.min(window.width - size.width).max(0.),
                origin.y.min(window.height - size.height).max(0.),
            );
            overlays.push(overlay::Element::new(Box::new(Popup {
                placed: Placed::new(popup, popup_tree, position, window),
                outside,
                on_dismiss: self.on_dismiss.clone(),
            })));
        }
        overlays
    }
}

impl<M: Clone> Overlay<M, Theme, Renderer> for Popup<'_, '_, M> {
    fn draw(
        &self,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        cursor: mouse::Cursor,
    ) {
        self.placed.draw(renderer, theme, style, cursor);
    }

    fn operate(&mut self, renderer: &Renderer, operation: &mut dyn Operation) {
        self.placed.operate(renderer, operation);
    }

    fn update(
        &mut self,
        event: &Event,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        shell: &mut Shell<'_, M>,
    ) {
        // A finger press carries its own position; the mouse cursor may lag behind it.
        let (press, cursor) = match event {
            Event::Mouse(mouse::Event::ButtonPressed(_)) => (true, cursor),
            Event::Touch(touch::Event::FingerPressed {
                position,
                ..
            }) => (true, mouse::Cursor::Available(*position)),
            _ => (false, cursor),
        };
        if press && !cursor.is_over(self.placed.bounds()) {
            match self.outside {
                // The trigger handles its own press, so clicking it again closes the menu.
                Outside::Dropdown {
                    trigger,
                } if cursor.is_over(trigger) => {}
                Outside::Dropdown {
                    ..
                } => shell.publish(self.on_dismiss.clone()),
                Outside::Modal => {
                    shell.publish(self.on_dismiss.clone());
                    shell.capture_event();
                }
            }
            return;
        }
        self.placed.forward(event, cursor, renderer, shell);
        if press {
            shell.capture_event();
        }
    }

    fn mouse_interaction(&self, cursor: mouse::Cursor, renderer: &Renderer) -> mouse::Interaction {
        if !cursor.is_over(self.placed.bounds()) {
            // Idle levitates the cursor for the content beneath a modal popup.
            return match self.outside {
                Outside::Dropdown {
                    ..
                } => mouse::Interaction::None,
                Outside::Modal => mouse::Interaction::Idle,
            };
        }
        self.placed.interaction(cursor, renderer)
    }

    fn overlay<'c>(
        &'c mut self,
        renderer: &Renderer,
    ) -> Vec<overlay::Element<'c, M, Theme, Renderer>> {
        self.placed.overlay(renderer)
    }

    fn index(&self) -> f32 {
        2.
    }
}

impl<'b, W> Placed<'b, W> {
    /// `tree` is already laid out: its size is the content's.
    pub(crate) fn new(content: W, tree: &'b mut Tree, position: Point, window: Size) -> Self {
        let layout = Layout::new(tree.size).move_to(position);
        Self {
            content,
            tree,
            layout,
            viewport: Rectangle::with_size(window),
        }
    }

    pub(crate) fn bounds(&self) -> Rectangle {
        self.layout.bounds()
    }

    pub(crate) fn draw<M>(
        &self,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        cursor: mouse::Cursor,
    ) where
        W: Widget<M, Theme, Renderer>,
    {
        renderer.with_layer(self.viewport, |renderer| {
            self.content.draw(
                self.tree,
                renderer,
                theme,
                style,
                self.layout,
                cursor,
                &self.viewport,
            );
        });
    }

    pub(crate) fn operate<M>(&mut self, renderer: &Renderer, operation: &mut dyn Operation)
    where
        W: Widget<M, Theme, Renderer>,
    {
        self.content
            .operate(self.tree, self.layout, &self.viewport, renderer, operation);
    }

    pub(crate) fn forward<M>(
        &mut self,
        event: &Event,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        shell: &mut Shell<'_, M>,
    ) where
        W: Widget<M, Theme, Renderer>,
    {
        self.content.update(
            self.tree,
            event,
            self.layout,
            cursor,
            renderer,
            shell,
            &self.viewport,
        );
    }

    pub(crate) fn interaction<M>(
        &self,
        cursor: mouse::Cursor,
        renderer: &Renderer,
    ) -> mouse::Interaction
    where
        W: Widget<M, Theme, Renderer>,
    {
        match self.content.mouse_interaction(
            self.tree,
            self.layout,
            cursor,
            &self.viewport,
            renderer,
        ) {
            mouse::Interaction::None => mouse::Interaction::Idle,
            interaction => interaction,
        }
    }

    pub(crate) fn overlay<'c, M>(
        &'c mut self,
        renderer: &Renderer,
    ) -> Vec<overlay::Element<'c, M, Theme, Renderer>>
    where
        W: Widget<M, Theme, Renderer>,
    {
        self.content.overlay(
            self.tree,
            self.layout,
            renderer,
            &self.viewport,
            Vector::ZERO,
            self.viewport.size(),
        )
    }
}

#[cfg(test)]
mod tests {
    use iced::event;
    use iced::keyboard::key::{Named, NativeCode, Physical};
    use iced::keyboard::{self, Key, Modifiers};
    use iced::widget::{Column, Container};
    use iced_test::simulator;

    use super::*;
    use crate::menu::MenuRow;
    use crate::widgets::button;

    #[derive(Clone, Debug, PartialEq)]
    enum Msg {
        Select(usize),
        Dismiss,
        Behind,
        Toggle,
    }

    fn entries() -> [MenuEntry<usize>; 1] {
        [MenuEntry::Item(MenuRow::new("One", 1))]
    }

    // Fills its space so a click there lands on it unless a menu stops it.
    fn behind<'a>() -> Element<'a, Msg> {
        button("Behind")
            .on_press(Msg::Behind)
            .width(Length::Fill)
            .height(Length::Fill)
            .boxed()
    }

    fn context(entries: &[MenuEntry<usize>]) -> Element<'_, Msg> {
        context_menu(
            behind(),
            Some(Point::new(10., 10.)),
            entries,
            Msg::Select,
            Msg::Dismiss,
        )
    }

    // The padding around the button is panel but no control.
    fn panel<'a>() -> Element<'a, Msg> {
        Container::new(button("Inside").on_press(Msg::Toggle))
            .padding(40)
            .width(200)
            .height(100)
            .boxed()
    }

    fn left_press() -> [Event; 1] {
        [Event::Mouse(mouse::Event::ButtonPressed(
            mouse::Button::Left,
        ))]
    }

    #[test]
    fn anchored_popup_keeps_its_presses_and_dismisses_outside_ones() {
        let popup = anchored(behind(), Some(panel()), Anchor::TopRight(16.), Msg::Dismiss);
        let mut ui = simulator(popup);
        // The default 1024x768 window puts the panel at x 808..1008, y 16..116.
        ui.point_at(Point::new(812., 20.));
        assert_eq!(ui.simulate(left_press()), [event::Status::Captured]);
        let outside = Point::new(600., 600.);
        ui.point_at(outside);
        assert_eq!(ui.simulate(left_press()), [event::Status::Captured]);
        let finger = Event::Touch(touch::Event::FingerPressed {
            id: touch::Finger(0),
            position: outside,
        });
        assert_eq!(ui.simulate([finger]), [event::Status::Captured]);
        assert_eq!(
            ui.into_messages().collect::<Vec<_>>(),
            [Msg::Dismiss, Msg::Dismiss]
        );
    }

    #[test]
    fn open_context_menu_blocks_background_clicks() {
        let entries = entries();
        let mut ui = simulator(context(&entries));
        ui.point_at(Point::new(600., 600.));
        assert_eq!(ui.simulate(left_press()), [event::Status::Captured]);
        assert_eq!(ui.into_messages().collect::<Vec<_>>(), [Msg::Dismiss]);
    }

    #[test]
    fn open_context_menu_captures_keys_except_command_chords() {
        let entries = entries();
        let mut ui = simulator(context(&entries));
        assert_eq!(
            ui.tap_key(Key::Named(Named::Delete)),
            event::Status::Captured
        );
        let save = Event::Keyboard(keyboard::Event::KeyPressed {
            key: Key::Character("s".into()),
            modified_key: Key::Character("s".into()),
            physical_key: Physical::Unidentified(NativeCode::Unidentified),
            location: keyboard::Location::Standard,
            modifiers: Modifiers::COMMAND,
            text: None,
            repeat: false,
        });
        assert_eq!(ui.simulate([save]), [event::Status::Ignored]);
        assert_eq!(ui.into_messages().collect::<Vec<_>>(), Vec::<Msg>::new());
    }

    #[test]
    fn dropdown_dismisses_on_outside_press_and_lets_it_through() {
        let entries = entries();
        let menu = dropdown(
            button("Menu").boxed(),
            true,
            &entries,
            Msg::Select,
            Msg::Dismiss,
        );
        let mut ui = simulator(
            Column::with_children([menu, behind()])
                .width(Length::Fill)
                .height(Length::Fill),
        );
        ui.point_at(Point::new(600., 600.));
        ui.simulate(simulator::click());
        assert_eq!(
            ui.into_messages().collect::<Vec<_>>(),
            [Msg::Dismiss, Msg::Behind]
        );
    }

    #[test]
    fn clicking_an_open_dropdown_trigger_only_reaches_the_trigger() {
        let entries = entries();
        let trigger = button("Menu")
            .on_press(Msg::Toggle)
            .width(Length::Fill)
            .boxed();
        let mut ui = simulator(dropdown(trigger, true, &entries, Msg::Select, Msg::Dismiss));
        ui.point_at(Point::new(500., 10.));
        ui.simulate(simulator::click());
        assert_eq!(ui.into_messages().collect::<Vec<_>>(), [Msg::Toggle]);
    }
}
