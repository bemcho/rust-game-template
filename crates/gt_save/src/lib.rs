//! Save slots: an autosave and the player's numbered slots, each its own text
//! file, in a format the game chooses.

mod codec;
mod folder;
mod plugin;
mod rows;
mod slot;
mod store;

pub use codec::{RonCodec, SaveCodec};
pub use folder::data_folder;
pub use plugin::{
    AutosaveHold, LoadFailed, LoadFrom, Loaded, SaveFailed, SavePlugin, SaveSlots, SaveTo, Saved,
    SavesOff, StartChoice,
};
pub use rows::{SlotRow, civil_date, load_rows, save_rows};
pub use slot::Slot;
pub use store::{SaveStore, SlotEntry};
