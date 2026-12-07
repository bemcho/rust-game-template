//! Player settings: a settings file, display, audio, graphics preset, rebindable keys and a settings screen.

#[cfg_attr(not(test), allow(dead_code))] // Only the tests bind keys yet.
mod bindings;
#[cfg_attr(not(test), allow(dead_code))] // Nothing reads or writes the file yet.
mod file;
mod folder;
#[cfg_attr(not(test), allow(dead_code))] // Only the tests read `Schema` and `Values` yet.
mod values;

pub use folder::data_folder;
pub use values::{Defaults, DisplayMode, DisplaySettings, PixelSize};
