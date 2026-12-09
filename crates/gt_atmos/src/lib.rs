//! The sky over a game's world: a clock with a hold, a release and a skip; the sun and a
//! full moon by latitude; a seeded climate of clear, humid, overcast and rainy days; a
//! breeze with gusts; the water rain leaves on the ground; and the light those give the
//! sky's lights and the camera.

mod clock;
mod light;
mod noise;
mod sun;
mod wetness;

pub use clock::Clock;
pub use light::{SkyLight, SkyLook};
pub use sun::SunPath;
pub use wetness::{Ramp, level};
