//! One distance law and a voice budget for one-shot sounds.
//!
//! Synthesis of the clips, their volumes, where the listener sits and the audio
//! devices are the game's.

// Nothing outside the tests calls the budget until the plugin does; `expect`
// then fails the lint, so this line cannot outlive its reason.
#[cfg_attr(not(test), expect(dead_code))]
mod budget;
mod law;

pub use law::gain;
