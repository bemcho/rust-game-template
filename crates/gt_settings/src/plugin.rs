//! The Bevy side: the plugin, the `Settings` and `Bindings` resources, the
//! messages, and the settings file, read in `build` and written on change.

mod actions;
mod audio;
#[cfg(feature = "screen")]
mod conditions;
#[cfg(feature = "screen")]
mod dialog;
mod display;
#[cfg(feature = "screen")]
mod fields;
#[cfg(feature = "screen")]
mod hover;
mod keys;
mod menu_sound;
#[cfg(feature = "screen")]
mod motion;
#[cfg(feature = "screen")]
mod pause;
#[cfg(feature = "screen")]
mod raised;
#[cfg(feature = "screen")]
mod row_scroll;
#[cfg(feature = "screen")]
mod screen;
#[cfg(feature = "screen")]
mod tooltip;

use std::hash::Hash;
use std::io;
use std::path::{Path, PathBuf};

use bevy::input::InputSystems;
use bevy::prelude::*;
use bevy::transform::TransformSystems;
use bevy::window::WindowResized;

use crate::args::flag_value;
use crate::bindings::{ActionDef, BindingTable, RebindError, Reservation};
use crate::dialog::MenuMove;
use crate::file;
use crate::folder::data_folder;
#[cfg(feature = "screen")]
use crate::menu::{GameRow, shown_value};
use crate::presets::{AUTO, CUSTOM, Declared, GameValueChange, Presets};
#[cfg(feature = "screen")]
use crate::values::is_file_value;
use crate::values::{Defaults, DisplaySettings, MASTER, Schema, Values, is_file_key};

use actions::read_actions;
pub use actions::{Actions, SettingsOpen, settings_closed};
pub use audio::{BaseVolume, ManualVolume, VolumeChannel};
use audio::{apply_volumes, set_pending_volumes};
#[cfg(feature = "screen")]
pub use conditions::RowConditions;
#[cfg(feature = "screen")]
pub use dialog::{
    DeletePlace, Dialog, DialogAnswer, DialogBack, DialogChosen, DialogCursor, DialogDefaults,
    DialogDelete, DialogHint, DialogPanel, DialogPlugin, DialogRowNode, DialogStyle, DialogSystems,
    DialogTitle, DialogViewport, TextLook,
};
use display::{
    HeldSize, WindowOutdated, apply_held_size, apply_keep_display, apply_set_display,
    apply_to_window, revert_display,
};
pub use display::{
    KeepDisplay, PendingDisplay, RevertDisplay, SetDisplay, display_choices, startup_window,
};
#[cfg(feature = "screen")]
pub use fields::{
    ListRow, ListRowPressed, ListRowSpec, ListRowToggled, TextFieldSpec, TextFieldSubmitted,
    clear_text_field, spawn_list_row, spawn_text_field, text_field_value,
};
#[cfg(feature = "screen")]
pub use hover::{HoverItem, HoverPlugin, HoverSystems, Hoverable};
pub use keys::{Binding, Capture, CaptureStart, capture_binding, display_name, menu_keys};
use keys::{binding_name, parse_binding};
pub use menu_sound::{MenuSoundPlugin, MenuSoundSystems, MenuSounds};
#[cfg(feature = "screen")]
pub use motion::Motion;
#[cfg(feature = "screen")]
pub use pause::{
    PauseAction, PauseMenu, PauseMenuAction, PauseMenuPlugin, PausePage, PauseStyles, PauseSystems,
    PauseTexts,
};
#[cfg(feature = "screen")]
pub use raised::{Raised, SelectionLook};
#[cfg(feature = "screen")]
pub use screen::{ScreenStyle, ScreenTexts};
#[cfg(feature = "screen")]
pub use tooltip::{
    RowHelps, TOOLTIP_Z, Tooltip, TooltipKeepsClear, TooltipPlugin, TooltipSelection,
    TooltipsEnabled, rows_without_help,
};

/// `key = value` pairs of the file.
type Entries = Vec<(String, String)>;

const MASTER_LABEL: &str = "Master";
/// The settings file in the game's data folder.
const FILE_NAME: &str = "settings.txt";
/// The agent playtest's quit key: never an action's.
const RESERVED: [Binding; 1] = [Binding::Key(KeyCode::F12)];

/// The player's motion preference and a game or platform accessibility override.
#[derive(Resource, Default)]
pub struct ReduceMotion {
    pub setting: bool,
    pub forced: bool,
}

impl ReduceMotion {
    pub fn on(&self) -> bool {
        self.setting || self.forced
    }
}

/// Apply and persist a new player motion preference.
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct SetReduceMotion(pub bool);

/// Set a volume channel (`"master"` included), from 0 to 1.
#[derive(Message, Clone, Debug, PartialEq)]
pub struct SetVolume {
    pub channel: String,
    pub value: f32,
}

/// Choose a graphics preset by its index, where 0 is Auto.
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct SetPreset(pub usize);

/// Store one of the game's own values, written as `game.<key>`. A key with
/// `=`, `#` or a space, or a value with `#` or a line break, is refused.
#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct SetGameValue {
    pub key: String,
    pub value: String,
}

/// A Settings tab whose contents the game supplies.
#[cfg(feature = "screen")]
pub struct GameTab {
    /// Unique identifier copied to the corresponding [`GameTabArea`].
    pub key: String,
    /// Text on the tab button.
    pub label: String,
}

/// Game-filled tabs in registration order, added by [`SettingsPlugin`].
#[cfg(feature = "screen")]
#[derive(Resource, Default)]
pub struct GameTabs(Vec<GameTab>);

#[cfg(feature = "screen")]
impl GameTabs {
    /// Append a tab after the built-in tabs the next time Settings opens.
    ///
    /// # Errors
    /// Rejects duplicate or empty keys, keys containing whitespace, `=` or
    /// `#`, and labels containing no visible text.
    pub fn register_game_tab(&mut self, tab: GameTab) -> Result<(), String> {
        let key = &tab.key;
        if !is_file_key(key) {
            return Err(format!(
                "game tab key {key:?} must be nonempty and contain no `=`, `#` or whitespace"
            ));
        }
        if self.0.iter().any(|known| known.key == *key) {
            return Err(format!("game tab {key:?} is already registered"));
        }
        if tab.label.trim().is_empty() {
            return Err(format!("game tab {key:?} needs a label"));
        }
        self.0.push(tab);
        Ok(())
    }
}

/// A column for game-owned children, created once per tab when Settings opens.
/// Only the selected tab is visible. Children survive redraws and are removed
/// with the screen. The game manages focus and input inside the column.
#[cfg(feature = "screen")]
#[derive(Component)]
pub struct GameTabArea {
    /// The registered [`GameTab::key`].
    pub key: String,
}

/// The game's Settings rows, in registration order. Added by [`SettingsPlugin`].
/// Keys are unique across both kinds, and a row is saved as `game.<key>`.
#[cfg(feature = "screen")]
#[derive(Resource, Default)]
pub struct GameRows {
    /// The rows of the Game tab.
    game: Vec<GameRow>,
    /// The rows under Preset on the Graphics tab.
    graphics: Vec<GameRow>,
}

#[cfg(feature = "screen")]
impl GameRows {
    /// Add a row to the Game tab before opening Settings, typically in a
    /// startup system.
    ///
    /// A row needs a unique settings-file key, nonblank labels, and at least
    /// one choice. The choice values must be unique and survive saving and
    /// loading unchanged. The default must be one of those values.
    pub fn register_game_row(&mut self, row: GameRow) -> Result<(), String> {
        self.check(&row)?;
        self.game.push(row);
        Ok(())
    }

    /// [`Self::register_game_row`] for a row on the Graphics tab, under Preset.
    ///
    /// # Errors
    /// The same as for a Game tab row.
    pub fn register_graphics_row(&mut self, row: GameRow) -> Result<(), String> {
        self.check(&row)?;
        self.graphics.push(row);
        Ok(())
    }

    fn row(&self, key: &str) -> Option<&GameRow> {
        let mut rows = self.game.iter().chain(&self.graphics);
        rows.find(|row| row.key == key)
    }

    fn check(&self, row: &GameRow) -> Result<(), String> {
        let key = &row.key;
        if !is_file_key(key) {
            return Err(format!(
                "game settings key {key:?} must be nonempty and contain no `=`, `#` or whitespace"
            ));
        }
        if self.row(key).is_some() {
            return Err(format!("game settings row {key:?} is already registered"));
        }
        if row.label.trim().is_empty() || row.choices.is_empty() {
            return Err(format!(
                "game settings row {key:?} needs a label and choices"
            ));
        }
        let mut values = std::collections::HashSet::new();
        for choice in &row.choices {
            let value = choice.value.as_str();
            if choice.label.trim().is_empty() {
                return Err(format!(
                    "game settings row {key:?} has a choice without a label"
                ));
            }
            if !is_file_value(value) {
                return Err(format!(
                    "game settings row {key:?} choice {value:?} must not contain `#` or a newline"
                ));
            }
            if value.trim() != value {
                return Err(format!(
                    "game settings row {key:?} choice {value:?} must not have surrounding whitespace"
                ));
            }
            if !values.insert(value) {
                return Err(format!(
                    "game settings row {key:?} repeats choice {value:?}"
                ));
            }
        }
        if !values.contains(row.default.as_str()) {
            return Err(format!(
                "game settings row {key:?} has an unknown default {:?}",
                row.default
            ));
        }
        Ok(())
    }
}

/// The graphics preset now in use. Also sent once at startup.
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct PresetChanged(pub usize);

/// A change was applied (and the file written, if it can be).
#[derive(Message, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SettingsChanged;

/// Bind `binding` to `action`. A unique conflicting holder takes `action`'s old
/// binding if the swap is valid. A reserved or unnamed binding, or a swap
/// that would violate a reservation or any conflict scope, is refused.
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rebind<A> {
    pub action: A,
    pub binding: Binding,
}

/// Give one action its default binding again, swapping as [`Rebind`] does, or
/// all of them (`None`). An invalid single-action swap is refused; resetting
/// all always succeeds.
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct ResetBindings<A>(pub Option<A>);

/// The screen's staged edits when they cannot be replayed as single rebinds.
#[derive(Message)]
struct ApplyBindings<A>(Vec<(A, Binding)>);

/// A [`Rebind`] or a staged binding change was applied.
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rebound<A> {
    pub action: A,
    /// The action that took `action`'s old binding in a single swap.
    /// An atomic staged change reports each changed action without a swap partner.
    pub swapped_with: Option<A>,
}

/// Open the settings screen. The built-in one opens on it; with
/// [`SettingsPlugin::no_screen`], or without the `screen` feature, nothing
/// built in does, and a game's own screen can listen for it.
#[derive(Message, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OpenSettings;

/// The settings screen closed: sent by the built-in one, and by a game's own
/// screen if it likes.
#[derive(Message, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SettingsClosed;

/// The focus moved in a menu: the settings screen's rows and tabs, and a
/// dialog's rows and answers. Written only when the choice changed.
/// Nothing here plays: the game gives each [`MenuMove`] its cue.
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct MenuMoved {
    pub kind: MenuMove,
}

/// One accepted action or pointer entry of a widget. Pause and the Settings
/// screen it opens accept fresh input immediately. Other menus start sending
/// these on the following frame. The template plays no cue for this message.
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct WidgetMoved {
    /// The hovered node for `Hover`, or the menu root for other moves.
    pub widget: Entity,
    pub kind: MenuMove,
}

/// The widget move writers in `Update`. Read [`WidgetMoved`] in a system
/// ordered `.after(WidgetSystems::Moved)` to receive this frame's moves.
#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum WidgetSystems {
    Moved,
}

/// In `PreUpdate`: `Apply` after Bevy's input, then `Actions`.
#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SettingsSystems {
    /// The messages are applied, to the window too, and the file written.
    Apply,
    /// The actions are read from the input.
    Actions,
}

/// The current settings. Read them at any time; change them with the
/// messages, so that one place applies them and writes the file.
#[derive(Resource)]
pub struct Settings {
    pub(crate) values: Values,
    /// Name and label of each volume channel, master first.
    channels: Vec<(String, String)>,
    /// The graphics preset labels, `Auto` first.
    presets: Vec<String>,
    /// The row values the presets carry.
    preset_values: Presets,
}

impl Settings {
    /// What the window shows, kept or not (see [`PendingDisplay`]).
    pub fn display(&self) -> DisplaySettings {
        self.values.display
    }

    /// The channel's own volume, if there is such a channel.
    pub fn volume(&self, channel: &str) -> Option<f32> {
        self.values.volume(channel)
    }

    /// How loud a sound on this channel plays: master times the channel. An
    /// unknown channel plays at master.
    pub fn gain(&self, channel: &str) -> f32 {
        self.values.gain(channel)
    }

    /// The graphics preset's index, where 0 is Auto.
    pub fn preset(&self) -> usize {
        self.values.preset
    }

    pub fn preset_labels(&self) -> &[String] {
        &self.presets
    }

    /// Each volume channel's name and label, master first.
    pub fn channels(&self) -> &[(String, String)] {
        &self.channels
    }

    /// The game value `game.<key>`: what the preset holds it at if the preset
    /// governs it (see [`SettingsPlugin::graphics_preset_values`]), else the
    /// stored value.
    pub fn game_value(&self, key: &str) -> Option<&str> {
        let held = self.preset_values.value(self.values.preset, key);
        held.or_else(|| self.values.game_value(key))
    }
}

/// Which binding each of the game's actions has.
#[derive(Resource)]
pub struct Bindings<A: Send + Sync + 'static> {
    pub(crate) table: BindingTable<A, Binding>,
}

/// An action as the screen lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BoundAction<A> {
    pub action: A,
    /// The name in the settings file.
    pub name: String,
    pub label: String,
    pub group: String,
    pub binding: Binding,
    pub default: Binding,
}

impl<A: Copy + Eq + Send + Sync + 'static> Bindings<A> {
    /// Panics on an action the game never declared.
    pub fn binding(&self, action: A) -> Binding {
        self.table
            .binding(action)
            .expect("gt_settings: an action that was never declared has no binding")
    }

    /// Every action with its binding, in declaration order.
    pub fn iter(&self) -> impl Iterator<Item = BoundAction<A>> + '_ {
        self.table.bound().map(|(def, binding)| BoundAction {
            action: def.action,
            name: def.name.clone(),
            label: def.label.clone(),
            group: def.group.clone(),
            binding,
            default: def.default,
        })
    }

    /// The `keys.*` entries to write, one per action in declaration order.
    /// (`build` and `Rebind` take no binding without a name.)
    fn entries(&self) -> impl Iterator<Item = (String, String)> + '_ {
        self.table
            .bound()
            .filter_map(|(def, binding)| Some((def.name.clone(), binding_name(binding)?)))
    }
}

/// Where the settings are written, and what the writing needs besides the
/// values.
#[derive(Resource)]
pub(crate) struct SettingsFile {
    /// The file, or why there is none (nothing is written then).
    pub path: Result<PathBuf, String>,
    pub schema: Schema,
    /// Stored `keys.*` entries that name no declared action, written back as
    /// they were.
    pub unknown_keys: Entries,
}

/// Set when a change is applied; the file is written once at the end of
/// `SettingsSystems::Apply`.
#[derive(Resource, Default)]
pub(crate) struct Dirty(pub bool);

/// Player settings kept in a settings file: display, volumes, the graphics
/// preset, the game's own values and the bindings of the game's actions `A`
/// (use `()` for a game without any).
///
/// The file is `settings.txt` in the game's data folder, or the one
/// `--settings FILE` or [`Self::file`] names.
///
/// It owns the volume of every sound without [`ManualVolume`]:
/// `PlaybackSettings::volume` and `GlobalVolume` are replaced by
/// [`BaseVolume`] times master times the sound's [`VolumeChannel`].
///
/// With the `screen` feature (on by default) it opens a settings screen on
/// [`OpenSettings`]; see `screen` and [`Self::no_screen`].
pub struct SettingsPlugin<A> {
    game_id: String,
    file: Option<PathBuf>,
    actions: Vec<ActionDef<A, Binding>>,
    /// The game's own reserved bindings, besides the crate's.
    reserved: Vec<Reservation<A, Binding>>,
    /// Name and label of each volume channel besides master.
    channels: Vec<(String, String)>,
    /// The game's preset labels; the crate puts `Auto` first.
    presets: Vec<String>,
    /// The row values declared for presets, in call order.
    preset_values: Vec<Declared>,
    defaults: Defaults,
    /// The built-in screen's style, or `None` for no screen.
    #[cfg(feature = "screen")]
    screen: Option<ScreenStyle>,
    #[cfg(feature = "screen")]
    reduce_motion_row: bool,
}

impl<A> SettingsPlugin<A> {
    /// No actions, only the master volume, no presets but Auto.
    pub fn new(game_id: impl Into<String>) -> Self {
        Self {
            game_id: game_id.into(),
            file: None,
            actions: Vec::new(),
            reserved: Vec::new(),
            channels: Vec::new(),
            presets: Vec::new(),
            preset_values: Vec::new(),
            defaults: Defaults::default(),
            #[cfg(feature = "screen")]
            screen: Some(ScreenStyle::default()),
            #[cfg(feature = "screen")]
            reduce_motion_row: false,
        }
    }

    /// [`Self::new`], with the file `--settings FILE` names, if `args` has it.
    pub fn from_args(args: impl IntoIterator<Item = String>, game_id: impl Into<String>) -> Self {
        let args: Vec<String> = args.into_iter().collect();
        let plugin = Self::new(game_id);
        match flag_value(&args, "--settings") {
            Some(path) => plugin.file(path),
            None => plugin,
        }
    }

    /// Keeps the settings in this file instead of the data folder's.
    pub fn file(mut self, path: impl Into<PathBuf>) -> Self {
        self.file = Some(path.into());
        self
    }

    /// Keys no action may have, besides F12: the ones the game's menus read
    /// as they are. The screen refuses them, a stored one is dropped with a
    /// warning, and a declared default among them panics in `build`. Calls add
    /// up.
    pub fn reserve(mut self, keys: &[Binding]) -> Self {
        self.reserved
            .extend(keys.iter().copied().map(Reservation::all));
        self
    }

    /// Reserves a key for everyone except the given actions. Calls add up:
    /// an action must be exempt from every reservation of the key, including
    /// `reserve` and the crate's unconditional F12 reservation.
    pub fn reserve_except(mut self, key: Binding, actions: &[A]) -> Self
    where
        A: Clone,
    {
        self.reserved.push(Reservation {
            key,
            except: actions.to_vec(),
        });
        self
    }

    /// An action in the unnamed group. `name` is its key in the file; it is
    /// also its label until [`Self::label`] gives another.
    pub fn action(self, name: &str, action: A, binding: Binding) -> Self {
        self.action_in("", name, action, binding)
    }

    /// An action under the screen heading `group`, also its first conflict scope.
    pub fn action_in(mut self, group: &str, name: &str, action: A, binding: Binding) -> Self {
        self.actions.push(ActionDef {
            action,
            name: name.into(),
            label: name.into(),
            group: group.into(),
            extra_scopes: Vec::new(),
            default: binding,
        });
        self
    }

    /// Adds conflict scopes to the already declared action named `name`,
    /// without changing its screen heading. Two actions clash if they share
    /// any scope, including their display group. Calls add up.
    pub fn also_conflicts_with(mut self, name: &str, scopes: &[&str]) -> Self {
        let def = self.actions.iter_mut().find(|def| def.name == name);
        let def = def.unwrap_or_else(|| {
            panic!("gt_settings: no action named {name:?} to add conflict scopes to")
        });
        def.extra_scopes
            .extend(scopes.iter().map(|&scope| scope.to_owned()));
        self
    }

    /// The text the screen shows for the action named `name`.
    pub fn label(mut self, name: &str, text: &str) -> Self {
        let def = self.actions.iter_mut().find(|def| def.name == name);
        let def = def.unwrap_or_else(|| panic!("gt_settings: no action named {name:?} to label"));
        def.label = text.into();
        self
    }

    /// A volume channel besides master, which is always there.
    pub fn volume_channel(mut self, name: &str, label: &str) -> Self {
        assert!(
            name != MASTER,
            "gt_settings: the master volume channel is always there; do not declare it"
        );
        assert!(
            self.channels.iter().all(|(known, _)| known != name),
            "gt_settings: volume channel {name:?} declared twice"
        );
        self.channels.push((name.into(), label.into()));
        self
    }

    /// The graphics preset labels, after `Auto`, which the crate puts first.
    pub fn graphics_presets(mut self, labels: &[&str]) -> Self {
        self.presets = labels.iter().map(|&label| label.into()).collect();
        self
    }

    /// The row values the preset `label` carries (`Auto` too): row keys without
    /// `game.`, and the values to store. Call it once for each preset.
    ///
    /// A preset governs the keys it lists: [`Settings::game_value`] returns its
    /// value, whatever is stored. Changing one of them to another value takes
    /// over what the preset holds and moves to a `Custom` preset, which stands
    /// after the game's once any preset has values.
    ///
    /// `build` panics on an unknown label, values for `Custom`, a game preset
    /// named `Custom`, a label or key given twice, and a key or value one line
    /// of the file cannot hold.
    pub fn graphics_preset_values(mut self, label: &str, values: &[(&str, &str)]) -> Self {
        let values = values
            .iter()
            .map(|&(key, value)| (key.into(), value.into()))
            .collect();
        self.preset_values.push((label.into(), values));
        self
    }

    pub fn defaults(mut self, defaults: Defaults) -> Self {
        self.defaults = defaults;
        self
    }

    /// Include a Reduce motion value on the built-in screen's Display tab.
    #[cfg(feature = "screen")]
    pub fn reduce_motion_row(mut self, on: bool) -> Self {
        self.reduce_motion_row = on;
        self
    }

    /// The built-in settings screen, in this style. It is on by default, in
    /// [`ScreenStyle::default`].
    #[cfg(feature = "screen")]
    pub fn screen(mut self, style: ScreenStyle) -> Self {
        self.screen = Some(style);
        self
    }

    /// No built-in settings screen: the game draws its own, or none.
    #[cfg(feature = "screen")]
    pub fn no_screen(mut self) -> Self {
        self.screen = None;
        self
    }

    /// No built-in settings screen; without the `screen` feature there is none
    /// anyway.
    #[cfg(not(feature = "screen"))]
    pub fn no_screen(self) -> Self {
        self
    }
}

/// What `build` reads: the resources, and a warning for each thing it could
/// not take.
struct Loaded<A: Send + Sync + 'static> {
    settings: Settings,
    bindings: Bindings<A>,
    file: SettingsFile,
    warnings: Vec<String>,
}

impl<A: Copy + Eq + Send + Sync + 'static> SettingsPlugin<A> {
    /// Panics on what the game declared wrongly.
    fn load(&self) -> Loaded<A> {
        self.load_from(self.path())
    }

    /// [`Self::load`] from this file, or with why there is none.
    fn load_from(&self, path: Result<PathBuf, String>) -> Loaded<A> {
        self.check_names();
        let reserved = RESERVED
            .iter()
            .copied()
            .map(Reservation::all)
            .chain(self.reserved.iter().cloned())
            .collect();
        let mut table = BindingTable::new(self.actions.clone(), reserved)
            .unwrap_or_else(|error| panic!("gt_settings: {error}"));
        let (labels, preset_values) = self.presets();
        let schema = self.schema(labels);
        let mut warnings = Vec::new();
        let text = match &path {
            Ok(path) => read_text(path, &mut warnings),
            Err(error) => {
                warnings.push(format!("Settings cannot be kept: {error}"));
                String::new()
            }
        };
        let (entries, parse_warnings) = file::parse(&text);
        let (mut values, value_warnings) = Values::from_entries(entries, &schema);
        warnings.extend(parse_warnings.into_iter().chain(value_warnings));
        let (stored, unknown_keys) =
            self.split_keys(std::mem::take(&mut values.keys), &mut warnings);
        warnings.extend(table.load(&stored));

        let master = (MASTER.to_owned(), MASTER_LABEL.to_owned());
        Loaded {
            settings: Settings {
                values,
                channels: std::iter::once(master)
                    .chain(self.channels.iter().cloned())
                    .collect(),
                presets: schema.presets.clone(),
                preset_values,
            },
            bindings: Bindings { table },
            file: SettingsFile {
                path,
                schema,
                unknown_keys,
            },
            warnings,
        }
    }

    /// Panics on a name or a default binding the file could not hold: the
    /// player's choice would be lost on the next start.
    fn check_names(&self) {
        let check = |what: &str, name: &str| {
            assert!(
                is_file_key(name),
                "gt_settings: {what} name {name:?} is empty or holds `=`, `#` or a space"
            );
        };
        for def in &self.actions {
            check("action", &def.name);
            assert!(
                binding_name(def.default).is_some(),
                "gt_settings: action {} defaults to {}, which has no name in the file",
                def.name,
                display_name(def.default)
            );
        }
        for (name, _) in &self.channels {
            check("volume channel", name);
        }
    }

    /// The preset labels to choose from and the values they carry. Panics on
    /// values declared wrongly.
    fn presets(&self) -> (Vec<String>, Presets) {
        let mut labels: Vec<String> = std::iter::once(AUTO.to_owned())
            .chain(self.presets.iter().cloned())
            .collect();
        let preset_values = Presets::new(&labels, &self.preset_values)
            .unwrap_or_else(|error| panic!("gt_settings: {error}"));
        if preset_values.custom().is_some() {
            labels.push(CUSTOM.to_owned());
        }
        (labels, preset_values)
    }

    /// Panics on a default preset that is not one.
    fn schema(&self, presets: Vec<String>) -> Schema {
        let mut defaults = self.defaults;
        assert!(
            defaults.preset < presets.len(),
            "gt_settings: the default preset {} is not one of the {} presets (Auto included)",
            defaults.preset,
            presets.len()
        );
        defaults.master_volume = defaults.master_volume.clamp(0.0, 1.0);
        Schema {
            channels: self.channels.iter().map(|(name, _)| name.clone()).collect(),
            presets,
            defaults,
        }
    }

    fn path(&self) -> Result<PathBuf, String> {
        match &self.file {
            Some(path) => Ok(path.clone()),
            None => data_folder(&self.game_id)
                .map(|folder| folder.join(FILE_NAME))
                .map_err(|error| error.to_string()),
        }
    }

    /// The stored bindings of declared actions, and the entries that name no
    /// declared action, kept as they are. A text that is no binding warns and
    /// counts as not in the file.
    fn split_keys(
        &self,
        keys: Entries,
        warnings: &mut Vec<String>,
    ) -> (Vec<(String, Binding)>, Entries) {
        let mut stored = Vec::new();
        let mut unknown = Vec::new();
        for (name, text) in keys {
            if !self.actions.iter().any(|def| def.name == name) {
                unknown.push((name, text));
            } else if let Some(binding) = parse_binding(&text) {
                stored.push((name, binding));
            } else {
                warnings.push(format!(
                    "settings: keys.{name} = {text}: not a key name; ignored"
                ));
            }
        }
        (stored, unknown)
    }
}

/// The file's text; none if it is missing or cannot be read.
fn read_text(path: &Path, warnings: &mut Vec<String>) -> String {
    match file::read(path) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => String::new(),
        Err(error) => {
            warnings.push(format!("Settings cannot be read: {error}"));
            String::new()
        }
    }
}

impl<A: Copy + Eq + Hash + Send + Sync + 'static> Plugin for SettingsPlugin<A> {
    fn build(&self, app: &mut App) {
        let loaded = self.load();
        for warning in &loaded.warnings {
            warn!("{warning}");
        }
        app.init_resource::<ReduceMotion>();
        app.world_mut().resource_mut::<ReduceMotion>().setting =
            loaded.settings.values.reduce_motion.unwrap_or(false);
        app.insert_resource(loaded.settings)
            .insert_resource(loaded.bindings)
            .insert_resource(loaded.file)
            .init_resource::<Dirty>()
            .init_resource::<WindowOutdated>()
            .init_resource::<HeldSize>()
            .add_message::<SetDisplay>()
            .add_message::<KeepDisplay>()
            .add_message::<RevertDisplay>()
            // Also Bevy's window plugin's to add.
            .add_message::<WindowResized>()
            .add_message::<SetVolume>()
            .add_message::<SetReduceMotion>()
            .add_message::<SetPreset>()
            .add_message::<SetGameValue>()
            .add_message::<PresetChanged>()
            .add_message::<SettingsChanged>()
            .add_message::<Rebind<A>>()
            .add_message::<ApplyBindings<A>>()
            .add_message::<ResetBindings<A>>()
            .add_message::<Rebound<A>>()
            .add_message::<OpenSettings>()
            .add_message::<SettingsClosed>()
            .add_message::<MenuMoved>()
            .add_message::<WidgetMoved>()
            .init_resource::<Actions<A>>()
            .configure_sets(
                PreUpdate,
                (
                    SettingsSystems::Apply.after(InputSystems),
                    SettingsSystems::Actions.after(SettingsSystems::Apply),
                ),
            )
            .add_systems(Startup, announce_preset)
            // Bevy creates the sinks in `PostUpdate`, in a private set that runs
            // after transform propagation: a waiting sound is given its volume
            // before that, so that it starts at it.
            .add_systems(
                PostUpdate,
                set_pending_volumes.before(TransformSystems::Propagate),
            )
            // `Last` is after the sinks: live changes, and sinks the game
            // inserts itself.
            .add_systems(Last, apply_volumes)
            .add_systems(
                PreUpdate,
                (
                    (
                        apply_volume,
                        apply_reduce_motion,
                        // In this order: a value that arrives with a preset is
                        // a change under that preset.
                        (apply_preset, apply_game_value).chain(),
                        // In this order, so "reset all, then bind" works in one frame.
                        (apply_reset_bindings::<A>, apply_rebind::<A>).chain(),
                        // In this order, so "set, then keep" works in one frame,
                        // and a late Keep still beats the countdown.
                        (
                            apply_set_display,
                            apply_keep_display,
                            revert_display,
                            apply_held_size,
                            apply_to_window,
                        )
                            .chain(),
                    ),
                    write_settings::<A>,
                )
                    .chain()
                    .in_set(SettingsSystems::Apply),
            )
            .add_systems(
                PreUpdate,
                read_actions::<A>.in_set(SettingsSystems::Actions),
            );
        #[cfg(feature = "screen")]
        {
            app.init_resource::<GameRows>()
                .init_resource::<GameTabs>()
                .init_resource::<RowHelps>()
                .init_resource::<RowConditions>();
            if let Some(style) = &self.screen {
                // Headless settings users can run without UI, picking or focus.
                if app.is_plugin_added::<bevy::ui::UiPlugin>()
                    && app.is_plugin_added::<bevy::picking::InteractionPlugin>()
                    && !app.is_plugin_added::<bevy::ui_widgets::TextInputPlugin>()
                {
                    app.init_resource::<bevy::input_focus::InputFocus>()
                        .add_plugins(bevy::ui_widgets::TextInputPlugin);
                }
                app.add_message::<TextFieldSubmitted>()
                    .add_message::<ListRowToggled>()
                    .add_message::<ListRowPressed>();
                fields::add(app);
                screen::add::<A>(app, style.clone(), self.reduce_motion_row);
            }
        }
    }
}

/// So the game sets up the stored preset the same way as a changed one.
fn announce_preset(settings: Res<Settings>, mut changed: MessageWriter<PresetChanged>) {
    changed.write(PresetChanged(settings.preset()));
}

fn apply_reduce_motion(
    mut requests: MessageReader<SetReduceMotion>,
    mut settings: ResMut<Settings>,
    mut motion: ResMut<ReduceMotion>,
    mut dirty: ResMut<Dirty>,
) {
    for &SetReduceMotion(value) in requests.read() {
        if settings.values.reduce_motion != Some(value) {
            settings.values.reduce_motion = Some(value);
            motion.setting = value;
            dirty.0 = true;
        }
    }
}

fn apply_volume(
    mut requests: MessageReader<SetVolume>,
    mut settings: ResMut<Settings>,
    mut dirty: ResMut<Dirty>,
) {
    for SetVolume { channel, value } in requests.read() {
        match settings.values.set_volume(channel, *value) {
            Ok(()) => dirty.0 = true,
            Err(problem) => warn!("{problem}"),
        }
    }
}

fn apply_preset(
    mut requests: MessageReader<SetPreset>,
    mut settings: ResMut<Settings>,
    mut dirty: ResMut<Dirty>,
    mut changed: MessageWriter<PresetChanged>,
) {
    for &SetPreset(preset) in requests.read() {
        if preset < settings.presets.len() {
            settings.values.preset = preset;
            dirty.0 = true;
            changed.write(PresetChanged(preset));
        } else {
            warn!("settings: there is no graphics preset {preset}; ignored");
        }
    }
}

fn apply_game_value(
    mut requests: MessageReader<SetGameValue>,
    mut settings: ResMut<Settings>,
    mut dirty: ResMut<Dirty>,
    mut changed: MessageWriter<PresetChanged>,
    #[cfg(feature = "screen")] rows: Res<GameRows>,
) {
    #[cfg(feature = "screen")]
    let shown = |key: &str, value: &str| shown_value(rows.row(key), value);
    #[cfg(not(feature = "screen"))]
    let shown = |_: &str, value: &str| value.to_owned();
    for SetGameValue { key, value } in requests.read() {
        let Settings {
            values,
            preset_values,
            ..
        } = &mut *settings;
        match preset_values.change(values, key, value, shown) {
            Ok(GameValueChange::Unchanged) => {}
            Ok(GameValueChange::Stored) => dirty.0 = true,
            Ok(GameValueChange::MovedToCustom(custom)) => {
                dirty.0 = true;
                changed.write(PresetChanged(custom));
            }
            Err(problem) => warn!("{problem}"),
        }
    }
}

fn apply_reset_bindings<A: Copy + Eq + Send + Sync + 'static>(
    mut requests: MessageReader<ResetBindings<A>>,
    mut bindings: ResMut<Bindings<A>>,
    mut dirty: ResMut<Dirty>,
) {
    for &ResetBindings(action) in requests.read() {
        if action.is_some_and(|action| bindings.table.binding(action).is_none()) {
            warn!("settings: a reset of an action that was never declared; ignored");
            continue;
        }
        if bindings.table.reset(action) {
            dirty.0 = true;
        } else {
            warn!(
                "settings: resetting this binding would produce a conflict or reserved binding; ignored"
            );
        }
    }
}

fn apply_rebind<A: Copy + Eq + Send + Sync + 'static>(
    mut requests: MessageReader<Rebind<A>>,
    mut staged: MessageReader<ApplyBindings<A>>,
    mut bindings: ResMut<Bindings<A>>,
    mut dirty: ResMut<Dirty>,
    mut rebound: MessageWriter<Rebound<A>>,
) {
    for &Rebind { action, binding } in requests.read() {
        if binding_name(binding).is_none() {
            warn!(
                "settings: {} has no name in the file; ignored",
                display_name(binding)
            );
            continue;
        }
        match bindings.table.rebind(action, binding) {
            Ok(swapped_with) => {
                dirty.0 = true;
                rebound.write(Rebound {
                    action,
                    swapped_with,
                });
            }
            Err(RebindError::Reserved) => warn!(
                "settings: binding {} would violate a reservation; ignored",
                display_name(binding)
            ),
            Err(RebindError::Conflict) => warn!(
                "settings: binding {} would create a conflict; ignored",
                display_name(binding)
            ),
            Err(RebindError::UnknownAction) => {
                warn!("settings: a rebind of an action that was never declared; ignored")
            }
        }
    }
    for ApplyBindings(targets) in staged.read() {
        if targets.iter().any(|&(_, key)| binding_name(key).is_none()) {
            warn!("settings: staged bindings include an unnamed key; ignored");
            continue;
        }
        match bindings.table.set_bindings(targets) {
            Ok(()) => {
                dirty.0 = true;
                for &(action, _) in targets {
                    rebound.write(Rebound {
                        action,
                        swapped_with: None,
                    });
                }
            }
            Err(error) => warn!("settings: staged bindings refused: {error:?}"),
        }
    }
}

/// Writes the file once, after every change of the frame is applied.
pub(crate) fn write_settings<A: Copy + Eq + Send + Sync + 'static>(
    mut dirty: ResMut<Dirty>,
    settings: Res<Settings>,
    bindings: Res<Bindings<A>>,
    file: Res<SettingsFile>,
    pending: Option<Res<PendingDisplay>>,
    mut changed: MessageWriter<SettingsChanged>,
) {
    if !dirty.0 {
        return;
    }
    dirty.0 = false;
    if let Ok(path) = &file.path {
        let keys: Vec<_> = bindings
            .entries()
            .chain(file.unknown_keys.iter().cloned())
            .collect();
        let mut values = settings.values.clone();
        // A display change nobody has kept yet is never stored.
        if let Some(pending) = pending {
            values.display = pending.previous();
        }
        let entries = values.to_entries(&file.schema, &keys);
        if let Err(error) = file::write_atomic(path, &file::render(&entries)) {
            warn!("Settings not saved: {error}");
        }
    }
    changed.write(SettingsChanged);
}

#[cfg(test)]
mod tests {
    use std::fs;

    use bevy::input::keyboard::{Key, KeyboardInput};
    use bevy::input::{ButtonState, InputPlugin};

    use super::*;

    #[derive(Resource, Default)]
    struct WidgetMoves(Vec<WidgetMoved>);

    fn collect_widget_moves(
        mut moves: ResMut<WidgetMoves>,
        mut messages: MessageReader<WidgetMoved>,
    ) {
        moves.0.extend(messages.read().copied());
    }

    pub(super) fn watch_widgets(app: &mut App) {
        app.init_resource::<WidgetMoves>()
            .add_systems(Update, collect_widget_moves.after(WidgetSystems::Moved));
    }

    pub(super) fn widget_moves(app: &mut App) -> Vec<WidgetMoved> {
        std::mem::take(&mut app.world_mut().resource_mut::<WidgetMoves>().0)
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    pub(super) enum TestAction {
        Jump,
        Crouch,
        Drive,
    }
    use TestAction::*;

    const SPACE: Binding = Binding::Key(KeyCode::Space);

    /// A folder of the test's own, removed when the test ends.
    pub(super) struct Scratch(PathBuf);

    impl Scratch {
        pub(super) fn new(test: &str) -> Self {
            let name = format!("gt_settings-plugin-{}-{test}", std::process::id());
            let dir = std::env::temp_dir().join(name);
            let _ = fs::remove_dir_all(&dir);
            Self(dir)
        }

        pub(super) fn file(&self) -> PathBuf {
            self.0.join("settings.txt")
        }

        pub(super) fn put(&self, text: &str) {
            fs::create_dir_all(&self.0).expect("made");
            fs::write(self.file(), text).expect("written");
        }

        /// The file's text; empty if there is none.
        pub(super) fn text(&self) -> String {
            fs::read_to_string(self.file()).unwrap_or_default()
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// Jump and crouch in the unnamed group, drive in its own; a music channel;
    /// the presets Auto, Low and High.
    pub(super) fn plugin_for_test(scratch: &Scratch) -> SettingsPlugin<TestAction> {
        SettingsPlugin::new("test-game")
            .file(scratch.file())
            .action("jump", Jump, SPACE)
            .action("crouch", Crouch, Binding::Key(KeyCode::KeyC))
            .action_in("drive", "drive.forward", Drive, Binding::Key(KeyCode::KeyW))
            .volume_channel("music", "Music")
            .graphics_presets(&["Low", "High"])
            .no_screen()
    }

    /// Every message the plugin sent, collected each frame.
    #[derive(Resource, Default)]
    pub(super) struct Seen {
        pub(super) presets: Vec<usize>,
        pub(super) changes: usize,
    }

    fn collect(
        mut seen: ResMut<Seen>,
        mut presets: MessageReader<PresetChanged>,
        mut changes: MessageReader<SettingsChanged>,
    ) {
        seen.presets.extend(presets.read().map(|changed| changed.0));
        seen.changes += changes.read().count();
    }

    /// The app after its first frame.
    pub(super) fn app(plugin: SettingsPlugin<TestAction>) -> App {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, InputPlugin))
            .init_resource::<Seen>()
            .add_systems(Update, collect)
            .add_plugins(plugin);
        app.update();
        app
    }

    /// Puts a key press or release in for the next frame.
    pub(super) fn key(app: &mut App, key_code: KeyCode, state: ButtonState) {
        app.world_mut().write_message(KeyboardInput {
            key_code,
            logical_key: Key::Dead(None),
            state,
            text: None,
            repeat: false,
            window: Entity::PLACEHOLDER,
        });
    }

    /// Sends `message` and runs one frame.
    pub(super) fn send<M: Message>(app: &mut App, message: M) {
        app.world_mut().write_message(message);
        app.update();
    }

    fn settings(app: &App) -> &Settings {
        app.world().resource::<Settings>()
    }

    pub(super) fn seen(app: &App) -> &Seen {
        app.world().resource::<Seen>()
    }

    fn bindings(app: &App) -> &Bindings<TestAction> {
        app.world().resource::<Bindings<TestAction>>()
    }

    fn strings(items: &[&str]) -> Vec<String> {
        items.iter().map(|&item| item.into()).collect()
    }

    #[test]
    fn forced_reduce_motion_beats_the_setting() {
        for (setting, forced, expected) in [
            (false, true, true),
            (true, false, true),
            (false, false, false),
        ] {
            assert_eq!(crate::ReduceMotion { setting, forced }.on(), expected);
        }
    }

    #[test]
    fn a_missing_file_gives_the_defaults() {
        let scratch = Scratch::new("a_missing_file_gives_the_defaults");
        let app = app(plugin_for_test(&scratch));
        let settings = settings(&app);
        assert_eq!(settings.display(), DisplaySettings::default());
        assert_eq!(settings.volume("master"), Some(1.0));
        assert_eq!(settings.volume("music"), Some(1.0));
        assert_eq!(settings.preset(), 0);
        assert_eq!(settings.preset_labels(), strings(&["Auto", "Low", "High"]));
        let channels = [("master", "Master"), ("music", "Music")]
            .map(|(name, label)| (name.to_owned(), label.to_owned()));
        assert_eq!(settings.channels(), channels);
        assert_eq!(settings.game_value("language"), None);
        assert_eq!(bindings(&app).binding(Jump), SPACE);
        // Nothing changed, so nothing is written.
        assert!(!scratch.0.exists());
        assert_eq!(seen(&app).changes, 0);
    }

    #[test]
    fn a_corrupt_line_warns_and_keeps_the_others() {
        let scratch = Scratch::new("a_corrupt_line_warns_and_keeps_the_others");
        scratch.put("display.vsync = off\nvolume.master = loud\n");
        let warnings = plugin_for_test(&scratch).load().warnings;
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert!(warnings[0].contains("volume.master = loud"), "{warnings:?}");

        let app = app(plugin_for_test(&scratch));
        assert!(!settings(&app).display().vsync);
        assert_eq!(settings(&app).volume("master"), Some(1.0));
    }

    #[test]
    fn an_unknown_key_survives_a_write() {
        let scratch = Scratch::new("an_unknown_key_survives_a_write");
        scratch.put("future.thing = 7\nkeys.fly = KeyF\n");
        let mut app = app(plugin_for_test(&scratch));
        send(
            &mut app,
            SetVolume {
                channel: "music".into(),
                value: 0.5,
            },
        );
        let text = scratch.text();
        for line in ["volume.music = 0.50", "keys.fly = KeyF", "future.thing = 7"] {
            assert!(text.contains(line), "{line} in:\n{text}");
        }
    }

    #[test]
    fn set_volume_updates_settings_and_writes_the_file() {
        let scratch = Scratch::new("set_volume_updates_settings_and_writes_the_file");
        let mut app = app(plugin_for_test(&scratch));
        send(
            &mut app,
            SetVolume {
                channel: "master".into(),
                value: 0.25,
            },
        );
        assert_eq!(settings(&app).volume("master"), Some(0.25));
        assert_eq!(settings(&app).gain("music"), 0.25);
        assert_eq!(seen(&app).changes, 1);
        assert_eq!(
            scratch.text(),
            "# Written by the game; safe to edit while it is not running.\n\
             version = 1\n\
             display.mode = windowed\n\
             display.size = 1280x720\n\
             display.vsync = on\n\
             volume.master = 0.25\n\
             volume.music = 1.00\n\
             graphics.preset = Auto\n\
             keys.jump = Space\n\
             keys.crouch = KeyC\n\
             keys.drive.forward = KeyW\n"
        );

        // Written once, not every frame; an unknown channel changes nothing.
        app.update();
        send(
            &mut app,
            SetVolume {
                channel: "voice".into(),
                value: 0.5,
            },
        );
        assert_eq!(seen(&app).changes, 1);
    }

    #[test]
    fn set_preset_sends_preset_changed() {
        let scratch = Scratch::new("set_preset_sends_preset_changed");
        let mut app = app(plugin_for_test(&scratch));
        send(&mut app, SetPreset(2));
        assert_eq!(settings(&app).preset(), 2);
        assert_eq!(seen(&app).presets, [0, 2]);
        assert!(scratch.text().contains("graphics.preset = High\n"));

        send(&mut app, SetPreset(3));
        assert_eq!(settings(&app).preset(), 2);
        assert_eq!(seen(&app).presets, [0, 2]);
        assert_eq!(seen(&app).changes, 1);
    }

    #[test]
    fn preset_changed_is_sent_at_startup_with_the_stored_preset() {
        let scratch = Scratch::new("preset_changed_is_sent_at_startup_with_the_stored_preset");
        scratch.put("graphics.preset = Low\n");
        let mut app = app(plugin_for_test(&scratch));
        app.update();
        assert_eq!(seen(&app).presets, [1]);
        // Reading is no change: the file stays as it was.
        assert_eq!(seen(&app).changes, 0);
        assert_eq!(scratch.text(), "graphics.preset = Low\n");
    }

    /// `plugin_for_test` (Auto, Low, High) with values for Low and High, so
    /// that Custom follows them.
    pub(super) fn preset_plugin(scratch: &Scratch) -> SettingsPlugin<TestAction> {
        plugin_for_test(scratch)
            .graphics_preset_values("Low", &[("bloom", "off"), ("ao", "off")])
            .graphics_preset_values("High", &[("bloom", "on"), ("ao", "high")])
    }

    const LOW: usize = 1;
    const HIGH: usize = 2;
    const CUSTOM_PRESET: usize = 3;

    fn value(key: &str, value: &str) -> SetGameValue {
        SetGameValue {
            key: key.into(),
            value: value.into(),
        }
    }

    /// The preset and what the game reads for both governed keys.
    fn graphics(app: &App) -> (usize, Option<&str>, Option<&str>) {
        let settings = settings(app);
        (
            settings.preset(),
            settings.game_value("bloom"),
            settings.game_value("ao"),
        )
    }

    #[test]
    fn custom_is_listed_after_the_games_presets() {
        let scratch = Scratch::new("custom_is_listed_after_the_games_presets");
        let app = app(preset_plugin(&scratch));
        assert_eq!(
            settings(&app).preset_labels(),
            strings(&["Auto", "Low", "High", "Custom"])
        );
    }

    #[test]
    fn a_named_preset_is_the_truth_and_leaves_the_saved_lines() {
        let scratch = Scratch::new("a_named_preset_is_the_truth_and_leaves_the_saved_lines");
        scratch.put("graphics.preset = Low\ngame.bloom = on\ngame.ao = high\n");
        let mut app = app(preset_plugin(&scratch));
        assert_eq!(graphics(&app), (LOW, Some("off"), Some("off")));

        send(&mut app, SetPreset(HIGH));
        send(&mut app, SetPreset(LOW));
        let text = scratch.text();
        for line in ["game.bloom = on\n", "game.ao = high\n"] {
            assert!(text.contains(line), "{line} in:\n{text}");
        }
    }

    #[test]
    fn an_ungoverned_key_is_saved_and_keeps_the_preset() {
        let scratch = Scratch::new("an_ungoverned_key_is_saved_and_keeps_the_preset");
        scratch.put("graphics.preset = Low\ngame.clouds = low\n");
        let mut app = app(preset_plugin(&scratch));
        assert_eq!(settings(&app).game_value("clouds"), Some("low"));

        send(&mut app, value("clouds", "high"));
        assert_eq!(settings(&app).game_value("clouds"), Some("high"));
        assert_eq!(settings(&app).preset(), LOW);
    }

    #[test]
    fn custom_reads_the_saved_values() {
        let scratch = Scratch::new("custom_reads_the_saved_values");
        scratch.put("graphics.preset = Custom\ngame.bloom = on\n");
        let app = app(preset_plugin(&scratch));
        assert_eq!(graphics(&app), (CUSTOM_PRESET, Some("on"), None));
    }

    #[test]
    fn a_changed_governed_value_moves_to_custom_and_says_so() {
        let scratch = Scratch::new("a_changed_governed_value_moves_to_custom_and_says_so");
        let mut app = app(preset_plugin(&scratch));
        send(&mut app, SetPreset(LOW));
        send(&mut app, value("bloom", "on"));
        assert_eq!(graphics(&app), (CUSTOM_PRESET, Some("on"), Some("off")));
        assert_eq!(seen(&app).presets, [0, LOW, CUSTOM_PRESET]);
    }

    #[test]
    fn the_governed_value_sent_again_changes_nothing() {
        let scratch = Scratch::new("the_governed_value_sent_again_changes_nothing");
        scratch.put("graphics.preset = Low\n");
        let mut app = app(preset_plugin(&scratch));
        send(&mut app, value("bloom", "off"));
        app.update();
        assert_eq!(settings(&app).preset(), LOW);
        assert_eq!(seen(&app).changes, 0);
        assert_eq!(seen(&app).presets, [LOW]);
        assert_eq!(scratch.text(), "graphics.preset = Low\n");
    }

    #[test]
    fn a_preset_and_a_value_of_one_frame_apply_the_preset_first() {
        let scratch = Scratch::new("a_preset_and_a_value_of_one_frame_apply_the_preset_first");
        let mut app = app(preset_plugin(&scratch));
        app.world_mut().write_message(value("bloom", "on"));
        app.world_mut().write_message(SetPreset(LOW));
        app.update();
        assert_eq!(graphics(&app), (CUSTOM_PRESET, Some("on"), Some("off")));
    }

    #[test]
    fn the_preset_and_the_values_are_the_same_after_a_restart() {
        let scratch = Scratch::new("the_preset_and_the_values_are_the_same_after_a_restart");
        let mut first = app(preset_plugin(&scratch));
        send(&mut first, SetPreset(HIGH));
        send(&mut first, value("ao", "off"));
        let again = app(preset_plugin(&scratch));
        assert_eq!(graphics(&again), (CUSTOM_PRESET, Some("on"), Some("off")));
        assert_eq!(graphics(&again), graphics(&first));
    }

    #[test]
    fn a_custom_line_without_preset_values_falls_back_to_auto() {
        let scratch = Scratch::new("a_custom_line_without_preset_values_falls_back_to_auto");
        scratch.put("graphics.preset = Custom\n");
        let loaded = plugin_for_test(&scratch).load();
        assert_eq!(loaded.warnings.len(), 1, "{:?}", loaded.warnings);
        assert_eq!(loaded.settings.preset(), 0);
    }

    #[cfg(feature = "screen")]
    #[test]
    fn a_take_over_keeps_the_rows_default_for_a_value_it_does_not_offer() {
        let scratch = Scratch::new("a_take_over_keeps_the_rows_default");
        let plugin = plugin_for_test(&scratch)
            .graphics_preset_values("Low", &[("ao", "huge"), ("bloom", "off")]);
        let mut app = app(plugin);
        let choice = |value: &str| crate::GameChoice {
            value: value.into(),
            label: value.into(),
        };
        app.world_mut()
            .resource_mut::<GameRows>()
            .register_graphics_row(GameRow {
                key: "ao".into(),
                label: "Ambient occlusion".into(),
                choices: vec![choice("off"), choice("high")],
                default: "high".into(),
            })
            .expect("a good row");
        send(&mut app, SetPreset(LOW));
        send(&mut app, value("bloom", "on"));
        assert_eq!(graphics(&app), (CUSTOM_PRESET, Some("on"), Some("high")));
    }

    #[test]
    #[should_panic(expected = "gt_settings: values are given for \"Ultra\"")]
    fn values_for_an_unknown_preset_panic_in_build() {
        let scratch = Scratch::new("values_for_an_unknown_preset_panic_in_build");
        let _ = app(plugin_for_test(&scratch).graphics_preset_values("Ultra", &[]));
    }

    #[test]
    #[should_panic(expected = "gt_settings: \"Custom\" keeps the player's own values")]
    fn values_for_custom_panic_in_build() {
        let scratch = Scratch::new("values_for_custom_panic_in_build");
        let _ = app(preset_plugin(&scratch).graphics_preset_values("Custom", &[]));
    }

    #[test]
    #[should_panic(expected = "gt_settings: the preset name \"Custom\" is taken")]
    fn a_game_preset_named_custom_panics_in_build() {
        let scratch = Scratch::new("a_game_preset_named_custom_panics_in_build");
        let _ = app(preset_plugin(&scratch).graphics_presets(&["Low", "High", "Custom"]));
    }

    #[test]
    #[should_panic(expected = "gt_settings: graphics preset \"Low\" is given values twice")]
    fn a_preset_given_values_twice_panics_in_build() {
        let scratch = Scratch::new("a_preset_given_values_twice_panics_in_build");
        let _ = app(preset_plugin(&scratch).graphics_preset_values("Low", &[]));
    }

    #[test]
    #[should_panic(expected = "gt_settings: graphics preset \"Auto\" is given \"ao\" twice")]
    fn a_key_given_twice_panics_in_build() {
        let scratch = Scratch::new("a_key_given_twice_panics_in_build");
        let twice = [("ao", "off"), ("ao", "high")];
        let _ = app(plugin_for_test(&scratch).graphics_preset_values("Auto", &twice));
    }

    #[test]
    fn set_game_value_is_stored_and_read_back() {
        let scratch = Scratch::new("set_game_value_is_stored_and_read_back");
        let mut app = app(plugin_for_test(&scratch));
        let value = |key: &str, value: &str| SetGameValue {
            key: key.into(),
            value: value.into(),
        };
        send(&mut app, value("language", "en"));
        assert_eq!(settings(&app).game_value("language"), Some("en"));
        assert!(scratch.text().contains("game.language = en\n"));

        for refused in [value("language", "de # x"), value("language", "de\nx")] {
            send(&mut app, refused);
        }
        send(&mut app, value("a b", "1"));
        assert_eq!(settings(&app).game_value("language"), Some("en"));
        assert_eq!(seen(&app).changes, 1);

        let again = self::app(plugin_for_test(&scratch));
        assert_eq!(settings(&again).game_value("language"), Some("en"));
    }

    #[test]
    fn an_action_whose_stored_text_is_no_key_makes_room_for_a_stored_key() {
        let scratch =
            Scratch::new("an_action_whose_stored_text_is_no_key_makes_room_for_a_stored_key");
        scratch.put("keys.jump = KeyC\nkeys.crouch = Banana\n");
        let loaded = plugin_for_test(&scratch).load();
        assert_eq!(loaded.bindings.binding(Jump), Binding::Key(KeyCode::KeyC));
        assert_eq!(loaded.bindings.binding(Crouch), SPACE);
        assert_eq!(
            loaded.warnings,
            [
                "settings: keys.crouch = Banana: not a key name; ignored",
                "settings: keys.jump has the default key of keys.crouch; \
                 keys.crouch takes the default key of keys.jump"
            ]
        );
    }

    #[test]
    fn stored_bindings_load_and_bad_ones_fall_back() {
        let scratch = Scratch::new("stored_bindings_load_and_bad_ones_fall_back");
        scratch.put("keys.jump = KeyJ\nkeys.crouch = Banana\nkeys.drive.forward = F12\n");
        let plugin = plugin_for_test(&scratch).label("jump", "Jump");
        assert_eq!(plugin.load().warnings.len(), 2);

        let app = app(plugin);
        let bindings = bindings(&app);
        assert_eq!(bindings.binding(Jump), Binding::Key(KeyCode::KeyJ));
        assert_eq!(bindings.binding(Crouch), Binding::Key(KeyCode::KeyC));
        assert_eq!(bindings.binding(Drive), Binding::Key(KeyCode::KeyW));
        let listed: Vec<_> = bindings.iter().collect();
        assert_eq!(listed.len(), 3);
        assert_eq!(
            listed[0],
            BoundAction {
                action: Jump,
                name: "jump".into(),
                label: "Jump".into(),
                group: "".into(),
                binding: Binding::Key(KeyCode::KeyJ),
                default: SPACE,
            }
        );
        assert_eq!(listed[2].group, "drive");
        assert_eq!(listed[2].label, "drive.forward");
    }

    #[test]
    fn from_args_reads_only_settings_file() {
        let file = |args: &[&str]| {
            let args = args.iter().map(|arg| arg.to_string());
            SettingsPlugin::<()>::from_args(args, "test-game").file
        };
        assert_eq!(
            file(&["game", "--new", "--settings", "/x/s.txt"]),
            Some(PathBuf::from("/x/s.txt"))
        );
        assert_eq!(file(&["game", "--new"]), None);
        assert_eq!(file(&["game", "--settings"]), None);
        assert_eq!(file(&["game", "--settings", "--new"]), None);
    }

    fn scoped_plugin(scratch: &Scratch) -> SettingsPlugin<TestAction> {
        SettingsPlugin::new("test-game")
            .file(scratch.file())
            .action_in("View", "jump", Jump, SPACE)
            .also_conflicts_with("jump", &["On foot", "Driving"])
            .action_in("On foot", "crouch", Crouch, Binding::Key(KeyCode::KeyW))
            .action_in(
                "Driving",
                "drive.forward",
                Drive,
                Binding::Key(KeyCode::KeyW),
            )
            .no_screen()
    }

    #[test]
    fn scoped_rebind_messages_and_atomic_apply_preserve_valid_bindings() {
        let scratch =
            Scratch::new("scoped_rebind_messages_and_atomic_apply_preserve_valid_bindings");
        let mut app = app(scoped_plugin(&scratch));
        let w = Binding::Key(KeyCode::KeyW);
        let c = Binding::Key(KeyCode::KeyC);
        let d = Binding::Key(KeyCode::KeyD);
        send(
            &mut app,
            Rebind {
                action: Jump,
                binding: w,
            },
        );
        assert_eq!(bindings(&app).binding(Jump), SPACE);
        assert_eq!(seen(&app).changes, 0);
        send(&mut app, ApplyBindings(vec![(Jump, w)]));
        assert_eq!(bindings(&app).binding(Jump), SPACE);
        assert_eq!(seen(&app).changes, 0);
        send(
            &mut app,
            ApplyBindings(vec![(Jump, w), (Crouch, c), (Drive, d)]),
        );
        assert_eq!(bindings(&app).binding(Jump), w);
        assert_eq!(bindings(&app).binding(Crouch), c);
        assert_eq!(bindings(&app).binding(Drive), d);
        assert_eq!(seen(&app).changes, 1);
        let loaded = scoped_plugin(&scratch).load();
        assert!(loaded.warnings.is_empty());
        assert_eq!(loaded.bindings.binding(Jump), w);
        assert_eq!(loaded.bindings.iter().next().unwrap().group, "View");
    }

    #[test]
    fn a_stored_scope_conflict_reverts_to_the_defaults() {
        let scratch = Scratch::new("a_stored_scope_conflict_reverts_to_the_defaults");
        scratch.put("keys.jump = KeyW\nkeys.crouch = KeyW\nkeys.drive.forward = KeyW\n");
        let loaded = scoped_plugin(&scratch).load();
        assert_eq!(loaded.warnings.len(), 1);
        assert_eq!(loaded.bindings.binding(Jump), SPACE);
        assert_eq!(loaded.bindings.binding(Crouch), Binding::Key(KeyCode::KeyW));
        assert_eq!(loaded.bindings.binding(Drive), Binding::Key(KeyCode::KeyW));
    }

    #[test]
    #[should_panic(expected = "both default to the same key in group")]
    fn a_duplicate_default_in_an_extra_scope_panics_in_build() {
        let scratch = Scratch::new("a_duplicate_default_in_an_extra_scope_panics_in_build");
        let _ = app(SettingsPlugin::new("test-game")
            .file(scratch.file())
            .action_in("View", "jump", Jump, SPACE)
            .also_conflicts_with("jump", &["Driving"])
            .action_in("Driving", "drive.forward", Drive, SPACE)
            .no_screen());
    }

    #[test]
    fn action_reservations_keep_exempt_stored_defaults_and_refuse_other_actions() {
        let scratch = Scratch::new(
            "action_reservations_keep_exempt_stored_defaults_and_refuse_other_actions",
        );
        scratch.put("keys.jump = Digit2\nkeys.crouch = Digit2\nkeys.drive.forward = Digit3\n");
        let digit2 = Binding::Key(KeyCode::Digit2);
        let digit3 = Binding::Key(KeyCode::Digit3);
        let plugin = SettingsPlugin::new("test-game")
            .file(scratch.file())
            .action("jump", Jump, SPACE)
            .action("crouch", Crouch, digit2)
            .action_in("drive", "drive.forward", Drive, digit3)
            .reserve_except(digit2, &[Crouch])
            .reserve_except(digit3, &[Drive])
            .no_screen();
        assert_eq!(plugin.load().warnings.len(), 1);
        let mut app = app(plugin);
        assert_eq!(bindings(&app).binding(Jump), SPACE);
        assert_eq!(bindings(&app).binding(Crouch), digit2);
        assert_eq!(bindings(&app).binding(Drive), digit3);
        send(
            &mut app,
            Rebind {
                action: Jump,
                binding: digit2,
            },
        );
        send(
            &mut app,
            Rebind {
                action: Crouch,
                binding: SPACE,
            },
        );
        assert_eq!(bindings(&app).binding(Jump), SPACE);
        assert_eq!(bindings(&app).binding(Crouch), digit2);
        assert_eq!(seen(&app).changes, 0);
        send(
            &mut app,
            Rebind {
                action: Crouch,
                binding: Binding::Key(KeyCode::KeyC),
            },
        );
        send(&mut app, ResetBindings(Some(Crouch)));
        assert_eq!(bindings(&app).binding(Crouch), digit2);
        assert_eq!(seen(&app).changes, 2);
    }

    #[test]
    #[should_panic(expected = "gt_settings: action jump defaults to a reserved key")]
    fn f12_cannot_be_exempted() {
        let scratch = Scratch::new("f12_cannot_be_exempted");
        let f12 = Binding::Key(KeyCode::F12);
        let _ = app(SettingsPlugin::new("test-game")
            .file(scratch.file())
            .action("jump", Jump, f12)
            .reserve_except(f12, &[Jump])
            .no_screen());
    }

    #[test]
    #[should_panic(expected = "gt_settings:")]
    fn a_duplicate_default_in_a_group_panics_in_build() {
        let scratch = Scratch::new("a_duplicate_default_in_a_group_panics_in_build");
        let _ = app(plugin_for_test(&scratch).action("leap", Crouch, SPACE));
    }

    #[test]
    #[should_panic(expected = "gt_settings: action crouch defaults to a reserved key")]
    fn a_reserved_game_key_is_refused_as_a_default() {
        let scratch = Scratch::new("a_reserved_game_key_is_refused_as_a_default");
        let keys = [Binding::Key(KeyCode::KeyC)];
        let _ = app(plugin_for_test(&scratch).reserve(&keys));
    }

    #[test]
    fn a_stored_reserved_game_key_keeps_the_default() {
        let scratch = Scratch::new("a_stored_reserved_game_key_keeps_the_default");
        scratch.put("keys.jump = Escape\nkeys.crouch = KeyK\n");
        let plugin = plugin_for_test(&scratch).reserve(&[Binding::Key(KeyCode::Escape)]);
        assert_eq!(plugin.load().warnings.len(), 1);
        let app = app(plugin);
        assert_eq!(bindings(&app).binding(Jump), SPACE);
        assert_eq!(bindings(&app).binding(Crouch), Binding::Key(KeyCode::KeyK));
    }

    #[test]
    #[should_panic(expected = "gt_settings:")]
    fn a_default_preset_that_is_none_panics_in_build() {
        let scratch = Scratch::new("a_default_preset_that_is_none_panics_in_build");
        let defaults = Defaults {
            preset: 3,
            ..Defaults::default()
        };
        let _ = app(plugin_for_test(&scratch).defaults(defaults));
    }

    #[test]
    fn the_default_master_volume_is_held_within_0_and_1() {
        let scratch = Scratch::new("the_default_master_volume_is_held_within_0_and_1");
        let defaults = Defaults {
            master_volume: 2.0,
            ..Defaults::default()
        };
        let app = app(plugin_for_test(&scratch).defaults(defaults));
        assert_eq!(settings(&app).volume("master"), Some(1.0));
    }

    #[test]
    #[should_panic(expected = "gt_settings: the master volume channel")]
    fn declaring_master_panics() {
        let _ = SettingsPlugin::<()>::new("test-game").volume_channel("master", "All");
    }

    #[test]
    #[should_panic(expected = "gt_settings: volume channel \"music\" declared twice")]
    fn a_repeated_channel_panics() {
        let _ = SettingsPlugin::<()>::new("test-game")
            .volume_channel("music", "Music")
            .volume_channel("music", "Tunes");
    }

    #[test]
    #[should_panic(expected = "gt_settings: action name \"a=b\"")]
    fn an_action_name_the_file_cannot_hold_panics_in_build() {
        let scratch = Scratch::new("an_action_name_the_file_cannot_hold_panics_in_build");
        let binding = Binding::Key(KeyCode::KeyL);
        let _ = app(plugin_for_test(&scratch).action_in("x", "a=b", Crouch, binding));
    }

    #[test]
    #[should_panic(expected = "gt_settings: volume channel name \"the voices\"")]
    fn a_channel_name_the_file_cannot_hold_panics_in_build() {
        let scratch = Scratch::new("a_channel_name_the_file_cannot_hold_panics_in_build");
        let _ = app(plugin_for_test(&scratch).volume_channel("the voices", "Voices"));
    }

    #[test]
    #[should_panic(
        expected = "gt_settings: action add defaults to NumpadAdd, which has no name in the file"
    )]
    fn a_default_binding_the_file_cannot_name_panics_in_build() {
        let scratch = Scratch::new("a_default_binding_the_file_cannot_name_panics_in_build");
        let plugin = SettingsPlugin::new("test-game").file(scratch.file());
        let _ = app(plugin.action("add", Jump, Binding::Key(KeyCode::NumpadAdd)));
    }

    #[test]
    fn a_byte_that_is_not_utf8_costs_only_its_line() {
        let scratch = Scratch::new("a_byte_that_is_not_utf8_costs_only_its_line");
        scratch.put("");
        fs::write(
            scratch.file(),
            b"volume.master = \xff\ndisplay.vsync = off\ngame.name = Ren\xe9\n",
        )
        .expect("written");
        let mut app = app(plugin_for_test(&scratch));
        assert!(!settings(&app).display().vsync);
        assert_eq!(settings(&app).game_value("name"), Some("Ren\u{fffd}"));

        send(&mut app, SetPreset(1));
        let text = scratch.text();
        for line in ["display.vsync = off", "game.name = Ren\u{fffd}"] {
            assert!(text.contains(line), "{line} in:\n{text}");
        }
    }

    #[test]
    fn without_a_path_the_defaults_apply_and_nothing_is_written() {
        let scratch = Scratch::new("without_a_path_the_defaults_apply_and_nothing_is_written");
        let no_folder = || Err("no data folder".to_owned());
        let loaded = plugin_for_test(&scratch).load_from(no_folder());
        assert_eq!(loaded.warnings, ["Settings cannot be kept: no data folder"]);
        assert_eq!(loaded.settings.display(), DisplaySettings::default());

        let mut app = app(plugin_for_test(&scratch));
        app.world_mut().resource_mut::<SettingsFile>().path = no_folder();
        send(&mut app, SetPreset(1));
        assert_eq!(settings(&app).preset(), 1);
        assert_eq!(seen(&app).changes, 1);
        assert!(!scratch.0.exists());
    }

    #[test]
    fn a_file_that_cannot_be_read_warns_and_gives_the_defaults() {
        let scratch = Scratch::new("a_file_that_cannot_be_read_warns_and_gives_the_defaults");
        scratch.put("display.vsync = off\n");
        // A folder is there, and cannot be read as a file.
        let loaded = plugin_for_test(&scratch).file(scratch.0.clone()).load();
        assert_eq!(loaded.warnings.len(), 1, "{:?}", loaded.warnings);
        assert!(loaded.warnings[0].starts_with("Settings cannot be read:"));
        assert_eq!(loaded.settings.display(), DisplaySettings::default());
    }

    #[test]
    #[should_panic(expected = "gt_settings: no action named \"fly\" to label")]
    fn labelling_an_unknown_action_panics() {
        let _ = SettingsPlugin::<()>::new("test-game").label("fly", "Fly");
    }
}
