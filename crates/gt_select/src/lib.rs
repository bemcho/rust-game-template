//! Shared click and drag selection geometry.

mod geometry;
pub use geometry::{DRAG_PIXELS, hits_outline, in_box, is_drag, pick};

#[cfg(feature = "bevy")]
pub mod plugin;
