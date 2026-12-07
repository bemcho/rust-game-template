//! Solids, a spatial index and unit separation on the ground plane (x, z), for games with many units.
//! The game keeps movement, pathfinding and heights.

mod shape;

pub use shape::{Footprint, Shape};
