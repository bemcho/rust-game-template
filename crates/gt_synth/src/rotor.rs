use std::f32::consts::TAU;
use std::sync::Arc;

use crate::noise::XorShift64;
use crate::{RATE, encode_wav};

/// Seconds in the loop: whole cycles of every tone in it, so it repeats seamlessly.
const LOOP: f32 = 2.0;
/// Blade passes a second at full rotor speed.
const SLAP: f32 = 11.0;

/// One loop of a rotor at full speed, 2 s of whole cycles so it repeats seamlessly: a
/// thump and a burst of wash at each of 11 blade passes a second over a steady wash, a
/// turbine and a tail rotor above. The game slows its playback as the rotor spins down.
pub fn rotor_loop() -> Arc<[u8]> {
    let count = (LOOP * RATE as f32) as usize;
    let mut rng = XorShift64::new(0x4E7A);
    let white: Vec<f32> = (0..count).map(|_| rng.next_f32() * 2.0 - 1.0).collect();
    // Run the filters over the loop once first, so they start where they end.
    let (mut low, mut body) = (0.0, 0.0);
    for &noise in &white {
        low += (noise - low) * 0.05;
        body += (noise - body) * 0.25;
    }
    let samples = white.iter().enumerate().map(|(i, &noise)| {
        let t = i as f32 / RATE as f32;
        low += (noise - low) * 0.05;
        body += (noise - body) * 0.25;
        // Seconds since the last blade passed.
        let age = (t * SLAP).fract() / SLAP;
        let slap = (-age * 36.0).exp();
        let thump = (TAU * 58.0 * age).sin() * (-age * 20.0).exp();
        let wash = low * 1.7 * (0.5 + 0.5 * slap) + body * 0.3 * slap;
        let turbine = (TAU * 1180.0 * t).sin() * 0.03 + (TAU * 2360.0 * t).sin() * 0.012;
        let tail = (TAU * 66.0 * t).sin() * 0.05 * (0.6 + 0.4 * (TAU * 33.0 * t).sin());
        (thump * 0.6 + wash + turbine + tail) * 0.75
    });
    encode_wav(RATE, count, samples.collect::<Vec<_>>())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rotor_loop_is_whole_blade_passes() {
        let samples = (LOOP * RATE as f32) as usize;
        assert_eq!(rotor_loop().len(), 44 + 2 * samples);
        // Whole blade passes in the loop, so it repeats without a stumble.
        assert_eq!((LOOP * SLAP).fract(), 0.0);
    }
}
