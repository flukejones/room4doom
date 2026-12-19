//! Application-owned vector icons drawn as cached path geometry.

use std::cell::Cell;

use iced::advanced::graphics::geometry::Renderer as _;
use iced::advanced::layout::{Layout, Limits};
use iced::advanced::renderer;
use iced::advanced::widget::{Meta, Tree, tree};
use iced::advanced::{Renderer as _, Widget};
use iced::mouse;
use iced::widget::canvas::{Cache, Path, Stroke};
use iced::widget::text;
use iced::{Color, Length, Point, Rectangle, Renderer, Size, Theme, Vector};

use crate::metrics::ICON_SIZE;

const GRID: f32 = 24.;
const STROKE_WIDTH: f32 = 1.5;

type Key = (Icon, Color);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    ChevronDown,
    ChevronRight,
    Box,
    Wireframe,
    Image,
    RotateCw,
    Plus,
    PlayFilled,
    Trash,
    FileGeneric,
    Folder,
    Check,
}

/// An icon stroked in the surrounding text colour.
pub struct Glyph {
    icon: Icon,
    style: fn(&Theme) -> text::Style,
}

#[derive(Default)]
struct State {
    cache: Cache,
    key: Cell<Option<Key>>,
}

impl Glyph {
    pub fn new(icon: Icon) -> Self {
        Self {
            icon,
            style: text::default,
        }
    }

    /// Stroke in the theme's secondary text colour instead.
    #[must_use]
    pub fn secondary(mut self) -> Self {
        self.style = text::secondary;
        self
    }
}

impl Meta for Glyph {}

impl<M> Widget<M, Theme, Renderer> for Glyph {
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fixed(ICON_SIZE), Length::Fixed(ICON_SIZE))
    }

    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn layout(&mut self, tree: &mut Tree, _: &Renderer, limits: &Limits) {
        tree.size = limits.resolve(ICON_SIZE, ICON_SIZE, Size::ZERO);
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout,
        _: mouse::Cursor,
        _: &Rectangle,
    ) {
        let state = tree.state.downcast_ref::<State>();
        let color = (self.style)(theme).color.unwrap_or(style.text_color);
        let key = (self.icon, color);
        if state.key.replace(Some(key)) != Some(key) {
            state.cache.clear();
        }
        let bounds = layout.bounds();
        let scale = ICON_SIZE / GRID;
        let stroke = Stroke::default().with_color(color).with_width(STROKE_WIDTH);
        let geometry = state.cache.draw(renderer, bounds.size(), |frame| {
            for points in self.icon.strokes() {
                let path = Path::new(|builder| {
                    let mut points = points
                        .iter()
                        .map(|&[x, y]| Point::new(x * scale, y * scale));
                    if let Some(first) = points.next() {
                        builder.move_to(first);
                        for point in points {
                            builder.line_to(point);
                        }
                    }
                });
                frame.stroke(&path, stroke);
            }
        });
        renderer.with_translation(Vector::new(bounds.x, bounds.y), |renderer| {
            renderer.draw_geometry(geometry);
        });
    }
}

impl Icon {
    fn strokes(self) -> &'static [&'static [[f32; 2]]] {
        match self {
            Self::ChevronDown => &[&[[6., 9.], [12., 15.], [18., 9.]]],
            Self::ChevronRight => &[&[[9., 6.], [15., 12.], [9., 18.]]],
            Self::Check => &[&[[4., 12.], [9., 17.], [20., 5.]]],
            Self::Plus => &[&[[3., 12.], [21., 12.]], &[[12., 3.], [12., 21.]]],
            Self::PlayFilled => &[&[[5., 3.], [21., 12.], [5., 21.], [5., 3.]]],
            Self::RotateCw => &[
                &[
                    [18., 7.],
                    [14., 3.],
                    [7., 4.],
                    [3., 10.],
                    [5., 18.],
                    [12., 21.],
                    [19., 17.],
                ],
                &[[18., 2.], [18., 8.], [12., 8.]],
            ],
            Self::Trash => &[
                &[[3., 6.], [21., 6.]],
                &[[8., 6.], [8., 3.], [16., 3.], [16., 6.]],
                &[[6., 6.], [7., 21.], [17., 21.], [18., 6.]],
            ],
            Self::Box => &[
                &[
                    [3., 7.],
                    [12., 2.],
                    [21., 7.],
                    [21., 17.],
                    [12., 22.],
                    [3., 17.],
                    [3., 7.],
                    [12., 12.],
                    [21., 7.],
                ],
                &[[12., 12.], [12., 22.]],
            ],
            Self::Wireframe => &[
                &[[3., 8.], [16., 8.], [16., 21.], [3., 21.], [3., 8.]],
                &[[8., 3.], [21., 3.], [21., 16.], [8., 16.], [8., 3.]],
                &[[3., 8.], [8., 3.]],
                &[[16., 8.], [21., 3.]],
                &[[16., 21.], [21., 16.]],
                &[[3., 21.], [8., 16.]],
            ],
            Self::Folder => &[&[
                [2., 6.],
                [9., 6.],
                [12., 9.],
                [22., 9.],
                [22., 20.],
                [2., 20.],
                [2., 6.],
            ]],
            Self::FileGeneric => &[&[
                [5., 2.],
                [14., 2.],
                [20., 8.],
                [20., 22.],
                [5., 22.],
                [5., 2.],
            ]],
            Self::Image => &[
                &[[3., 3.], [21., 3.], [21., 21.], [3., 21.], [3., 3.]],
                &[[3., 18.], [10., 10.], [15., 15.], [18., 12.], [21., 16.]],
            ],
        }
    }
}
