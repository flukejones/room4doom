//! A scrolling list or grid of uniform cells that builds only the cells in view.

use std::ops::Range;

use iced::advanced::layout::{Layout, Limits};
use iced::advanced::renderer;
use iced::advanced::widget::operation::Scrollable as ScrollState;
use iced::advanced::widget::operation::scrollable::AbsoluteOffset;
use iced::advanced::widget::{Meta, Operation, Tree, tree};
use iced::advanced::{Shell, Widget, overlay};
use iced::widget::operation::Animation;
use iced::widget::{self, Scrollable};
use iced::{Element, Event, Length, Rectangle, Renderer, Size, Theme, Vector, mouse, window};

use crate::metrics::{GAP, ROW_MIN, SCROLLBAR_SPACING};

type Build<'a, M> = Box<dyn Fn(usize) -> Element<'a, M> + 'a>;

pub struct List<'a, M> {
    scroll: Scrollable<'a, M, Cells<'a, M>>,
    reveal: Option<usize>,
}

/// The item and column count last brought into view.
#[derive(Default)]
struct Revealed(Option<(usize, usize)>);

/// The scrolled content: every cell's place, with only those in view built.
struct Cells<'a, M> {
    count: usize,
    /// `None` for full-width rows.
    cell: Option<Size>,
    build: Build<'a, M>,
    first: usize,
    items: Vec<Element<'a, M>>,
}

#[derive(Default)]
struct Grid {
    offset: f32,
    viewport: f32,
    columns: usize,
    rows: usize,
    pitch: f32,
    cell: f32,
    built: Range<usize>,
}

struct ScrollTo(f32);

impl<'a, M: 'a> List<'a, M> {
    /// Full-width rows, each `ROW_MIN` tall.
    pub fn new(count: usize, row: impl Fn(usize) -> Element<'a, M> + 'a) -> Self {
        Self::over(Cells {
            count,
            cell: None,
            build: Box::new(row),
            first: 0,
            items: Vec::new(),
        })
    }

    /// Cells of `cell` size, as many to a row as fit, `GAP` apart.
    pub fn grid(count: usize, cell: Size, item: impl Fn(usize) -> Element<'a, M> + 'a) -> Self {
        Self::over(Cells {
            count,
            cell: Some(cell),
            build: Box::new(item),
            first: 0,
            items: Vec::new(),
        })
    }

    fn over(cells: Cells<'a, M>) -> Self {
        Self {
            scroll: Scrollable::new(cells)
                .width(Length::Fill)
                .height(Length::Fill)
                .spacing(SCROLLBAR_SPACING),
            reveal: None,
        }
    }

    #[must_use]
    pub fn id(mut self, id: widget::Id) -> Self {
        self.scroll = self.scroll.id(id);
        self
    }

    /// Scroll `index` into view when it or the column count changes; the user's own scrolling stands otherwise.
    #[must_use]
    pub fn reveal(mut self, index: Option<usize>) -> Self {
        self.reveal = index;
        self
    }
}

impl<M> Meta for List<'_, M> {}

impl<'a, M: 'a> Widget<M, Theme, Renderer> for List<'a, M> {
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }

    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Revealed>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(Revealed::default())
    }

    fn diff(&mut self, tree: &mut Tree) {
        tree.children.resize_with(1, Tree::empty);
        tree.children[0].diff(&mut self.scroll);
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &Limits) {
        let Tree {
            state,
            children,
            ..
        } = tree;
        let scroll = &mut children[0];
        self.scroll.layout(scroll, renderer, limits);
        let grid = scroll.children[0].state.downcast_mut::<Grid>();
        let wanted = self.reveal.map(|index| (index, grid.columns));
        let revealed = state.downcast_mut::<Revealed>();
        if revealed.0 != wanted {
            revealed.0 = wanted;
            if let Some(offset) = self.reveal.and_then(|index| grid.reveal(index)) {
                grid.offset = offset;
                let bounds = Rectangle::with_size(scroll.size);
                self.scroll.operate(
                    scroll,
                    Layout::new(bounds.size()),
                    &bounds,
                    renderer,
                    &mut ScrollTo(offset),
                );
                self.scroll.layout(scroll, renderer, limits);
            }
        }
        scroll.translation = Vector::ZERO;
        tree.size = scroll.size;
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout,
        viewport: &Rectangle,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        if let Some((layout, tree)) = layout.iter_mut(&mut tree.children).next() {
            self.scroll
                .operate(tree, layout, viewport, renderer, operation);
        }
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
            self.scroll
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
        if let Some((layout, tree)) = layout.iter(&tree.children).next() {
            self.scroll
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
            .next()
            .map_or(mouse::Interaction::None, |(layout, tree)| {
                self.scroll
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
                self.scroll
                    .overlay(tree, layout, renderer, viewport, translation, window)
            }
            None => Vec::new(),
        }
    }
}

impl<M> Meta for Cells<'_, M> {}

impl<M> Widget<M, Theme, Renderer> for Cells<'_, M> {
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fit)
    }

    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Grid>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(Grid::default())
    }

    // Cells are built and reconciled in `layout`, once the rows in view are known.
    fn diff(&mut self, _: &mut Tree) {}

    #[expect(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "row and column counts stay far below 2^24, and pixel offsets floor to row indices"
    )]
    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &Limits) {
        let width = limits.max.width;
        let viewport = limits.max.height;
        let (columns, cell, pitch) = match self.cell {
            None => (1, Size::new(width, ROW_MIN), Size::new(width, ROW_MIN)),
            Some(cell) => (
                (((width + GAP) / (cell.width + GAP)) as usize).max(1),
                cell,
                Size::new(cell.width + GAP, cell.height + GAP),
            ),
        };
        let rows = self.count.div_ceil(columns);
        let content = rows as f32 * pitch.height;
        let grid = tree.state.downcast_mut::<Grid>();
        let offset = grid.offset.min(content - viewport).max(0.);
        let built = ((offset / pitch.height) as usize)
            .saturating_sub(1)
            .min(rows)
            ..(((offset + viewport) / pitch.height).ceil() as usize)
                .saturating_add(1)
                .min(rows);
        *grid = Grid {
            offset,
            viewport,
            columns,
            rows,
            pitch: pitch.height,
            cell: cell.height,
            built: built.clone(),
        };
        self.first = built.start * columns;
        self.items = (self.first..(built.end * columns).min(self.count))
            .map(|index| (self.build)(index))
            .collect();
        tree.diff_children(&mut self.items);
        let limits = Limits::new(Size::ZERO, cell);
        for (place, (item, child)) in self.items.iter_mut().zip(&mut tree.children).enumerate() {
            let index = self.first + place;
            item.layout(child, renderer, &limits);
            child.translation = Vector::new(
                (index % columns) as f32 * pitch.width,
                (index / columns) as f32 * pitch.height,
            );
        }
        tree.size = Size::new(width, content);
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout,
        viewport: &Rectangle,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        operation.traverse(&mut |operation| {
            let children = layout.iter_mut(&mut tree.children);
            for (item, (layout, tree)) in self.items.iter_mut().zip(children) {
                item.operate(tree, layout, viewport, renderer, operation);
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
        for (item, (layout, tree)) in self.items.iter_mut().zip(children) {
            item.update(tree, event, layout, cursor, renderer, shell, viewport);
        }
        if let Event::Window(window::Event::RedrawRequested(_)) = event {
            let grid = tree.state.downcast_mut::<Grid>();
            grid.offset = (viewport.y - layout.bounds().y).max(0.);
            grid.viewport = viewport.height;
            if !grid.covers_view() {
                shell.invalidate_layout();
            }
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
        for (item, (layout, tree)) in self.items.iter().zip(layout.iter(&tree.children)) {
            if layout.bounds().intersects(viewport) {
                item.draw(tree, renderer, theme, defaults, layout, cursor, viewport);
            }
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
        self.items
            .iter()
            .zip(layout.iter(&tree.children))
            .map(|(item, (layout, tree))| {
                item.mouse_interaction(tree, layout, cursor, viewport, renderer)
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
        self.items
            .iter_mut()
            .zip(layout.iter_mut(&mut tree.children))
            .flat_map(|(item, (layout, tree))| {
                item.overlay(tree, layout, renderer, viewport, translation, window)
            })
            .collect()
    }
}

impl Grid {
    /// The offset that brings `index` into view; `None` when it already shows.
    #[expect(clippy::cast_precision_loss, reason = "row counts stay far below 2^24")]
    fn reveal(&self, index: usize) -> Option<f32> {
        let top = (index / self.columns.max(1)) as f32 * self.pitch;
        let bottom = top + self.cell;
        if top < self.offset {
            Some(top)
        } else if bottom > self.offset + self.viewport {
            Some((bottom - self.viewport).min(top))
        } else {
            None
        }
    }

    /// Whether the built rows span everything between the viewport's edges.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "pixel offsets floor to row indices"
    )]
    fn covers_view(&self) -> bool {
        if self.pitch <= 0. {
            return true;
        }
        let first = ((self.offset / self.pitch) as usize).min(self.rows);
        let last = (((self.offset + self.viewport) / self.pitch).ceil() as usize).min(self.rows);
        self.built.start <= first && last <= self.built.end
    }
}

impl Operation for ScrollTo {
    fn traverse(&mut self, _: &mut dyn FnMut(&mut dyn Operation)) {}

    fn scrollable(
        &mut self,
        _: Option<&widget::Id>,
        bounds: Rectangle,
        content: Size,
        _: Vector,
        state: &mut dyn ScrollState,
    ) {
        state.scroll_to(
            AbsoluteOffset {
                x: None,
                y: Some(self.0),
            },
            Animation::Instant,
            bounds,
            content,
        );
    }
}

#[cfg(test)]
mod tests {
    use iced::widget::{Text, Widget as _};
    use iced::{Point, mouse};
    use iced_test::Simulator;

    use super::*;
    use crate::window::app_settings;

    const WINDOW: Size = Size::new(300., 400.);

    fn rows<'a>(reveal: Option<usize>) -> List<'a, ()> {
        List::new(10_000, |index| Text::new(index.to_string()).boxed()).reveal(reveal)
    }

    fn cells<'a>(reveal: Option<usize>) -> List<'a, ()> {
        List::grid(200, Size::new(100., 100.), |index| {
            Text::new(index.to_string()).boxed()
        })
        .reveal(reveal)
    }

    fn wheel(ui: &mut Simulator<'_, ()>, y: f32) {
        ui.point_at(Point::new(100., 100.));
        ui.scroll(mouse::ScrollDelta::Pixels {
            x: 0.,
            y,
        });
        ui.draw(&Theme::Dark);
    }

    #[test]
    fn only_the_rows_in_view_are_built_and_they_follow_the_scroll() {
        let mut ui = Simulator::with_size(app_settings(), WINDOW, rows(None));
        assert!(ui.find("0").is_ok(), "the top row is built");
        assert!(ui.find("9999").is_err(), "the last row is not");
        wheel(&mut ui, -4_800.);
        assert!(
            ui.find("200").is_ok(),
            "row 200 is in view 4800 px down a list of 24 px rows"
        );
        assert!(ui.find("0").is_err(), "the top row was let go");
    }

    #[test]
    fn a_revealed_row_shows_until_the_user_scrolls_away() {
        let mut ui = Simulator::with_size(app_settings(), WINDOW, rows(Some(9_999)));
        assert!(ui.find("9999").is_ok(), "the revealed row is built");
        assert!(ui.find("0").is_err(), "the top row is out of view");
        ui.draw(&Theme::Dark);
        wheel(&mut ui, 4_800.);
        let mut ui = ui.rebuild(rows(Some(9_999)));
        assert!(
            ui.find("9999").is_err(),
            "the same reveal leaves the user's scroll alone"
        );
        let mut ui = ui.rebuild(rows(Some(5_000)));
        assert!(ui.find("5000").is_ok(), "a new reveal scrolls to its row");
    }

    #[test]
    fn a_new_column_count_brings_the_revealed_cell_back() {
        let mut ui = Simulator::with_size(app_settings(), (700., 400.), cells(Some(150)));
        assert!(ui.find("150").is_ok(), "the revealed cell is built");
        ui.draw(&Theme::Dark);
        wheel(&mut ui, 4_800.);
        assert!(ui.find("150").is_err(), "the user scrolled to the top");
        let mut ui = ui.resize((360., 400.));
        assert!(
            ui.find("150").is_ok(),
            "three columns instead of six put the cell on another row"
        );
    }
}
