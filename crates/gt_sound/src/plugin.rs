//! The Bevy side: the plugin, the message that asks for a sound, and the voices.

use std::time::Duration;

use bevy::audio::{SpatialScale, Volume};
use bevy::ecs::system::SystemParam;
use bevy::platform::time::Instant;
use bevy::prelude::*;

use crate::budget::{Caps, Picked, Request, pick};

/// The most voices a game may ask for.
const MAX_VOICES: usize = 256;

/// Plays [`PlaySound`] messages within a voice budget.
///
/// `build` panics when [`validate`](Self::validate) fails.
#[derive(Clone, Copy, Debug)]
pub struct SoundPlugin {
    /// One-shot voices this plugin may have alive at once, 1 to 256.
    pub voices: usize,
    /// Voices of those that priority 0 may not use; fewer than `voices`.
    pub reserve: usize,
    /// Side of the cell, in metres, within which the same clip merges.
    pub merge_radius: f32,
    /// A request merges into a voice of its clip and cell started this recently.
    pub merge_window: Duration,
    /// A voice is despawned after this, played or not.
    pub voice_life: Duration,
}

impl SoundPlugin {
    /// 24 voices, 8 of them kept from priority 0, 16 m cells, a 100 ms merge
    /// window and a voice life of 3 s.
    pub fn new() -> Self {
        Self {
            voices: 24,
            reserve: 8,
            merge_radius: 16.0,
            merge_window: Duration::from_millis(100),
            voice_life: Duration::from_secs(3),
        }
    }

    /// Names the first field that is out of range, with its value.
    pub fn validate(&self) -> Result<(), String> {
        let Self {
            voices,
            reserve,
            merge_radius,
            merge_window,
            voice_life,
        } = *self;
        if !(1..=MAX_VOICES).contains(&voices) {
            return Err(format!(
                "SoundPlugin.voices must be 1 to {MAX_VOICES}, not {voices}"
            ));
        }
        if reserve >= voices {
            return Err(format!(
                "SoundPlugin.reserve must be below voices ({voices}), not {reserve}"
            ));
        }
        if !merge_radius.is_finite() || merge_radius <= 0.0 {
            return Err(format!(
                "SoundPlugin.merge_radius must be finite and above 0, not {merge_radius}"
            ));
        }
        if voice_life.is_zero() {
            return Err(format!(
                "SoundPlugin.voice_life must be above 0, not {voice_life:?}"
            ));
        }
        if merge_window > voice_life {
            return Err(format!(
                "SoundPlugin.merge_window must be at most voice_life ({voice_life:?}), \
                 not {merge_window:?}"
            ));
        }
        Ok(())
    }
}

impl Default for SoundPlugin {
    fn default() -> Self {
        Self::new()
    }
}

impl Plugin for SoundPlugin {
    fn build(&self, app: &mut App) {
        if let Err(error) = self.validate() {
            panic!("SoundPlugin: {error}");
        }
        app.add_message::<PlaySound>()
            .init_resource::<SoundStats>()
            .insert_resource(Config(*self))
            .add_systems(Update, play_sounds.in_set(SoundSystems));
    }
}

/// Ask for a one-shot sound. Of a frame's requests only those the budget picks
/// start a voice.
///
/// Requests with the same clip in the same cell (flat ones: with the same clip)
/// merge into the loudest, or into a voice of theirs started within the merge
/// window, whatever their priority: so a cue that must keep its reserve uses a
/// clip of its own.
#[derive(Message, Clone, Debug)]
pub struct PlaySound {
    /// What to play.
    pub clip: Handle<AudioSource>,
    /// Where it sounds, in metres; `None` is a flat sound, heard everywhere.
    pub at: Option<Vec3>,
    /// Metres at which a positional sound is silent; ignored when flat.
    pub reach: f32,
    /// Higher starts first; 0 is the crowd, which may not use the reserve.
    pub priority: u8,
    /// Linear volume before the distance law.
    pub volume: f32,
}

impl PlaySound {
    /// A flat sound, such as a UI cue: priority 0, volume 1.
    pub fn flat(clip: Handle<AudioSource>) -> Self {
        Self {
            clip,
            at: None,
            reach: 0.0,
            priority: 0,
            volume: 1.0,
        }
    }

    /// A sound at a place, silent `reach` metres from the listener: priority 0,
    /// volume 1.
    pub fn at(clip: Handle<AudioSource>, at: Vec3, reach: f32) -> Self {
        Self {
            at: Some(at),
            reach,
            ..Self::flat(clip)
        }
    }

    fn request(&self) -> Request<AssetId<AudioSource>> {
        Request {
            clip: self.clip.id(),
            at: self.at.map(|at| at.to_array()),
            reach: self.reach,
            priority: self.priority,
            volume: self.volume,
        }
    }
}

/// On every voice this plugin spawns: query `With<Voice>` to pause or despawn
/// them.
#[derive(Component, Debug)]
pub struct Voice {
    /// `Time<Real>` seconds.
    started: f64,
    /// The clip and merge cell, for the merge window.
    key: (AssetId<AudioSource>, Option<[i32; 3]>),
}

/// A voice's volume after the distance law, fixed at its start. It is also the
/// voice's `PlaybackSettings::volume`; a game whose own mixing writes that field
/// reads the loudness from here, in an observer on `Add<Loudness>`.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct Loudness(pub f32);

/// What became of the requests of the last run of [`SoundSystems`].
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq)]
pub struct SoundStats {
    /// Requests read: `culled + merged + capped + started`.
    pub requested: u32,
    /// Not audible, or malformed.
    pub culled: u32,
    /// Folded into another request or a voice just started.
    pub merged: u32,
    /// No voice free.
    pub capped: u32,
    /// Voices started.
    pub started: u32,
    /// Voices alive, the started ones included.
    pub voices: u32,
    /// Wall time, in milliseconds, from reading the requests to the last spawn.
    pub pick_ms: f32,
}

/// The system that plays the requests, in `Update`.
///
/// Send `PlaySound` `.before(SoundSystems)`, as one sent later plays the next
/// frame; hold it with `configure_sets(Update, SoundSystems.run_if(..))`.
#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SoundSystems;

/// A listener `gap` apart (above 0) that hears a sound on its +X side in the
/// right channel.
///
/// rodio 0.22 swaps the channels of a spatial sound, so the ears are swapped
/// here; Bevy's `SpatialListener::new` pans mirrored.
pub fn ears(gap: f32) -> SpatialListener {
    let half = Vec3::X * gap / 2.0;
    SpatialListener {
        left_ear_offset: half,
        right_ear_offset: -half,
    }
}

/// The plugin's config.
#[derive(Resource)]
struct Config(SoundPlugin);

/// The one place sounds are heard from.
#[derive(SystemParam)]
struct Listener<'w, 's> {
    all: Query<'w, 's, &'static GlobalTransform, With<SpatialListener>>,
    warned: Local<'s, bool>,
}

impl Listener<'_, '_> {
    /// `None` without a listener, and with several, which is warned of once.
    fn position(&mut self) -> Option<[f32; 3]> {
        if let Ok(listener) = self.all.single() {
            return Some(listener.translation().to_array());
        }
        let count = self.all.iter().len();
        if count > 1 && !*self.warned {
            warn!("gt_sound: {count} SpatialListeners; positional sounds need one");
            *self.warned = true;
        }
        None
    }
}

fn play_sounds(
    mut commands: Commands,
    config: Res<Config>,
    time: Res<Time<Real>>,
    voices: Query<(Entity, &Voice)>,
    mut listener: Listener,
    mut sounds: MessageReader<PlaySound>,
    mut stats: ResMut<SoundStats>,
) {
    let config = config.0;
    // Real time: rodio plays in wall time, whatever the game's clock does.
    let now = time.elapsed_secs_f64();
    let mut in_use = 0;
    let mut recent = Vec::new();
    for (entity, voice) in &voices {
        let age = now - voice.started;
        // Without an audio device no sink ever ends, so this frees the budget.
        if age >= config.voice_life.as_secs_f64() {
            commands.entity(entity).try_despawn();
            continue;
        }
        in_use += 1;
        if age < config.merge_window.as_secs_f64() {
            recent.push(voice.key);
        }
    }

    let reading = Instant::now();
    let sounds: Vec<&PlaySound> = sounds.read().collect();
    let requests: Vec<_> = sounds.iter().map(|sound| sound.request()).collect();
    let caps = Caps {
        voices: config.voices,
        reserve: config.reserve,
        merge_radius: config.merge_radius,
    };
    let (picked, tally) = pick(&requests, listener.position(), &recent, in_use, &caps);
    for picked in &picked {
        spawn_voice(&mut commands, sounds[picked.index], picked, now);
    }
    *stats = SoundStats {
        requested: requests.len() as u32,
        culled: tally.culled as u32,
        merged: tally.merged as u32,
        capped: tally.capped as u32,
        started: picked.len() as u32,
        voices: (in_use + picked.len()) as u32,
        pick_ms: reading.elapsed().as_secs_f32() * 1000.0,
    };
}

fn spawn_voice(commands: &mut Commands, sound: &PlaySound, picked: &Picked, now: f64) {
    let voice = (
        Voice {
            started: now,
            key: (sound.clip.id(), picked.cell),
        },
        Loudness(picked.loudness),
        AudioPlayer(sound.clip.clone()),
    );
    let playback = PlaybackSettings::DESPAWN.with_volume(Volume::Linear(picked.loudness));
    match sound.at {
        // The scale keeps rodio's own falloff at 1 inside the reach: it only pans.
        Some(at) => commands.spawn((
            voice,
            playback
                .with_spatial(true)
                .with_spatial_scale(SpatialScale::new(1.0 / sound.reach)),
            Transform::from_translation(at),
        )),
        None => commands.spawn((voice, playback)),
    };
}

#[cfg(test)]
mod tests {
    use std::num::NonZero;
    use std::sync::Arc;

    use bevy::asset::AssetPlugin;
    use bevy::audio::PlaybackMode;
    use bevy::time::TimeUpdateStrategy;
    use bevy::transform::TransformSystems;
    use rodio::buffer::SamplesBuffer;
    use rodio::source::Spatial;

    use super::*;

    const REACH: f32 = 400.0;

    /// A headless app, 16 ms a frame, with no audio device.
    fn app(plugin: SoundPlugin) -> App {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default(), TransformPlugin))
            .init_asset::<AudioSource>()
            .insert_resource(frame(16))
            .add_plugins(plugin);
        app.update();
        app
    }

    fn frame(millis: u64) -> TimeUpdateStrategy {
        TimeUpdateStrategy::ManualDuration(Duration::from_millis(millis))
    }

    /// A clip that is never decoded: there is no `AudioPlugin`.
    fn clip(app: &mut App) -> Handle<AudioSource> {
        app.world_mut()
            .resource_mut::<Assets<AudioSource>>()
            .add(AudioSource {
                bytes: Arc::from([]),
            })
    }

    fn listener(app: &mut App, at: Vec3) {
        app.world_mut()
            .spawn((ears(4.0), Transform::from_translation(at)));
        app.update();
    }

    fn send(app: &mut App, sound: PlaySound) {
        app.world_mut().write_message(sound);
        app.update();
    }

    /// 5,000 sounds of one clip in one frame, 5 m apart, 71 to a row.
    fn burst(app: &mut App, clip: &Handle<AudioSource>) {
        for i in 0..5000 {
            let x = -175.0 + 5.0 * (i % 71) as f32;
            let z = -175.0 + 5.0 * (i / 71) as f32;
            let sound = PlaySound::at(clip.clone(), Vec3::new(x, 0.0, z), REACH);
            app.world_mut().write_message(sound);
        }
        app.update();
    }

    fn voices(app: &mut App) -> usize {
        let world = app.world_mut();
        world
            .query_filtered::<(), With<Voice>>()
            .iter(world)
            .count()
    }

    /// The one voice there is.
    fn voice(app: &mut App) -> (Loudness, Handle<AudioSource>, PlaybackSettings, Vec3) {
        let world = app.world_mut();
        let (loudness, player, playback, transform) = world
            .query_filtered::<(
                &Loudness,
                &AudioPlayer,
                &PlaybackSettings,
                Option<&Transform>,
            ), With<Voice>>()
            .single(world)
            .expect("one voice");
        let at = transform.map_or(Vec3::ZERO, |transform| transform.translation);
        (*loudness, player.0.clone(), *playback, at)
    }

    fn stats(app: &App) -> SoundStats {
        *app.world().resource::<SoundStats>()
    }

    #[test]
    fn a_flat_sound_spawns_one_voice_at_its_volume() {
        let mut app = app(SoundPlugin::new());
        let c = clip(&mut app);
        let sound = PlaySound {
            volume: 0.7,
            ..PlaySound::flat(c.clone())
        };
        send(&mut app, sound);
        let (loudness, played, playback, _) = voice(&mut app);
        assert_eq!(loudness, Loudness(0.7));
        assert_eq!(played, c);
        assert!(matches!(playback.mode, PlaybackMode::Despawn));
        assert_eq!(playback.volume.to_linear(), 0.7);
        assert!(!playback.spatial);
    }

    #[test]
    fn a_positional_sound_gets_the_law_and_the_scale() {
        let mut app = app(SoundPlugin::new());
        listener(&mut app, Vec3::ZERO);
        let c = clip(&mut app);
        let at = Vec3::new(0.0, 0.0, 100.0);
        let sound = PlaySound {
            volume: 0.8,
            ..PlaySound::at(c, at, REACH)
        };
        send(&mut app, sound);
        let (loudness, _, playback, translation) = voice(&mut app);
        assert!((loudness.0 - 0.4).abs() < 1e-6, "{}", loudness.0);
        assert_eq!(playback.volume.to_linear(), loudness.0);
        assert!(playback.spatial);
        let scale = playback.spatial_scale.map(|SpatialScale(scale)| scale);
        assert_eq!(scale, Some(Vec3::splat(0.0025)));
        assert_eq!(translation, at);
    }

    #[test]
    fn a_sound_past_its_reach_plays_nothing() {
        let mut app = app(SoundPlugin::new());
        listener(&mut app, Vec3::ZERO);
        let c = clip(&mut app);
        send(
            &mut app,
            PlaySound::at(c, Vec3::new(400.0, 0.0, 0.0), REACH),
        );
        assert_eq!(voices(&mut app), 0);
        assert_eq!(stats(&app).culled, 1);
    }

    #[test]
    fn five_thousand_arrivals_start_sixteen_voices() {
        let mut app = app(SoundPlugin::new());
        listener(&mut app, Vec3::ZERO);
        let c = clip(&mut app);
        burst(&mut app, &c);
        assert_eq!(voices(&mut app), 16);
        let stats = stats(&app);
        assert_eq!(
            stats,
            SoundStats {
                requested: 5000,
                culled: 0,
                merged: 4516,
                capped: 468,
                started: 16,
                voices: 16,
                pick_ms: stats.pick_ms,
            }
        );
        assert!(stats.pick_ms > 0.0);
    }

    #[test]
    fn a_ui_cue_plays_over_a_full_crowd() {
        let mut app = app(SoundPlugin::new());
        listener(&mut app, Vec3::ZERO);
        let crowd = clip(&mut app);
        let cue = clip(&mut app);
        burst(&mut app, &crowd);
        let sound = PlaySound {
            priority: 2,
            ..PlaySound::flat(cue)
        };
        send(&mut app, sound);
        assert_eq!(voices(&mut app), 17);
        assert_eq!((stats(&app).started, stats(&app).voices), (1, 17));
    }

    #[test]
    fn without_ears_only_flat_sounds_play() {
        let mut app = app(SoundPlugin::new());
        let c = clip(&mut app);
        app.world_mut()
            .write_message(PlaySound::at(c.clone(), Vec3::ZERO, REACH));
        send(&mut app, PlaySound::flat(c));
        assert_eq!(voices(&mut app), 1);
        assert!(!voice(&mut app).2.spatial);
        assert_eq!(stats(&app).culled, 1);
    }

    #[test]
    fn two_listeners_play_no_positional_sound() {
        let mut app = app(SoundPlugin::new());
        listener(&mut app, Vec3::ZERO);
        listener(&mut app, Vec3::X);
        let c = clip(&mut app);
        // Twice: the warning is once, and the second frame must not panic either.
        for _ in 0..2 {
            send(&mut app, PlaySound::at(c.clone(), Vec3::ZERO, REACH));
            assert_eq!(voices(&mut app), 0);
            assert_eq!(stats(&app).culled, 1);
        }
    }

    #[test]
    fn bad_input_never_spawns() {
        let mut app = app(SoundPlugin::new());
        listener(&mut app, Vec3::ZERO);
        let c = clip(&mut app);
        let nowhere = PlaySound::at(c.clone(), Vec3::new(f32::NAN, 0.0, 0.0), REACH);
        let endless = PlaySound::at(c.clone(), Vec3::ZERO, f32::INFINITY);
        let loudless = PlaySound {
            volume: f32::NAN,
            ..PlaySound::flat(c)
        };
        app.world_mut().write_message(nowhere);
        app.world_mut().write_message(endless);
        send(&mut app, loudless);
        assert_eq!(voices(&mut app), 0);
        assert_eq!(stats(&app).culled, 3);
    }

    #[test]
    fn voices_expire_and_free_the_budget() {
        let mut app = app(SoundPlugin {
            voice_life: Duration::from_secs(1),
            ..SoundPlugin::new()
        });
        app.insert_resource(frame(100));
        listener(&mut app, Vec3::ZERO);
        let c = clip(&mut app);
        burst(&mut app, &c);
        assert_eq!(voices(&mut app), 16);
        for _ in 0..11 {
            app.update();
        }
        assert_eq!(voices(&mut app), 0);
        burst(&mut app, &c);
        assert_eq!(voices(&mut app), 16);
    }

    #[test]
    fn a_repeat_within_the_window_merges() {
        let mut app = app(SoundPlugin::new());
        listener(&mut app, Vec3::ZERO);
        let c = clip(&mut app);
        let sound = PlaySound::at(c, Vec3::new(10.0, 0.0, 10.0), REACH);
        send(&mut app, sound.clone());
        send(&mut app, sound.clone());
        assert_eq!(voices(&mut app), 1);
        assert_eq!(stats(&app).merged, 1);
        for _ in 0..9 {
            app.update();
        }
        send(&mut app, sound);
        assert_eq!(voices(&mut app), 2);
    }

    #[test]
    fn a_held_set_plays_nothing() {
        let mut app = app(SoundPlugin::new());
        app.configure_sets(Update, SoundSystems.run_if(|| false));
        let c = clip(&mut app);
        send(&mut app, PlaySound::flat(c));
        app.update();
        app.update();
        assert_eq!(voices(&mut app), 0);
    }

    #[test]
    fn loudness_is_there_for_a_post_update_reader() {
        #[derive(Component)]
        struct Base(f32);

        #[derive(Resource, Default)]
        struct Seen(Vec<f32>);

        fn copy(add: On<Add<Loudness>>, loud: Query<&Loudness>, mut commands: Commands) {
            if let Ok(loudness) = loud.get(add.entity) {
                commands.entity(add.entity).insert(Base(loudness.0));
            }
        }

        fn read(new: Query<&Base, Added<Voice>>, mut seen: ResMut<Seen>) {
            seen.0.extend(new.iter().map(|base| base.0));
        }

        let mut app = app(SoundPlugin::new());
        app.init_resource::<Seen>()
            .add_observer(copy)
            .add_systems(PostUpdate, read.before(TransformSystems::Propagate));
        let c = clip(&mut app);
        let sound = PlaySound {
            volume: 0.7,
            ..PlaySound::flat(c)
        };
        send(&mut app, sound);
        assert_eq!(app.world().resource::<Seen>().0, vec![0.7_f32]);
    }

    /// The loudness of a sound on +X as rodio plays it: (left, right) channels.
    fn channels(listener: &SpatialListener) -> (f32, f32) {
        let one = |n: u16| NonZero::new(n).expect("not zero");
        let mono = SamplesBuffer::new(one(1), NonZero::new(48_000).expect("not zero"), [1.0; 4]);
        let ear = |offset: Vec3| (offset / REACH).to_array();
        let mut stereo = Spatial::new(
            mono,
            [1.0, 0.0, 0.0],
            ear(listener.left_ear_offset),
            ear(listener.right_ear_offset),
        );
        let mut next = || stereo.next().expect("a sample");
        (next(), next())
    }

    /// If this fails, rodio fixed the swap: make `ears` return
    /// `SpatialListener::new(gap)` and update the docs.
    #[test]
    fn rodio_swaps_the_channels() {
        let (left, right) = channels(&SpatialListener::new(4.0));
        assert!(left > right, "left {left}, right {right}");
    }

    #[test]
    fn ears_put_a_sound_on_the_right_in_the_right_channel() {
        let (left, right) = channels(&ears(4.0));
        assert!(right > left, "left {left}, right {right}");
    }

    #[test]
    fn bad_config_names_the_field() {
        let bad = |p: SoundPlugin, needle: &str| {
            assert!(p.validate().unwrap_err().contains(needle), "{needle}");
        };
        let d = SoundPlugin::new;
        bad(SoundPlugin { voices: 0, ..d() }, "SoundPlugin.voices");
        bad(SoundPlugin { voices: 257, ..d() }, "SoundPlugin.voices");
        bad(SoundPlugin { reserve: 24, ..d() }, "SoundPlugin.reserve");
        for merge_radius in [0.0, f32::NAN, f32::INFINITY] {
            let p = SoundPlugin {
                merge_radius,
                ..d()
            };
            bad(p, "SoundPlugin.merge_radius");
        }
        let lifeless = SoundPlugin {
            voice_life: Duration::ZERO,
            ..d()
        };
        bad(lifeless, "SoundPlugin.voice_life");
        let wide = SoundPlugin {
            merge_window: Duration::from_secs(5),
            ..d()
        };
        bad(wide, "SoundPlugin.merge_window");
        assert_eq!(d().validate(), Ok(()));
    }

    #[test]
    #[should_panic(expected = "SoundPlugin.voices")]
    fn a_bad_config_panics_in_build() {
        App::new().add_plugins(SoundPlugin {
            voices: 0,
            ..SoundPlugin::new()
        });
    }
}
