//! A full-width list row: optional expander and icon, a title that gives way, a value on the right.

use iced::advanced::layout::{Layout, Limits};
use iced::advanced::renderer::{self, Quad};
use iced::advanced::text::{Ellipsis, Wrapping};
use iced::advanced::widget::{Meta, Operation, Tree, tree};
use iced::advanced::{Renderer as _, Shell, Widget};
use iced::widget::Text;
use iced::widget::button::{self, Status};
use iced::widget::text::{self, IntoFragment};
use iced::{
    Background, Color, Event, Length, Rectangle, Renderer, Size, Theme, Vector, mouse, touch,
    window,
};

use super::glyph::{Glyph, Icon};
use crate::metrics::{CONTROL_PADDING, GAP, ICON_SIZE, ROW_MIN, TIGHT_GAP};

const INSET: f32 = CONTROL_PADDING[1];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Part {
    Row,
    Expander,
}

pub struct ListRow<'a, M> {
    indent: u16,
    /// Keep the expander's place, so a leaf's icon lines up with a directory's.
    slot: bool,
    chevron: Option<Glyph>,
    icon: Option<Glyph>,
    title: Text<'a>,
    value: Option<Text<'a>>,
    selected: bool,
    on_press: Option<M>,
    on_toggle: Option<M>,
    status: Option<Status>,
}

#[derive(Default)]
struct State {
    pressed: Option<Part>,
}

impl<'a, M> ListRow<'a, M> {
    pub fn new(title: impl IntoFragment<'a>) -> Self {
        Self {
            indent: 0,
            slot: false,
            chevron: None,
            icon: None,
            title: Text::new(title)
                .wrapping(Wrapping::None)
                .ellipsis(Ellipsis::End),
            value: None,
            selected: false,
            on_press: None,
            on_toggle: None,
            status: None,
        }
    }

    /// Shift the row's content right by `levels` steps of `GAP`.
    #[must_use]
    pub fn indent(mut self, levels: u16) -> Self {
        self.indent = levels;
        self
    }

    /// Lead with a chevron whose press publishes `on_toggle` instead of the row's message.
    #[must_use]
    pub fn expander(mut self, expanded: bool, on_toggle: M) -> Self {
        let icon = if expanded {
            Icon::ChevronDown
        } else {
            Icon::ChevronRight
        };
        self.slot = true;
        self.chevron = Some(Glyph::new(icon).secondary());
        self.on_toggle = Some(on_toggle);
        self
    }

    /// Leave an expander's width empty, for a row among expandable ones.
    #[must_use]
    pub fn leaf(mut self) -> Self {
        self.slot = true;
        self
    }

    #[must_use]
    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(Glyph::new(icon).secondary());
        self
    }

    /// Right-aligned text in the secondary colour; the title shortens before it does.
    #[must_use]
    pub fn value(mut self, value: impl IntoFragment<'a>) -> Self {
        self.value = Some(
            Text::new(value)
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

    fn lead(&self) -> f32 {
        INSET + f32::from(self.indent) * GAP
    }

    /// The expander's press target: its slot and half the gap either side, at full row height.
    fn expander_bounds(&self, bounds: Rectangle) -> Rectangle {
        Rectangle {
            x: bounds.x + self.lead() - TIGHT_GAP / 2.,
            width: ICON_SIZE + TIGHT_GAP,
            ..bounds
        }
    }

    fn message(&self, part: Part) -> Option<&M> {
        match part {
            Part::Row => self.on_press.as_ref(),
            Part::Expander => self.on_toggle.as_ref(),
        }
    }
}

impl<M> Meta for ListRow<'_, M> {}

impl<M: Clone> Widget<M, Theme, Renderer> for ListRow<'_, M> {
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fixed(ROW_MIN))
    }

    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn diff(&mut self, tree: &mut Tree) {
        tree.children.resize_with(4, Tree::empty);
        tree.children[0].diff::<M, Theme, Renderer>(&mut self.chevron);
        tree.children[1].diff::<M, Theme, Renderer>(&mut self.icon);
        tree.children[2].diff::<M, Theme, Renderer>(&mut self.title);
        tree.children[3].diff::<M, Theme, Renderer>(&mut self.value);
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &Limits) {
        let size = limits.resolve(Length::Fill, ROW_MIN, Size::ZERO);
        let centred = |height: f32| (size.height - height) / 2.;
        let [chevron, icon, title, value] = &mut tree.children[..] else {
            return;
        };
        let glyph = Limits::new(Size::ZERO, Size::new(ICON_SIZE, ROW_MIN));
        let mut left = self.lead();
        if self.slot {
            Widget::<M, Theme, Renderer>::layout(&mut self.chevron, chevron, renderer, &glyph);
            chevron.translation = Vector::new(left, centred(ICON_SIZE));
            left += ICON_SIZE + TIGHT_GAP;
        }
        if self.icon.is_some() {
            Widget::<M, Theme, Renderer>::layout(&mut self.icon, icon, renderer, &glyph);
            icon.translation = Vector::new(left, centred(ICON_SIZE));
            left += ICON_SIZE + TIGHT_GAP;
        }
        let mut right = size.width - INSET;
        let within = |left: f32, right: f32| {
            Limits::new(Size::ZERO, Size::new((right - left).max(0.), ROW_MIN))
        };
        if self.value.is_some() {
            Widget::<M, Theme, Renderer>::layout(
                &mut self.value,
                value,
                renderer,
                &within(left, right),
            );
            right -= value.size.width;
            value.translation = Vector::new(right, centred(value.size.height));
            right -= TIGHT_GAP;
        }
        Widget::<M, Theme, Renderer>::layout(
            &mut self.title,
            title,
            renderer,
            &within(left, right),
        );
        title.translation = Vector::new(left, centred(title.size.height));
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
            let mut children = layout.iter_mut(&mut tree.children).skip(2);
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
                && self.value.is_some()
            {
                Widget::<M, Theme, Renderer>::operate(
                    &mut self.value,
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
        let bounds = layout.bounds();
        let over = cursor.position_over(bounds).map(|point| {
            if self.on_toggle.is_some() && self.expander_bounds(bounds).contains(point) {
                Part::Expander
            } else {
                Part::Row
            }
        });
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
            | Event::Touch(touch::Event::FingerPressed {
                ..
            }) if !shell.is_event_captured() => {
                if let Some(part) = over
                    && self.message(part).is_some()
                {
                    state.pressed = Some(part);
                    shell.capture_event();
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
            | Event::Touch(touch::Event::FingerLifted {
                ..
            }) => {
                if let Some(part) = state.pressed.take()
                    && over == Some(part)
                    && let Some(message) = self.message(part)
                {
                    shell.publish(message.clone());
                }
            }
            Event::Touch(touch::Event::FingerLost {
                ..
            }) => state.pressed = None,
            _ => {}
        }
        let status = if self.on_press.is_none() || over != Some(Part::Row) {
            Status::Active
        } else if state.pressed == Some(Part::Row) {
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
        for glyph in [&self.chevron, &self.icon] {
            if let Some((layout, tree)) = children.next() {
                Widget::<M, Theme, Renderer>::draw(
                    glyph, tree, renderer, theme, &defaults, layout, cursor, viewport,
                );
            }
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
                &self.value,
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
        let bounds = layout.bounds();
        let pressable = cursor.position_over(bounds).is_some_and(|point| {
            self.on_press.is_some()
                || (self.on_toggle.is_some() && self.expander_bounds(bounds).contains(point))
        });
        if pressable {
            mouse::Interaction::Pointer
        } else {
            mouse::Interaction::None
        }
    }
}

#[cfg(test)]
mod tests {
    use iced::Point;
    use iced_test::Simulator;
    use iced_test::simulator::click;

    use super::*;
    use crate::window::app_settings;

    #[derive(Clone, Debug, PartialEq)]
    enum Msg {
        Open,
        Toggle,
    }

    #[test]
    fn a_narrow_row_shortens_its_title_and_keeps_the_whole_value() {
        let row: ListRow<'_, Msg> =
            ListRow::new("A_VERY_LONG_LUMP_NAME_THAT_CANNOT_FIT").value("65536 B");
        let mut ui = Simulator::with_size(app_settings(), (120., 24.), row);
        let value = ui.find("65536 B").expect("the value lays out").bounds();
        let title = ui
            .find("A_VERY_LONG_LUMP_NAME_THAT_CANNOT_FIT")
            .expect("the title lays out")
            .bounds();
        assert!(
            value.x + value.width <= 120. && value.width > 30.,
            "the value keeps its width inside the row: {value:?}"
        );
        assert!(
            title.x + title.width <= value.x,
            "the title ends before the value: {title:?} {value:?}"
        );
    }

    #[test]
    fn the_expander_and_the_row_publish_their_own_messages() {
        let row = ListRow::new("maps")
            .expander(false, Msg::Toggle)
            .on_press(Msg::Open);
        let mut ui = Simulator::with_size(app_settings(), (200., 24.), row);
        ui.point_at(Point::new(15., 12.));
        ui.simulate(click());
        ui.click("maps").expect("the title lays out");
        assert_eq!(
            ui.into_messages().collect::<Vec<_>>(),
            [Msg::Toggle, Msg::Open]
        );
    }
}
