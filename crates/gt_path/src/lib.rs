//! Paths for many units at once. So far: the walk grid, and A* over it.

// Until the planner and the plugin use these modules' crate-side surface.
#[allow(dead_code)]
mod grid;
#[allow(dead_code)]
mod search;
#[allow(dead_code)]
mod tiles;

pub use grid::{BLOCKED, Grid, OPEN};
