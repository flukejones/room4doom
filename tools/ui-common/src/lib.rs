//! Shared Iced widgets, theme choice and native chrome for the room4doom tools.

pub mod appearance;
#[cfg(target_os = "macos")]
mod appkit;
pub mod draft;
pub mod form;
pub mod frame_view;
#[cfg(target_os = "macos")]
mod glass;
pub mod icons;
mod intercept;
pub mod menu;
pub mod metrics;
pub mod overlay;
#[cfg(target_os = "macos")]
pub mod pinch;
pub mod splitter;
pub mod virtual_list;
pub mod widgets;
pub mod window;

use std::sync::atomic::{AtomicU64, Ordering};

pub use iced::Element;
pub use intercept::intercept_keys;

// Never reused: a reinstalled subscription restarts, a new frame view gets a fresh texture.
fn next_id() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

#[expect(
    clippy::cast_precision_loss,
    reason = "menu and list row counts stay far below 2^24"
)]
fn rows_height(rows: usize, row_height: f32) -> f32 {
    rows as f32 * row_height
}
