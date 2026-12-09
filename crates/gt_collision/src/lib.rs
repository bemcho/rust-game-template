//! Collision without physics, in two models that share nothing: solids, a spatial index and unit
//! separation on the ground plane (x, z), for games with many units; and upright pillars with a
//! height band, which a body steps over, passes under, climbs and stands on, for a game with a
//! walking hero; and a walker that moves one such body over the pillars and the game's ground.
//! The game keeps input, pathfinding and what each step is asked to do.

mod cells;
mod pillar;
mod plugin;
mod shape;
mod solids;
mod units;
mod walker;

pub use pillar::{Pillar, PillarRules, Upright};
pub use plugin::{
    CollisionPlugin, CollisionStats, CollisionSystems, Pillars, Roll, Separation, Solid,
    SolidIndex, SolidsChanged, Surroundings, Unit, UnitIndex, WalkIntent, Walked, Walker,
    posed_pillars,
};
pub use shape::{Footprint, Shape};
pub use units::SeparationRules;
pub use walker::{
    Gait, JumpPose, KeyState, Posture, RollDirection, RollRules, WalkAction, WalkLimits,
    WalkerRules,
};
