//! Solids, a spatial index and unit separation on the ground plane (x, z), for games with many units.
//! The game keeps movement, pathfinding and heights.

mod cells;
mod plugin;
mod shape;
mod solids;
mod units;

pub use plugin::{
    CollisionPlugin, CollisionStats, CollisionSystems, Separation, Solid, SolidIndex,
    SolidsChanged, Unit, UnitIndex,
};
pub use shape::{Footprint, Shape};
pub use units::SeparationRules;
