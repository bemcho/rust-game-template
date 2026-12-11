//! A sound for every [`MenuMoved`]: the game hands over its clips, the crate
//! plays them on a volume channel. The crate makes no sound of its own.

use bevy::prelude::*;

use super::{BaseVolume, MenuMoved, Settings, VolumeChannel, WidgetMoved};
use crate::dialog::MenuMove;

/// The clips of the menu's cues, made by the game (the crate cannot depend on
/// the crate that makes sounds). Without this resource nothing plays.
#[derive(Resource, Clone, Debug)]
pub struct MenuSounds {
    /// A key, the pointer or a tab moved the focus; also Escape and a no.
    pub tick: Handle<AudioSource>,
    /// Enter, a click or a yes. `None`: the tick.
    pub confirm: Option<Handle<AudioSource>>,
}

impl MenuSounds {
    fn clip(&self, kind: MenuMove) -> &Handle<AudioSource> {
        match (kind, &self.confirm) {
            (MenuMove::Confirm, Some(confirm)) => confirm,
            _ => &self.tick,
        }
    }
}

/// Plays [`MenuSounds`] on [`MenuMoved`]: on one volume channel (so master and
/// its volume apply), one cue at a time (a new one cuts the old), none while the
/// channel is silent and none before the game's first frame.
///
/// The crate has no mute of its own: a master or channel volume of 0 is silent.
/// A game's own mute gates [`MenuSoundSystems`].
///
/// The cue plays in the frame after the move at the latest: [`MenuSoundSystems`]
/// is not ordered against the dialogs' or the screen's systems. The moves of the
/// frame in which the set first runs, which a gate on it may put off, are dropped.
pub struct MenuSoundPlugin {
    /// A channel declared with `SettingsPlugin::volume_channel`; one that was
    /// not follows master only.
    pub channel: String,
}

impl Default for MenuSoundPlugin {
    fn default() -> Self {
        Self::on_channel("effects")
    }
}

impl MenuSoundPlugin {
    pub fn on_channel(channel: impl Into<String>) -> Self {
        Self {
            channel: channel.into(),
        }
    }
}

/// The system that plays the cues, in `Update`. Gate it to silence them.
#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MenuSoundSystems;

impl Plugin for MenuSoundPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<MenuMoved>()
            .add_message::<WidgetMoved>()
            .insert_resource(CueChannel(self.channel.clone()))
            .add_systems(Update, play_menu_cue.in_set(MenuSoundSystems));
    }
}

#[derive(Resource)]
struct CueChannel(String);

/// The cue that is playing.
#[derive(Component)]
struct MenuCue;

/// Plays what the last move of the frame asks for, cutting the cue before it.
fn play_menu_cue(
    mut moved: MessageReader<MenuMoved>,
    sounds: Option<Res<MenuSounds>>,
    settings: Res<Settings>,
    channel: Res<CueChannel>,
    playing: Query<Entity, With<MenuCue>>,
    mut started: Local<bool>,
    mut commands: Commands,
) {
    // What was said before the game's first frame is not for the ear.
    if !std::mem::replace(&mut *started, true) {
        moved.clear();
        return;
    }
    let Some(MenuMoved { kind }) = moved.read().last().copied() else {
        return;
    };
    let Some(sounds) = sounds else {
        return;
    };
    if settings.gain(&channel.0) <= 0.0 {
        return;
    }
    for cue in &playing {
        commands.entity(cue).despawn();
    }
    // The settings plugin gives it its volume before it starts. `BaseVolume`
    // says the clip is played at its own level, as a game's audit of sounds
    // without a volume wants.
    commands.spawn((
        MenuCue,
        AudioPlayer::<AudioSource>(sounds.clip(kind).clone()),
        PlaybackSettings::DESPAWN,
        VolumeChannel(channel.0.clone()),
        BaseVolume::default(),
    ));
}

#[cfg(test)]
mod tests {
    use bevy::asset::AssetPlugin;

    use super::super::tests::{Scratch, app, plugin_for_test, send};
    use super::*;

    fn clip(app: &mut App, tag: u8) -> Handle<AudioSource> {
        let bytes = vec![tag].into();
        let mut sources = app.world_mut().resource_mut::<Assets<AudioSource>>();
        sources.add(AudioSource { bytes })
    }

    /// An app after its first frame with the plugin in, on a settings file of
    /// the test's own, and the two clips.
    fn sound_app_on(scratch: &Scratch, file: &str) -> (App, MenuSounds) {
        scratch.put(file);
        let mut app = app(plugin_for_test(scratch));
        app.add_plugins(AssetPlugin::default())
            .init_asset::<AudioSource>()
            .add_plugins(MenuSoundPlugin::on_channel("music"));
        let sounds = MenuSounds {
            tick: clip(&mut app, 1),
            confirm: Some(clip(&mut app, 2)),
        };
        app.insert_resource(sounds.clone());
        app.update();
        (app, sounds)
    }

    /// With music at 0.5 (and master at 1).
    fn sound_app(scratch: &Scratch) -> (App, MenuSounds) {
        sound_app_on(scratch, "volume.music = 0.5\n")
    }

    fn moved(kind: MenuMove) -> MenuMoved {
        MenuMoved { kind }
    }

    /// The cues, each with its clip, channel and starting volume.
    fn cues(app: &mut App) -> Vec<(Entity, Handle<AudioSource>, VolumeChannel, f32)> {
        let world = app.world_mut();
        let mut query = world.query_filtered::<(
            Entity,
            &AudioPlayer<AudioSource>,
            &VolumeChannel,
            &PlaybackSettings,
        ), With<MenuCue>>();
        query
            .iter(world)
            .map(|(cue, player, channel, playback)| {
                let volume = playback.volume.to_linear();
                (cue, player.0.clone(), channel.clone(), volume)
            })
            .collect()
    }

    #[test]
    fn a_move_plays_one_tick_on_the_channel_at_its_volume() {
        let scratch = Scratch::new("a_move_plays_one_tick_on_the_channel_at_its_volume");
        let (mut app, sounds) = sound_app(&scratch);
        for kind in [
            MenuMove::Step,
            MenuMove::Hover,
            MenuMove::Tab,
            MenuMove::Back,
        ] {
            send(&mut app, moved(kind));
            let [(_, clip, channel, volume)] = cues(&mut app).try_into().expect("one cue");
            assert_eq!(clip, sounds.tick, "{kind:?}");
            assert_eq!(channel, VolumeChannel("music".into()));
            assert_eq!(volume, 0.5);
            let cue = cues(&mut app)[0].0;
            let base = app.world().get::<BaseVolume>(cue);
            assert_eq!(base, Some(&BaseVolume::default()), "{kind:?} has a base");
        }
    }

    #[test]
    fn a_confirm_plays_its_own_clip_or_the_tick_when_there_is_none() {
        let scratch = Scratch::new("a_confirm_plays_its_own_clip_or_the_tick_when_there_is_none");
        let (mut app, sounds) = sound_app(&scratch);
        send(&mut app, moved(MenuMove::Confirm));
        assert_eq!(cues(&mut app)[0].1, sounds.confirm.clone().expect("a clip"));

        app.insert_resource(MenuSounds {
            confirm: None,
            ..sounds.clone()
        });
        send(&mut app, moved(MenuMove::Confirm));
        assert_eq!(cues(&mut app)[0].1, sounds.tick);
    }

    #[test]
    fn a_new_cue_cuts_the_old_and_one_frame_plays_one() {
        let scratch = Scratch::new("a_new_cue_cuts_the_old_and_one_frame_plays_one");
        let (mut app, sounds) = sound_app(&scratch);
        send(&mut app, moved(MenuMove::Step));
        let first = cues(&mut app)[0].0;
        send(&mut app, moved(MenuMove::Step));
        let now = cues(&mut app);
        assert_eq!(now.len(), 1);
        assert_ne!(now[0].0, first, "the old cue was cut");

        // Two moves in a frame: the last is heard.
        app.world_mut().write_message(moved(MenuMove::Step));
        send(&mut app, moved(MenuMove::Confirm));
        let now = cues(&mut app);
        assert_eq!(now.len(), 1);
        assert_eq!(now[0].1, sounds.confirm.expect("a clip"));
    }

    #[test]
    fn stock_menu_sound_ignores_the_new_message() {
        let scratch = Scratch::new("stock_menu_sound_ignores_the_new_message");
        let (mut app, sounds) = sound_app(&scratch);
        let widget = app.world_mut().spawn_empty().id();
        let confirm = WidgetMoved {
            widget,
            kind: MenuMove::Confirm,
        };
        send(&mut app, confirm);
        assert!(cues(&mut app).is_empty());
        app.world_mut().write_message(moved(MenuMove::Confirm));
        app.world_mut().write_message(moved(MenuMove::Step));
        send(&mut app, confirm);
        let played = cues(&mut app);
        assert_eq!(played.len(), 1);
        assert_eq!(played[0].1, sounds.tick);
    }

    #[test]
    fn menu_sounds_absent_plays_nothing() {
        let scratch = Scratch::new("menu_sounds_absent_plays_nothing");
        let mut app = unstarted(&scratch);
        app.update();
        send(&mut app, moved(MenuMove::Step));
        assert!(cues(&mut app).is_empty());

        let (mut muted, _) = sound_app_on(&scratch, "volume.music = 0\n");
        send(&mut muted, moved(MenuMove::Step));
        assert!(cues(&mut muted).is_empty());
    }

    #[test]
    fn a_silent_channel_plays_nothing_and_master_silences_it_too() {
        let files = [
            "volume.music = 0\n",
            "volume.master = 0\nvolume.music = 0.5\n",
        ];
        for file in files {
            let scratch = Scratch::new("a_silent_channel_plays_nothing");
            let (mut app, _) = sound_app_on(&scratch, file);
            send(&mut app, moved(MenuMove::Step));
            assert!(cues(&mut app).is_empty(), "{file}");
        }
    }

    /// The plugin in, no frame run since: its first is still to come.
    fn unstarted(scratch: &Scratch) -> App {
        let mut app = app(plugin_for_test(scratch));
        app.add_plugins(AssetPlugin::default())
            .init_asset::<AudioSource>()
            .add_plugins(MenuSoundPlugin::on_channel("music"));
        app
    }

    #[test]
    fn nothing_plays_before_the_first_frame() {
        let scratch = Scratch::new("nothing_plays_before_the_first_frame");
        let mut app = unstarted(&scratch);
        let tick = clip(&mut app, 1);
        app.insert_resource(MenuSounds {
            tick,
            confirm: None,
        });
        // Said before the plugin's first frame, then one move in the next.
        app.world_mut().write_message(moved(MenuMove::Step));
        app.update();
        assert!(cues(&mut app).is_empty());
        send(&mut app, moved(MenuMove::Step));
        assert_eq!(cues(&mut app).len(), 1);
    }

    #[test]
    fn without_clips_or_with_the_set_gated_nothing_plays() {
        let scratch = Scratch::new("without_clips_or_with_the_set_gated_nothing_plays");
        let mut app = unstarted(&scratch);
        app.update();
        send(&mut app, moved(MenuMove::Step));
        assert!(cues(&mut app).is_empty(), "no clips");

        let tick = clip(&mut app, 1);
        app.insert_resource(MenuSounds {
            tick,
            confirm: None,
        });
        app.configure_sets(Update, MenuSoundSystems.run_if(|| false));
        send(&mut app, moved(MenuMove::Step));
        assert!(cues(&mut app).is_empty(), "the game's mute");
    }
}
