//! Window settings and parenting shared by the tools.

#[cfg(target_os = "macos")]
use iced::Task;
use iced::widget::text::LineHeight;
use iced::window::Settings;
#[cfg(target_os = "macos")]
use iced::window::settings::PlatformSpecific;
#[cfg(target_os = "macos")]
use iced::window::{self, Window};
use iced::{Pixels, Size};
#[cfg(target_os = "macos")]
use objc2::MainThreadMarker;
#[cfg(target_os = "macos")]
use objc2_app_kit::{NSApplication, NSWindowOrderingMode, NSWindowTabbingMode};

#[cfg(target_os = "macos")]
use crate::appkit::ns_window;
#[cfg(target_os = "macos")]
use crate::glass;
use crate::metrics::{LINE_HEIGHT, TEXT_SIZE};

/// Application settings carrying the text size and line height every widget falls back to.
pub fn app_settings() -> iced::Settings {
    iced::Settings {
        text_size: Pixels(TEXT_SIZE),
        line_height: LineHeight::Absolute(Pixels(LINE_HEIGHT)),
        ..iced::Settings::default()
    }
}

pub fn settings(size: Size, min_size: Option<Size>) -> Settings {
    Settings {
        size,
        min_size,
        exit_on_close_request: false,
        ..Settings::default()
    }
}

/// Make `child` a child window of `parent`, kept out of its tabs; run before `child` first shows.
#[cfg(target_os = "macos")]
pub fn attach(parent: window::Id, child: window::Id) -> Task<()> {
    window::run(parent, |handle| ns_window(handle).windowNumber())
        .then(move |number| window::run(child, move |handle| adopt(handle, number)))
}

/// `settings` for a window with glass: see-through, its content running under a transparent titlebar so the glass spans it.
#[cfg(target_os = "macos")]
pub fn glass_settings(settings: Settings) -> Settings {
    Settings {
        transparent: true,
        platform_specific: PlatformSpecific {
            titlebar_transparent: true,
            fullsize_content_view: true,
            ..settings.platform_specific
        },
        ..settings
    }
}

/// Put glass beneath `id`'s content, once; the window needs [`glass_settings`] for it to show.
#[cfg(target_os = "macos")]
pub fn add_glass(id: window::Id) -> Task<()> {
    window::run(id, glass::add)
}

/// Height of `id`'s titlebar, which content runs under in a window made with [`glass_settings`].
#[cfg(target_os = "macos")]
pub fn titlebar_height(id: window::Id) -> Task<f32> {
    window::run(id, |handle| {
        let window = ns_window(handle);
        #[expect(
            clippy::cast_possible_truncation,
            reason = "a titlebar is tens of points tall"
        )]
        let height = (window.frame().size.height - window.contentLayoutRect().size.height) as f32;
        height
    })
}

#[cfg(target_os = "macos")]
fn adopt(handle: &dyn Window, parent: isize) {
    let mtm = MainThreadMarker::new().expect("window::run runs on the main thread");
    let child = ns_window(handle);
    child.setTabbingMode(NSWindowTabbingMode::Disallowed);
    if let Some(parent) = NSApplication::sharedApplication(mtm).windowWithWindowNumber(parent) {
        // SAFETY: `child` is a different window and holds no windows of its own.
        unsafe { parent.addChildWindow_ordered(&child, NSWindowOrderingMode::Above) };
    }
}
