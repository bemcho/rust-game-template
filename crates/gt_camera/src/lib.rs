//! An orbit camera rig: drag to turn around a focus point, drag to move it,
//! and scroll to zoom. Each camera's [`OrbitControls`] name the buttons, and can
//! add panning with keys or from the window's edge. A and D can turn it too, if
//! the game asks. Each camera's [`OrbitView`] can trail the orbit and stay clear
//! of the ground. The game spawns the camera; the plugin only drives it.

mod orbit;
mod pan;
mod plugin;
mod view;

pub use orbit::{Orbit, ZoomPitch};
pub use pan::edge_direction;
pub use plugin::{Crown, RoofError, RoofMap, RoofRules};
pub use plugin::{
    DragPan, OrbitCamera, OrbitCameraAdjust, OrbitCameraFloor, OrbitCameraMouse, OrbitCameraPan,
    OrbitCameraPlace, OrbitCameraPlugin, OrbitCameraSystems, OrbitControls, OrbitView, PanKeys,
};
pub use plugin::{Eye, EyeError, EyeRules};
pub use view::{Lag, response};
