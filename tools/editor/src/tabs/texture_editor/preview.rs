//! The composite preview: fitted drawing, texel picking and patch dragging.

use iced::widget::Widget as _;
use iced::widget::canvas::{self, Canvas, Frame, Geometry, Image};
use iced::widget::image::{FilterMethod, Handle};
use iced::{Event, Length, Point, Rectangle, Renderer, Size, Theme, mouse};
use ui_common::Element;
use ui_common::draft::Draft;

use super::actions::offset;
use super::{Message, PatchDrag, TextureTab};
use crate::app::session::Session;
use crate::assets::patch_dims;

/// Room left around the fitted texture.
const MARGIN: f32 = 16.;
const MAX_ZOOM: f32 = 8.;

/// Whether a press on the preview is still held.
#[derive(Default)]
struct Dragging(bool);

/// Draws a texture at the largest whole zoom that fits and reports presses in texels.
struct PreviewCanvas<'a> {
    image: &'a Handle,
    size: [u32; 2],
}

pub(super) fn preview(image: &Handle, size: [u32; 2]) -> Element<'_, Message> {
    Canvas::new(PreviewCanvas {
        image,
        size,
    })
    .width(Length::Fill)
    .height(Length::Fill)
    .boxed()
}

impl PreviewCanvas<'_> {
    /// Whole-number zoom and the top-left of the centred texture within `bounds`.
    #[expect(
        clippy::cast_precision_loss,
        reason = "texture sizes are at most 4096 texels"
    )]
    fn fit(&self, bounds: Size) -> (f32, Point) {
        let [width, height] = self.size.map(|side| side.max(1) as f32);
        let zoom = ((bounds.width - MARGIN).max(1.) / width)
            .min((bounds.height - MARGIN).max(1.) / height)
            .clamp(1., MAX_ZOOM)
            .floor();
        let origin = Point::new(
            (bounds.width - width * zoom) * 0.5,
            (bounds.height - height * zoom) * 0.5,
        );
        (zoom, origin)
    }

    #[expect(
        clippy::cast_possible_truncation,
        reason = "a pointer position is rounded down to a texel"
    )]
    fn texel(&self, bounds: Rectangle, position: Point) -> [i32; 2] {
        let (zoom, origin) = self.fit(bounds.size());
        [
            ((position.x - bounds.x - origin.x) / zoom).floor() as i32,
            ((position.y - bounds.y - origin.y) / zoom).floor() as i32,
        ]
    }
}

impl canvas::Program<Message, Theme, Renderer> for PreviewCanvas<'_> {
    type State = Dragging;

    fn update(
        &self,
        state: &mut Dragging,
        event: &Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<canvas::Action<Message>> {
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let at = cursor.position_over(bounds)?;
                state.0 = true;
                let press = Message::PreviewPress(self.texel(bounds, at));
                Some(canvas::Action::publish(press).and_capture())
            }
            Event::Mouse(mouse::Event::CursorMoved {
                position,
            }) if state.0 => {
                let drag = Message::PreviewDrag(self.texel(bounds, *position));
                Some(canvas::Action::publish(drag).and_capture())
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if state.0 => {
                state.0 = false;
                Some(canvas::Action::publish(Message::PreviewRelease).and_capture())
            }
            _ => None,
        }
    }

    #[expect(
        clippy::cast_precision_loss,
        reason = "texture sizes are at most 4096 texels"
    )]
    fn draw(
        &self,
        _: &Dragging,
        renderer: &Renderer,
        _: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        let (zoom, origin) = self.fit(bounds.size());
        let size = Size::new(self.size[0] as f32 * zoom, self.size[1] as f32 * zoom);
        frame.draw_image(
            Rectangle::new(origin, size),
            Image::new(self.image).filter_method(FilterMethod::Nearest),
        );
        vec![frame.into_geometry()]
    }
}

impl TextureTab {
    /// Select the topmost patch under `texel` and hold it for dragging.
    pub(super) fn preview_press(&mut self, session: &Session, texel: [i32; 2]) {
        let hit = self.current.and_then(|index| {
            let assets = session.assets.as_ref()?;
            let wad = session.wad_data.as_ref()?;
            let def = assets.textures().get(index)?;
            def.patches
                .iter()
                .enumerate()
                .rev()
                .find_map(|(slot, patch)| {
                    let (width, height) =
                        patch_dims(assets.imported_patches(), wad, patch.patch.as_str())?;
                    let width = i32::try_from(width).ok()?;
                    let height = i32::try_from(height).ok()?;
                    (texel[0] >= patch.origin_x
                        && texel[0] < patch.origin_x + width
                        && texel[1] >= patch.origin_y
                        && texel[1] < patch.origin_y + height)
                        .then(|| {
                            (
                                slot,
                                [texel[0] - patch.origin_x, texel[1] - patch.origin_y],
                                patch.patch,
                            )
                        })
                })
        });
        if let Some((patch, grab, name)) = hit {
            self.selected_patch = Some(patch);
            self.patch_name = Draft::new(name.as_str().to_owned());
            self.drag = Some(PatchDrag {
                patch,
                grab,
                recorded: false,
            });
        } else {
            self.selected_patch = None;
            self.drag = None;
        }
    }

    /// The held patch follows the pointer by its grabbed texel; history records once per drag.
    pub(super) fn preview_drag(&mut self, session: &mut Session, texel: [i32; 2]) {
        let (Some(drag), Some(index)) = (&mut self.drag, self.current) else {
            return;
        };
        let Some(assets) = session.assets.as_mut() else {
            return;
        };
        let Some(placement) = assets
            .textures()
            .get(index)
            .and_then(|def| def.patches.get(drag.patch))
        else {
            return;
        };
        let origin = [
            offset(texel[0], -drag.grab[0]),
            offset(texel[1], -drag.grab[1]),
        ];
        if [placement.origin_x, placement.origin_y] == origin {
            return;
        }
        if !drag.recorded {
            self.history.record(assets);
            drag.recorded = true;
        }
        let Some(placement) = assets
            .texture_mut(index)
            .and_then(|def| def.patches.get_mut(drag.patch))
        else {
            return;
        };
        placement.origin_x = origin[0];
        placement.origin_y = origin[1];
        session.assets_dirty = true;
    }
}
