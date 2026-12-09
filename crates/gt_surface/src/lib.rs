//! Procedural surfaces: tiling maps baked offline from periodic noise and patterns, a WESL library that
//! filters detail where it is made and wets it with the weather's numbers, and the switch between a game's
//! plain and procedural materials. The maps are the game's assets: the crate bakes their sources and never
//! loads a file.
//!
//! Four parts: the [`bake`] of the maps' sources; the WESL library ([`SHADER_LIBRARY`]), registered by
//! [`SurfacePlugin`]; the detail a game's materials draw at ([`SurfaceDetail`]) and the pipeline key it sets
//! ([`SurfaceKey`]); and the wetness input ([`SurfaceWater`], [`water_stale`]).

pub mod bake;

mod plugin;
mod shaders;
mod wetness;

pub use plugin::{SurfaceDetail, SurfaceKey, SurfacePlugin};
pub use shaders::{PROCEDURAL, SHADER_LIBRARY, ShaderModule, UNFILTERED};
pub use wetness::{SurfaceWater, WATER_STEP, water_stale};
