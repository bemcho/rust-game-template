//! An orbit camera rig: drag (or hold A or D) to turn around a focus point,
//! drag to move it, and scroll to zoom. The game spawns the camera; the plugin
//! only drives it.

mod orbit;
mod plugin;

pub use orbit::Orbit;
pub use plugin::{OrbitCamera, OrbitCameraPlugin, OrbitCameraSystems};
