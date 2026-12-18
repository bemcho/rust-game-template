//! Shared click and drag selection geometry, and the box a pointer's ray enters first.

mod geometry;
pub use geometry::{DRAG_PIXELS, first_hit, hits_outline, in_box, is_drag, pick, ray_enters_box};

#[cfg(feature = "bevy")]
pub mod plugin;
