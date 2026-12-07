//! An orbit camera rig: drag to turn around a focus point, drag to move it,
//! and scroll to zoom. A and D can turn it too, if the game asks. The game
//! spawns the camera; the plugin only drives it.

mod orbit;
mod plugin;

pub use orbit::Orbit;
pub use plugin::{OrbitCamera, OrbitCameraPlugin, OrbitCameraSystems};
