//! Solids, a spatial index and unit separation on the ground plane (x, z), for games with many units.
//! The game keeps movement, pathfinding and heights.

// Nothing public reaches the indexes until the plugin does.
#[cfg_attr(not(test), expect(dead_code))]
mod cells;
mod shape;
#[cfg_attr(not(test), expect(dead_code))]
mod solids;
#[cfg_attr(not(test), expect(dead_code))]
mod units;

pub use shape::{Footprint, Shape};
pub use units::SeparationRules;
