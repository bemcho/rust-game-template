//! The feed of the ground fog's uniform from the weather, the sky, the wind and the
//! view's ground height.

use std::f32::consts::PI;

use bevy::camera::Exposure;
use bevy::prelude::*;

use crate::fog::FogLaw;

use super::{Atmos, DenseFog, GroundFog, SkyCamera, ViewGround, Weather, Wind, WorldClock};

/// Writes the weather, the clouds, the wind's drift, the sky light and the dense sources
/// into the [`GroundFog`] of every [`SkyCamera`], and thins the fog as the camera climbs
/// to an overview. It writes nothing while the game gives no [`ViewGround`]. The plugin
/// registers it in [`AtmosSystems::Fog`](super::AtmosSystems::Fog) when its `fog` is set;
/// public for tests and custom schedules.
pub fn feed_ground_fog(
    time: Res<Time>,
    (clock, atmos): (Res<WorldClock>, Res<Atmos>),
    (weather, wind, dense): (Res<Weather>, Res<Wind>, Res<DenseFog>),
    ground: Res<ViewGround>,
    mut cameras: Query<(&mut GroundFog, &Transform, &Exposure), With<SkyCamera>>,
) {
    let Some(ground) = ground.0 else {
        return;
    };
    let law = &atmos.fog;
    let day = atmos.daylight(&clock);
    let sky = Vec3::from_array(law.sky_light(day, atmos.light.moon_lux, weather.cloud));
    let (drift, churn) = law.drift(wind.velocity.to_array(), wind.gust, time.delta_secs());
    for (mut fog, camera, exposure) in &mut cameras {
        let height = (camera.translation.y - ground).max(0.0);
        let fade = law.overview_fade(height);
        let tendency = law.tendency(weather.fog, clock.hour());
        fog.weather = Vec4::new(tendency, fade, 0.0, 0.0);
        fog.clouds = Vec4::new(law.cloud_cover(weather.cloud), weather.cloud, 0.0, 0.0);
        fog.wind += Vec4::new(drift[0], drift[1], churn, 0.0);
        fog.ambient = (sky * exposure.exposure() / PI).extend(0.0);
        fog.sources = dense.sources;
        // The march only reaches up for dense fog while some source gives it off.
        let top = if dense.sources.iter().any(|source| source.w > 0.0) {
            law.source_top
        } else {
            0.0
        };
        fog.source_look = Vec4::new(top, FogLaw::extinction(law.source_visibility), 0.0, 0.0);
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use bevy::render::render_resource::ShaderType;
    use bevy::time::TimeUpdateStrategy;

    use super::*;
    use crate::fog::FogLook;
    use crate::plugin::clear_ground_fog;

    const FRAME: Duration = Duration::from_nanos(16_666_667);

    /// An app at `hour` with this weather, a camera 2 m above a ground at 0, and Bevy's
    /// zero-length first frame already past.
    fn app_at(hour: f32, fog: f32, cloud: f32) -> (App, Entity) {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .insert_resource(TimeUpdateStrategy::ManualDuration(FRAME))
            .insert_resource(Atmos::default())
            .insert_resource(WorldClock::at(hour))
            .insert_resource(Weather {
                fog,
                cloud,
                ..Weather::default()
            })
            .insert_resource(Wind::default())
            .insert_resource(DenseFog::default())
            .insert_resource(ViewGround(Some(0.0)))
            .add_systems(Update, feed_ground_fog);
        let camera = app
            .world_mut()
            .spawn((
                GroundFog::default(),
                Transform::from_xyz(0.0, 2.0, 0.0),
                Exposure { ev100: 13.0 },
                SkyCamera,
            ))
            .id();
        app.update();
        (app, camera)
    }

    fn fog(app: &App, camera: Entity) -> GroundFog {
        *app.world().get::<GroundFog>(camera).expect("a fog")
    }

    fn bits(v: Vec4) -> [u32; 4] {
        v.to_array().map(f32::to_bits)
    }

    #[test]
    fn the_feed_writes_the_tendency_and_the_overview_fade() {
        let (mut app, camera) = app_at(12.0, 0.4, 0.0);
        app.update();
        assert_eq!(fog(&app, camera).weather, Vec4::new(0.4, 1.0, 0.0, 0.0));
        app.world_mut()
            .get_mut::<Transform>(camera)
            .expect("a transform")
            .translation
            .y = 330.0;
        app.update();
        let weather = fog(&app, camera).weather;
        let fade = Atmos::default().fog.overview_fade(330.0);
        assert!(0.0 < fade && fade < 1.0, "{fade}");
        assert_eq!(weather.y.to_bits(), fade.to_bits());
        assert_eq!(weather.x, 0.4);
    }

    #[test]
    fn night_raises_the_tendency_whatever_the_weather() {
        let (mut app, camera) = app_at(23.0, 0.0, 0.0);
        app.update();
        assert_eq!(fog(&app, camera).weather.x, 0.7);
    }

    #[test]
    fn the_clouds_follow_the_weather() {
        let (mut app, camera) = app_at(12.0, 0.0, 0.65);
        app.update();
        let cover = Atmos::default().fog.cloud_cover(0.65);
        assert_eq!(fog(&app, camera).clouds, Vec4::new(cover, 0.65, 0.0, 0.0));
    }

    #[test]
    fn the_wind_drifts_the_banks_and_churns_them_up() {
        let (mut app, camera) = app_at(12.0, 0.0, 0.0);
        app.world_mut().resource_mut::<Wind>().velocity = Vec2::new(3.0, 1.0);
        let mut expected = fog(&app, camera).wind;
        for gust in [0.0_f32, 0.0, 1.0] {
            app.world_mut().resource_mut::<Wind>().gust = gust;
            app.update();
            let dt = app.world().resource::<Time>().delta_secs();
            assert!(dt > 0.0);
            expected += Vec4::new(3.0 * dt, 1.0 * dt, dt * 0.05 * (1.0 + 2.0 * gust), 0.0);
            assert_eq!(bits(fog(&app, camera).wind), bits(expected), "gust {gust}");
        }
        assert!(expected.x > 0.0 && expected.z > 0.0);
    }

    #[test]
    fn the_ambient_light_is_the_sky_times_the_exposure() {
        let (mut app, camera) = app_at(12.0, 0.0, 0.5);
        app.update();
        let atmos = Atmos::default();
        let clock = WorldClock::at(12.0);
        let sky = Vec3::from_array(atmos.fog.sky_light(
            atmos.daylight(&clock),
            atmos.light.moon_lux,
            0.5,
        ));
        let expected = (sky * Exposure { ev100: 13.0 }.exposure() / PI).extend(0.0);
        assert_eq!(bits(fog(&app, camera).ambient), bits(expected));
        assert!(expected.x > 0.0);
    }

    #[test]
    fn dense_sources_raise_the_march_ceiling_only_while_one_gives_off() {
        let (mut app, camera) = app_at(12.0, 0.0, 0.0);
        app.update();
        let quiet = fog(&app, camera);
        assert_eq!(quiet.source_look.x, 0.0);
        assert_eq!(quiet.sources, [Vec4::ZERO; 4]);

        let sources = [
            Vec4::new(10.0, 20.0, 5.0, 0.0),
            Vec4::new(30.0, 40.0, 6.0, 1.0),
            Vec4::ZERO,
            Vec4::ZERO,
        ];
        app.world_mut().resource_mut::<DenseFog>().sources = sources;
        app.update();
        let dense = fog(&app, camera);
        assert_eq!(dense.sources, sources);
        assert_eq!(dense.source_look.x, 7.0);
        assert_eq!(
            dense.source_look.y.to_bits(),
            FogLaw::extinction(3.0).to_bits()
        );
    }

    #[test]
    fn with_no_view_ground_nothing_is_written() {
        let (mut app, camera) = app_at(23.0, 0.9, 0.9);
        app.insert_resource(ViewGround(None));
        *app.world_mut().get_mut::<GroundFog>(camera).expect("a fog") = GroundFog::default();
        for _ in 0..3 {
            app.update();
        }
        assert_eq!(fog(&app, camera), GroundFog::default());
    }

    #[test]
    fn a_camera_without_the_sky_marker_is_left_alone() {
        let (mut app, _) = app_at(23.0, 0.9, 0.9);
        let plain = app
            .world_mut()
            .spawn((
                GroundFog::default(),
                Transform::from_xyz(0.0, 2.0, 0.0),
                Exposure { ev100: 13.0 },
            ))
            .id();
        app.update();
        assert_eq!(fog(&app, plain), GroundFog::default());
    }

    #[test]
    fn clearing_zeroes_the_fog_and_clouds_the_crate_owns_and_leaves_the_games_lanes() {
        let one = Vec4::ONE;
        let mut fog = GroundFog {
            field: one,
            weather: one,
            shape: one,
            wind: one,
            ambient: one,
            clear_box: one,
            clouds: one,
            settled: one,
            source_look: one,
            sources: [one; 4],
            extra: [one; 4],
        };
        clear_ground_fog(&mut fog);
        assert_eq!(fog.shape, Vec4::new(1.0, 1.0, 0.0, 0.0));
        assert_eq!(fog.settled, Vec4::new(1.0, 1.0, 0.0, 0.0));
        assert_eq!(fog.clouds, Vec4::ZERO);
        assert_eq!(fog.sources, [Vec4::ZERO; 4]);
        for untouched in [
            fog.field,
            fog.weather,
            fog.wind,
            fog.ambient,
            fog.clear_box,
            fog.source_look,
        ] {
            assert_eq!(untouched, one);
        }
        assert_eq!(fog.extra, [one; 4]);
    }

    #[test]
    fn a_new_component_carries_the_looks_lanes() {
        let look = FogLook::default();
        let fog = GroundFog::new(&look);
        assert_eq!(fog.shape, Vec4::from_array(look.shape()));
        assert_eq!(fog.settled, Vec4::from_array(look.settled()));

        let own = FogLook {
            clear_box: [10.0, 20.0, 18.5, 20.5],
            field_origin: [-512.0, 256.0],
            field_extent: 2_048.0,
            ..look
        };
        let fog = GroundFog::new(&own);
        assert_eq!(fog.field, Vec4::new(-512.0, 256.0, 1.0 / 2_048.0, 0.0));
        assert_eq!(fog.clear_box, Vec4::new(10.0, 20.0, 18.5, 20.5));
        assert_eq!(fog.weather, Vec4::ZERO);
        assert_eq!(fog.ambient, Vec4::ZERO);
        assert_eq!(fog.extra, [Vec4::ZERO; 4]);
    }

    #[test]
    fn the_component_is_272_bytes_of_seventeen_vec4s() {
        assert_eq!(<GroundFog as ShaderType>::min_size().get(), 272);
        assert_eq!(272, 17 * 16);
    }
}
