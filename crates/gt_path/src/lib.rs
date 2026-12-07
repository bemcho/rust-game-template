//! Paths for many units at once. So far: the walk grid, and the planner of a move
//! order, which gives each unit a slot at the goal and a flow field that leads there.

// Until the plugin uses these modules' crate-side surface.
#[allow(dead_code)]
mod field;
#[allow(dead_code)]
mod grid;
mod plan;
mod queue;
#[allow(dead_code)]
mod search;
mod spread;
#[allow(dead_code)]
mod tiles;

pub use field::{Field, Steer};
pub use grid::{BLOCKED, Grid, OPEN};
pub use plan::{Agent, Limits, OrderPlan, PlanTiming, UnitPlan, plan_order};
