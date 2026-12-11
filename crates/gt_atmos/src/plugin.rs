//! The Bevy side: the plugin and its config, the resources the sky's state lives in, the
//! markers a game puts on its lights and camera, the set and the systems, and the bundles
//! that spawn the sky. The logic is in the std modules.

mod bend;
mod feed;
mod fog;
mod fog_component;
#[cfg(test)]
mod glam_order;

pub use bend::{WindBend, WindBuffer, bend_wind, prepare_wind_buffer};
pub use feed::feed_ground_fog;
pub use fog::{FogRenderPlugin, layout_entries as fog_layout_entries};
pub use fog_component::{
    DenseFog, FogField, FogFragment, FogOverlay, FogPass, GroundFog, ViewGround, clear_ground_fog,
};

use bevy::asset::embedded_asset;
use bevy::camera::Exposure;
use bevy::light::atmosphere::ScatteringMedium;
use bevy::light::{Atmosphere, SunDisk};
use bevy::prelude::*;
use bevy::shader::load_shader_library;

use crate::climate::{Climate, Conditions, GroundWater, Sky};
use crate::clock::Clock;
use crate::fog::FogLaw;
use crate::light::SkyLight;
use crate::sun::SunPath;
use crate::wind::{gust, strength, velocity};

/// The numbers of a game's sky, inserted by [`AtmosPlugin`] and read by its systems.
/// The defaults are one particular day: a 24-minute day that starts shortly after
/// sunrise at a northern latitude, with a week of weather by seed.
#[derive(Resource, Clone, Copy, Debug, PartialEq)]
pub struct Atmos {
    /// Real seconds per game hour.
    pub seconds_per_hour: f32,
    /// The hour a run starts at (the default's morning is while night's fog still lies low).
    pub start_hour: f32,
    /// Where the sun and the moon stand.
    pub sun: SunPath,
    /// The days' weather.
    pub climate: Climate,
    /// The light the sky gives.
    pub light: SkyLight,
    /// The ground fog's law: when it gathers, how it is lit and how it drifts.
    pub fog: FogLaw,
}

impl Default for Atmos {
    fn default() -> Self {
        Self {
            seconds_per_hour: 60.0,
            start_hour: 6.25,
            sun: SunPath::default(),
            climate: Climate::default(),
            light: SkyLight::default(),
            fog: FogLaw::DEFAULT,
        }
    }
}

impl Atmos {
    /// The weather at `clock`.
    pub fn weather(&self, clock: &WorldClock) -> Weather {
        Weather::from(self.climate.conditions(clock.0))
    }

    /// 0.0 at night to 1.0 once the sun is well clear of the horizon, at `clock`'s hour.
    pub fn daylight(&self, clock: &WorldClock) -> f32 {
        self.sun.daylight(clock.hour())
    }

    /// How wet the ground is at `clock`: rain leaves it damp into the next morning.
    pub fn ground_wetness(&self, weather: &Weather, clock: &WorldClock) -> f32 {
        self.climate.ground_wetness(weather.sky, clock.0)
    }

    /// The water on the ground at `clock`.
    pub fn ground_water(&self, weather: &Weather, clock: &WorldClock) -> GroundWater {
        self.climate.ground_water(weather.sky, clock.0)
    }

    /// Direction toward the sun at `hour` of the day.
    pub fn sun_direction(&self, hour: f32) -> Vec3 {
        Vec3::from_array(self.sun.sun(hour))
    }

    /// Direction toward the full moon at `hour` of the day.
    pub fn moon_direction(&self, hour: f32) -> Vec3 {
        Vec3::from_array(self.sun.moon(hour))
    }

    /// Checks the numbers; the error names the field.
    pub fn validate(&self) -> Result<(), String> {
        above_zero("seconds_per_hour", self.seconds_per_hour)?;
        finite("start_hour", self.start_hour)?;
        finite("sun.latitude", self.sun.latitude)?;
        finite("sun.declination", self.sun.declination)?;
        if !(0.0..=1.0).contains(&self.climate.rainy) {
            return Err(format!(
                "Atmos.climate.rainy must be in 0..=1, not {}",
                self.climate.rainy
            ));
        }
        above_zero("climate.wet.rise_h", self.climate.wet.rise_h)?;
        above_zero("climate.wet.drain_h", self.climate.wet.drain_h)?;
        above_zero("climate.puddles.rise_h", self.climate.puddles.rise_h)?;
        above_zero("climate.puddles.drain_h", self.climate.puddles.drain_h)?;
        not_below_zero("light.sun_lux", self.light.sun_lux)?;
        not_below_zero("light.moon_lux", self.light.moon_lux)?;
        finite("light.day_ev", self.light.day_ev)?;
        finite("light.night_ev", self.light.night_ev)?;
        above_zero("light.density", self.light.density)?;
        self.fog
            .validate()
            .map_err(|error| format!("Atmos.{error}"))
    }
}

fn finite(field: &str, value: f32) -> Result<(), String> {
    if value.is_finite() {
        Ok(())
    } else {
        Err(format!("Atmos.{field} must be finite, not {value}"))
    }
}

fn above_zero(field: &str, value: f32) -> Result<(), String> {
    if value.is_finite() && value > 0.0 {
        Ok(())
    } else {
        Err(format!(
            "Atmos.{field} must be finite and above 0, not {value}"
        ))
    }
}

fn not_below_zero(field: &str, value: f32) -> Result<(), String> {
    if value.is_finite() && value >= 0.0 {
        Ok(())
    } else {
        Err(format!(
            "Atmos.{field} must be finite and not below 0, not {value}"
        ))
    }
}

/// The clock, the weather, the wind and the sky's light, run by [`AtmosSystems::Sky`].
/// Nothing but [`Atmos`] and [`ClockRate`] exists until the game runs [`start_clock`].
///
/// # Panics
///
/// Panics if [`Atmos::validate`] fails.
///
/// With `plant_wind` set it also keeps a [`WindBuffer`] of the wind for the plants' vertex
/// shader (`gt_atmos::plugin::fog::bend`), which needs the asset server and
/// `Assets<Shader>` and `Assets<ShaderBuffer>` (any game with a renderer has them).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct AtmosPlugin {
    pub atmos: Atmos,
    /// How far the wind bends the plants; `None` (the default) keeps no wind buffer.
    pub plant_wind: Option<WindBend>,
    /// The ground fog and cloud pass: `None` (the default) keeps none, and the feed does
    /// not run.
    pub fog: Option<FogPass>,
}

impl AtmosPlugin {
    pub fn new(atmos: Atmos) -> Self {
        Self {
            atmos,
            plant_wind: None,
            fog: None,
        }
    }
}

impl Plugin for AtmosPlugin {
    fn build(&self, app: &mut App) {
        if let Err(error) = self.atmos.validate() {
            panic!("{error}");
        }
        if let Some(pass) = self.fog
            && let Err(error) = pass.look.validate()
        {
            panic!("AtmosPlugin.fog.{error}");
        }
        app.insert_resource(self.atmos)
            .init_resource::<ClockRate>()
            .configure_sets(
                Update,
                AtmosSystems::Sky.run_if(resource_exists::<WorldClock>),
            )
            .add_systems(
                Update,
                (advance_clock, blow_wind, light_the_sky)
                    .chain()
                    .in_set(AtmosSystems::Sky),
            );
        if let Some(pass) = self.fog {
            load_fog_library(app);
            app.add_plugins(FogRenderPlugin {
                fragment: pass.fragment,
            });
            app.init_resource::<DenseFog>()
                .init_resource::<ViewGround>()
                .configure_sets(
                    Update,
                    AtmosSystems::Fog
                        .after(AtmosSystems::Sky)
                        .run_if(resource_exists::<WorldClock>),
                )
                .add_systems(Update, feed_ground_fog.in_set(AtmosSystems::Fog));
        }
        if let Some(bend) = self.plant_wind {
            load_shader_library!(app, "plugin/fog/bend.wesl");
            app.insert_resource(bend)
                .configure_sets(
                    Update,
                    AtmosSystems::Bend
                        .after(AtmosSystems::Sky)
                        .run_if(resource_exists::<Wind>)
                        .run_if(resource_exists::<WindBuffer>),
                )
                .add_systems(Startup, prepare_wind_buffer.in_set(AtmosSystems::Prepare))
                .add_systems(Update, bend_wind.in_set(AtmosSystems::Bend));
        }
    }
}

/// Registers the fog's WESL library under its import paths, and the default fragment as an
/// embedded asset, in the order of [`SHADER_MODULES`](crate::SHADER_MODULES).
fn load_fog_library(app: &mut App) {
    load_shader_library!(app, "plugin/fog/types.wesl");
    load_shader_library!(app, "plugin/fog/noise.wesl");
    load_shader_library!(app, "plugin/fog/sample.wesl");
    load_shader_library!(app, "plugin/fog/light.wesl");
    load_shader_library!(app, "plugin/fog/layer.wesl");
    load_shader_library!(app, "plugin/fog/clouds.wesl");
    embedded_asset!(app, "plugin/fog/fog.wesl");
}

/// Game time. Save [`Clock::hours`] and restore it with [`WorldClock::at`].
#[derive(Resource, Clone, Copy, Debug, PartialEq, Deref, DerefMut)]
pub struct WorldClock(pub Clock);

impl WorldClock {
    /// A running clock at `hours` since midnight before the first day.
    pub fn at(hours: f32) -> Self {
        Self(Clock::at(hours))
    }
}

impl Default for WorldClock {
    /// The default atmosphere's start.
    fn default() -> Self {
        Self::at(Atmos::default().start_hour)
    }
}

/// The weather right now, derived from the clock.
#[derive(Resource, Clone, Copy, Debug, PartialEq)]
pub struct Weather {
    pub sky: Sky,
    /// Air temperature, in °C.
    pub temperature: f32,
    /// Relative humidity, from 0.0 to 1.0.
    pub humidity: f32,
    /// How readily ground fog forms, from 0.0 (dry air) to 1.0 (saturated).
    pub fog: f32,
    /// How much cloud dims the sun and moon, from 0.0 to 1.0.
    pub cloud: f32,
    /// The day's breeze, in m/s, x and z.
    pub wind: Vec2,
}

impl From<Conditions> for Weather {
    fn from(c: Conditions) -> Self {
        Self {
            sky: c.sky,
            temperature: c.temperature,
            humidity: c.humidity,
            fog: c.fog,
            cloud: c.cloud,
            wind: Vec2::from_array(c.wind),
        }
    }
}

impl Default for Weather {
    fn default() -> Self {
        Atmos::default().weather(&WorldClock::default())
    }
}

/// The air moving trees, plants and cloth: the day's breeze, with gusts that come and go.
#[derive(Resource, Clone, Copy, Default, Debug)]
pub struct Wind {
    /// Horizontal air velocity, in m/s, gusts included.
    pub velocity: Vec2,
    /// How far the current gust has risen, from 0.0 (none) to 1.0.
    pub gust: f32,
    /// Seconds the wind has blown, which pace the flutter of leaves and cloth. Real
    /// seconds, whatever the clock's rate, so they start again with each run.
    pub seconds: f32,
}

impl Wind {
    /// How far the wind bends things: about 0.1–0.3 in a breeze, near 1.0 in a strong
    /// gust, at most 1.5.
    pub fn strength(&self) -> f32 {
        strength(self.velocity.length())
    }

    /// Where the wind blows to, on the ground plane.
    pub fn direction(&self) -> Vec2 {
        self.velocity.normalize_or(Vec2::X)
    }
}

/// How many times faster than [`Atmos::seconds_per_hour`] the clock runs: a time-lapse
/// key sets it.
#[derive(Resource, Clone, Copy, Debug, PartialEq)]
pub struct ClockRate(pub f32);

impl Default for ClockRate {
    fn default() -> Self {
        Self(1.0)
    }
}

/// A directional light placed as the sun; its translation points at it.
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct SkySun;

/// The full moon, opposite the sun.
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct SkyMoon;

/// A camera whose `Exposure` and `DistanceFog` colours follow the sky; take it off for an
/// interior.
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct SkyCamera;

/// The plugin's system sets.
#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AtmosSystems {
    /// In `Update`: the clock, the weather, the wind and the sky's light, chained. It runs
    /// once [`WorldClock`] exists; gate it with your pause.
    Sky,
    /// In `Startup`, when `AtmosPlugin::plant_wind` is set: makes the [`WindBuffer`]. Order
    /// the plant material that takes its handle after it.
    Prepare,
    /// In `Update`, when `AtmosPlugin::plant_wind` is set: writes the [`WindBuffer`] after
    /// [`AtmosSystems::Sky`], once [`Wind`] exists. The crate does not gate it: it keeps
    /// running while the game is paused, so the plants' motion settles to none; gate it
    /// with your own state if you want it still.
    Bend,
    /// In `Update`, when `AtmosPlugin::fog` is set: feeds every [`GroundFog`] on a
    /// [`SkyCamera`] after [`AtmosSystems::Sky`], once [`WorldClock`] exists. Gate it with
    /// your pause, and order your own feeds of the game's lanes before it.
    Fog,
}

/// Starts the clock at [`Atmos::start_hour`] and the weather and the wind with it. Run it
/// where your game begins, in `OnEnter` of its playing state.
pub fn start_clock(mut commands: Commands, atmos: Res<Atmos>) {
    let clock = WorldClock::at(atmos.start_hour);
    commands.insert_resource(clock);
    commands.insert_resource(atmos.weather(&clock));
    commands.insert_resource(Wind::default());
}

/// Runs the clock on by the frame, at [`ClockRate`], and brings the weather up to it.
/// The plugin registers it in [`AtmosSystems::Sky`]; public for tests and custom
/// schedules.
pub fn advance_clock(
    time: Res<Time>,
    rate: Res<ClockRate>,
    atmos: Res<Atmos>,
    mut clock: ResMut<WorldClock>,
    mut weather: ResMut<Weather>,
) {
    clock.advance(time.delta_secs() * rate.0 / atmos.seconds_per_hour);
    *weather = atmos.weather(&clock);
}

/// Gusts the day's breeze up, veering it a little while they blow. The plugin registers
/// it in [`AtmosSystems::Sky`]; public for tests and custom schedules.
pub fn blow_wind(
    time: Res<Time>,
    weather: Res<Weather>,
    atmos: Res<Atmos>,
    mut wind: ResMut<Wind>,
) {
    wind.seconds += time.delta_secs();
    wind.gust = gust(wind.seconds, atmos.climate.seed);
    wind.velocity = Vec2::from_array(velocity(weather.wind.to_array(), wind.gust, wind.seconds));
}

/// A sky light (`Of`), kept apart from the other one (`Not`).
type LightQuery<'w, 's, Of, Not> = Query<
    'w,
    's,
    (&'static mut Transform, &'static mut DirectionalLight),
    (With<Of>, Without<Not>),
>;

/// Places the sun and moon, hands shadows to whichever is up, and adapts the exposure and
/// haze of the cameras marked [`SkyCamera`] to the light. The plugin registers it in
/// [`AtmosSystems::Sky`]; public for tests and custom schedules.
pub fn light_the_sky(
    clock: Res<WorldClock>,
    weather: Res<Weather>,
    atmos: Res<Atmos>,
    mut suns: LightQuery<SkySun, SkyMoon>,
    mut moons: LightQuery<SkyMoon, SkySun>,
    mut cameras: Query<(&mut Exposure, &mut DistanceFog), With<SkyCamera>>,
) {
    let hour = clock.hour();
    let (sun, moon) = (atmos.sun.sun(hour), atmos.sun.moon(hour));
    let look = atmos.light.look(sun, moon, weather.cloud);
    for (mut transform, mut light) in &mut suns {
        *transform =
            Transform::from_translation(Vec3::from_array(sun)).looking_at(Vec3::ZERO, Vec3::Y);
        light.illuminance = look.sun_lux;
        light.shadow_maps_enabled = look.sun_shadows;
    }
    for (mut transform, mut light) in &mut moons {
        *transform =
            Transform::from_translation(Vec3::from_array(moon)).looking_at(Vec3::ZERO, Vec3::Y);
        light.illuminance = look.moon_lux;
        light.shadow_maps_enabled = look.moon_shadows;
    }
    let [r, g, b] = look.fog;
    let glow = look.glow;
    for (mut exposure, mut fog) in &mut cameras {
        exposure.ev100 = look.ev100;
        fog.color = Color::linear_rgb(r, g, b);
        fog.directional_light_color = Color::linear_rgba(glow[0], glow[1], glow[2], glow[3]);
    }
}

/// The sun, for your own spawn under your own root; add your components beside it.
pub fn sun_light(atmos: &Atmos, hour: f32) -> impl Bundle {
    (
        SkySun,
        DirectionalLight {
            illuminance: atmos.light.sun_lux,
            shadow_maps_enabled: true,
            ..default()
        },
        SunDisk::EARTH,
        Transform::from_translation(atmos.sun_direction(hour)).looking_at(Vec3::ZERO, Vec3::Y),
    )
}

/// The full moon, for your own spawn under your own root; add your components beside it.
pub fn moon_light(atmos: &Atmos, hour: f32) -> impl Bundle {
    let c = atmos.light.moon_colour;
    (
        SkyMoon,
        DirectionalLight {
            illuminance: atmos.light.moon_lux,
            color: Color::linear_rgb(c[0], c[1], c[2]),
            shadow_maps_enabled: false,
            ..default()
        },
        SunDisk {
            angular_size: 0.0125,
            intensity: 1.0,
        },
        Transform::from_translation(atmos.moon_direction(hour)).looking_at(Vec3::ZERO, Vec3::Y),
    )
}

/// An Earth-like sky thickened by [`SkyLight::density`], for your own spawn under your own
/// root: the atmosphere and the transform that puts the planet's surface at the origin.
pub fn sky_atmosphere(
    atmos: &Atmos,
    mediums: &mut Assets<ScatteringMedium>,
) -> (Atmosphere, Transform) {
    let medium =
        mediums.add(ScatteringMedium::earth(256, 256).with_density_multiplier(atmos.light.density));
    let atmosphere = Atmosphere::earth(medium);
    let centre = Transform::from_xyz(0.0, -atmosphere.inner_radius, 0.0);
    (atmosphere, centre)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use bevy::asset::embedded_path;
    use bevy::ecs::system::RunSystemOnce;
    use bevy::light::light_consts::lux;
    use bevy::render::storage::ShaderBuffer;
    use bevy::shader::{Shader, ShaderImport};
    use bevy::time::TimeUpdateStrategy;

    use super::*;
    use crate::fog::FogLook;
    use crate::wind::velocity as wind_velocity;

    const FRAME: Duration = Duration::from_nanos(16_666_667);

    /// A game's own day: nothing in it equals the defaults the clock tests could hide behind.
    fn own_day() -> Atmos {
        Atmos {
            seconds_per_hour: 30.0,
            start_hour: 9.0,
            ..Atmos::default()
        }
    }

    /// The plugin with manual time, as an app with nothing else.
    fn headless_with(atmos: Atmos) -> App {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default()))
            .init_asset::<ScatteringMedium>()
            .insert_resource(TimeUpdateStrategy::ManualDuration(FRAME))
            .add_plugins(AtmosPlugin::new(atmos));
        app
    }

    fn headless() -> App {
        headless_with(Atmos::default())
    }

    /// Started, and past Bevy's first update, whose delta is zero.
    fn started() -> App {
        started_with(Atmos::default())
    }

    fn started_with(atmos: Atmos) -> App {
        let mut app = headless_with(atmos);
        app.world_mut()
            .run_system_once(start_clock)
            .expect("start_clock runs");
        app.update();
        app
    }

    fn frame_secs(app: &App) -> f32 {
        app.world().resource::<Time>().delta_secs()
    }

    fn hours(app: &App) -> f32 {
        app.world().resource::<WorldClock>().hours()
    }

    #[test]
    fn bad_atmos_names_the_field() {
        assert_eq!(Atmos::default().validate(), Ok(()));
        type Spoil = fn(&mut Atmos);
        let cases: [(&str, Spoil); 5] = [
            ("seconds_per_hour", |a| a.seconds_per_hour = 0.0),
            ("start_hour", |a| a.start_hour = f32::NAN),
            ("climate.rainy", |a| a.climate.rainy = 1.5),
            ("climate.puddles.drain_h", |a| {
                a.climate.puddles.drain_h = 0.0
            }),
            ("light.density", |a| a.light.density = -1.0),
        ];
        for (field, spoil) in cases {
            let mut atmos = Atmos::default();
            spoil(&mut atmos);
            let error = atmos.validate().expect_err(field);
            assert!(
                error.starts_with(&format!("Atmos.{field} must be")),
                "{error}"
            );
        }
    }

    #[test]
    fn the_default_atmos_carries_the_default_fog_law() {
        assert_eq!(Atmos::default().fog, FogLaw::DEFAULT);
    }

    #[test]
    fn atmos_validate_reaches_the_fog_law() {
        let mut atmos = Atmos::default();
        atmos.fog.churn = 0.0;
        let error = atmos.validate().expect_err("a bad churn");
        assert!(error.starts_with("Atmos.fog.churn must be"), "{error}");
    }

    #[test]
    #[should_panic(expected = "Atmos.seconds_per_hour must be")]
    fn the_plugin_refuses_bad_numbers() {
        let atmos = Atmos {
            seconds_per_hour: -5.0,
            ..Atmos::default()
        };
        App::new().add_plugins(AtmosPlugin::new(atmos));
    }

    #[test]
    fn nothing_runs_before_start_clock() {
        let mut app = headless();
        for _ in 0..3 {
            app.update();
        }
        assert!(app.world().get_resource::<WorldClock>().is_none());
        assert!(app.world().get_resource::<Weather>().is_none());
        assert!(app.world().get_resource::<Wind>().is_none());
        assert!(app.world().get_resource::<Atmos>().is_some());
        assert_eq!(app.world().resource::<ClockRate>(), &ClockRate(1.0));
    }

    #[test]
    fn start_clock_sets_the_start() {
        let mut app = headless_with(own_day());
        app.world_mut()
            .run_system_once(start_clock)
            .expect("start_clock runs");
        let atmos = *app.world().resource::<Atmos>();
        let clock = *app.world().resource::<WorldClock>();
        assert_eq!(clock, WorldClock::at(9.0));
        assert_eq!(*app.world().resource::<Weather>(), atmos.weather(&clock));
        let wind = app.world().resource::<Wind>();
        assert_eq!(wind.velocity, Vec2::ZERO);
        assert_eq!((wind.gust, wind.seconds), (0.0, 0.0));
    }

    #[test]
    fn the_clock_runs_at_its_rate_and_stands_held() {
        let mut app = started_with(own_day());
        let start = hours(&app);
        app.update();
        let dt = frame_secs(&app);
        assert!(dt > 0.0, "the warm-up is over");
        assert_eq!(hours(&app), start + dt * 1.0 / 30.0);

        app.insert_resource(ClockRate(40.0));
        let before = hours(&app);
        app.update();
        let dt = frame_secs(&app);
        assert_eq!(hours(&app), before + dt * 40.0 / 30.0);

        app.world_mut().resource_mut::<WorldClock>().hold();
        let held = hours(&app);
        app.update();
        assert_eq!(hours(&app), held);

        let atmos = *app.world().resource::<Atmos>();
        let clock = *app.world().resource::<WorldClock>();
        assert_eq!(*app.world().resource::<Weather>(), atmos.weather(&clock));
        app.world_mut().resource_mut::<WorldClock>().release(30.0);
        app.update();
        let clock = *app.world().resource::<WorldClock>();
        assert_eq!(*app.world().resource::<Weather>(), atmos.weather(&clock));
    }

    #[test]
    fn the_wind_blows_by_real_seconds_not_the_clock() {
        let mut app = started();
        app.insert_resource(ClockRate(40.0));
        for _ in 0..3 {
            let before = app.world().resource::<Wind>().seconds;
            app.update();
            let dt = frame_secs(&app);
            let wind = *app.world().resource::<Wind>();
            assert_eq!(wind.seconds, before + dt);
            let seed = app.world().resource::<Atmos>().climate.seed;
            assert_eq!(wind.gust, gust(wind.seconds, seed));
            let breeze = app.world().resource::<Weather>().wind.to_array();
            assert_eq!(
                wind.velocity,
                Vec2::from_array(wind_velocity(breeze, wind.gust, wind.seconds))
            );
        }
    }

    #[test]
    fn the_sky_lights_only_marked_lights_and_cameras() {
        let mut app = started();
        let spawn_light = |app: &mut App, marker: Option<bool>| {
            let light = DirectionalLight {
                illuminance: 123.0,
                shadow_maps_enabled: false,
                ..default()
            };
            let mut entity = app.world_mut().spawn((Transform::IDENTITY, light));
            match marker {
                Some(true) => entity.insert(SkySun),
                Some(false) => entity.insert(SkyMoon),
                None => &mut entity,
            };
            entity.id()
        };
        let spawn_camera = |app: &mut App, marked: bool| {
            let fog = DistanceFog {
                color: Color::linear_rgb(0.5, 0.5, 0.5),
                directional_light_color: Color::NONE,
                ..default()
            };
            let mut entity = app.world_mut().spawn((Exposure { ev100: 5.0 }, fog));
            if marked {
                entity.insert(SkyCamera);
            }
            entity.id()
        };
        let sun = spawn_light(&mut app, Some(true));
        let moon = spawn_light(&mut app, Some(false));
        let plain = spawn_light(&mut app, None);
        let marked_camera = spawn_camera(&mut app, true);
        let plain_camera = spawn_camera(&mut app, false);
        app.update();

        let atmos = *app.world().resource::<Atmos>();
        let hour = app.world().resource::<WorldClock>().hour();
        let weather = *app.world().resource::<Weather>();
        let (sun_at, moon_at) = (atmos.sun.sun(hour), atmos.sun.moon(hour));
        let look = atmos.light.look(sun_at, moon_at, weather.cloud);

        let world = app.world();
        let light_of = |e: Entity| {
            let e = world.entity(e);
            (
                *e.get::<Transform>().expect("a transform"),
                *e.get::<DirectionalLight>().expect("a light"),
            )
        };
        let (transform, light) = light_of(sun);
        assert_eq!(
            transform,
            Transform::from_translation(Vec3::from_array(sun_at)).looking_at(Vec3::ZERO, Vec3::Y)
        );
        assert_eq!(light.illuminance, look.sun_lux);
        assert_eq!(light.shadow_maps_enabled, look.sun_shadows);
        let (transform, light) = light_of(moon);
        assert_eq!(
            transform,
            Transform::from_translation(Vec3::from_array(moon_at)).looking_at(Vec3::ZERO, Vec3::Y)
        );
        assert_eq!(light.illuminance, look.moon_lux);
        assert_eq!(light.shadow_maps_enabled, look.moon_shadows);
        let (transform, light) = light_of(plain);
        assert_eq!(transform, Transform::IDENTITY);
        assert_eq!(light.illuminance, 123.0);
        assert!(!light.shadow_maps_enabled);

        let camera = world.entity(marked_camera);
        assert_eq!(
            camera.get::<Exposure>().expect("exposure").ev100,
            look.ev100
        );
        let fog = camera.get::<DistanceFog>().expect("fog");
        assert_eq!(
            fog.color,
            Color::linear_rgb(look.fog[0], look.fog[1], look.fog[2])
        );
        let g = look.glow;
        assert_eq!(
            fog.directional_light_color,
            Color::linear_rgba(g[0], g[1], g[2], g[3])
        );
        let camera = world.entity(plain_camera);
        assert_eq!(camera.get::<Exposure>().expect("exposure").ev100, 5.0);
        let fog = camera.get::<DistanceFog>().expect("fog");
        assert_eq!(fog.color, Color::linear_rgb(0.5, 0.5, 0.5));
        assert_eq!(fog.directional_light_color, Color::NONE);
    }

    #[test]
    fn the_bundles_are_the_sky_at_an_hour() {
        let mut app = headless();
        let atmos = Atmos::default();
        let sun = app.world_mut().spawn(sun_light(&atmos, 6.25)).id();
        let moon = app.world_mut().spawn(moon_light(&atmos, 6.25)).id();
        let world = app.world();

        let e = world.entity(sun);
        assert!(e.contains::<SkySun>());
        assert_eq!(
            *e.get::<Transform>().expect("a transform"),
            Transform::from_translation(atmos.sun_direction(6.25)).looking_at(Vec3::ZERO, Vec3::Y)
        );
        let light = e.get::<DirectionalLight>().expect("a light");
        assert_eq!(light.illuminance, atmos.light.sun_lux);
        assert!(light.shadow_maps_enabled);
        let disk = e.get::<SunDisk>().expect("a disk");
        assert_eq!(disk.angular_size, SunDisk::EARTH.angular_size);
        assert_eq!(disk.intensity, SunDisk::EARTH.intensity);

        let e = world.entity(moon);
        assert!(e.contains::<SkyMoon>());
        assert_eq!(
            *e.get::<Transform>().expect("a transform"),
            Transform::from_translation(atmos.moon_direction(6.25)).looking_at(Vec3::ZERO, Vec3::Y)
        );
        let light = e.get::<DirectionalLight>().expect("a light");
        let c = atmos.light.moon_colour;
        assert_eq!(light.color, Color::linear_rgb(c[0], c[1], c[2]));
        assert_eq!(light.illuminance, atmos.light.moon_lux);
        assert!(!light.shadow_maps_enabled);
        assert_eq!(e.get::<SunDisk>().expect("a disk").angular_size, 0.0125);

        let mut mediums = app.world_mut().resource_mut::<Assets<ScatteringMedium>>();
        let (atmosphere, centre) = sky_atmosphere(&atmos, &mut mediums);
        assert!(atmosphere.inner_radius > 0.0);
        assert_eq!(
            centre.translation,
            Vec3::new(0.0, -atmosphere.inner_radius, 0.0)
        );
        assert!(mediums.get(&atmosphere.medium).is_some());
    }

    /// An app with the renderer's assets stood in for and the plants' wind asked for.
    fn bending() -> App {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default()))
            .init_asset::<Shader>()
            .init_asset::<ShaderBuffer>()
            .insert_resource(TimeUpdateStrategy::ManualDuration(FRAME))
            .add_plugins(AtmosPlugin {
                plant_wind: Some(WindBend::default()),
                ..AtmosPlugin::new(Atmos::default())
            });
        app
    }

    fn wind_buffer(app: &App) -> Vec<Vec4> {
        let handle = &app.world().resource::<WindBuffer>().0;
        let buffers = app.world().resource::<Assets<ShaderBuffer>>();
        let buffer = buffers.get(handle).expect("the wind buffer stays");
        buffer.cast_slice::<Vec4>().expect("vec4s").to_vec()
    }

    #[test]
    fn the_plugin_wires_the_bend_only_when_asked() {
        let mut app = headless();
        app.init_asset::<ShaderBuffer>();
        app.update();
        assert!(app.world().get_resource::<WindBuffer>().is_none());
        assert!(app.world().get_resource::<WindBend>().is_none());

        let mut app = bending();
        assert!(app.world().get_resource::<WindBuffer>().is_none());
        app.update();
        assert!(app.world().get_resource::<WindBuffer>().is_some());
        assert_eq!(
            *app.world().resource::<WindBend>(),
            WindBend::default(),
            "the plugin inserts the bend it was given"
        );
    }

    #[test]
    fn without_a_buffer_nothing_runs() {
        let mut app = bending();
        app.insert_resource(Wind {
            seconds: 3.0,
            ..default()
        });
        app.update();
        app.world_mut().remove_resource::<WindBuffer>();
        for _ in 0..3 {
            app.update();
        }
        assert!(app.world().get_resource::<WindBuffer>().is_none());
    }

    #[test]
    fn the_buffer_is_written_while_the_game_is_paused() {
        let mut app = bending();
        // The game's pause stops the sky; the bend has no gate of its own.
        app.configure_sets(Update, AtmosSystems::Sky.run_if(|| false));
        app.insert_resource(Wind {
            velocity: Vec2::new(3.0, 1.0),
            gust: 0.2,
            seconds: 10.0,
        });
        app.update();
        let first = wind_buffer(&app);
        assert_ne!(first[0], Vec4::ZERO);
        app.world_mut().resource_mut::<Wind>().seconds += 1.0;
        app.update();
        let second = wind_buffer(&app);
        assert_eq!(second[0].z, 11.0);
        assert_eq!(second[1], first[0], "last frame's wind kept");
    }

    #[test]
    fn the_bend_waits_for_the_wind() {
        // Before `start_clock` there is no `Wind`: the set stays quiet instead of panicking.
        let mut app = bending();
        for _ in 0..3 {
            app.update();
        }
        assert_eq!(wind_buffer(&app), vec![Vec4::ZERO; 2]);
        app.world_mut()
            .run_system_once(start_clock)
            .expect("start_clock runs");
        app.update();
        assert_ne!(wind_buffer(&app)[0], Vec4::ZERO);
    }

    #[test]
    fn the_library_registers_under_its_import_paths() {
        // The path `load_shader_library!` embeds each module at, and the import path Bevy gives a
        // WESL shader at that path, are the ones `SHADER_MODULES` names, in its order.
        let paths = [
            embedded_path!("plugin/fog/types.wesl"),
            embedded_path!("plugin/fog/noise.wesl"),
            embedded_path!("plugin/fog/sample.wesl"),
            embedded_path!("plugin/fog/light.wesl"),
            embedded_path!("plugin/fog/layer.wesl"),
            embedded_path!("plugin/fog/clouds.wesl"),
            embedded_path!("plugin/fog/bend.wesl"),
        ];
        for (module, path) in crate::SHADER_MODULES.iter().zip(paths) {
            let name = module.import.rsplit("::").next().expect("a module name");
            assert_eq!(
                path,
                std::path::Path::new("gt_atmos/plugin/fog").join(format!("{name}.wesl"))
            );
            let shader = Shader::from_wesl(module.source, format!("embedded://{}", path.display()));
            assert_eq!(
                shader.import_path,
                ShaderImport::Custom(module.import.into())
            );
        }
    }

    #[test]
    fn the_default_fragment_is_embedded_beside_the_library() {
        let path = embedded_path!("plugin/fog/fog.wesl");
        assert_eq!(path, std::path::Path::new("gt_atmos/plugin/fog/fog.wesl"));
        assert_eq!(
            crate::DEFAULT_FRAGMENT.import,
            "gt_atmos::plugin::fog::fog",
            "the import path a game's offline test serves it under"
        );
    }

    #[test]
    #[should_panic(expected = "AtmosPlugin.fog.look")]
    fn a_bad_fog_look_panics_with_its_name() {
        let pass = FogPass {
            fragment: FogFragment::Default,
            look: FogLook {
                field_extent: 0.0,
                ..FogLook::default()
            },
        };
        App::new().add_plugins(AtmosPlugin {
            fog: Some(pass),
            ..AtmosPlugin::new(Atmos::default())
        });
    }

    #[test]
    fn the_feed_runs_in_the_fog_set_after_the_sky_only_when_asked() {
        let pass = FogPass {
            fragment: FogFragment::Default,
            look: FogLook::default(),
        };
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default()))
            .init_asset::<Shader>()
            .insert_resource(TimeUpdateStrategy::ManualDuration(FRAME))
            .add_plugins(AtmosPlugin {
                fog: Some(pass),
                ..AtmosPlugin::new(Atmos::default())
            });
        assert!(app.world().get_resource::<DenseFog>().is_some());
        assert_eq!(*app.world().resource::<ViewGround>(), ViewGround(None));
        let camera = app
            .world_mut()
            .spawn((
                GroundFog::default(),
                Transform::from_xyz(0.0, 2.0, 0.0),
                Exposure { ev100: 13.0 },
                SkyCamera,
            ))
            .id();
        app.world_mut()
            .run_system_once(start_clock)
            .expect("start_clock runs");
        app.update();
        let fog = |app: &App| *app.world().get::<GroundFog>(camera).expect("a fog");
        assert_eq!(fog(&app), GroundFog::default(), "no view ground: nothing");

        app.insert_resource(ViewGround(Some(0.0)));
        app.update();
        let weather = *app.world().resource::<Weather>();
        let clock = *app.world().resource::<WorldClock>();
        let expected = Atmos::default().fog.tendency(weather.fog, clock.hour());
        assert_eq!(fog(&app).weather, Vec4::new(expected, 1.0, 0.0, 0.0));
        assert!(
            fog(&app).ambient.x > 0.0,
            "lit by the sky after the sky ran"
        );

        let plain = headless();
        assert!(plain.world().get_resource::<DenseFog>().is_none());
        assert!(plain.world().get_resource::<ViewGround>().is_none());
    }

    #[test]
    fn the_defaults_are_the_documented_numbers() {
        let atmos = Atmos::default();
        assert_eq!(atmos.seconds_per_hour, 60.0);
        assert_eq!(atmos.start_hour, 6.25);
        assert_eq!(atmos.sun.latitude, 50.0 * std::f32::consts::PI / 180.0);
        assert_eq!(atmos.sun.declination, 10.0 * std::f32::consts::PI / 180.0);
        assert_eq!(atmos.climate.seed, 0x5EA5_0001);
        assert_eq!(atmos.climate.rainy, 0.45);
        assert_eq!(atmos.climate.first_sky, Some(Sky::Humid));
        assert_eq!(
            (atmos.climate.wet.rise_h, atmos.climate.wet.drain_h),
            (0.5, 3.0)
        );
        assert_eq!(
            (atmos.climate.puddles.rise_h, atmos.climate.puddles.drain_h),
            (2.0, 4.0)
        );
        let light = atmos.light;
        assert_eq!(light.sun_lux, lux::RAW_SUNLIGHT);
        assert_eq!(light.moon_lux, 1_800.0);
        assert_eq!(light.moon_colour, [0.62, 0.74, 1.0]);
        assert_eq!((light.day_ev, light.night_ev), (13.0, 9.0));
        assert_eq!(light.haze_clear, [0.72, 0.80, 0.76]);
        assert_eq!(light.haze_overcast, [0.62, 0.66, 0.68]);
        assert_eq!(light.dusk, [0.78 * 0.55, 0.52 * 0.55, 0.40 * 0.55]);
        assert_eq!(light.night, [0.030, 0.042, 0.065]);
        assert_eq!(light.glow, [1.0, 0.74, 0.38, 0.18]);
        assert_eq!(light.density, 2.5);
        assert_eq!(WorldClock::default(), WorldClock::at(6.25));
        assert_eq!(ClockRate::default(), ClockRate(1.0));
    }
}
