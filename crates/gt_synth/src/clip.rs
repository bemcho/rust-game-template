use std::sync::Arc;

use crate::noise::XorShift64;
use crate::wav::primed;

/// `duration` seconds of `sample(t)`, `t` in seconds. It is not primed, for it is as good
/// a loop as a one-shot: make a one-shot with [`primed`](crate::primed) of it.
pub fn render(duration: f32, mut sample: impl FnMut(f32) -> f32) -> Arc<[u8]> {
    let count = (duration * crate::RATE as f32) as usize;
    crate::encode_wav(
        crate::RATE,
        count,
        (0..count).map(|i| sample(i as f32 / crate::RATE as f32)),
    )
}

/// A seamless loop of `seconds`: `sample(t, noise)`, its white noise the
/// same every pass. Every tone in it must run whole cycles in the loop; it
/// is run over the loop once first, so the filters it keeps start where
/// they end.
pub fn seamless(seconds: f32, seed: u64, mut sample: impl FnMut(f32, f32) -> f32) -> Arc<[u8]> {
    let count = (seconds * crate::RATE as f32) as usize;
    let mut rng = XorShift64::new(seed);
    let white: Vec<f32> = (0..count).map(|_| rng.next_f32() * 2.0 - 1.0).collect();
    let time = |i: usize| i as f32 / crate::RATE as f32;
    for (i, &noise) in white.iter().enumerate() {
        sample(time(i), noise);
    }
    let samples: Vec<f32> = white
        .iter()
        .enumerate()
        .map(|(i, &noise)| sample(time(i), noise))
        .collect();
    crate::encode_wav(crate::RATE, count, samples)
}

/// A one-shot of `seconds` from `sample(t, noise)`, led by
/// [`PRIME_SAMPLES`](crate::PRIME_SAMPLES) of silence (see [`primed`]).
pub fn once(seconds: f32, seed: u64, mut sample: impl FnMut(f32, f32) -> f32) -> Arc<[u8]> {
    let count = (seconds * crate::RATE as f32) as usize;
    let mut rng = XorShift64::new(seed);
    let samples: Vec<f32> = (0..count)
        .map(|i| sample(i as f32 / crate::RATE as f32, rng.next_f32() * 2.0 - 1.0))
        .collect();
    primed(&crate::encode_wav(crate::RATE, count, samples))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{PRIME_SAMPLES, RATE, encode_wav};

    #[test]
    fn render_gives_whole_samples_of_its_length() {
        assert_eq!(render(0.1, |_| 0.0).len(), 44 + 2 * 2205);
        let mut times = Vec::new();
        render(0.1, |t| {
            times.push(t);
            0.0
        });
        assert_eq!(times[0], 0.0);
        assert_eq!(times[1], 1.0 / RATE as f32);
    }

    #[test]
    fn seamless_keeps_the_second_pass() {
        let count = (0.01 * RATE as f32) as usize;
        let mut calls = 0usize;
        let clip = seamless(0.01, 7, |_, _| {
            calls += 1;
            // Every call differs, so the two passes differ.
            (calls as f32 / (2 * count) as f32) * 2.0 - 1.0
        });
        assert_eq!(calls, 2 * count);
        let second_pass =
            (count + 1..=2 * count).map(|n| (n as f32 / (2 * count) as f32) * 2.0 - 1.0);
        assert_eq!(clip, encode_wav(RATE, count, second_pass));
    }

    #[test]
    fn once_is_the_prime_and_then_the_unprimed_clip() {
        let shape = |t: f32, noise: f32| (t * 900.0).sin() * 0.4 + noise * 0.1;
        let count = (0.02 * RATE as f32) as usize;
        let mut rng = XorShift64::new(5);
        let unprimed = encode_wav(
            RATE,
            count,
            (0..count).map(|i| shape(i as f32 / RATE as f32, rng.next_f32() * 2.0 - 1.0)),
        );
        let clip = once(0.02, 5, shape);
        assert_eq!(clip.len(), unprimed.len() + 2 * PRIME_SAMPLES);
        assert!(clip[44..44 + 2 * PRIME_SAMPLES].iter().all(|&b| b == 0));
        assert_eq!(clip[44 + 2 * PRIME_SAMPLES..], unprimed[44..]);
        assert_eq!(clip, primed(&unprimed));
    }

    #[test]
    fn a_loop_keeps_its_length_without_a_lead() {
        let count = (0.01 * RATE as f32) as usize;
        assert_eq!(seamless(0.01, 7, |_, n| n).len(), 44 + 2 * count);
    }

    #[test]
    fn once_draws_one_noise_a_sample() {
        let mut rng = XorShift64::new(99);
        let mut seen = 0;
        once(0.01, 99, |_, noise| {
            assert_eq!(noise, rng.next_f32() * 2.0 - 1.0);
            seen += 1;
            0.0
        });
        assert_eq!(seen, (0.01 * RATE as f32) as usize);
    }
}
