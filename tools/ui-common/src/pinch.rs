//! Trackpad magnification for one window; Iced reports no magnify event.

use std::hash::{Hash, Hasher};
use std::ptr::NonNull;

use async_channel::{Receiver, Sender};
use block2::RcBlock;
use iced::window::{self, Window};
use iced::{Subscription, Task};
use objc2::MainThreadMarker;
use objc2::rc::Weak;
use objc2_app_kit::{NSEvent, NSEventMask};

use crate::appkit::ns_window;
use crate::next_id;

/// Smallest per-event zoom factor; a larger inward pinch would invert the zoom.
const MIN_FACTOR: f32 = 0.01;

#[derive(Clone)]
pub struct Pinch {
    id: u64,
    deltas: Receiver<f32>,
}

impl Pinch {
    // window::run skips an unopened window; call after the window's Opened event.
    pub fn install(window: window::Id) -> (Self, Task<()>) {
        let (sender, deltas) = async_channel::unbounded();
        let task = window::run(window, move |handle| monitor(handle, sender));
        (
            Self {
                id: next_id(),
                deltas,
            },
            task,
        )
    }

    pub fn subscription(&self) -> Subscription<f32> {
        Subscription::run_with(self.clone(), deltas)
    }
}

/// The zoom factor one magnification `delta` applies.
pub fn factor(delta: f32) -> f32 {
    (1. + delta).max(MIN_FACTOR)
}

impl Hash for Pinch {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.id.hash(state);
    }
}

fn monitor(handle: &dyn Window, deltas: Sender<f32>) {
    let mtm = MainThreadMarker::new().expect("window::run runs on the main thread");
    let target = Weak::from_retained(&ns_window(handle));
    // AppKit retains the monitor until `removeMonitor:`, never called: each install leaks one.
    let block = RcBlock::new(move |pointer: NonNull<NSEvent>| -> *mut NSEvent {
        // SAFETY: AppKit passes monitors a valid event.
        let event = unsafe { pointer.as_ref() };
        if event
            .window(mtm)
            .is_some_and(|window| Some(window) == target.load())
        {
            #[expect(
                clippy::cast_possible_truncation,
                reason = "magnification deltas are small fractions"
            )]
            let delta = event.magnification() as f32;
            let _ = deltas.try_send(delta);
        }
        pointer.as_ptr()
    });
    // SAFETY: the handler returns the valid event it was given.
    unsafe { NSEvent::addLocalMonitorForEventsMatchingMask_handler(NSEventMask::Magnify, &block) };
}

fn deltas(pinch: &Pinch) -> Receiver<f32> {
    pinch.deltas.clone()
}
