//! Paths in two models that share nothing. For many units: a walk grid over the whole
//! map, group orders planned in the background, and shared flow fields that steer units
//! to their slots. For one mover: a trip searched on a grid the size of the trip, which
//! the game fills when it asks.

mod field;
mod flat;
mod grid;
mod plan;
mod plugin;
mod queue;
mod search;
mod spread;
mod tiles;
mod trip;

pub use field::{Field, Steer};
pub use grid::{BLOCKED, Grid, OPEN};
pub use plan::{Agent, Limits, OrderPlan, PlanTiming, UnitPlan, plan_order};
pub use plugin::{
    Arrived, MoveOrder, NavAgent, NavDirection, NavGrid, NavOrder, NavStats, PathFailed,
    PathPlugin, PathSystems,
};
pub use trip::{Reach, TripGrid, TripRules};
