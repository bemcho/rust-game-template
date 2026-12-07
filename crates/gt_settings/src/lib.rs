//! Player settings: a settings file, display, audio, graphics preset, rebindable keys and a settings screen.

#[cfg_attr(not(test), allow(dead_code))] // Only the tests bind keys yet.
mod bindings;
#[cfg_attr(not(test), allow(dead_code))] // Only the tests count down yet.
mod countdown;
#[cfg_attr(not(test), allow(dead_code))] // Nothing reads or writes the file yet.
mod file;
mod folder;
#[cfg_attr(not(test), allow(dead_code))] // No screen draws the menu yet.
mod menu;
mod resolution;
#[cfg_attr(not(test), allow(dead_code))] // Only the tests read `Schema` and `Values` yet.
mod values;

pub use countdown::CONFIRM_SECONDS;
pub use folder::data_folder;
pub use resolution::{WINDOWED_SIZES, resolution_choices, windowed_size_choices};
pub use values::{Defaults, DisplayMode, DisplaySettings, PixelSize};
