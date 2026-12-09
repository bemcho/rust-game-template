//! Visual damage: a seeded blast of fire, sparks, shards and smoke, and bends that wreck a mesh
//! (pressed flat, wrung, sunk at a point, scorched). Every part is a pure function of its seed and
//! inputs.

mod blast;
mod deform;
mod hash;
mod plugin;

pub use blast::{BlastLook, FlashLook, Glow, Haze, Mote, STAGES, Shard};
pub use hash::{mix, unit};
pub use plugin::{
    Blast, BlastRoot, Bounds, Deformation, Footprint, Particle, Smoulder, VertexData, VfxPlugin,
    VfxSystems, clear_blasts, deformed_mesh, sag, scorch, squash, twist,
};
