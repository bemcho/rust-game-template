//! Collision without physics, in two models that share nothing: solids, a spatial index and unit
//! separation on the ground plane (x, z), for games with many units; and upright pillars with a
//! height band, which a body steps over, passes under, climbs and stands on, for a game with a
//! walking hero. The game keeps movement and pathfinding.

mod cells;
mod pillar;
mod plugin;
mod shape;
mod solids;
mod units;

pub use pillar::{Pillar, PillarRules, Upright};
pub use plugin::{
    CollisionPlugin, CollisionStats, CollisionSystems, Pillars, Separation, Solid, SolidIndex,
    SolidsChanged, Unit, UnitIndex, posed_pillars,
};
pub use shape::{Footprint, Shape};
pub use units::SeparationRules;
