//! Paths for many units at once. So far: the walk grid, A* over it, and the flow
//! field that steers units along a path.

// Until the planner and the plugin use these modules' crate-side surface.
#[allow(dead_code)]
mod field;
#[allow(dead_code)]
mod grid;
#[allow(dead_code)]
mod search;
#[allow(dead_code)]
mod tiles;

pub use field::{Field, Steer};
pub use grid::{BLOCKED, Grid, OPEN};
