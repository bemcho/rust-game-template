//! Paths for many units at once: a walk grid, background group orders, and shared
//! flow fields that steer units to their slots.

// Until replanning uses the remaining crate-side field surface.
#[allow(dead_code)]
mod field;
mod grid;
mod plan;
mod plugin;
mod queue;
mod search;
mod spread;
mod tiles;

pub use field::{Field, Steer};
pub use grid::{BLOCKED, Grid, OPEN};
pub use plan::{Agent, Limits, OrderPlan, PlanTiming, UnitPlan, plan_order};
pub use plugin::{
    Arrived, MoveOrder, NavAgent, NavDirection, NavGrid, NavOrder, NavStats, PathFailed,
    PathPlugin, PathSystems,
};
