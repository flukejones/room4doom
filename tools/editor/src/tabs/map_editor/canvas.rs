//! The map canvas: pointer capture in local logical coordinates, drawn as one GPU primitive.
use iced::widget::shader::{self, Action};
use iced::{Event, Point, Rectangle, keyboard, mouse, touch};
use ui_common::appearance::CanvasColors;

use super::gesture::{PointerEvent, PointerKind};
use super::{MapTab, Message};
use crate::level_editor::tool::Tool;
use crate::render::pipeline::MapPrimitive;
use crate::render::sync::frame_uniforms;

/// A captured drag and the modifiers mouse events do not carry.
#[derive(Default)]
pub(crate) struct CanvasState {
    pressed: Option<mouse::Button>,
    finger: Option<touch::Finger>,
    last: [f32; 2],
    inside: bool,
    modifiers: keyboard::Modifiers,
}

pub(crate) struct MapCanvas<'a> {
    pub(crate) tab: &'a MapTab,
    pub(crate) colours: CanvasColors,
}

fn local(position: Point, bounds: Rectangle) -> [f32; 2] {
    [position.x - bounds.x, position.y - bounds.y]
}

impl CanvasState {
    fn publish(&self, kind: PointerKind, pos: [f32; 2]) -> Action<Message> {
        Action::publish(Message::Pointer(PointerEvent {
            kind,
            pos,
            modifiers: self.modifiers,
        }))
    }

    fn press(&mut self, button: mouse::Button, at: [f32; 2]) -> Action<Message> {
        self.last = at;
        if button == mouse::Button::Right {
            return Action::publish(Message::ContextMenu(Point::new(at[0], at[1]))).and_capture();
        }
        self.pressed = Some(button);
        self.publish(PointerKind::Press(button), at).and_capture()
    }

    fn moved(&mut self, at: [f32; 2], over: bool) -> Option<Action<Message>> {
        if self.pressed.is_some() {
            self.last = at;
            return Some(self.publish(PointerKind::Move, at).and_capture());
        }
        if over {
            self.inside = true;
            self.last = at;
            return Some(self.publish(PointerKind::Move, at));
        }
        self.left()
    }

    fn release(&mut self, button: mouse::Button) -> Option<Action<Message>> {
        if self.pressed != Some(button) {
            return None;
        }
        self.pressed = None;
        Some(
            self.publish(PointerKind::Release(button), self.last)
                .and_capture(),
        )
    }

    fn left(&mut self) -> Option<Action<Message>> {
        if !self.inside || self.pressed.is_some() {
            return None;
        }
        self.inside = false;
        Some(self.publish(PointerKind::Leave, self.last))
    }
}

impl shader::Program<Message> for MapCanvas<'_> {
    type State = CanvasState;
    type Primitive = MapPrimitive;

    fn update(
        &self,
        state: &mut CanvasState,
        event: &Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<Action<Message>> {
        match event {
            Event::Keyboard(keyboard::Event::ModifiersChanged(modifiers)) => {
                state.modifiers = *modifiers;
                None
            }
            Event::Mouse(mouse::Event::ButtonPressed(button)) => {
                let at = cursor.position_over(bounds)?;
                Some(state.press(*button, local(at, bounds)))
            }
            Event::Mouse(mouse::Event::CursorMoved {
                position,
            }) => state.moved(local(*position, bounds), cursor.is_over(bounds)),
            Event::Mouse(mouse::Event::ButtonReleased(button)) => state.release(*button),
            Event::Mouse(mouse::Event::CursorLeft) => state.left(),
            Event::Mouse(mouse::Event::WheelScrolled {
                delta,
            }) => {
                let at = cursor.position_over(bounds)?;
                let (delta, pixels) = match *delta {
                    mouse::ScrollDelta::Lines {
                        x,
                        y,
                    } => ([x, y], false),
                    mouse::ScrollDelta::Pixels {
                        x,
                        y,
                    } => ([x, y], true),
                };
                let wheel = PointerKind::Wheel {
                    delta,
                    pixels,
                };
                Some(state.publish(wheel, local(at, bounds)).and_capture())
            }
            Event::Touch(touch::Event::FingerPressed {
                id,
                position,
            }) => {
                if state.finger.is_some() || !bounds.contains(*position) {
                    return None;
                }
                state.finger = Some(*id);
                Some(state.press(mouse::Button::Left, local(*position, bounds)))
            }
            Event::Touch(touch::Event::FingerMoved {
                id,
                position,
            }) if state.finger == Some(*id) => state.moved(local(*position, bounds), true),
            Event::Touch(
                touch::Event::FingerLifted {
                    id,
                    ..
                }
                | touch::Event::FingerLost {
                    id,
                    ..
                },
            ) if state.finger == Some(*id) => {
                state.finger = None;
                state.release(mouse::Button::Left)
            }
            _ => None,
        }
    }

    fn draw(&self, _: &CanvasState, _: mouse::Cursor, _: Rectangle) -> MapPrimitive {
        MapPrimitive {
            owner: self.tab.document.owner.clone(),
            scene: self.tab.document.render.scene.clone(),
            frame: frame_uniforms(&self.tab.editor, &self.colours),
        }
    }

    fn mouse_interaction(
        &self,
        state: &CanvasState,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> mouse::Interaction {
        if state.pressed.is_some() && self.tab.document.gestures.grabbing() {
            return mouse::Interaction::Grabbing;
        }
        if !cursor.is_over(bounds) {
            return mouse::Interaction::None;
        }
        match self.tab.editor.tool {
            Tool::Draw(_) | Tool::Thing | Tool::Sector => mouse::Interaction::Crosshair,
            Tool::Select(_) | Tool::Launch => mouse::Interaction::Idle,
        }
    }
}
