//! One distance law and a voice budget for one-shot sounds.
//!
//! Add [`SoundPlugin`], put one listener built with [`ears`] where the game
//! hears from, and send [`PlaySound`].
//!
//! Synthesis of the clips, their volumes, where the listener sits and the audio
//! devices are the game's.

mod budget;
mod law;
mod plugin;

pub use law::gain;
pub use plugin::{Loudness, PlaySound, SoundPlugin, SoundStats, SoundSystems, Voice, ears};
