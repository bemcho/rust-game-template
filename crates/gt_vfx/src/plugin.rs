//! The Bevy side: the blast's plugin and the glam maths of the bends and the blast's motion. The
//! bends have no system: call them where your game decides.

mod deform;
mod mesh;
#[cfg(test)]
mod samples;

pub use deform::{Bounds, Deformation, Footprint, sag, scorch, squash, twist};
pub use mesh::{VertexData, deformed_mesh};
