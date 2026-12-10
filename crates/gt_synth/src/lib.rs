//! Sound clips made in code, with no audio files: a WAV encoder, a seeded noise
//! generator, render helpers and stock voices. Every clip is a pure function of
//! its numbers and seeds, the same bytes on every run.
//!
//! A clip is mono 16-bit PCM WAV in an `Arc<[u8]>`, ready for Bevy's
//! `AudioSource { bytes }` (Bevy's `wav` feature plays it). When, where and how
//! loud a clip plays is the game's.
//!
//! A one-shot starts with [`PRIME_SAMPLES`] silent samples, which Bevy's player
//! needs to play all of the clip at its pitch (see [`primed`]); a loop does not.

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
pub use wav::{PRIME_SAMPLES, encode_wav, primed};
pub use wind::{
    CREAKS, Creak, FLAPS, Flap, Odds, PUFFS, Puff, RUSTLES, Rustle, Tone, WHISTLES, Whistle,
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wav::samples;

    fn lead_is_silent(clip: &[u8]) -> bool {
        samples(clip)[..PRIME_SAMPLES].iter().all(|&s| s == 0.0)
    }

    #[test]
    fn every_stock_one_shot_leads_with_silence() {
        let one_shots = [
            ("ready_signal", ready_signal()),
            ("step", step(1, 0.1, 120.0, 0.5)),
            ("door", door(true)),
            ("menu_tick", menu_tick()),
            ("menu_confirm", menu_confirm()),
            ("voice", voice(7, &[(0.0, 0.2, 400.0, 300.0)], 0.4, 20.0)),
            ("boom", boom()),
            ("burst", burst(Burst::LIGHT)),
            ("footstep", footstep(Surface::METAL, Tread::WALK)),
            (
                "footstep on asphalt",
                footstep(Surface::ASPHALT, Tread::RUN),
            ),
            ("once", once(0.05, 3, |_, noise| noise)),
        ];
        for (name, clip) in one_shots {
            assert!(lead_is_silent(&clip), "{name} is not primed");
            // Not all silence: the clip itself follows the lead.
            assert!(
                samples(&clip)[PRIME_SAMPLES..].iter().any(|&s| s != 0.0),
                "{name} is silent"
            );
        }
    }

    #[test]
    fn a_loop_is_not_primed() {
        let loops = [
            ("engine", engine()),
            ("rotor_loop", rotor_loop()),
            ("seamless", seamless(0.1, 3, |_, noise| noise)),
            ("render", render(0.1, |t| t.sin())),
        ];
        for (name, clip) in loops {
            assert!(
                samples(&clip)[..PRIME_SAMPLES].iter().any(|&s| s != 0.0),
                "{name} starts with a lead"
            );
        }
    }
}
