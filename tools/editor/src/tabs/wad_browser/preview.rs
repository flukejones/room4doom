//! Lump and map previews.

use std::cell::Cell;
use std::rc::Rc;

use editor_core::{EditorMap, import_wad_map};
use iced::widget::canvas::{self, Cache, Canvas, Geometry, Path, Stroke};
use iced::widget::image::{FilterMethod, Handle};
use iced::widget::{Column, Scrollable, Text, Widget as _, image, space};
use iced::{ContentFit, Length, Point, Rectangle, Renderer, Theme, mouse};
use ui_common::Element;
use ui_common::appearance::CanvasColors;
use ui_common::metrics::{GAP, SCROLLBAR_SPACING};
use ui_common::widgets::Button;

use super::{Message, WadTab};

#[derive(Default)]
pub(super) enum Content {
    #[default]
    Empty,
    Text(String),
    Image(Handle),
    Wireframe(Rc<Wireframe>),
}

#[derive(Default)]
pub(super) struct Preview {
    pub(super) title: String,
    pub(super) content: Content,
}

/// Independent line segments in display coordinates, grouped one-sided, two-sided, special.
pub(super) struct Wireframe {
    lines: [Vec<[f32; 4]>; 3],
    origin: [f32; 2],
    size: [f32; 2],
    /// Tessellated strokes, redrawn when the canvas size or the line colours change.
    strokes: Cache,
    /// The line colours `strokes` holds.
    drawn: Cell<Option<[[u8; 4]; 3]>>,
}

/// Draws a wireframe scaled to fit and centred, in the theme's line colours.
struct WireframeView<'a> {
    wireframe: &'a Wireframe,
}

impl Preview {
    pub(super) fn clear(&mut self) {
        *self = Self::default();
    }
}

impl WadTab {
    pub(super) fn map_wireframe(&mut self, wad: usize, name: &str) -> Option<Rc<Wireframe>> {
        let key = (wad, name.to_owned());
        if let Some(wireframe) = self.wireframes.get(&key) {
            return Some(Rc::clone(wireframe));
        }
        let loaded = self.wads.get(wad)?;
        match import_wad_map(&loaded.wad, name) {
            Ok(map) => {
                let wireframe = Wireframe::from_map(&map);
                self.wireframes.insert(key, Rc::clone(&wireframe));
                Some(wireframe)
            }
            Err(error) => {
                log::error!("Preview {name}: {error}");
                None
            }
        }
    }

    pub(super) fn preview_view(&self) -> Element<'_, Message> {
        let mut rows: Vec<Element<'_, Message>> = Vec::with_capacity(3);
        if !self.preview.title.is_empty() {
            rows.push(Text::new(self.preview.title.as_str()).boxed());
        }
        if self.selected_map.is_some() {
            rows.push(
                Button::new("Edit Map")
                    .primary()
                    .on_press(Message::EditMap)
                    .boxed(),
            );
        }
        rows.push(match &self.preview.content {
            Content::Empty => space().boxed(),
            Content::Text(text) => Scrollable::new(Text::new(text.as_str()))
                .spacing(SCROLLBAR_SPACING)
                .width(Length::Fill)
                .height(Length::Fill)
                .boxed(),
            Content::Image(handle) => image(handle.clone())
                .content_fit(ContentFit::Contain)
                .filter_method(FilterMethod::Nearest)
                .width(Length::Fill)
                .height(Length::Fill)
                .boxed(),
            Content::Wireframe(wireframe) => Canvas::new(WireframeView {
                wireframe,
            })
            .width(Length::Fill)
            .height(Length::Fill)
            .boxed(),
        });
        Column::with_children(rows)
            .spacing(GAP)
            .width(Length::Fill)
            .height(Length::Fill)
            .boxed()
    }
}

impl Wireframe {
    pub(super) fn from_map(map: &EditorMap) -> Rc<Self> {
        let mut lines = [Vec::new(), Vec::new(), Vec::new()];
        let mut min = [f32::INFINITY; 2];
        let mut max = [f32::NEG_INFINITY; 2];
        for line in map.lines.values() {
            let (Some(a), Some(b)) = (map.vertices.get(line.v1), map.vertices.get(line.v2)) else {
                continue;
            };
            let group = if line.special != 0 {
                2
            } else {
                usize::from(line.back.is_some())
            };
            lines[group].push([a.x, -a.y, b.x, -b.y]);
            for vertex in [a, b] {
                min[0] = min[0].min(vertex.x);
                min[1] = min[1].min(-vertex.y);
                max[0] = max[0].max(vertex.x);
                max[1] = max[1].max(-vertex.y);
            }
        }
        let (origin, size) = if min[0].is_finite() {
            let width = (max[0] - min[0]).max(1.);
            let height = (max[1] - min[1]).max(1.);
            let pad = width.max(height) * 0.04;
            (
                [min[0] - pad, min[1] - pad],
                [width + 2. * pad, height + 2. * pad],
            )
        } else {
            ([0.; 2], [1.; 2])
        };
        Rc::new(Self {
            lines,
            origin,
            size,
            strokes: Cache::new(),
            drawn: Cell::new(None),
        })
    }
}

impl canvas::Program<Message, Theme, Renderer> for WireframeView<'_> {
    type State = ();

    fn draw(
        &self,
        _: &(),
        renderer: &Renderer,
        theme: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<Geometry> {
        let Wireframe {
            lines,
            origin,
            size,
            strokes,
            drawn,
        } = self.wireframe;
        let canvas = CanvasColors::from_theme(theme);
        let colours = [canvas.one_sided, canvas.two_sided, canvas.special];
        if drawn.replace(Some(colours)) != Some(colours) {
            strokes.clear();
        }
        let scale = (bounds.width / size[0]).min(bounds.height / size[1]);
        let offset = [
            (bounds.width - size[0] * scale) * 0.5,
            (bounds.height - size[1] * scale) * 0.5,
        ];
        let place = |x: f32, y: f32| {
            Point::new(
                offset[0] + (x - origin[0]) * scale,
                offset[1] + (y - origin[1]) * scale,
            )
        };
        let geometry = strokes.draw(renderer, bounds.size(), |frame| {
            for (group, colour) in lines.iter().zip(colours) {
                let path = Path::new(|builder| {
                    for &[x0, y0, x1, y1] in group {
                        builder.move_to(place(x0, y0));
                        builder.line_to(place(x1, y1));
                    }
                });
                frame.stroke(
                    &path,
                    Stroke::default()
                        .with_color(CanvasColors::color(colour))
                        .with_width(1.),
                );
            }
        });
        vec![geometry]
    }
}
