//! Player settings: a settings file, display, audio, graphics preset, rebindable keys and a settings screen.

#[cfg_attr(not(test), allow(dead_code))] // Nothing reads or writes the file yet.
mod file;
mod folder;

pub use folder::data_folder;
