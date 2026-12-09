//! Procedural surfaces: tiling maps baked offline from periodic noise and patterns, a WESL library that
//! filters detail where it is made and wets it with the weather's numbers, and the switch between a game's
//! plain and procedural materials. The maps are the game's assets: the crate bakes their sources and never
//! loads a file.

pub mod bake;

mod shaders;

pub use shaders::{PROCEDURAL, SHADER_LIBRARY, ShaderModule, UNFILTERED};
