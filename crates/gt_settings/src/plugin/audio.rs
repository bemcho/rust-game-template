//! Volume channels: each playing sound is set to its base volume times master
//! times its channel.

use bevy::audio::{AudioSinkPlayback, Volume};
use bevy::ecs::query::QueryItem;
use bevy::prelude::*;

use super::Settings;
use crate::values::MASTER;

/// The volume channel a sound plays on, by a name declared with
/// [`SettingsPlugin::volume_channel`](super::SettingsPlugin::volume_channel).
/// A sound without it, or on a name never declared, follows master only.
#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct VolumeChannel(pub String);

/// A sound's own volume, linear, before master and its channel. A fade or a
/// falloff writes this, never the sink: the plugin sets the sink, which
/// replaces `PlaybackSettings::volume` and `GlobalVolume`.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct BaseVolume(pub f32);

impl Default for BaseVolume {
    fn default() -> Self {
        Self(1.0)
    }
}

/// A playing sound: its channel, its base volume and its sink of either kind.
type Sound = (
    Option<&'static VolumeChannel>,
    Option<&'static BaseVolume>,
    AnyOf<(&'static mut AudioSink, &'static mut SpatialAudioSink)>,
);

/// A sound whose volume may be out of date though the settings are not.
type Outdated = Or<(
    Added<AudioSink>,
    Added<SpatialAudioSink>,
    Changed<BaseVolume>,
    Changed<VolumeChannel>,
)>;

/// Sets every sound after a change of the settings, else only the outdated ones.
pub(super) fn apply_volumes(
    settings: Res<Settings>,
    mut sounds: ParamSet<(Query<Sound>, Query<Sound, Outdated>)>,
) {
    if settings.is_changed() {
        for sound in &mut sounds.p0() {
            set_gain(&settings, sound);
        }
    } else {
        for sound in &mut sounds.p1() {
            set_gain(&settings, sound);
        }
    }
}

fn set_gain(settings: &Settings, (channel, base, (sink, spatial)): QueryItem<Sound>) {
    let channel = channel.map_or(MASTER, |channel| channel.0.as_str());
    let base = base.copied().unwrap_or_default();
    let volume = Volume::Linear(base.0 * settings.gain(channel));
    if let Some(mut sink) = sink {
        sink.set_volume(volume);
    }
    if let Some(mut sink) = spatial {
        sink.set_volume(volume);
    }
}

#[cfg(test)]
mod tests {
    use std::num::NonZero;

    use bevy::transform::TransformSystems;
    use rodio::{Player, SpatialPlayer};

    use super::super::SetVolume;
    use super::super::tests::{Scratch, app, plugin_for_test, send};
    use super::*;

    /// An app with music at 0.6 (and master at 1).
    fn app_with_music(scratch: &Scratch) -> App {
        scratch.put("volume.music = 0.6\n");
        app(plugin_for_test(scratch))
    }

    /// A sink that no audio device plays.
    fn sink() -> AudioSink {
        AudioSink::new(Player::new().0)
    }

    fn music() -> VolumeChannel {
        VolumeChannel("music".into())
    }

    /// Spawns a playing sound and runs one frame.
    fn play(app: &mut App, bundle: impl Bundle) -> Entity {
        let sound = app.world_mut().spawn((sink(), bundle)).id();
        app.update();
        sound
    }

    fn volume(app: &App, sound: Entity) -> f32 {
        let sink = app.world().get::<AudioSink>(sound).expect("a sink");
        sink.volume().to_linear()
    }

    fn set_volume(app: &mut App, channel: &str, value: f32) {
        let channel = channel.into();
        send(app, SetVolume { channel, value });
    }

    #[test]
    fn a_playing_sound_follows_a_volume_change() {
        let scratch = Scratch::new("a_playing_sound_follows_a_volume_change");
        let mut app = app_with_music(&scratch);
        let sound = play(&mut app, music());
        assert_eq!(volume(&app, sound), 0.6);

        set_volume(&mut app, "music", 0.3);
        assert_eq!(volume(&app, sound), 0.3);
        set_volume(&mut app, "master", 0.5);
        assert_eq!(volume(&app, sound), 0.15);
    }

    #[test]
    fn a_base_volume_fade_composes_with_the_channel() {
        let scratch = Scratch::new("a_base_volume_fade_composes_with_the_channel");
        let mut app = app_with_music(&scratch);
        let sound = play(&mut app, (music(), BaseVolume(0.5)));
        assert_eq!(volume(&app, sound), 0.3);

        // A fade moves the sound with no change of the settings.
        app.world_mut().entity_mut(sound).insert(BaseVolume(0.25));
        app.update();
        assert_eq!(volume(&app, sound), 0.15);
        assert_eq!(BaseVolume::default(), BaseVolume(1.0));
    }

    #[test]
    fn a_sound_without_a_channel_follows_master_only() {
        let scratch = Scratch::new("a_sound_without_a_channel_follows_master_only");
        let mut app = app_with_music(&scratch);
        let plain = play(&mut app, ());
        let undeclared = play(&mut app, VolumeChannel("voice".into()));
        for sound in [plain, undeclared] {
            assert_eq!(volume(&app, sound), 1.0);
        }
        set_volume(&mut app, "master", 0.5);
        for sound in [plain, undeclared] {
            assert_eq!(volume(&app, sound), 0.5);
        }
    }

    #[test]
    fn a_sound_that_joins_a_channel_later_follows_it() {
        let scratch = Scratch::new("a_sound_that_joins_a_channel_later_follows_it");
        let mut app = app_with_music(&scratch);
        let sound = play(&mut app, ());
        app.world_mut().entity_mut(sound).insert(music());
        app.update();
        assert_eq!(volume(&app, sound), 0.6);
    }

    #[test]
    fn a_sound_is_set_only_when_something_changed() {
        let scratch = Scratch::new("a_sound_is_set_only_when_something_changed");
        let mut app = app_with_music(&scratch);
        let sound = play(&mut app, music());
        let mut entity = app.world_mut().entity_mut(sound);
        let mut sink = entity.get_mut::<AudioSink>().expect("a sink");
        sink.set_volume(Volume::Linear(0.9));
        app.update();
        assert_eq!(volume(&app, sound), 0.9);
    }

    #[test]
    fn a_spatial_sound_follows_its_channel() {
        let scratch = Scratch::new("a_spatial_sound_follows_its_channel");
        let mut app = app_with_music(&scratch);
        let (channels, rate) = (NonZero::new(2), NonZero::new(44_100));
        let (mixer, _output) =
            rodio::mixer::mixer(channels.expect("not zero"), rate.expect("not zero"));
        let player =
            SpatialPlayer::connect_new(&mixer, [0.0; 3], [-1.0, 0.0, 0.0], [1.0, 0.0, 0.0]);
        let sound = app
            .world_mut()
            .spawn((SpatialAudioSink::new(player), music()))
            .id();
        let volume = |app: &App| {
            let sink = app.world().get::<SpatialAudioSink>(sound).expect("a sink");
            sink.volume().to_linear()
        };
        app.update();
        assert_eq!(volume(&app), 0.6);
        set_volume(&mut app, "music", 0.3);
        assert_eq!(volume(&app), 0.3);
    }

    /// The sound waiting for its sink.
    #[derive(Component)]
    struct Starting;

    /// Gives a starting sound its sink through `Commands`, as Bevy does.
    fn start(mut commands: Commands, starting: Query<Entity, With<Starting>>) {
        for sound in &starting {
            commands.entity(sound).insert(sink()).remove::<Starting>();
        }
    }

    /// Bevy inserts the sink with `Commands` in `PostUpdate`, after transform
    /// propagation (`play_queued_audio_system` in `bevy_audio`). A game may
    /// insert one of its own earlier, as in `Update`.
    #[test]
    fn a_new_sink_gets_its_gain_in_the_frame_it_appears() {
        let scratch = Scratch::new("a_new_sink_gets_its_gain_in_the_frame_it_appears");
        let in_update = |app: &mut App| {
            app.add_systems(Update, start);
        };
        let where_bevy_does = |app: &mut App| {
            app.add_systems(PostUpdate, start.after(TransformSystems::Propagate));
        };
        for add_start in [in_update, where_bevy_does] {
            let mut app = app_with_music(&scratch);
            add_start(&mut app);
            let sound = app.world_mut().spawn((Starting, music())).id();
            app.update();
            assert_eq!(volume(&app, sound), 0.6);
        }
    }
}
