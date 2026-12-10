use std::rc::Rc;

use iced::advanced::layout::{Layout, Limits};
use iced::advanced::overlay::{self, Overlay};
use iced::advanced::renderer::{self, Quad};
use iced::advanced::widget::{Meta, Operation, Tree, tree};
use iced::advanced::{Renderer as _, Shell, Widget};
use iced::keyboard::key::Named;
use iced::keyboard::{self, Key, Modifiers};
use iced::mouse;
use iced::overlay::menu;
use iced::widget::{Container, Widget as _, container, rule, text, void};
use iced::{Element, Event, Length, Point, Rectangle, Renderer, Size, Theme, Vector};

use super::MenuEntry;
use crate::icons::{Icon, icon};
use crate::metrics::{
    CHECKBOX_SIZE, CHECKBOX_SPACING, CONTROL_HEIGHT, CONTROL_PADDING, FRAMED_INSET, GAP,
    SEPARATOR_THICKNESS,
};
use crate::rows_height;
use crate::widgets::label;

type OnSelect<'a, A, M> = Rc<dyn Fn(A) -> M + 'a>;

struct State {
    highlight: Option<usize>,
    pressed: Option<usize>,
    submenu: Option<Submenu>,
}

struct Submenu {
    index: usize,
    focused: bool,
    tree: Tree,
}

struct MenuList<'a, A, M> {
    entries: &'a [MenuEntry<A>],
    on_select: OnSelect<'a, A, M>,
    on_dismiss: M,
    initial: Option<usize>,
    nested: bool,
    // Three cells per entry: check mark, label, shortcut or submenu chevron; all inherit their row's text colour.
    cells: Vec<Element<'a, M>>,
}

struct SubmenuOverlay<'a, 'b, M> {
    content: Element<'a, M>,
    tree: &'b mut Tree,
    focused: &'b mut bool,
    layout: Layout,
    viewport: Rectangle,
}

/// The menu in a panel styled like Iced's own pick list menu.
pub fn menu_list<'a, A: Clone + 'a, M: Clone + 'a>(
    entries: &'a [MenuEntry<A>],
    on_select: impl Fn(A) -> M + 'a,
    on_dismiss: M,
) -> Element<'a, M> {
    menu_panel(MenuList::new(entries, Rc::new(on_select), on_dismiss, None, false).boxed())
}

fn menu_panel<'a, M: 'a>(list: Element<'a, M>) -> Element<'a, M> {
    Container::new(list)
        .padding(FRAMED_INSET)
        .style(menu_panel_style)
        .boxed()
}

fn menu_panel_style(theme: &Theme) -> container::Style {
    let menu_style = menu::default(theme);
    container::Style {
        text_color: Some(menu_style.text_color),
        background: Some(menu_style.background),
        border: menu_style.border,
        shadow: menu_style.shadow,
        ..container::Style::default()
    }
}

impl<'a, A: Clone + 'a, M: Clone + 'a> MenuList<'a, A, M> {
    fn new(
        entries: &'a [MenuEntry<A>],
        on_select: OnSelect<'a, A, M>,
        on_dismiss: M,
        initial: Option<usize>,
        nested: bool,
    ) -> Self {
        Self {
            entries,
            on_select,
            on_dismiss,
            initial,
            nested,
            cells: entries.iter().flat_map(cells).collect(),
        }
    }
}

fn cells<'a, A, M: 'a>(entry: &'a MenuEntry<A>) -> [Element<'a, M>; 3] {
    match entry {
        MenuEntry::Item(row) => [
            if row.checked {
                icon(Icon::Check, CHECKBOX_SIZE, text::default)
            } else {
                void().boxed()
            },
            label(row.label.as_str()).boxed(),
            match &row.shortcut {
                Some(shortcut) => label(shortcut.label()).boxed(),
                None => void().boxed(),
            },
        ],
        MenuEntry::Separator => [void().boxed(), void().boxed(), void().boxed()],
        MenuEntry::Submenu {
            label: title,
            ..
        } => [
            void().boxed(),
            label(title.as_str()).boxed(),
            icon(Icon::ChevronRight, CHECKBOX_SIZE, text::default),
        ],
    }
}

impl<A, M> Meta for MenuList<'_, A, M> {}

impl<'a, A: Clone + 'a, M: Clone + 'a> Widget<M, Theme, Renderer> for MenuList<'a, A, M> {
    fn size(&self) -> Size<Length> {
        Size::new(Length::Shrink, Length::Shrink)
    }

    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State {
            highlight: self.initial,
            pressed: None,
            submenu: None,
        })
    }

    fn diff(&mut self, tree: &mut Tree) {
        tree.diff_children(&mut self.cells);
        let state = tree.state.downcast_mut::<State>();
        if state
            .highlight
            .is_some_and(|index| !self.entries.get(index).is_some_and(is_enabled))
        {
            state.highlight = None;
        }
        if state.submenu.as_ref().is_some_and(|submenu| {
            !matches!(
                self.entries.get(submenu.index),
                Some(MenuEntry::Submenu { .. })
            )
        }) {
            state.submenu = None;
        }
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &Limits) {
        let unbounded = Limits::new(Size::ZERO, Size::INFINITE);
        for (cell, child) in self.cells.iter_mut().zip(&mut tree.children) {
            cell.layout(child, renderer, &unbounded);
        }
        let widest = |slot: usize| {
            tree.children
                .iter()
                .skip(slot)
                .step_by(3)
                .map(|child| child.size.width)
                .fold(0., f32::max)
        };
        let (labels, trails) = (widest(1), widest(2));
        let pad = CONTROL_PADDING[1];
        let label_x = pad + CHECKBOX_SIZE + CHECKBOX_SPACING;
        let trail_width = if trails > 0. { GAP + trails } else { 0. };
        let width = label_x + labels + trail_width + pad;
        for (index, row) in tree.children.chunks_mut(3).enumerate() {
            let top = rows_height(index, CONTROL_HEIGHT);
            for (slot, child) in row.iter_mut().enumerate() {
                let x = match slot {
                    0 => pad,
                    1 => label_x,
                    _ => width - pad - child.size.width,
                };
                child.translation = Vector::new(x, top + (CONTROL_HEIGHT - child.size.height) / 2.);
            }
        }
        let height = rows_height(self.entries.len(), CONTROL_HEIGHT);
        tree.size = limits.resolve(Length::Shrink, Length::Shrink, Size::new(width, height));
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
        let state = tree.state.downcast_ref::<State>();
        let bounds = layout.bounds();
        let menu_style = menu::default(theme);
        if let Some(index) = state.highlight {
            renderer.fill_quad(
                Quad {
                    bounds: row_bounds(bounds, index),
                    ..Quad::default()
                },
                menu_style.selected_background,
            );
        }
        for (index, _) in self
            .entries
            .iter()
            .enumerate()
            .filter(|(_, entry)| matches!(entry, MenuEntry::Separator))
        {
            let row = row_bounds(bounds, index);
            renderer.fill_quad(
                Quad {
                    bounds: Rectangle {
                        y: row.center_y() - SEPARATOR_THICKNESS / 2.,
                        height: SEPARATOR_THICKNESS,
                        ..row
                    },
                    ..Quad::default()
                },
                rule::default(theme).color,
            );
        }
        let muted = text::secondary(theme).color.unwrap_or(style.text_color);
        for (index, (cell, (cell_layout, child))) in self
            .cells
            .iter()
            .zip(layout.iter(&tree.children))
            .enumerate()
        {
            let row = index / 3;
            let entry = &self.entries[row];
            let shortcut = index % 3 == 2 && matches!(entry, MenuEntry::Item(_));
            let text_color = if state.highlight == Some(row) {
                menu_style.selected_text_color
            } else if shortcut || !is_enabled(entry) {
                muted
            } else {
                style.text_color
            };
            cell.draw(
                child,
                renderer,
                theme,
                &renderer::Style {
                    text_color,
                },
                cell_layout,
                cursor,
                viewport,
            );
        }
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
            for (cell, (cell_layout, child)) in self
                .cells
                .iter_mut()
                .zip(layout.iter_mut(&mut tree.children))
            {
                cell.operate(child, cell_layout, viewport, renderer, operation);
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
        match event {
            Event::Mouse(mouse::Event::CursorMoved {
                ..
            }) => {
                self.hover(state, bounds, cursor, shell);
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
                if cursor.is_over(bounds) =>
            {
                state.pressed = self.row_at(bounds, cursor);
                shell.capture_event();
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                if let Some(index) = state.pressed.take()
                    && self.row_at(bounds, cursor) == Some(index)
                    && let MenuEntry::Item(row) = &self.entries[index]
                    && row.enabled
                {
                    shell.publish((self.on_select)(row.action.clone()));
                    shell.capture_event();
                }
            }
            Event::Keyboard(keyboard::Event::KeyPressed {
                key,
                modifiers,
                ..
            }) => {
                self.key(state, key, *modifiers, shell);
            }
            _ => {}
        }
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout,
        renderer: &Renderer,
        _: &Rectangle,
        translation: Vector,
        window: Size,
    ) -> Vec<overlay::Element<'b, M, Theme, Renderer>> {
        let entries = self.entries;
        let Some(Submenu {
            index,
            focused,
            tree: subtree,
        }) = &mut tree.state.downcast_mut::<State>().submenu
        else {
            return Vec::new();
        };
        let MenuEntry::Submenu {
            entries: inner,
            ..
        } = &entries[*index]
        else {
            return Vec::new();
        };
        let initial = if *focused {
            step(inner, None, true)
        } else {
            None
        };
        let list = Self::new(
            inner,
            Rc::clone(&self.on_select),
            self.on_dismiss.clone(),
            initial,
            true,
        );
        let mut content = menu_panel(list.boxed());
        subtree.diff(&mut content);
        content.layout(subtree, renderer, &Limits::new(Size::ZERO, window));
        let size = subtree.size;
        let row = row_bounds(layout.bounds(), *index) + translation;
        let right = row.x + row.width + FRAMED_INSET;
        let x = if right + size.width <= window.width {
            right
        } else {
            row.x - FRAMED_INSET - size.width
        };
        let y = (row.y - FRAMED_INSET).min(window.height - size.height);
        vec![overlay::Element::new(Box::new(SubmenuOverlay {
            content,
            tree: subtree,
            focused,
            layout: Layout::new(size).move_to(Point::new(x.max(0.), y.max(0.))),
            viewport: Rectangle::with_size(window),
        }))]
    }
}

impl<A: Clone, M: Clone> MenuList<'_, A, M> {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "the cursor is over the menu, so this is a small row index; truncation floors"
    )]
    fn row_at(&self, bounds: Rectangle, cursor: mouse::Cursor) -> Option<usize> {
        let position = cursor.position_over(bounds)?;
        let index = ((position.y - bounds.y) / CONTROL_HEIGHT) as usize;
        (index < self.entries.len()).then_some(index)
    }

    fn hover(
        &self,
        state: &mut State,
        bounds: Rectangle,
        cursor: mouse::Cursor,
        shell: &mut Shell<'_, M>,
    ) {
        let Some(position) = cursor.position() else {
            return;
        };
        if !bounds.contains(position) {
            // An open submenu keeps its row lit while the pointer travels to it.
            if state.submenu.is_none() && state.highlight.take().is_some() {
                shell.request_redraw();
            }
            return;
        }
        let row = self
            .row_at(bounds, cursor)
            .filter(|&index| is_enabled(&self.entries[index]));
        if state.highlight != row {
            state.highlight = row;
            shell.request_redraw();
        }
        if let Some(submenu) = &mut state.submenu
            && Some(submenu.index) == row
        {
            submenu.focused = false;
        } else {
            self.open(state, row, false, shell);
        }
    }

    fn open(&self, state: &mut State, row: Option<usize>, focused: bool, shell: &mut Shell<'_, M>) {
        let submenu = row
            .filter(|&index| matches!(self.entries[index], MenuEntry::Submenu { .. }))
            .map(|index| Submenu {
                index,
                focused,
                tree: Tree::empty(),
            });
        if state.submenu.is_some() || submenu.is_some() {
            shell.invalidate_overlay();
        }
        state.submenu = submenu;
    }

    fn key(&self, state: &mut State, key: &Key, modifiers: Modifiers, shell: &mut Shell<'_, M>) {
        // Command chords stay uncaptured so app shortcuts still fire under an open menu.
        if modifiers.command() {
            return;
        }
        let named = match key {
            Key::Named(named) => Some(*named),
            Key::Character(_) | Key::Unidentified => None,
        };
        let highlight = state.highlight;
        if state
            .submenu
            .as_ref()
            .is_some_and(|submenu| submenu.focused)
        {
            // The focused submenu saw the key first and passes up only Left and Escape.
            if matches!(named, Some(Named::ArrowLeft | Named::Escape)) {
                self.open(state, None, false, shell);
            }
            shell.capture_event();
            return;
        }
        match named {
            Some(Named::ArrowDown) => {
                self.move_highlight(state, step(self.entries, highlight, true), shell);
            }
            Some(Named::ArrowUp) => {
                self.move_highlight(state, step(self.entries, highlight, false), shell);
            }
            Some(Named::Home) => self.move_highlight(state, step(self.entries, None, true), shell),
            Some(Named::End) => self.move_highlight(state, step(self.entries, None, false), shell),
            Some(Named::Enter | Named::Space) => {
                match highlight.map(|index| &self.entries[index]) {
                    Some(MenuEntry::Item(row)) if row.enabled => {
                        shell.publish((self.on_select)(row.action.clone()));
                    }
                    Some(MenuEntry::Submenu {
                        ..
                    }) => self.open(state, highlight, true, shell),
                    _ => {}
                }
            }
            Some(Named::ArrowRight)
                if highlight.is_some_and(|index| {
                    matches!(self.entries[index], MenuEntry::Submenu { .. })
                }) =>
            {
                self.open(state, highlight, true, shell);
            }
            Some(Named::ArrowLeft) if state.submenu.is_some() => {
                self.open(state, None, false, shell);
            }
            // A submenu leaves these to its parent, which closes this level.
            Some(Named::ArrowLeft | Named::Escape) if self.nested => return,
            Some(Named::ArrowLeft | Named::Escape | Named::Tab) => {
                shell.publish(self.on_dismiss.clone());
            }
            _ => {}
        }
        shell.capture_event();
    }

    fn move_highlight(&self, state: &mut State, target: Option<usize>, shell: &mut Shell<'_, M>) {
        if state
            .submenu
            .as_ref()
            .is_some_and(|submenu| Some(submenu.index) != target)
        {
            self.open(state, None, false, shell);
        }
        state.highlight = target;
        shell.request_redraw();
    }
}

fn row_bounds(bounds: Rectangle, index: usize) -> Rectangle {
    Rectangle {
        y: bounds.y + rows_height(index, CONTROL_HEIGHT),
        height: CONTROL_HEIGHT,
        ..bounds
    }
}

fn step<A>(entries: &[MenuEntry<A>], from: Option<usize>, forward: bool) -> Option<usize> {
    let len = entries.len();
    let enabled = |index: &usize| is_enabled(&entries[*index]);
    match (from, forward) {
        (Some(index), true) => (index + 1..len).chain(0..=index).find(enabled),
        (Some(index), false) => (0..index).rev().chain((index..len).rev()).find(enabled),
        (None, true) => (0..len).find(enabled),
        (None, false) => (0..len).rev().find(enabled),
    }
}

fn is_enabled<A>(entry: &MenuEntry<A>) -> bool {
    match entry {
        MenuEntry::Item(row) => row.enabled,
        MenuEntry::Separator => false,
        MenuEntry::Submenu {
            entries,
            ..
        } => !entries.is_empty(),
    }
}

impl<M> Overlay<M, Theme, Renderer> for SubmenuOverlay<'_, '_, M> {
    fn draw(
        &self,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        cursor: mouse::Cursor,
    ) {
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

    fn operate(&mut self, renderer: &Renderer, operation: &mut dyn Operation) {
        self.content
            .operate(self.tree, self.layout, &self.viewport, renderer, operation);
    }

    fn update(
        &mut self,
        event: &Event,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        shell: &mut Shell<'_, M>,
    ) {
        let over = cursor.is_over(self.layout.bounds());
        match event {
            Event::Keyboard(_) if !*self.focused => return,
            Event::Mouse(mouse::Event::CursorMoved {
                ..
            }) if over => *self.focused = true,
            _ => {}
        }
        self.content.update(
            self.tree,
            event,
            self.layout,
            cursor,
            renderer,
            shell,
            &self.viewport,
        );
        if over && matches!(event, Event::Mouse(mouse::Event::ButtonPressed(_))) {
            shell.capture_event();
        }
    }

    fn mouse_interaction(&self, cursor: mouse::Cursor, renderer: &Renderer) -> mouse::Interaction {
        if !cursor.is_over(self.layout.bounds()) {
            return mouse::Interaction::None;
        }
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

    fn overlay<'c>(
        &'c mut self,
        renderer: &Renderer,
    ) -> Vec<overlay::Element<'c, M, Theme, Renderer>> {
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
    use iced_test::simulator;

    use super::*;
    use crate::menu::MenuRow;

    // Two downs reach the submenu on the second enabled row of `with_submenu`.
    const OPEN_SUBMENU: [Named; 3] = [Named::ArrowDown, Named::ArrowDown, Named::ArrowRight];

    #[derive(Clone, Debug, PartialEq)]
    enum Msg {
        Select(usize),
        Dismiss,
    }

    fn item(label: &str, action: usize, enabled: bool) -> MenuEntry<usize> {
        MenuEntry::Item(MenuRow {
            enabled,
            ..MenuRow::new(label, action)
        })
    }

    #[test]
    fn dropdown_navigation_skips_disabled_items_and_dismisses() {
        let entries = [
            item("One", 1, true),
            item("Two", 2, false),
            MenuEntry::Separator,
            item("Three", 3, true),
        ];
        let mut ui = simulator(menu_list(&entries, Msg::Select, Msg::Dismiss));
        ui.tap_key(Key::Named(Named::ArrowDown));
        ui.tap_key(Key::Named(Named::ArrowDown));
        ui.tap_key(Key::Named(Named::Enter));
        ui.tap_key(Key::Named(Named::Escape));
        assert_eq!(
            ui.into_messages().collect::<Vec<_>>(),
            [Msg::Select(3), Msg::Dismiss]
        );
    }

    fn with_submenu() -> [MenuEntry<usize>; 3] {
        [
            item("One", 1, true),
            MenuEntry::Submenu {
                label: "More".to_owned(),
                entries: vec![item("Nested", 10, true)],
            },
            item("Three", 3, true),
        ]
    }

    #[test]
    fn keyboard_opens_a_submenu_and_selects_inside_it() {
        let entries = with_submenu();
        let mut ui = simulator(menu_list(&entries, Msg::Select, Msg::Dismiss));
        for key in OPEN_SUBMENU {
            ui.tap_key(Key::Named(key));
        }
        ui.tap_key(Key::Named(Named::Enter));
        assert_eq!(ui.into_messages().collect::<Vec<_>>(), [Msg::Select(10)]);
    }

    #[test]
    fn escape_closes_a_focused_submenu_before_the_menu() {
        let entries = with_submenu();
        let mut ui = simulator(menu_list(&entries, Msg::Select, Msg::Dismiss));
        for key in OPEN_SUBMENU {
            ui.tap_key(Key::Named(key));
        }
        assert_eq!(
            ui.tap_key(Key::Named(Named::Escape)),
            event::Status::Captured
        );
        ui.tap_key(Key::Named(Named::Escape));
        assert_eq!(ui.into_messages().collect::<Vec<_>>(), [Msg::Dismiss]);
    }
}
