//! The Bevy side of the save slots: save and load messages, the autosave and
//! the `--new` / `--continue` start.

use std::path::PathBuf;
use std::time::Duration;

use bevy::app::OnAppExitSystems;
use bevy::ecs::message::MessageCursor;
use bevy::prelude::*;

use crate::{SaveCodec, SaveStore, Slot, SlotEntry};

/// Save the game into this slot at the end of the frame.
#[derive(Message, Clone, Copy, PartialEq, Eq, Debug)]
pub struct SaveTo(pub Slot);

/// Load this slot; [`Loaded`] or [`LoadFailed`] follows in `PreUpdate`.
#[derive(Message, Clone, Copy, PartialEq, Eq, Debug)]
pub struct LoadFrom(pub Slot);

/// The slot has been written.
#[derive(Message, Clone, Copy, PartialEq, Eq, Debug)]
pub struct Saved(pub Slot);

/// The slot was not written; it keeps what it had.
#[derive(Message, Clone, PartialEq, Eq, Debug)]
pub struct SaveFailed {
    pub slot: Slot,
    pub error: String,
}

/// A slot's save, decoded, for the game to apply.
#[derive(Message, Clone, PartialEq, Debug)]
pub struct Loaded<T: Send + Sync + 'static> {
    pub slot: Slot,
    pub data: T,
}

/// The slot could not be read or decoded.
#[derive(Message, Clone, PartialEq, Eq, Debug)]
pub struct LoadFailed {
    pub slot: Slot,
    pub error: String,
}

/// Present: nothing is written, neither the autosave nor a slot the game
/// asks for, and no [`Saved`] or [`SaveFailed`] is sent. For playtest aids
/// whose artificial progress must never reach a save. Loading is untouched.
#[derive(Resource, Default)]
pub struct SavesOff;

/// Present: the timer stops and quitting writes no autosave, for a moment a
/// save cannot hold (the player dead, a cut scene). A [`SaveTo`] the game
/// sends is still written.
#[derive(Resource, Default)]
pub struct AutosaveHold;

/// The save files, for the game's menus.
#[derive(Resource)]
pub struct SaveSlots(Result<SaveStore, String>);

impl SaveSlots {
    /// The slots of `store`: what the plugin inserts, and what a test or a
    /// tool makes without it.
    pub fn new(store: SaveStore) -> Self {
        Self(Ok(store))
    }

    /// The slots that hold a file, newest first and unreadable ones last;
    /// none when the system has no save folder.
    pub fn list(&self) -> Vec<SlotEntry> {
        self.0.as_ref().map(SaveStore::list).unwrap_or_default()
    }

    /// Removes the slot's file.
    pub fn delete(&self, slot: Slot) -> Result<(), String> {
        let store = self.store()?;
        store.delete(slot).map_err(|error| error.to_string())
    }

    /// The newest slot whose save `codec` decodes: what `--continue` loads.
    /// For a game that continues on its own, before entering its in-game
    /// state, with [`StartChoice::Ask`].
    pub fn newest_loadable<T>(&self, codec: &impl SaveCodec<T>) -> Option<Slot> {
        self.list()
            .into_iter()
            .find(|entry| {
                let text = entry.text.as_deref();
                text.is_some_and(|text| codec.decode(text).is_ok())
            })
            .map(|entry| entry.slot)
    }

    fn store(&self) -> Result<&SaveStore, String> {
        self.0.as_ref().map_err(Clone::clone)
    }
}

/// How the game starts, from the command line. Also a resource, so the
/// game's menu knows whether to show itself.
#[derive(Resource, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum StartChoice {
    /// The game's menu asks.
    #[default]
    Ask,
    /// `--new`: a new game, no save loaded.
    New,
    /// `--continue`: the newest save that loads, or a new game without one.
    Continue,
}

/// Saves and loads the game's `T` in slots, written as text by `codec`.
///
/// Add after `DefaultPlugins`: `build` logs.
///
/// The quit autosave is asked for in `Last`'s `OnAppExitSystems`, after a
/// closed window's exit: it sees an `AppExit` sent in or before `Last`'s exit
/// systems.
pub struct SavePlugin<T, C, S> {
    pub game_id: String,
    /// How many slots the player saves into by hand, beside the autosave.
    pub player_slots: u8,
    pub codec: C,
    /// The game's progress, taken when a save is written. A plain function
    /// over the world; a game may run its own `SystemState` inside it.
    /// `None` declines (the world is not ready, say): nothing is written and
    /// neither [`Saved`] nor [`SaveFailed`] is sent. A declined autosave
    /// restarts the timer as a written one does.
    pub snapshot: fn(&mut World) -> Option<T>,
    /// How often the autosave is written while in `in_game`; never if `None`.
    pub autosave_every: Option<Duration>,
    /// The state the game is played in: the autosave timer runs and quitting
    /// autosaves only there, and `--continue` loads on entering it.
    pub in_game: S,
    pub start: StartChoice,
    /// The save folder itself: the files go straight into it, with no
    /// `saves/` inside. `None` is the default, `<data>/<game-id>/saves/`.
    pub dir: Option<PathBuf>,
}

impl<T, C, S> SavePlugin<T, C, S> {
    /// Six player slots, no timed autosave, the menu asks how to start.
    pub fn new(
        game_id: impl Into<String>,
        codec: C,
        snapshot: fn(&mut World) -> Option<T>,
        in_game: S,
    ) -> Self {
        Self {
            game_id: game_id.into(),
            player_slots: 6,
            codec,
            snapshot,
            autosave_every: None,
            in_game,
            start: StartChoice::Ask,
            dir: None,
        }
    }

    /// [`Self::new`], with `--new` and `--continue` (which wins when both are
    /// given) read from `args`.
    pub fn from_args(
        args: impl IntoIterator<Item = String>,
        game_id: impl Into<String>,
        codec: C,
        snapshot: fn(&mut World) -> Option<T>,
        in_game: S,
    ) -> Self {
        let args: Vec<String> = args.into_iter().collect();
        let has = |flag: &str| args.iter().any(|arg| arg == flag);
        let start = if has("--continue") {
            StartChoice::Continue
        } else if has("--new") {
            StartChoice::New
        } else {
            StartChoice::Ask
        };
        Self {
            start,
            ..Self::new(game_id, codec, snapshot, in_game)
        }
    }

    /// Keeps the save files in `dir` (for tests and the walker). `dir` is the
    /// save folder itself: the files go straight into it, with no `saves/`
    /// inside, unlike the default `<data>/<game-id>/saves/`.
    pub fn with_dir(mut self, dir: impl Into<PathBuf>) -> Self {
        self.dir = Some(dir.into());
        self
    }
}

impl<T, C, S> Plugin for SavePlugin<T, C, S>
where
    T: Send + Sync + 'static,
    C: SaveCodec<T> + Clone,
    S: States,
{
    fn build(&self, app: &mut App) {
        let store = match &self.dir {
            Some(dir) => Ok(SaveStore::new(dir, self.player_slots)),
            None => SaveStore::for_game(&self.game_id, self.player_slots),
        };
        let slots = match store {
            Ok(store) => SaveSlots::new(store),
            Err(error) => {
                warn!("Saves cannot be kept: {error}");
                SaveSlots(Err(error.to_string()))
            }
        };
        app.insert_resource(slots)
            .insert_resource(self.start)
            .insert_resource(Format {
                codec: self.codec.clone(),
                snapshot: self.snapshot,
            })
            .insert_resource(AutosaveClock {
                every: self.autosave_every,
                since: Duration::ZERO,
            })
            .add_message::<SaveTo>()
            .add_message::<LoadFrom>()
            .add_message::<Saved>()
            .add_message::<SaveFailed>()
            .add_message::<Loaded<T>>()
            .add_message::<LoadFailed>()
            .add_systems(PreUpdate, load::<T, C>)
            .add_systems(
                Last,
                (
                    request_autosave
                        .run_if(in_state(self.in_game.clone()))
                        .run_if(not(resource_exists::<AutosaveHold>)),
                    save::<T, C>,
                )
                    .chain()
                    // After `bevy_window` sends a closed window's `AppExit`.
                    .in_set(OnAppExitSystems),
            );
        if self.start == StartChoice::Continue {
            app.add_systems(OnEnter(self.in_game.clone()), continue_newest::<T, C>);
        }
    }
}

/// The game's codec and snapshot, for the systems.
#[derive(Resource)]
struct Format<T: Send + Sync + 'static, C: Send + Sync + 'static> {
    codec: C,
    snapshot: fn(&mut World) -> Option<T>,
}

/// The timed autosave: how often, and how long since the last.
#[derive(Resource)]
struct AutosaveClock {
    every: Option<Duration>,
    since: Duration,
}

/// Asks for the autosave when its time comes and when the game quits.
fn request_autosave(
    time: Res<Time>,
    mut exits: MessageReader<AppExit>,
    mut clock: ResMut<AutosaveClock>,
    mut saves: MessageWriter<SaveTo>,
) {
    clock.since += time.delta();
    let quitting = exits.read().count() > 0;
    let due = clock.every.is_some_and(|every| clock.since >= every);
    if quitting || due {
        clock.since = Duration::ZERO;
        saves.write(SaveTo(Slot::Autosave));
    }
}

/// Writes every slot asked for this frame from one snapshot. Exclusive,
/// since the snapshot takes the whole world. Any autosave, the timer's or
/// the game's own, restarts the timer.
fn save<T, C>(world: &mut World, mut requests: Local<MessageCursor<SaveTo>>)
where
    T: Send + Sync + 'static,
    C: SaveCodec<T>,
{
    let mut slots: Vec<Slot> = Vec::new();
    for SaveTo(slot) in requests.read(world.resource::<Messages<SaveTo>>()) {
        if !slots.contains(slot) {
            slots.push(*slot);
        }
    }
    if slots.is_empty() || world.contains_resource::<SavesOff>() {
        return;
    }
    if slots.contains(&Slot::Autosave) {
        world.resource_mut::<AutosaveClock>().since = Duration::ZERO;
    }
    let snapshot = world.resource::<Format<T, C>>().snapshot;
    let Some(data) = snapshot(world) else {
        debug!("The snapshot declined; nothing saved");
        return;
    };
    let text = world.resource::<Format<T, C>>().codec.encode(&data);
    for slot in slots {
        let written = text.clone().and_then(|text| {
            let store = world.resource::<SaveSlots>().store()?;
            store.write(slot, &text).map_err(|error| error.to_string())
        });
        match written {
            Ok(()) => {
                world.write_message(Saved(slot));
            }
            Err(error) => {
                warn!("Saving {slot:?} failed: {error}");
                world.write_message(SaveFailed { slot, error });
            }
        }
    }
}

/// Answers each `LoadFrom` with `Loaded` or `LoadFailed`, in `PreUpdate`
/// so the game sees the save the frame it asked.
fn load<T, C>(
    mut requests: MessageReader<LoadFrom>,
    slots: Res<SaveSlots>,
    format: Res<Format<T, C>>,
    mut loaded: MessageWriter<Loaded<T>>,
    mut failed: MessageWriter<LoadFailed>,
) where
    T: Send + Sync + 'static,
    C: SaveCodec<T>,
{
    for &LoadFrom(slot) in requests.read() {
        let data = slots
            .store()
            .and_then(|store| store.read(slot).map_err(|error| error.to_string()))
            .and_then(|text| format.codec.decode(&text));
        match data {
            Ok(data) => {
                loaded.write(Loaded { slot, data });
            }
            Err(error) => {
                warn!("Loading {slot:?} failed: {error}");
                failed.write(LoadFailed { slot, error });
            }
        }
    }
}

/// `--continue`: on first entering the game, loads the newest save that
/// decodes; without one the game starts new. Its `Loaded` arrives in the
/// next frame's `PreUpdate`.
fn continue_newest<T, C>(
    mut done: Local<bool>,
    slots: Res<SaveSlots>,
    format: Res<Format<T, C>>,
    mut loads: MessageWriter<LoadFrom>,
) where
    T: Send + Sync + 'static,
    C: SaveCodec<T>,
{
    if std::mem::replace(&mut *done, true) {
        return;
    }
    match slots.newest_loadable(&format.codec) {
        Some(slot) => {
            loads.write(LoadFrom(slot));
        }
        None if !slots.list().is_empty() => {
            warn!("--continue: no save can be read; starting a new game")
        }
        None => {}
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use std::fs;
    use std::time::UNIX_EPOCH;

    use bevy::state::app::StatesPlugin;
    use bevy::time::TimeUpdateStrategy;
    use serde::{Deserialize, Serialize};

    use super::*;
    use crate::RonCodec;

    #[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
    struct Progress {
        hours: u32,
    }

    /// The game's state the save holds.
    #[derive(Resource)]
    struct Clock(u32);

    /// Declines while the world has no clock.
    fn snapshot(world: &mut World) -> Option<Progress> {
        let hours = world.get_resource::<Clock>()?.0;
        Some(Progress { hours })
    }

    #[derive(States, Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
    enum Screen {
        #[default]
        Menu,
        Playing,
    }

    /// A folder of the test's own, removed when the test ends.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("gt-save-plugin-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            Self(dir)
        }

        fn plugin(&self) -> SavePlugin<Progress, RonCodec, Screen> {
            SavePlugin::from_args([], "test-game", RonCodec, snapshot, Screen::Playing)
                .with_dir(&self.0)
        }

        fn put(&self, slot: Slot, text: &str, modified_secs: u64) {
            fs::create_dir_all(&self.0).expect("made");
            let path = self.0.join(slot.file_name());
            fs::write(&path, text).expect("written");
            let modified = UNIX_EPOCH + Duration::from_secs(modified_secs);
            fs::File::options()
                .write(true)
                .open(path)
                .and_then(|file| file.set_modified(modified))
                .expect("dated");
        }

        fn progress(&self, slot: Slot) -> Option<Progress> {
            let text = fs::read_to_string(self.0.join(slot.file_name())).ok()?;
            Some(RonCodec.decode(&text).expect("a save"))
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn encoded(hours: u32) -> String {
        RonCodec.encode(&Progress { hours }).expect("written")
    }

    /// Every message the plugin sent, collected each frame.
    #[derive(Resource, Default)]
    struct Seen {
        saved: Vec<Slot>,
        save_failed: Vec<SaveFailed>,
        loaded: Vec<Loaded<Progress>>,
        load_failed: Vec<Slot>,
    }

    fn collect(
        mut seen: ResMut<Seen>,
        mut saved: MessageReader<Saved>,
        mut save_failed: MessageReader<SaveFailed>,
        mut loaded: MessageReader<Loaded<Progress>>,
        mut load_failed: MessageReader<LoadFailed>,
    ) {
        seen.saved.extend(saved.read().map(|message| message.0));
        seen.save_failed.extend(save_failed.read().cloned());
        seen.loaded.extend(loaded.read().cloned());
        seen.load_failed
            .extend(load_failed.read().map(|message| message.slot));
    }

    fn app<C: SaveCodec<Progress> + Clone>(
        plugin: SavePlugin<Progress, C, Screen>,
        screen: Screen,
    ) -> App {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, StatesPlugin))
            .insert_state(screen)
            .insert_resource(Clock(7))
            .init_resource::<Seen>()
            .add_systems(Update, collect)
            .add_plugins(plugin);
        app
    }

    fn run(app: &mut App, frames: usize) {
        for _ in 0..frames {
            app.update();
        }
    }

    fn seen(app: &App) -> &Seen {
        app.world().resource::<Seen>()
    }

    #[test]
    fn from_args_reads_new_and_continue() {
        let start = |args: &[&str]| {
            let args = args.iter().map(|arg| arg.to_string());
            SavePlugin::from_args(args, "test-game", RonCodec, snapshot, Screen::Playing).start
        };
        assert_eq!(start(&[]), StartChoice::Ask);
        assert_eq!(start(&["--vram", "6", "--new"]), StartChoice::New);
        assert_eq!(start(&["--continue"]), StartChoice::Continue);
        assert_eq!(start(&["--new", "--continue"]), StartChoice::Continue);
        let plugin = SavePlugin::from_args([], "test-game", RonCodec, snapshot, Screen::Playing);
        assert_eq!(plugin.player_slots, 6);
        assert_eq!(plugin.autosave_every, None);
    }

    #[test]
    fn save_to_writes_the_snapshot_and_reports_saved() {
        let scratch = Scratch::new("save-to");
        let mut app = app(scratch.plugin(), Screen::Playing);
        app.world_mut().write_message(SaveTo(Slot::Player(2)));
        run(&mut app, 2);
        assert_eq!(
            scratch.progress(Slot::Player(2)),
            Some(Progress { hours: 7 })
        );
        assert_eq!(scratch.progress(Slot::Autosave), None);
        assert_eq!(seen(&app).saved, [Slot::Player(2)]);
        assert_eq!(seen(&app).save_failed, []);
    }

    #[test]
    fn a_save_the_codec_cannot_write_sends_save_failed() {
        #[derive(Clone)]
        struct Unwritable;

        impl SaveCodec<Progress> for Unwritable {
            fn encode(&self, _value: &Progress) -> Result<String, String> {
                Err("no ink".into())
            }

            fn decode(&self, text: &str) -> Result<Progress, String> {
                RonCodec.decode(text)
            }
        }

        let scratch = Scratch::new("unwritable");
        let plugin = SavePlugin::from_args([], "test-game", Unwritable, snapshot, Screen::Playing)
            .with_dir(&scratch.0);
        let mut app = app(plugin, Screen::Playing);
        app.world_mut().write_message(SaveTo(Slot::Player(1)));
        run(&mut app, 2);
        assert!(!scratch.0.exists(), "nothing written");
        assert_eq!(
            seen(&app).save_failed,
            [SaveFailed {
                slot: Slot::Player(1),
                error: "no ink".into()
            }]
        );
        assert_eq!(seen(&app).saved, []);
    }

    #[test]
    fn a_blocked_slot_sends_save_failed() {
        let scratch = Scratch::new("blocked");
        // A folder where the slot's file should be.
        fs::create_dir_all(scratch.0.join(Slot::Player(1).file_name())).expect("made");
        let mut app = app(scratch.plugin(), Screen::Playing);
        app.world_mut().write_message(SaveTo(Slot::Player(1)));
        run(&mut app, 2);
        let failed = &seen(&app).save_failed;
        assert_eq!(failed.len(), 1, "{failed:?}");
        assert_eq!(failed[0].slot, Slot::Player(1));
    }

    #[test]
    fn load_from_sends_loaded_with_the_decoded_data() {
        let scratch = Scratch::new("load-from");
        scratch.put(Slot::Player(1), &encoded(42), 10);
        let mut app = app(scratch.plugin(), Screen::Playing);
        app.world_mut().write_message(LoadFrom(Slot::Player(1)));
        // One frame: the game sees the save the frame it asked.
        run(&mut app, 1);
        assert_eq!(
            seen(&app).loaded,
            [Loaded {
                slot: Slot::Player(1),
                data: Progress { hours: 42 }
            }]
        );
    }

    #[test]
    fn a_damaged_slot_sends_load_failed() {
        let scratch = Scratch::new("damaged");
        scratch.put(Slot::Player(3), "not a save", 10);
        let mut app = app(scratch.plugin(), Screen::Playing);
        app.world_mut().write_message(LoadFrom(Slot::Player(3)));
        app.world_mut().write_message(LoadFrom(Slot::Player(4)));
        run(&mut app, 2);
        assert_eq!(seen(&app).load_failed, [Slot::Player(3), Slot::Player(4)]);
        assert_eq!(seen(&app).loaded, []);
    }

    #[test]
    fn saves_off_writes_nothing() {
        let scratch = Scratch::new("saves-off");
        let mut app = app(scratch.plugin(), Screen::Playing);
        app.insert_resource(SavesOff);
        app.world_mut().write_message(SaveTo(Slot::Player(1)));
        app.world_mut().write_message(AppExit::Success);
        run(&mut app, 2);
        assert!(!scratch.0.exists(), "nothing written");
        assert_eq!(seen(&app).saved, []);
        assert_eq!(seen(&app).save_failed, []);
    }

    #[test]
    fn a_declined_snapshot_writes_nothing_and_sends_nothing() {
        let scratch = Scratch::new("declined");
        let mut app = app(scratch.plugin(), Screen::Playing);
        app.world_mut().remove_resource::<Clock>();
        app.world_mut().write_message(SaveTo(Slot::Autosave));
        app.world_mut().write_message(SaveTo(Slot::Player(1)));
        run(&mut app, 2);
        app.world_mut().write_message(AppExit::Success);
        run(&mut app, 2);
        assert!(!scratch.0.exists(), "nothing written");
        assert_eq!(seen(&app).saved, []);
        assert_eq!(seen(&app).save_failed, []);
    }

    #[test]
    fn a_declined_autosave_restarts_the_timer() {
        let scratch = Scratch::new("declined-timer");
        let plugin = SavePlugin {
            autosave_every: Some(Duration::from_secs(60)),
            ..scratch.plugin()
        };
        let mut app = app(plugin, Screen::Playing);
        app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs(40)));
        app.world_mut()
            .resource_mut::<Time<Virtual>>()
            .set_max_delta(Duration::from_secs(120));
        app.world_mut().remove_resource::<Clock>();
        // The first frame takes no time; the timer is due at 80 s.
        run(&mut app, 3);
        app.insert_resource(Clock(7));
        run(&mut app, 1);
        assert_eq!(scratch.progress(Slot::Autosave), None, "not asked again");
        run(&mut app, 1);
        assert_eq!(
            scratch.progress(Slot::Autosave),
            Some(Progress { hours: 7 })
        );
    }

    #[test]
    fn autosave_fires_after_the_interval_unless_held() {
        let scratch = Scratch::new("autosave");
        let plugin = SavePlugin {
            autosave_every: Some(Duration::from_secs(60)),
            ..scratch.plugin()
        };
        let mut app = app(plugin, Screen::Playing);
        app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs(61)));
        app.world_mut()
            .resource_mut::<Time<Virtual>>()
            .set_max_delta(Duration::from_secs(120));
        // The first frame takes no time.
        run(&mut app, 1);
        assert_eq!(scratch.progress(Slot::Autosave), None, "too early");

        app.insert_resource(AutosaveHold);
        run(&mut app, 1);
        assert_eq!(scratch.progress(Slot::Autosave), None, "held");

        app.world_mut().remove_resource::<AutosaveHold>();
        run(&mut app, 1);
        assert_eq!(
            scratch.progress(Slot::Autosave),
            Some(Progress { hours: 7 })
        );
        // `Saved` is sent in `Last`, so it is collected the next frame.
        run(&mut app, 1);
        assert_eq!(seen(&app).saved, [Slot::Autosave]);
    }

    #[test]
    fn app_exit_writes_the_autosave() {
        let scratch = Scratch::new("exit");
        let mut app = app(scratch.plugin(), Screen::Playing);
        app.world_mut().write_message(AppExit::Success);
        run(&mut app, 1);
        assert_eq!(
            scratch.progress(Slot::Autosave),
            Some(Progress { hours: 7 })
        );
    }

    /// Where a closed window sends `AppExit`: `Last`, before the exit systems.
    #[derive(SystemSet, Clone, PartialEq, Eq, Hash, Debug)]
    struct WindowClosed;

    #[test]
    fn an_exit_sent_in_lasts_exit_systems_writes_the_autosave() {
        let scratch = Scratch::new("window-close");
        let mut app = app(scratch.plugin(), Screen::Playing);
        app.configure_sets(Last, WindowClosed.before(bevy::app::OnAppExitSystems))
            .add_systems(
                Last,
                (|mut exits: MessageWriter<AppExit>| {
                    exits.write(AppExit::Success);
                })
                .in_set(WindowClosed),
            );
        // The app ends after this frame.
        run(&mut app, 1);
        assert_eq!(
            scratch.progress(Slot::Autosave),
            Some(Progress { hours: 7 })
        );
        run(&mut app, 1);
        assert!(seen(&app).saved.contains(&Slot::Autosave));
    }

    #[test]
    fn the_games_own_autosave_restarts_the_timer() {
        let scratch = Scratch::new("autosave-restart");
        let plugin = SavePlugin {
            autosave_every: Some(Duration::from_secs(60)),
            ..scratch.plugin()
        };
        let mut app = app(plugin, Screen::Playing);
        app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs(40)));
        app.world_mut()
            .resource_mut::<Time<Virtual>>()
            .set_max_delta(Duration::from_secs(120));
        // The first frame takes no time.
        run(&mut app, 1);
        app.world_mut().write_message(SaveTo(Slot::Autosave));
        run(&mut app, 1);
        assert_eq!(
            scratch.progress(Slot::Autosave),
            Some(Progress { hours: 7 })
        );
        // 80 s since the start, 40 s since the game's save: not due.
        app.insert_resource(Clock(8));
        run(&mut app, 1);
        assert_eq!(
            scratch.progress(Slot::Autosave),
            Some(Progress { hours: 7 })
        );
    }

    #[test]
    fn a_held_autosave_skips_quitting_but_not_the_games_own_save() {
        let scratch = Scratch::new("held");
        let mut app = app(scratch.plugin(), Screen::Playing);
        app.insert_resource(AutosaveHold);
        app.world_mut().write_message(AppExit::Success);
        run(&mut app, 2);
        assert_eq!(scratch.progress(Slot::Autosave), None);
        app.world_mut().write_message(SaveTo(Slot::Autosave));
        run(&mut app, 2);
        assert_eq!(seen(&app).saved, [Slot::Autosave]);
    }

    #[test]
    fn quitting_outside_the_game_state_writes_nothing() {
        let scratch = Scratch::new("menu-exit");
        let mut app = app(scratch.plugin(), Screen::Menu);
        app.world_mut().write_message(AppExit::Success);
        run(&mut app, 2);
        assert!(!scratch.0.exists(), "nothing written");
    }

    fn continuing(scratch: &Scratch) -> App {
        let args = ["--continue".to_string()];
        let plugin = SavePlugin::from_args(args, "test-game", RonCodec, snapshot, Screen::Playing)
            .with_dir(&scratch.0);
        app(plugin, Screen::Menu)
    }

    fn enter(app: &mut App, screen: Screen) {
        app.world_mut()
            .resource_mut::<NextState<Screen>>()
            .set(screen);
        run(app, 2);
    }

    #[test]
    fn continue_loads_the_newest_slot_on_entering_the_game_state() {
        let scratch = Scratch::new("continue");
        scratch.put(Slot::Player(1), &encoded(1), 10);
        scratch.put(Slot::Autosave, &encoded(2), 20);
        // The newest file, but it does not decode.
        scratch.put(Slot::Player(2), "not a save", 30);
        let mut app = continuing(&scratch);
        assert_eq!(
            *app.world().resource::<StartChoice>(),
            StartChoice::Continue
        );
        run(&mut app, 2);
        assert_eq!(seen(&app).loaded, [], "not before the game");

        enter(&mut app, Screen::Playing);
        let newest = Loaded {
            slot: Slot::Autosave,
            data: Progress { hours: 2 },
        };
        assert_eq!(seen(&app).loaded, std::slice::from_ref(&newest));

        // Only the first time: later games come from the game's menu.
        enter(&mut app, Screen::Menu);
        enter(&mut app, Screen::Playing);
        assert_eq!(seen(&app).loaded, [newest]);
        assert_eq!(seen(&app).load_failed, []);
    }

    #[test]
    fn continue_without_a_readable_save_starts_new() {
        let scratch = Scratch::new("continue-none");
        scratch.put(Slot::Autosave, "not a save", 10);
        let mut app = continuing(&scratch);
        enter(&mut app, Screen::Playing);
        assert_eq!(seen(&app).loaded, []);
        assert_eq!(seen(&app).load_failed, []);
    }

    #[test]
    fn save_slots_deletes_a_slot_in_the_plugins_folder() {
        let scratch = Scratch::new("delete");
        scratch.put(Slot::Player(1), &encoded(1), 10);
        scratch.put(Slot::Player(2), &encoded(2), 20);
        let app = app(scratch.plugin(), Screen::Menu);
        let slots = app.world().resource::<SaveSlots>();
        assert_eq!(slots.delete(Slot::Player(1)), Ok(()));
        let left: Vec<Slot> = slots.list().into_iter().map(|entry| entry.slot).collect();
        assert_eq!(left, [Slot::Player(2)]);
        assert!(slots.delete(Slot::Player(1)).is_err(), "already gone");
    }

    #[test]
    fn newest_loadable_skips_saves_that_do_not_decode() {
        let scratch = Scratch::new("newest");
        let app = app(scratch.plugin(), Screen::Menu);
        let slots = app.world().resource::<SaveSlots>();
        assert_eq!(slots.newest_loadable::<Progress>(&RonCodec), None);

        scratch.put(Slot::Player(1), &encoded(1), 10);
        scratch.put(Slot::Autosave, &encoded(2), 20);
        scratch.put(Slot::Player(2), "not a save", 30);
        assert_eq!(
            slots.newest_loadable::<Progress>(&RonCodec),
            Some(Slot::Autosave)
        );
    }

    #[test]
    fn new_reads_no_flags() {
        let plugin = SavePlugin::new("test-game", RonCodec, snapshot, Screen::Playing);
        assert_eq!(plugin.start, StartChoice::Ask);
        assert_eq!(plugin.game_id, "test-game");
        assert_eq!(plugin.player_slots, 6);
        assert_eq!(plugin.autosave_every, None);
        assert_eq!(plugin.dir, None);
    }

    #[test]
    fn save_slots_lists_the_files() {
        let scratch = Scratch::new("list");
        scratch.put(Slot::Player(1), &encoded(1), 10);
        let app = app(scratch.plugin(), Screen::Menu);
        let slots: Vec<Slot> = app
            .world()
            .resource::<SaveSlots>()
            .list()
            .into_iter()
            .map(|entry| entry.slot)
            .collect();
        assert_eq!(slots, [Slot::Player(1)]);
    }

    #[test]
    fn save_slots_from_a_dir_lists_its_files() {
        let scratch = Scratch::new("from-dir");
        scratch.put(Slot::Player(1), &encoded(1), 10);
        scratch.put(Slot::Autosave, &encoded(2), 20);
        let slots = SaveSlots::new(SaveStore::new(&scratch.0, 6));
        let listed: Vec<Slot> = slots.list().into_iter().map(|entry| entry.slot).collect();
        assert_eq!(listed, [Slot::Autosave, Slot::Player(1)]);
    }
}
