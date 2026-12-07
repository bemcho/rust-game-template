//! Player settings: a settings file, display, audio, graphics preset, rebindable keys and a settings screen.

mod args;
mod bindings;
mod countdown;
mod file;
mod folder;
#[cfg_attr(not(test), allow(dead_code))] // Task 10's screen is the first user.
mod menu;
mod plugin;
mod resolution;
mod values;

pub use countdown::CONFIRM_SECONDS;
pub use folder::data_folder;
pub use plugin::{
    Actions, BaseVolume, Binding, Bindings, BoundAction, Capture, CaptureStart, KeepDisplay,
    ManualVolume, PendingDisplay, PresetChanged, Rebind, Rebound, ResetBindings, RevertDisplay,
    SetDisplay, SetGameValue, SetPreset, SetVolume, Settings, SettingsChanged, SettingsOpen,
    SettingsPlugin, SettingsSystems, VolumeChannel, capture_binding, display_choices, display_name,
    settings_closed, startup_window,
};
pub use resolution::{WINDOWED_SIZES, resolution_choices, windowed_size_choices};
pub use values::{Defaults, DisplayMode, DisplaySettings, PixelSize};
