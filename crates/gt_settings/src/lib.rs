//! Player settings: a settings file, display, audio, graphics preset, rebindable keys and a settings screen.

mod args;
mod bindings;
#[cfg(any(test, feature = "screen"))]
mod condition;
mod countdown;
mod dialog;
#[cfg(any(test, feature = "screen"))]
mod dwell;
mod file;
mod folder;
#[cfg(any(test, feature = "screen"))]
mod help;
#[cfg(any(test, feature = "screen"))]
mod menu;
#[cfg(any(test, feature = "screen"))]
mod placement;
mod plugin;
mod presets;
mod resolution;
mod values;

#[cfg(feature = "screen")]
pub use condition::RowCondition;
pub use countdown::CONFIRM_SECONDS;
pub use dialog::{
    AnswerOrder, Asked, DialogChoice, DialogDirection, DialogInput, DialogRow, DialogState,
    MenuKey, MenuMove, Question, step,
};
pub use folder::data_folder;
#[cfg(feature = "screen")]
pub use help::{MissingHelp, RowHelp, RowId};
#[cfg(feature = "screen")]
pub use menu::{GameChoice, GameRow};
pub use plugin::{
    Actions, BaseVolume, Binding, Bindings, BoundAction, Capture, CaptureStart, KeepDisplay,
    ManualVolume, MenuMoved, MenuSoundPlugin, MenuSoundSystems, MenuSounds, OpenSettings,
    PendingDisplay, PresetChanged, Rebind, Rebound, ReduceMotion, ResetBindings, RevertDisplay,
    SetDisplay, SetGameValue, SetPreset, SetReduceMotion, SetVolume, Settings, SettingsChanged,
    SettingsClosed, SettingsOpen, SettingsPlugin, SettingsSystems, VolumeChannel, WidgetMoved,
    WidgetSystems, capture_binding, display_choices, display_name, menu_keys, settings_closed,
    startup_window,
};
#[cfg(feature = "screen")]
pub use plugin::{
    DeletePlace, Dialog, DialogAnswer, DialogBack, DialogChosen, DialogCursor, DialogDefaults,
    DialogDelete, DialogHint, DialogPanel, DialogPlugin, DialogRowNode, DialogStyle, DialogSystems,
    DialogTitle, DialogViewport, GameRows, GameTab, GameTabArea, GameTabs, HoverItem, HoverPlugin,
    HoverSystems, Hoverable, ListRow, ListRowPressed, ListRowSpec, ListRowToggled, Motion,
    PauseAction, PauseMenu, PauseMenuAction, PauseMenuPlugin, PausePage, PauseStyles, PauseSystems,
    PauseTexts, Raised, RowConditions, RowHelps, ScreenStyle, ScreenTexts, SelectionLook,
    TextFieldSpec, TextFieldSubmitted, TextLook, clear_text_field, rows_without_help,
    spawn_list_row, spawn_text_field, text_field_value,
};
pub use resolution::{WINDOWED_SIZES, resolution_choices, windowed_size_choices};
pub use values::{Defaults, DisplayMode, DisplaySettings, PixelSize};
