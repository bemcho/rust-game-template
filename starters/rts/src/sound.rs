//! The starter's sound: the ears at the camera's focus, the cue clips, what each
//! cue the game asks for sounds like, and the units' arrivals as cues.
//! `gt_sound` decides which play. The settings screen's ticks are `gt_synth`'s,
//! played by `gt_settings`.

use bevy::prelude::*;
use bevy::transform::TransformSystems;
use gt_camera::{OrbitCamera, OrbitCameraSystems};
use gt_path::{Arrived, PathSystems};
use gt_settings::{BaseVolume, MenuSoundPlugin, MenuSounds, VolumeChannel};
use gt_sound::{Loudness, PlaySound, SoundPlugin, SoundSystems, ears};

use crate::AppState;
use crate::cues::{CueKind, RATE};
use crate::units::UnitKind;

/// How far apart the ears are, in metres.
pub const EAR_GAP: f32 = 4.0;
/// A unit's sound is silent this far from the ears, in metres.
pub const UNIT_REACH: f32 = 400.0;
/// The volume channel every cue plays on.
pub const CHANNEL: &str = "effects";

/// Asks for a cue. Under `--no-sound` nothing reads it.
#[derive(Message, Clone, Copy, Debug, PartialEq)]
pub(crate) struct Cue {
    /// What it says.
    pub kind: CueKind,
    /// Where in the world it sounds; `None` is heard everywhere.
    pub at: Option<Vec3>,
}

impl Cue {
    /// A cue that answers the player, heard wherever the camera is.
    pub fn flat(kind: CueKind) -> Self {
        Self { kind, at: None }
    }
}

/// The clip of each kind, by `CueKind as usize`.
#[derive(Resource)]
pub(crate) struct CueClips(pub [Handle<AudioSource>; 6]);

/// Where the game hears from.
#[derive(Component)]
pub(crate) struct Ears;

/// A cue's priority and volume: the player's own actions start before the
/// units' arrivals, which are quiet because many play at once.
pub(crate) fn cue_sound(kind: CueKind) -> (u8, f32) {
    match kind {
        CueKind::Select => (2, 0.5),
        CueKind::Order | CueKind::Refused => (2, 0.7),
        CueKind::Build | CueKind::Raze => (2, 0.8),
        CueKind::Arrive => (0, 0.15),
    }
}

/// Plays the game's [`Cue`]s, unless `--no-sound` asks for none.
pub(crate) fn add_sound(app: &mut App, args: &[String]) {
    app.add_message::<Cue>();
    if args.iter().any(|arg| arg == "--no-sound") {
        return;
    }
    app.add_plugins((SoundPlugin::new(), MenuSoundPlugin::on_channel(CHANNEL)))
        .add_systems(Startup, (make_clips, spawn_ears))
        .add_systems(
            Update,
            (play_arrivals, play_cues)
                .chain()
                .after(PathSystems)
                .before(SoundSystems),
        )
        .add_systems(
            PostUpdate,
            place_ears
                .after(OrbitCameraSystems)
                .before(TransformSystems::Propagate)
                .run_if(in_state(AppState::Playing)),
        )
        .add_observer(mix_voice);
}

fn make_clips(mut commands: Commands, mut sources: ResMut<Assets<AudioSource>>) {
    commands.insert_resource(MenuSounds {
        tick: sources.add(AudioSource {
            bytes: gt_synth::menu_tick(),
        }),
        confirm: Some(sources.add(AudioSource {
            bytes: gt_synth::menu_confirm(),
        })),
    });
    commands.insert_resource(CueClips(CueKind::ALL.map(|kind| {
        sources.add(AudioSource {
            bytes: {
                let samples = kind.samples();
                // A cue is a one-shot: lead it with the silence Bevy's player eats.
                gt_synth::primed(&gt_synth::encode_wav(RATE, samples.len(), samples))
            },
        })
    })));
}

fn spawn_ears(mut commands: Commands) {
    commands.spawn((Ears, ears(EAR_GAP), Transform::default()));
}

/// At the point the camera looks at, turned as the camera is, so that what is
/// right of the screen is heard on the right.
fn place_ears(
    cameras: Query<(&OrbitCamera, &Transform), Without<Ears>>,
    mut listeners: Query<&mut Transform, With<Ears>>,
) {
    let Ok((camera, view)) = cameras.single() else {
        return;
    };
    for mut ears in &mut listeners {
        ears.translation = Vec3::from_array(camera.0.focus);
        ears.rotation = view.rotation;
    }
}

/// A cue where each unit whose order ended stands, if it still does. The ends
/// of other orders, as the caravan leader's, are silent.
fn play_arrivals(
    mut arrived: MessageReader<Arrived>,
    units: Query<&GlobalTransform, With<UnitKind>>,
    mut cues: MessageWriter<Cue>,
) {
    for &Arrived { unit, .. } in arrived.read() {
        if let Ok(at) = units.get(unit) {
            cues.write(Cue {
                kind: CueKind::Arrive,
                at: Some(at.translation()),
            });
        }
    }
}

fn play_cues(
    clips: Res<CueClips>,
    mut cues: MessageReader<Cue>,
    mut sounds: MessageWriter<PlaySound>,
) {
    for &Cue { kind, at } in cues.read() {
        let clip = clips.0[kind as usize].clone();
        let sound = match at {
            Some(at) => PlaySound::at(clip, at, UNIT_REACH),
            None => PlaySound::flat(clip),
        };
        let (priority, volume) = cue_sound(kind);
        sounds.write(PlaySound {
            priority,
            volume,
            ..sound
        });
    }
}

/// `gt_settings` sets every sound's volume, so each voice's loudness is given to
/// it as the sound's own volume, on the effects channel.
fn mix_voice(add: On<Add<Loudness>>, voices: Query<&Loudness>, mut commands: Commands) {
    let Ok(&Loudness(loudness)) = voices.get(add.entity) else {
        return;
    };
    commands
        .entity(add.entity)
        .insert((BaseVolume(loudness), VolumeChannel(CHANNEL.into())));
}

#[cfg(test)]
mod tests {
    use bevy::asset::AssetPlugin;
    use bevy::input::{ButtonState, InputPlugin};
    use gt_settings::{MenuMove, MenuMoved};
    use gt_sound::{SoundStats, Voice};

    use super::*;
    use crate::input::Selected;
    use crate::input::tests::{app as input_app, click, frame, mouse, point, unit};
    use crate::play::tests::{app as play_app, run};
    use crate::settings_plugin;
    use crate::sites::PAD;
    use crate::spawn::{SPACING, spots};
    use crate::tests::{Scratch, key};

    /// Adds the starter's sound, with no audio device, to a headless app.
    fn with_sound(mut app: App) -> App {
        app.add_plugins(AssetPlugin::default())
            .init_asset::<AudioSource>();
        add_sound(&mut app, &[]);
        app
    }

    /// The input tests' app, with sound.
    fn app(scratch: &Scratch) -> App {
        with_sound(input_app(scratch))
    }

    /// The script tests' app, with the settings the game always has (the menu
    /// cue reads them) on a scratch file, and with sound.
    fn script_app(scratch: &Scratch, script: &str) -> App {
        let file = scratch.0.join("settings.txt");
        let args = ["rts", "--settings", file.to_str().expect("UTF-8")];
        let mut app = play_app(script);
        app.add_plugins((
            InputPlugin,
            settings_plugin(args.map(String::from).to_vec()),
        ));
        with_sound(app)
    }

    /// The cues whose voices started since the last call. The voices are removed,
    /// so that a later cue is not merged into one of them.
    fn played(app: &mut App) -> Vec<CueKind> {
        let world = app.world_mut();
        let voices: Vec<(Entity, Handle<AudioSource>)> = world
            .query_filtered::<(Entity, &AudioPlayer), With<Voice>>()
            .iter(world)
            .map(|(voice, player)| (voice, player.0.clone()))
            .collect();
        voices
            .into_iter()
            .map(|(voice, clip)| {
                world.despawn(voice);
                let clips = &world.resource::<CueClips>().0;
                let index = clips.iter().position(|cue| *cue == clip).expect("a cue");
                CueKind::ALL[index]
            })
            .collect()
    }

    fn right_click(app: &mut App, ground: Option<Vec2>) {
        point(app, ground);
        mouse(app, MouseButton::Right, ButtonState::Pressed);
        app.update();
        mouse(app, MouseButton::Right, ButtonState::Released);
        app.update();
    }

    fn tap(app: &mut App, key_code: KeyCode) {
        key(app, key_code, ButtonState::Pressed);
        app.update();
        key(app, key_code, ButtonState::Released);
        app.update();
    }

    /// Two selected units, standing 10 m apart.
    fn two_selected(app: &mut App) {
        for ground in [Vec2::ZERO, Vec2::new(10.0, 0.0)] {
            let unit = unit(app, ground);
            app.world_mut().entity_mut(unit).insert(Selected);
        }
    }

    #[test]
    fn a_right_click_order_plays_one_order_cue() {
        let scratch = Scratch::new("cue-order");
        let mut app = app(&scratch);
        two_selected(&mut app);
        right_click(&mut app, Some(Vec2::new(20.0, 30.0)));
        assert_eq!(played(&mut app), [CueKind::Order]);
    }

    #[test]
    fn a_refused_order_plays_the_refused_cue() {
        let scratch = Scratch::new("cue-refused");
        let mut app = app(&scratch);
        let a = unit(&mut app, Vec2::ZERO);
        right_click(&mut app, Some(Vec2::new(20.0, 30.0)));
        assert_eq!(played(&mut app), [CueKind::Refused]);
        app.world_mut().entity_mut(a).insert(Selected);
        right_click(&mut app, None);
        assert_eq!(played(&mut app), [CueKind::Refused]);
    }

    #[test]
    fn a_selection_change_plays_one_select_cue() {
        let scratch = Scratch::new("cue-select");
        let mut app = app(&scratch);
        unit(&mut app, Vec2::ZERO);
        click(&mut app, Vec2::ZERO);
        assert_eq!(played(&mut app), [CueKind::Select]);
        // The same unit again changes nothing.
        click(&mut app, Vec2::ZERO);
        assert_eq!(played(&mut app), []);
    }

    #[test]
    fn b_and_x_play_build_and_raze_cues() {
        let scratch = Scratch::new("cue-build");
        let mut app = app(&scratch);
        point(&mut app, Some(Vec2::new(20.0, -10.0)));
        tap(&mut app, KeyCode::KeyB);
        assert_eq!(played(&mut app), [CueKind::Build]);
        tap(&mut app, KeyCode::KeyX);
        assert_eq!(played(&mut app), [CueKind::Raze]);
        // Nothing is left to raze there.
        tap(&mut app, KeyCode::KeyX);
        assert_eq!(played(&mut app), [CueKind::Refused]);
        point(&mut app, None);
        for key_code in [KeyCode::KeyB, KeyCode::KeyX] {
            tap(&mut app, key_code);
            assert_eq!(played(&mut app), [CueKind::Refused]);
        }
    }

    #[test]
    fn a_wander_plays_one_order_cue() {
        let scratch = Scratch::new("cue-wander");
        let mut app = script_app(&scratch, "0 spawn 250 0 0; 1 wander");
        assert_eq!(run(&mut app, 12).len(), 3);
        // A unit already at its place may have arrived: that depends on when
        // its plan was done.
        let mut cues = played(&mut app);
        cues.retain(|&kind| kind != CueKind::Arrive);
        assert_eq!(cues, [CueKind::Order]);
    }

    #[test]
    fn the_script_builds_razes_and_refuses_as_the_keys_do() {
        let scratch = Scratch::new("cue-script");
        let mut app = script_app(&scratch, "0 build 10 10 8 4; 0.5 raze 10 10; 1 order 0 0");
        run(&mut app, 1);
        assert_eq!(played(&mut app), [CueKind::Build]);
        run(&mut app, 6);
        assert_eq!(played(&mut app), [CueKind::Raze]);
        // There are no units to order.
        run(&mut app, 6);
        assert_eq!(played(&mut app), [CueKind::Refused]);
    }

    #[test]
    fn a_voice_gets_base_volume_and_the_effects_channel() {
        let scratch = Scratch::new("cue-volume");
        let mut app = app(&scratch);
        two_selected(&mut app);
        point(&mut app, Some(Vec2::new(20.0, 30.0)));
        mouse(&mut app, MouseButton::Right, ButtonState::Pressed);
        frame(&mut app);
        let world = app.world_mut();
        let (base, channel) = world
            .query_filtered::<(&BaseVolume, &VolumeChannel), With<Voice>>()
            .single(world)
            .expect("one voice");
        assert_eq!(*base, BaseVolume(0.7));
        assert_eq!(*channel, VolumeChannel("effects".into()));
    }

    #[test]
    fn the_ears_sit_at_the_focus_with_the_cameras_turn() {
        let scratch = Scratch::new("cue-ears");
        let mut app = app(&scratch);
        let turn = Quat::from_euler(EulerRot::YXZ, 1.0, -0.9, 0.0);
        let world = app.world_mut();
        let (mut camera, mut view) = world
            .query::<(&mut OrbitCamera, &mut Transform)>()
            .single_mut(world)
            .expect("one orbit camera");
        camera.0.focus = [10.0, 2.0, -5.0];
        view.rotation = turn;
        app.update();
        let world = app.world_mut();
        let ears = world
            .query_filtered::<&Transform, With<Ears>>()
            .single(world)
            .expect("one pair of ears");
        assert_eq!(ears.translation, Vec3::new(10.0, 2.0, -5.0));
        assert_eq!(ears.rotation, turn);
    }

    fn unit_at(app: &mut App, at: Vec3) -> Entity {
        app.world_mut()
            .spawn((
                UnitKind::Small,
                Transform::from_translation(at),
                GlobalTransform::from_translation(at),
            ))
            .id()
    }

    fn arrive(app: &mut App, units: &[Entity]) {
        for &unit in units {
            app.world_mut().write_message(Arrived {
                unit,
                held_back: false,
            });
        }
        app.update();
    }

    #[test]
    fn five_thousand_arrivals_play_at_most_sixteen() {
        let scratch = Scratch::new("cue-arrivals");
        let mut app = app(&scratch);
        let units: Vec<Entity> = spots(PAD, SPACING)
            .take(5000)
            .map(|[x, z]| unit_at(&mut app, Vec3::new(x, 0.0, z)))
            .collect();
        for &gone in units.iter().step_by(500) {
            app.world_mut().despawn(gone);
        }
        arrive(&mut app, &units);
        assert_eq!(app.world().resource::<SoundStats>().requested, 4990);
        // The 24 voices less the 8 kept for the player's cues.
        assert_eq!(played(&mut app), [CueKind::Arrive; 16]);
    }

    #[test]
    fn only_a_unit_s_arrival_plays() {
        let scratch = Scratch::new("cue-npc");
        let mut app = app(&scratch);
        let at = Vec3::new(PAD[0], 0.0, PAD[1]);
        // The paths steer others too, which are not the player's.
        let walker = app
            .world_mut()
            .spawn((
                Transform::from_translation(at),
                GlobalTransform::from_translation(at),
            ))
            .id();
        arrive(&mut app, &[walker]);
        assert_eq!(played(&mut app), []);
        let unit = unit_at(&mut app, at);
        arrive(&mut app, &[unit]);
        assert_eq!(played(&mut app), [CueKind::Arrive]);
    }

    #[test]
    fn arrivals_past_the_reach_play_nothing() {
        let scratch = Scratch::new("cue-far");
        let mut app = app(&scratch);
        let far = unit_at(&mut app, Vec3::new(450.0, 0.0, 0.0));
        arrive(&mut app, &[far]);
        assert_eq!(app.world().resource::<SoundStats>().culled, 1);
        assert_eq!(played(&mut app), []);
    }

    #[test]
    fn no_sound_leaves_the_plugin_out() {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins);
        add_sound(&mut app, &["rts".into(), "--no-sound".into()]);
        // The game may still ask: the message is there.
        let asked = app.world_mut().write_message(Cue::flat(CueKind::Order));
        assert!(asked.is_some());
        app.update();
        let world = app.world_mut();
        assert!(!world.contains_resource::<SoundStats>());
        assert!(!world.contains_resource::<MenuSounds>());
        assert_eq!(world.query::<&Voice>().iter(world).count(), 0);
    }

    /// The menu cues playing: their clip and channel.
    fn menu_cues(app: &mut App) -> Vec<(Handle<AudioSource>, VolumeChannel)> {
        let world = app.world_mut();
        world
            .query_filtered::<(&AudioPlayer, &VolumeChannel), Without<Voice>>()
            .iter(world)
            .map(|(player, channel)| (player.0.clone(), channel.clone()))
            .collect()
    }

    #[test]
    fn a_menu_move_ticks_on_the_effects_channel_and_a_confirm_rings() {
        let scratch = Scratch::new("cue-menu");
        let mut app = app(&scratch);
        // The plugin's first frame; the clips are made at startup.
        app.update();
        let sounds = app.world().resource::<MenuSounds>().clone();
        let sources = app.world().resource::<Assets<AudioSource>>();
        let tick = sources.get(&sounds.tick).expect("the tick");
        assert_eq!(tick.bytes, gt_synth::menu_tick());

        let effects = VolumeChannel(CHANNEL.into());
        app.world_mut().write_message(MenuMoved {
            kind: MenuMove::Step,
        });
        app.update();
        assert_eq!(
            menu_cues(&mut app),
            [(sounds.tick.clone(), effects.clone())]
        );

        app.world_mut().write_message(MenuMoved {
            kind: MenuMove::Confirm,
        });
        app.update();
        let confirm = sounds.confirm.expect("a confirm");
        assert_eq!(menu_cues(&mut app), [(confirm, effects)]);
    }
}
