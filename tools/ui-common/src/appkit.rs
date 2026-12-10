//! The AppKit window behind an open Iced window.

use iced::window::Window;
use iced::window::raw_window_handle::RawWindowHandle;
use objc2::rc::Retained;
use objc2_app_kit::{NSView, NSWindow};

/// The window's `NSWindow`; call only from a `window::run` closure.
pub(crate) fn ns_window(handle: &dyn Window) -> Retained<NSWindow> {
    let RawWindowHandle::AppKit(appkit) = handle
        .window_handle()
        .expect("an open window has a handle")
        .as_raw()
    else {
        unreachable!("macOS windows have AppKit handles");
    };
    // SAFETY: an AppKit handle's `ns_view` is a live `NSView` while its window is open.
    let view = unsafe { appkit.ns_view.cast::<NSView>().as_ref() };
    view.window()
        .expect("an open window's content view is in it")
}
