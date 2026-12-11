//! The plants' wind bend: a buffer of the wind now and a frame ago, which a plant's
//! vertex shader (`gt_atmos::plugin::fog::bend`) reads to lean the stems downwind.

use bevy::prelude::*;
use bevy::render::storage::ShaderBuffer;

use crate::wind::bend;

use super::Wind;

/// How far the wind bends plants: a bend of `calm` at no wind, `per_strength` more at full
/// strength. Inserted by [`AtmosPlugin`](super::AtmosPlugin) when `plant_wind` is set.
#[derive(Resource, Clone, Copy, Debug, PartialEq)]
pub struct WindBend {
    /// The lean in a dead calm, in metres at a 1 m tip.
    pub calm: f32,
    /// The lean a full-strength wind adds.
    pub per_strength: f32,
}

impl Default for WindBend {
    fn default() -> Self {
        Self {
            calm: 0.05,
            per_strength: 0.18,
        }
    }
}

/// The buffer of two `vec4`s the plants' shader reads, shared by every plant material:
/// the wind now and a frame ago. `xy`: the downwind bend in metres at a 1 m tip, `z`:
/// seconds of wind, `w`: the gust (0.0 to 1.0).
#[derive(Resource, Clone)]
pub struct WindBuffer(pub Handle<ShaderBuffer>);

/// Creates the [`WindBuffer`]. The plugin registers it in `Startup`, in
/// [`AtmosSystems::Prepare`](super::AtmosSystems::Prepare): order the plant material
/// that takes its handle after it.
pub fn prepare_wind_buffer(mut commands: Commands, mut buffers: ResMut<Assets<ShaderBuffer>>) {
    let buffer = buffers.add(ShaderBuffer::from(vec![Vec4::ZERO; 2]));
    commands.insert_resource(WindBuffer(buffer));
}

/// Hands the wind to the plants' shader, with last frame's for their motion vectors (the
/// same on the first frame). The crate does not gate it: it runs while the game is
/// paused too, where the wind holds still, so the plants' motion settles to none. The
/// plugin registers it in [`AtmosSystems::Bend`](super::AtmosSystems::Bend).
pub fn bend_wind(
    wind: Res<Wind>,
    config: Res<WindBend>,
    buffer: Res<WindBuffer>,
    mut buffers: ResMut<Assets<ShaderBuffer>>,
    mut last: Local<Option<Vec4>>,
) {
    let [x, y] = bend(
        wind.direction().to_array(),
        wind.strength(),
        config.calm,
        config.per_strength,
    );
    let now = Vec4::new(x, y, wind.seconds, wind.gust);
    let before = last.replace(now).unwrap_or(now);
    if let Some(mut buffer) = buffers.get_mut(&buffer.0) {
        buffer.clear();
        buffer.extend([now, before]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An app with the wind buffer made and the bend running every frame, the wind set by
    /// hand: the buffer's handle comes with it.
    fn bending(wind: Wind) -> (App, Handle<ShaderBuffer>) {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default()))
            .init_asset::<ShaderBuffer>()
            .insert_resource(wind)
            .insert_resource(WindBend::default())
            .add_systems(Startup, prepare_wind_buffer)
            .add_systems(Update, bend_wind);
        app.update();
        let handle = app.world().resource::<WindBuffer>().0.clone();
        (app, handle)
    }

    fn read(app: &App, handle: &Handle<ShaderBuffer>) -> Vec<Vec4> {
        let buffers = app.world().resource::<Assets<ShaderBuffer>>();
        let buffer = buffers.get(handle).expect("the wind buffer stays");
        buffer.cast_slice::<Vec4>().expect("vec4s").to_vec()
    }

    #[test]
    fn the_plants_wind_buffer_keeps_last_frames_wind() {
        let wind = Wind {
            velocity: Vec2::new(3.0, 1.0),
            gust: 0.2,
            seconds: 10.0,
        };
        let (mut app, handle) = bending(wind);
        let first = read(&app, &handle);
        assert_eq!(first[0], first[1], "no motion on the first frame");
        {
            let mut blowing = app.world_mut().resource_mut::<Wind>();
            blowing.seconds += 1.0;
            blowing.gust = 0.7;
        }
        app.update();
        let second = read(&app, &handle);
        assert_ne!(second[0], first[0]);
        assert_eq!(second[1], first[0], "last frame's wind kept");
    }

    #[test]
    fn the_buffer_holds_the_bend_the_seconds_and_the_gust() {
        let wind = Wind {
            velocity: Vec2::new(3.0, 1.0),
            gust: 0.2,
            seconds: 10.0,
        };
        let (app, handle) = bending(wind);
        let bend = wind.direction() * (0.05 + 0.18 * wind.strength());
        let expected = Vec4::new(bend.x, bend.y, 10.0, 0.2);
        let [now, before] = read(&app, &handle)[..] else {
            panic!("two vec4s");
        };
        assert_eq!(
            now.to_array().map(f32::to_bits),
            expected.to_array().map(f32::to_bits)
        );
        assert_eq!(before, now);
    }

    #[test]
    fn the_buffer_is_made_zeroed_with_two_vec4s() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default()))
            .init_asset::<ShaderBuffer>()
            .add_systems(Startup, prepare_wind_buffer);
        app.update();
        let handle = app.world().resource::<WindBuffer>().0.clone();
        assert_eq!(read(&app, &handle), vec![Vec4::ZERO; 2]);
    }

    #[test]
    fn the_default_bend_is_roadsides_numbers() {
        let bend = WindBend::default();
        assert_eq!((bend.calm, bend.per_strength), (0.05, 0.18));
    }
}
