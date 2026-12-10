use std::f32::consts::TAU;
use std::sync::Arc;

use crate::noise::XorShift64;
use crate::{RATE, encode_wav, primed};

/// Seconds of a [`boom`].
const BOOM_SECONDS: f32 = 2.6;

/// A blast: a deep thump falling from 70 Hz to 30 Hz under a burst of roar, then a
/// thinning crackle; 2.6 s, a one-shot, primed.
pub fn boom() -> Arc<[u8]> {
    let mut rng = XorShift64::new(0xB00F);
    let (mut low, mut mid) = (0.0, 0.0);
    let count = (BOOM_SECONDS * RATE as f32) as usize;
    primed(&encode_wav(
        RATE,
        count,
        (0..count).map(|i| {
            let t = i as f32 / RATE as f32;
            let white = rng.next_f32() * 2.0 - 1.0;
            low += (white - low) * 0.03;
            mid += (white - mid) * 0.2;
            let attack = (t / 0.004).min(1.0);
            // The thump falls from 70 Hz to 30 Hz as it dies.
            let thump = (TAU * (70.0 * t - 13.0 * t * t)).sin() * (-t * 4.5).exp();
            let roar = low * 3.2 * (-t * 2.2).exp() + mid * 0.6 * (-t * 7.0).exp();
            let pop = rng.next_f32();
            let crackle =
                if pop > 0.997 { white * 0.5 } else { 0.0 } * (-(t - 0.3).max(0.0) * 1.4).exp();
            ((thump * 0.9 + roar + crackle) * attack * ((BOOM_SECONDS - t) * 8.0).min(1.0)).tanh()
        }),
    ))
}

/// A burst of fire: shots at `rate` a second for `firing` seconds, each a noise
/// crack and a thump at `pitch` dying at `decay`, at `gain`, in a clip of `length` seconds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Burst {
    pub seed: u64,
    pub rate: f32,
    pub pitch: f32,
    pub decay: f32,
    pub gain: f32,
    pub firing: f32,
    pub length: f32,
}

impl Burst {
    /// Quick light cracks, 24 a second.
    pub const LIGHT: Self = Self {
        seed: 0x6A7C,
        rate: 24.0,
        pitch: 132.0,
        decay: 36.0,
        gain: 0.6,
        firing: 0.6,
        length: 0.8,
    };
    /// Slower heavy thumps, 7 a second.
    pub const HEAVY: Self = Self {
        seed: 0x6A11,
        rate: 7.0,
        pitch: 58.0,
        decay: 11.0,
        gain: 0.95,
        firing: 0.6,
        length: 0.8,
    };
}

/// One burst of fire, as `spec` says, a one-shot, primed.
pub fn burst(spec: Burst) -> Arc<[u8]> {
    let Burst {
        seed,
        rate,
        pitch,
        decay,
        gain,
        firing,
        length,
    } = spec;
    let last_shot = ((firing * rate).ceil() - 1.0) / rate;
    let mut rng = XorShift64::new(seed);
    let mut low = 0.0;
    let count = (length * RATE as f32) as usize;
    primed(&encode_wav(
        RATE,
        count,
        (0..count).map(|i| {
            let t = i as f32 / RATE as f32;
            let white = rng.next_f32() * 2.0 - 1.0;
            low += (white - low) * 0.22;
            let age = t - ((t * rate).floor() / rate).min(last_shot);
            let crack = (white * 0.55 + low * 1.4) * (-age * decay).exp();
            let thump = (TAU * pitch * age).sin() * (-age * decay * 0.6).exp();
            (crack + thump * 0.8) * gain * ((length - t) * 25.0).min(1.0)
        }),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PRIME_SAMPLES;
    use crate::wav::samples;

    fn peak(values: &[f32]) -> f32 {
        values.iter().fold(0.0f32, |peak, s| peak.max(s.abs()))
    }

    #[test]
    fn a_boom_lasts_its_length() {
        assert_eq!(
            boom().len(),
            44 + 2 * (PRIME_SAMPLES + (BOOM_SECONDS * RATE as f32) as usize)
        );
    }

    #[test]
    fn the_bursts_differ_and_last_their_length() {
        let (light, heavy) = (burst(Burst::LIGHT), burst(Burst::HEAVY));
        assert_ne!(light, heavy);
        let bytes = 44 + 2 * (PRIME_SAMPLES + (0.8 * RATE as f32) as usize);
        assert_eq!((light.len(), heavy.len()), (bytes, bytes));
    }

    #[test]
    fn a_burst_falls_silent_after_its_last_shot() {
        let clip = burst(Burst::LIGHT);
        let values = &samples(&clip)[PRIME_SAMPLES..];
        let tenth = (0.1 * RATE as f32) as usize;
        let (first, last) = (&values[..tenth], &values[values.len() - tenth..]);
        assert!(peak(last) < peak(first));
    }
}
