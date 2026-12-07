//! Player settings: a settings file, display, audio, graphics preset, rebindable keys and a settings screen.

mod args;
mod bindings;
#[cfg_attr(not(test), allow(dead_code))] // Task 8's display confirm is the first user.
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
    Actions, Binding, Bindings, BoundAction, Capture, CaptureStart, PresetChanged, Rebind, Rebound,
    ResetBindings, SetGameValue, SetPreset, SetVolume, Settings, SettingsChanged, SettingsOpen,
    SettingsPlugin, SettingsSystems, capture_binding, display_name, settings_closed,
};
pub use resolution::{WINDOWED_SIZES, resolution_choices, windowed_size_choices};
pub use values::{Defaults, DisplayMode, DisplaySettings, PixelSize};
