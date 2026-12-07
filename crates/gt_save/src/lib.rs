//! Save slots: an autosave and the player's numbered slots, each its own text
//! file, in a format the game chooses.

mod codec;
mod folder;
mod slot;
mod store;

pub use codec::{RonCodec, SaveCodec};
pub use folder::data_folder;
pub use slot::Slot;
pub use store::{SaveStore, SlotEntry};
