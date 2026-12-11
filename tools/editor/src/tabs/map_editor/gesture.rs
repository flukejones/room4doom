//! Canvas pointer gestures: presses, drags past the slop, double clicks, wheel and pinch, turned into map commands.

use std::mem;

use iced::advanced::mouse::{Click, click};
use iced::{Point, keyboard, mouse};
use ui_common::appearance::CanvasColors;

use super::{MapCommand, MapTab};
use crate::app::action::Action;
use crate::app::session::Session;

/// Pointer travel before a press becomes a drag, in logical pixels.
const DRAG_SLOP: f32 = 3.;
/// Logical pixels one wheel line scrolls.
const LINE_WHEEL_PX: f32 = 40.;
/// Smallest per-event pinch factor; a larger inward pinch would invert the zoom.
#[cfg(target_os = "macos")]
const PINCH_MIN: f32 = 0.01;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum PointerKind {
    Press(mouse::Button),
    Release(mouse::Button),
    Move,
    Wheel { delta: [f32; 2], pixels: bool },
    Leave,
}

/// A canvas pointer event in local logical coordinates; positions are unclamped while a press is captured.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PointerEvent {
    pub kind: PointerKind,
    pub pos: [f32; 2],
    pub modifiers: keyboard::Modifiers,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum GestureKind {
    Edit,
    Pan,
    Orbit,
}

/// A press in progress on the canvas.
#[derive(Clone, Copy)]
struct Gesture {
    kind: GestureKind,
    start: [f32; 2],
    last: [f32; 2],
    toggle: bool,
    dragging: bool,
}

/// Pointer state carried between canvas events.
#[derive(Default)]
pub(crate) struct Gestures {
    active: Option<Gesture>,
    /// A shift-wheel orbit is under way, so its pivot is already set.
    scroll_orbit: bool,
    last_click: Option<Click>,
    /// The pointer while it is over the canvas, for the coordinates label.
    pub(super) hover_at: Option<[f32; 2]>,
    /// The last pointer position over the canvas; pinches zoom about it.
    #[cfg(target_os = "macos")]
    at: [f32; 2],
}

impl Gestures {
    /// A pan or orbit holds the pointer.
    pub(super) fn grabbing(&self) -> bool {
        self.active
            .is_some_and(|gesture| matches!(gesture.kind, GestureKind::Pan | GestureKind::Orbit))
    }

    /// Abandon the gesture in flight; true when it was an edit drag the editor must discard.
    pub(super) fn cancel(&mut self) -> bool {
        self.scroll_orbit = false;
        self.hover_at = None;
        self.active
            .take()
            .is_some_and(|gesture| gesture.kind == GestureKind::Edit && gesture.dragging)
    }
}

pub(super) fn pointer(
    tab: &mut MapTab,
    session: &mut Session,
    colours: &CanvasColors,
    event: PointerEvent,
) -> Action {
    let PointerEvent {
        kind,
        pos,
        modifiers,
    } = event;
    #[cfg(target_os = "macos")]
    if kind != PointerKind::Leave {
        tab.document.gestures.at = pos;
    }
    match kind {
        PointerKind::Press(button) => press(tab, session, colours, button, pos, modifiers),
        PointerKind::Move => moved(tab, session, colours, pos),
        PointerKind::Release(_) => release(tab, session, colours, pos),
        PointerKind::Wheel {
            delta,
            pixels,
        } => wheel(tab, session, colours, delta, pixels, pos, modifiers),
        PointerKind::Leave => {
            tab.document.gestures.hover_at = None;
            Action::None
        }
    }
}

fn press(
    tab: &mut MapTab,
    session: &mut Session,
    colours: &CanvasColors,
    button: mouse::Button,
    pos: [f32; 2],
    modifiers: keyboard::Modifiers,
) -> Action {
    tab.dismiss();
    tab.commit_draft(session, colours);
    if tab.document.line_drag.is_some() {
        return Action::None;
    }
    let pressed = Click::new(
        Point::new(pos[0], pos[1]),
        button,
        tab.document.gestures.last_click,
    );
    tab.document.gestures.last_click = Some(pressed);
    if button == mouse::Button::Left && pressed.kind() == click::Kind::Double {
        let [x, y] = pos;
        return tab.dispatch(session, colours, &[MapCommand::DoubleClicked(x, y)]);
    }
    let mut action = Action::None;
    let kind = match button {
        mouse::Button::Left if modifiers.shift() => {
            let [x, y] = pos;
            action = tab.dispatch(session, colours, &[MapCommand::OrbitStart(x, y)]);
            GestureKind::Orbit
        }
        mouse::Button::Middle => GestureKind::Pan,
        mouse::Button::Left if modifiers.alt() => GestureKind::Pan,
        mouse::Button::Left => GestureKind::Edit,
        _ => return Action::None,
    };
    tab.document.gestures.active = Some(Gesture {
        kind,
        start: pos,
        last: pos,
        toggle: modifiers.shift() || modifiers.control() || modifiers.logo(),
        dragging: false,
    });
    action
}

fn moved(tab: &mut MapTab, session: &mut Session, colours: &CanvasColors, pos: [f32; 2]) -> Action {
    if tab.document.trim.is_some() {
        return Action::None;
    }
    let [x, y] = pos;
    let Some(mut gesture) = tab.document.gestures.active else {
        if tab.document.gestures.hover_at == Some(pos) {
            return Action::None;
        }
        tab.document.gestures.hover_at = Some(pos);
        tab.document.gestures.scroll_orbit = false;
        return tab.dispatch(session, colours, &[MapCommand::Hover(x, y)]);
    };
    let [dx, dy] = [x - gesture.last[0], y - gesture.last[1]];
    let action = match gesture.kind {
        GestureKind::Pan => tab.dispatch(session, colours, &[MapCommand::Pan(dx, dy)]),
        GestureKind::Orbit => tab.dispatch(session, colours, &[MapCommand::Orbit(dx, dy)]),
        GestureKind::Edit => {
            let drag = MapCommand::ToolDrag(x, y);
            let travel = [x - gesture.start[0], y - gesture.start[1]];
            if gesture.dragging {
                tab.dispatch(session, colours, &[drag])
            } else if travel[0].abs() > DRAG_SLOP || travel[1].abs() > DRAG_SLOP {
                gesture.dragging = true;
                let [sx, sy] = gesture.start;
                let start = MapCommand::ToolDragStart(sx, sy, gesture.toggle);
                tab.dispatch(session, colours, &[start, drag])
            } else {
                Action::None
            }
        }
    };
    gesture.last = pos;
    tab.document.gestures.active = Some(gesture);
    let [width, height] = tab.editor.camera.viewport();
    let inside = (0. ..width).contains(&x) && (0. ..height).contains(&y);
    tab.document.gestures.hover_at = inside.then_some(pos);
    action
}

fn release(
    tab: &mut MapTab,
    session: &mut Session,
    colours: &CanvasColors,
    pos: [f32; 2],
) -> Action {
    if tab.document.trim.is_some() {
        tab.cancel_gesture();
        return Action::None;
    }
    let Some(gesture) = tab.document.gestures.active.take() else {
        return Action::None;
    };
    if gesture.kind != GestureKind::Edit {
        return Action::None;
    }
    let [x, y] = pos;
    let command = if gesture.dragging {
        MapCommand::ToolDragEnd(x, y)
    } else {
        MapCommand::ToolClick(x, y, gesture.toggle)
    };
    tab.dispatch(session, colours, &[command])
}

fn wheel(
    tab: &mut MapTab,
    session: &mut Session,
    colours: &CanvasColors,
    delta: [f32; 2],
    pixels: bool,
    pos: [f32; 2],
    modifiers: keyboard::Modifiers,
) -> Action {
    if tab.document.trim.is_some() {
        return Action::None;
    }
    let scale = if pixels { 1. } else { LINE_WHEEL_PX };
    let [dx, dy] = [delta[0] * scale, delta[1] * scale];
    let [x, y] = pos;
    if modifiers.shift() {
        let orbit = MapCommand::Orbit(dx, dy);
        if mem::replace(&mut tab.document.gestures.scroll_orbit, true) {
            return tab.dispatch(session, colours, &[orbit]);
        }
        return tab.dispatch(session, colours, &[MapCommand::OrbitStart(x, y), orbit]);
    }
    tab.document.gestures.scroll_orbit = false;
    let command = if modifiers.control() || !pixels {
        MapCommand::ZoomAt(dy, x, y)
    } else {
        MapCommand::Pan(dx, dy)
    };
    tab.dispatch(session, colours, &[command])
}

/// Zoom about the last pointer position by one pinch step.
#[cfg(target_os = "macos")]
pub(super) fn pinch(tab: &mut MapTab, session: &mut Session, colours: &CanvasColors, delta: f32) {
    let damage = tab
        .editor
        .handle_pinch((1. + delta).max(PINCH_MIN), tab.document.gestures.at);
    tab.apply(session, colours, damage);
}
