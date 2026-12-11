//! Canvas pointer rules the tools share: when a press becomes a drag, and what a scroll means.

use iced::keyboard::Modifiers;
use iced::mouse::ScrollDelta;

/// Pointer travel before a press becomes a drag, in logical pixels.
const DRAG_SLOP: f32 = 3.;
/// Logical pixels one wheel line scrolls.
const LINE_WHEEL_PX: f32 = 40.;

/// A scroll over a canvas, in logical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Scroll {
    Pan([f32; 2]),
    Zoom(f32),
}

/// A press whose pointer has travelled `travel` logical pixels is a drag.
pub fn past_slop(travel: [f32; 2]) -> bool {
    travel[0].hypot(travel[1]) > DRAG_SLOP
}

/// `delta` in logical pixels.
pub fn pixels(delta: ScrollDelta) -> [f32; 2] {
    match delta {
        ScrollDelta::Lines {
            x,
            y,
        } => [x * LINE_WHEEL_PX, y * LINE_WHEEL_PX],
        ScrollDelta::Pixels {
            x,
            y,
        } => [x, y],
    }
}

/// Trackpad scrolls pan; wheel lines and Ctrl-scrolls zoom.
pub fn scroll(delta: ScrollDelta, modifiers: Modifiers) -> Scroll {
    let moved = pixels(delta);
    let trackpad = matches!(delta, ScrollDelta::Pixels { .. });
    if trackpad && !modifiers.control() {
        Scroll::Pan(moved)
    } else {
        Scroll::Zoom(moved[1])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trackpad_pans_while_wheels_and_control_zoom() {
        let trackpad = ScrollDelta::Pixels {
            x: 3.,
            y: -5.,
        };
        let wheel = ScrollDelta::Lines {
            x: 0.,
            y: 2.,
        };
        assert_eq!(
            scroll(trackpad, Modifiers::default()),
            Scroll::Pan([3., -5.])
        );
        assert_eq!(scroll(trackpad, Modifiers::CTRL), Scroll::Zoom(-5.));
        assert_eq!(scroll(wheel, Modifiers::default()), Scroll::Zoom(80.));
    }

    #[test]
    fn a_drag_starts_past_three_pixels_in_any_direction() {
        assert!(
            !past_slop([2., 2.]),
            "2.8 px of diagonal travel stays a press"
        );
        assert!(past_slop([2.5, 2.5]), "3.5 px of diagonal travel drags");
        assert!(past_slop([0., -3.5]));
    }
}
