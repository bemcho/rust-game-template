//! Paths for many units at once. So far: the walk grid, with a cost and a clearance per cell.

// Until the planner and the plugin use the grid's crate-side surface.
#[allow(dead_code)]
mod grid;

pub use grid::{BLOCKED, Grid, OPEN};
