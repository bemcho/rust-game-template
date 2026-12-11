//! The sky over a game's world: a clock with a hold, a release and a skip; the sun and a
//! full moon by latitude; a seeded climate of clear, humid, overcast and rainy days; a
//! breeze with gusts; the water rain leaves on the ground; and the light those give the
//! sky's lights and the camera.
//!
//! The logic modules are plain `f32` and array code with their tests. [`AtmosPlugin`]
//! keeps the clock, the weather and the wind as resources, and lights the marked sun,
//! moon and camera each frame; the game starts it with [`start_clock`], spawns the sky
//! with [`sun_light`], [`moon_light`] and [`sky_atmosphere`], and gates
//! [`AtmosSystems::Sky`] with its pause.

mod climate;
mod clock;
mod fog;
mod light;
mod noise;
mod plugin;
mod shaders;
mod sun;
mod wetness;
mod wind;

pub use climate::{Climate, Conditions, GroundWater, Sky, WEEK};
pub use clock::Clock;
pub use fog::{FOG_EXTRA, FOG_SOURCES, FogLaw, FogLook};
pub use light::{SkyLight, SkyLook};
pub use plugin::{
    Atmos, AtmosPlugin, AtmosSystems, ClockRate, DenseFog, FogField, FogFragment, FogOverlay,
    FogPass, FogRenderPlugin, GroundFog, SkyCamera, SkyMoon, SkySun, ViewGround, Weather, Wind,
    WindBend, WindBuffer, WorldClock, advance_clock, bend_wind, blow_wind, clear_ground_fog,
    feed_ground_fog, fog_layout_entries, light_the_sky, moon_light, prepare_wind_buffer,
    sky_atmosphere, start_clock, sun_light,
};
pub use shaders::{DEFAULT_FRAGMENT, SHADER_MODULES, ShaderModule};
pub use sun::SunPath;
pub use wetness::{Ramp, level};
pub use wind::{
    FULL_BEND, GUST_SLOT, bend as wind_bend, gust, strength as wind_strength,
    velocity as wind_velocity,
};
