//! Collision without physics. Many units share flat solids, a spatial index and separation on
//! the ground plane (x, z). A walker steps over, passes under, climbs and stands on upright
//! pillars and the game's ground. With the `sweep` feature, a standing capsule walks, jumps and
//! falls over a mesh of triangles and sees what it can climb over. A prone body crawls along the
//! mesh, and a camera ball moves through it. A game can supply overlapping meshes as it
//! streams a larger world.
//! The game keeps input, pathfinding and what each step is asked to do.

mod cells;
mod pillar;
mod plugin;
mod shape;
mod solids;
#[cfg(feature = "sweep")]
mod sweep;
mod units;
mod walker;

pub use pillar::{Pillar, PillarRules, Upright};
pub use plugin::{
    CollisionPlugin, CollisionStats, CollisionSystems, Pillars, Roll, Separation, Solid,
    SolidIndex, SolidsChanged, Surroundings, Unit, UnitIndex, WalkIntent, Walked, Walker,
    posed_pillars,
};
pub use shape::{Footprint, Shape};
#[cfg(feature = "sweep")]
pub use sweep::{
    BodySize, CrawlRules, CrawlSurface, Flown, Over, OverLimits, Prone, SolidMesh, SolidMeshError,
    StepLimits, Stepped, Support, TileStatus, TiledMesh,
};
pub use units::SeparationRules;
pub use walker::{
    Gait, JumpPose, KeyState, Posture, RollClock, RollDirection, RollRules, RollStep, WalkAction,
    WalkLimits, WalkerRules,
};
