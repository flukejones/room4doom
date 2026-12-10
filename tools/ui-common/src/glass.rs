//! The `NSVisualEffectView` that shows a window's glass beneath its Iced content.

use std::ptr;

use iced::window::Window;
use objc2::rc::Retained;
use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{
    NSAutoresizingMaskOptions, NSResponder, NSView, NSVisualEffectBlendingMode,
    NSVisualEffectMaterial, NSVisualEffectState, NSVisualEffectView, NSWindowOrderingMode,
};
use objc2_foundation::{NSObject, NSPoint};

use crate::appkit::ns_window;

define_class!(
    // SAFETY: `NSVisualEffectView` has no subclassing requirements, and `hitTest:` keeps its signature.
    #[unsafe(super(NSVisualEffectView, NSView, NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "Room4DoomGlassView"]
    struct GlassView;

    impl GlassView {
        // A subview is hit-tested before its superview; declining keeps every click on winit's view.
        #[unsafe(method(hitTest:))]
        fn hit_test(&self, point: NSPoint) -> *mut NSView {
            ptr::null_mut()
        }
    }
);

impl GlassView {
    /// Add a glass view filling `host`, beneath everything `host` draws.
    fn install(mtm: MainThreadMarker, host: &NSView) {
        // SAFETY: `initWithFrame:` is `NSView`'s designated initializer.
        let view: Retained<Self> =
            unsafe { msg_send![Self::alloc(mtm), initWithFrame: host.bounds()] };
        view.setMaterial(NSVisualEffectMaterial::UnderWindowBackground);
        view.setBlendingMode(NSVisualEffectBlendingMode::BehindWindow);
        view.setState(NSVisualEffectState::FollowsWindowActiveState);
        view.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable
                | NSAutoresizingMaskOptions::ViewHeightSizable,
        );
        host.addSubview_positioned_relativeTo(&view, NSWindowOrderingMode::Below, None);
        view.setWantsLayer(true);
        // wgpu's CAMetalLayer is a plain sublayer of `host`, which AppKit stacks below subview layers.
        view.layer()
            .expect("a layer-backed view has a layer")
            .setZPosition(-1.);
    }
}

/// Put glass beneath the window's content; its material follows the window's light or dark appearance.
pub(crate) fn add(handle: &dyn Window) {
    let mtm = MainThreadMarker::new().expect("window::run runs on the main thread");
    if let Some(content) = ns_window(handle).contentView() {
        GlassView::install(mtm, &content);
    }
}
