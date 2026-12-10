//! Uniform-row list that lays out only the rows in view.

use std::iter;
use std::ops::Range;
use std::rc::Rc;

use iced::widget::operation::Animation;
use iced::widget::operation::scrollable::{AbsoluteOffset, scroll_to};
use iced::widget::scrollable::{Offset, Scroll, Viewport};
use iced::widget::{self, Column, Container, Scrollable, Widget as _, sensor, space};
use iced::{Element, Length, Rectangle, Size, Task};

use crate::rows_height;
use crate::widgets::scrollbar;

#[derive(Clone, Copy, Debug, Default)]
pub struct ListScroll {
    offset: f32,
    viewport: f32,
}

impl ListScroll {
    pub fn on_scroll(&mut self, viewport: Viewport) {
        self.offset = viewport.absolute_offset().y;
        self.viewport = viewport.bounds.height;
    }

    #[expect(
        clippy::cast_possible_truncation,
        reason = "pixel offsets over the content give row indices; truncation floors"
    )]
    pub fn visible(&self, count: usize, row_height: f32) -> Range<usize> {
        let content = rows_height(count, row_height);
        let offset = self.offset.min((content - self.viewport).max(0.));
        let first = (offset / row_height) as usize;
        let last = ((offset + self.viewport) / row_height).ceil() as usize;
        first.saturating_sub(1).min(count)..last.saturating_add(1).min(count)
    }
}

pub fn virtual_list<'a, M: 'a>(
    id: widget::Id,
    scroll: &ListScroll,
    count: usize,
    row_height: f32,
    row: impl Fn(usize) -> Element<'a, M> + 'a,
    on_scroll: impl Fn(Viewport) -> M + 'a,
) -> Element<'a, M> {
    let rows = scroll.visible(count, row_height);
    let content = rows_height(count, row_height);
    let top = rows_height(rows.start, row_height);
    let bottom = content - rows_height(rows.end, row_height);
    let column: Column<Element<'a, M>> = Column::with_children(
        iter::once(space().height(top).boxed())
            .chain(rows.map(|index| {
                Container::new(row(index))
                    .width(Length::Fill)
                    .height(row_height)
                    .boxed()
            }))
            .chain(iter::once(space().height(bottom).boxed())),
    )
    .width(Length::Fill);
    let report = Rc::new(on_scroll);
    let fits = Rc::clone(&report);
    let list: Scrollable<'a, M, Column<Element<'a, M>>> =
        Scrollable::with_direction(column, scrollbar())
            .id(id)
            .width(Length::Fill)
            .height(Length::Fill)
            .on_scroll(move |scrolled: Scroll| report(scrolled.viewport));
    // A scrollable whose content fits never reports its viewport, so report the size instead.
    sensor(list)
        .on_resize(move |size: Size| {
            (content <= size.height).then(|| {
                fits(Viewport {
                    x: Offset::Absolute(0.),
                    y: Offset::Absolute(0.),
                    bounds: Rectangle::with_size(size),
                    content: Size::new(size.width, content),
                })
            })
        })
        .boxed()
}

pub fn scroll_to_index<M>(
    id: widget::Id,
    scroll: &ListScroll,
    index: usize,
    row_height: f32,
) -> Task<M> {
    let top = rows_height(index, row_height);
    let bottom = top + row_height;
    let y = if top < scroll.offset {
        top
    } else if bottom > scroll.offset + scroll.viewport {
        (bottom - scroll.viewport).min(top)
    } else {
        return Task::none();
    };
    scroll_to(
        id,
        AbsoluteOffset {
            x: None,
            y: Some(y),
        },
        Animation::Instant,
    )
}

#[cfg(test)]
mod tests {
    use iced::Settings;
    use iced_test::Simulator;

    use super::*;
    use crate::widgets::label;

    enum Msg {
        Scrolled,
    }

    fn viewport(offset: f32, height: f32) -> Viewport {
        Viewport {
            x: Offset::Absolute(0.),
            y: Offset::Absolute(offset),
            bounds: Rectangle::with_size(Size::new(300., height)),
            content: Size::new(300., 200_000.),
        }
    }

    #[test]
    fn visible_range_follows_offset_and_clamps_at_the_end() {
        let mut scroll = ListScroll::default();
        scroll.on_scroll(viewport(0., 400.));
        assert_eq!(scroll.visible(10_000, 20.), 0..21);
        scroll.on_scroll(viewport(199_600., 400.));
        assert_eq!(scroll.visible(10_000, 20.), 9_979..10_000);
    }

    #[test]
    fn virtual_list_lays_out_only_visible_rows() {
        let mut scroll = ListScroll::default();
        scroll.on_scroll(viewport(0., 400.));
        let list = virtual_list(
            widget::Id::unique(),
            &scroll,
            10_000,
            20.,
            |index| label(index.to_string()).boxed(),
            |_| Msg::Scrolled,
        );
        let mut ui = Simulator::with_size(Settings::default(), (300., 400.), list);
        assert!(ui.find("0").is_ok());
        assert!(ui.find("9999").is_err());
    }
}
