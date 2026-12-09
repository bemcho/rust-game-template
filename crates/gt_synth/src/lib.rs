//! Sound clips made in code, with no audio files: a WAV encoder, a seeded noise
//! generator, render helpers and stock voices. Every clip is a pure function of
//! its numbers and seeds, the same bytes on every run.
//!
//! A clip is mono 16-bit PCM WAV in an `Arc<[u8]>`, ready for Bevy's
//! `AudioSource { bytes }` (Bevy's `wav` feature plays it). When, where and how
//! loud a clip plays is the game's.

/// Samples a second of every stock voice and of [`render`], [`once`] and [`seamless`].
pub const RATE: u32 = 22_050;

mod clip;
mod effects;
mod fire;
mod footsteps;
mod gusts;
mod noise;
mod rotor;
mod wav;
mod wind;

pub use clip::{once, render, seamless};
pub use effects::{Note, door, engine, menu_confirm, menu_tick, ready_signal, step, voice};
pub use fire::{Burst, boom, burst};
pub use footsteps::{Heel, Surface, Texture, Tread, footstep};
pub use gusts::{Cadence, Family, GustBank, GustScheduler, Gusted};
pub use noise::XorShift64;
pub use rotor::rotor_loop;
pub use wav::encode_wav;
pub use wind::{
    CREAKS, Creak, FLAPS, Flap, Odds, PUFFS, Puff, RUSTLES, Rustle, Tone, WHISTLES, Whistle,
};
