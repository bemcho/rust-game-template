//! The wind's one-shots, synthesized once and played as a gust blows. They are
//! never a steady bed of noise (that sounded like water):
//! - air bursts (`PUFFS`): puffs of 0.25–0.7 s, quick to rise, of different
//!   sizes and colours;
//! - cloth slapping (`FLAPS`): cloth in the wind (a sail, a flag), clusters of
//!   3–8 cracks of 10–25 ms fluttering at 7–12 Hz, from a heavy hem to a light
//!   collar;
//! - whistles (`WHISTLES`): wind across holes and gaps, a narrow resonance
//!   excited by noise (the smaller the gap, the higher), of every kind:
//!   700 Hz–5 kHz, 0.3–2.8 s, steady, rising, falling, warbling, pulsing,
//!   overblown or a beating pair, faint to clear, common to rare, some only
//!   in the strongest gusts;
//! - rustles (`RUSTLES`): weeds, grass, leaves and bushes moving, grains of
//!   clicks gathered in bursts, never a smooth hiss;
//! - creaks (`CREAKS`): trees and branches moving, a wooden resonance
//!   plucked by stick-slip pulses.
//!
//! Each bank lists a one-shot's numbers; `samples` makes its clip, peaking at 1.
//! Every variant carries its peak at a full gust (`gain`) and its [`Odds`].

use std::f32::consts::{FRAC_1_SQRT_2, PI, TAU};

use crate::RATE;
use crate::noise::XorShift64;

/// When a variant may play: from which gust on, and how often next to the
/// others (`weight`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Odds {
    pub gust: f32,
    pub weight: f32,
}

impl Odds {
    /// In any gust its family sounds in, as often as most.
    pub const ANY: Self = Self::new(0.0, 1.0);

    pub const fn new(gust: f32, weight: f32) -> Self {
        Self { gust, weight }
    }
}

/// An air burst: its length, its band (`low` to `low * width` Hz), how
/// fast it rises, its peak at a full gust, and its odds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Puff {
    pub seconds: f32,
    pub low: f32,
    pub width: f32,
    pub rise: f32,
    pub gain: f32,
    pub odds: Odds,
}

/// The air bursts, from small bright flicks to big dark shoves (in strong
/// gusts only). Peaks 0.11–0.22 at a full gust, 0.6 of the prototype's
/// for headroom.
#[rustfmt::skip]
pub const PUFFS: [Puff; 8] = [
    Puff { seconds: 0.25, low: 1100.0, width: 3.5, rise: 45.0, gain: 0.11, odds: Odds::ANY },
    Puff { seconds: 0.30, low: 850.0, width: 4.0, rise: 35.0, gain: 0.13, odds: Odds::ANY },
    Puff { seconds: 0.40, low: 650.0, width: 4.0, rise: 25.0, gain: 0.17, odds: Odds::ANY },
    Puff { seconds: 0.45, low: 520.0, width: 4.0, rise: 25.0, gain: 0.17, odds: Odds::ANY },
    // Narrow and hissy, a rasp of air through grass.
    Puff { seconds: 0.50, low: 1400.0, width: 2.5, rise: 20.0, gain: 0.12, odds: Odds::ANY },
    Puff { seconds: 0.55, low: 900.0, width: 3.0, rise: 30.0, gain: 0.14, odds: Odds::ANY },
    Puff { seconds: 0.60, low: 450.0, width: 4.5, rise: 18.0, gain: 0.19, odds: Odds::new(0.55, 0.8) },
    Puff { seconds: 0.70, low: 400.0, width: 3.5, rise: 12.0, gain: 0.22, odds: Odds::new(0.7, 0.6) },
];

/// Cloth slapping: how many cracks, how fast they flutter (Hz), each
/// crack's length, its band (Hz), its peak at a full gust, and its odds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Flap {
    pub cracks: usize,
    pub flutter: f32,
    pub crack: f32,
    pub low: f32,
    pub high: f32,
    pub gain: f32,
    pub odds: Odds,
}

/// The cloth's slaps, from the heavy hem (slow, long, low cracks) to the
/// light collar and a flag-like flutter. Peaks 0.11–0.2 at a full gust, 0.6
/// of the prototype's for headroom.
#[rustfmt::skip]
pub const FLAPS: [Flap; 8] = [
    Flap { cracks: 3, flutter: 7.0, crack: 0.025, low: 150.0, high: 1200.0, gain: 0.19, odds: Odds::ANY },
    Flap { cracks: 5, flutter: 7.5, crack: 0.022, low: 180.0, high: 1400.0, gain: 0.2, odds: Odds::ANY },
    Flap { cracks: 5, flutter: 8.5, crack: 0.020, low: 220.0, high: 1800.0, gain: 0.18, odds: Odds::ANY },
    Flap { cracks: 4, flutter: 9.5, crack: 0.018, low: 250.0, high: 2200.0, gain: 0.18, odds: Odds::ANY },
    Flap { cracks: 6, flutter: 10.0, crack: 0.016, low: 300.0, high: 2500.0, gain: 0.16, odds: Odds::ANY },
    Flap { cracks: 7, flutter: 11.0, crack: 0.012, low: 400.0, high: 3000.0, gain: 0.13, odds: Odds::ANY },
    Flap { cracks: 3, flutter: 11.5, crack: 0.014, low: 350.0, high: 2800.0, gain: 0.11, odds: Odds::ANY },
    Flap { cracks: 8, flutter: 12.0, crack: 0.010, low: 450.0, high: 3200.0, gain: 0.12, odds: Odds::new(0.75, 0.7) },
];

/// Weeds, grass, leaves or a bush moving: how long, how many grains a
/// second at the thickest, their band (Hz), how often they bunch (Hz), its
/// peak at a full gust, and its odds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rustle {
    pub seconds: f32,
    pub grains: f32,
    pub low: f32,
    pub high: f32,
    pub bunch: f32,
    pub gain: f32,
    pub odds: Odds,
}

/// The rustles, from a few dry ticks of seed heads to a long sweep through a
/// field. Peaks 0.06–0.13 at a full gust.
#[rustfmt::skip]
pub const RUSTLES: [Rustle; 8] = [
    // Dry weeds: sparse, bright crackle.
    Rustle { seconds: 0.9, grains: 450.0, low: 2500.0, high: 8000.0, bunch: 6.0, gain: 0.10, odds: Odds::ANY },
    // Tall grass, a fuller hush in bursts.
    Rustle { seconds: 1.4, grains: 900.0, low: 1200.0, high: 6000.0, bunch: 3.5, gain: 0.10, odds: Odds::ANY },
    // Leaves in a crown: dense and bright.
    Rustle { seconds: 1.8, grains: 1500.0, low: 3000.0, high: 8000.0, bunch: 4.5, gain: 0.08, odds: Odds::ANY },
    // A bush shaken: fewer, lower grains in quick bursts.
    Rustle { seconds: 0.7, grains: 350.0, low: 900.0, high: 5000.0, bunch: 9.0, gain: 0.12, odds: Odds::ANY },
    // Seed heads ticking: very few, high.
    Rustle { seconds: 0.5, grains: 120.0, low: 3500.0, high: 8000.0, bunch: 8.0, gain: 0.06, odds: Odds::ANY },
    // Litter skittering over the ground.
    Rustle { seconds: 0.6, grains: 200.0, low: 600.0, high: 3500.0, bunch: 12.0, gain: 0.10, odds: Odds::ANY },
    // A long sweep through a field, in strong gusts.
    Rustle { seconds: 2.6, grains: 1200.0, low: 1000.0, high: 7000.0, bunch: 2.2, gain: 0.09, odds: Odds::new(0.5, 0.8) },
    // Stiff reeds knocking together.
    Rustle { seconds: 1.2, grains: 700.0, low: 1800.0, high: 6500.0, bunch: 5.0, gain: 0.10, odds: Odds::ANY },
];

/// A tree or branch moving: how long, the wood's pitch (Hz), the pitch's end
/// as a share of its start, the stick-slip pulses a second, its peak at a
/// full gust, and its odds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Creak {
    pub seconds: f32,
    pub pitch: f32,
    pub glide: f32,
    pub slips: f32,
    pub gain: f32,
    pub odds: Odds,
}

/// The creaks, from a dark trunk's groan to a rubbing of boughs. Peaks
/// 0.09–0.16 at a full gust.
#[rustfmt::skip]
pub const CREAKS: [Creak; 5] = [
    Creak { seconds: 1.4, pitch: 160.0, glide: 0.8, slips: 14.0, gain: 0.14, odds: Odds::ANY },
    Creak { seconds: 0.9, pitch: 320.0, glide: 1.25, slips: 22.0, gain: 0.11, odds: Odds::ANY },
    Creak { seconds: 0.7, pitch: 520.0, glide: 0.7, slips: 35.0, gain: 0.09, odds: Odds::ANY },
    Creak { seconds: 1.6, pitch: 250.0, glide: 1.0, slips: 55.0, gain: 0.10, odds: Odds::ANY },
    // A long dark sway, in strong gusts only.
    Creak { seconds: 2.2, pitch: 120.0, glide: 1.3, slips: 9.0, gain: 0.16, odds: Odds::new(0.7, 0.6) },
];

/// How a whistle's pitch and loudness move.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Steady,
    /// Up by a third over its length.
    Rising,
    /// Down by a third over its length.
    Falling,
    /// A fast vibrato, 6.5 Hz.
    Warbling,
    /// Swelling and fading five times a second.
    Pulsing,
    /// Blown so hard it leaps to its octave at the peak.
    Overblown,
    /// Two holes of nearly one size, beating against each other.
    Beating,
}

/// A hole the wind whistles across: its tone, its pitch (Hz; the smaller
/// the hole, the higher), its length, its peak at a full gust, and its odds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Whistle {
    pub tone: Tone,
    pub pitch: f32,
    pub seconds: f32,
    pub gain: f32,
    pub odds: Odds,
}

/// The whistles: common short chirps from any gust worth whistling in,
/// longer calls from gust 0.5, strong calls from 0.75 and rare long moans
/// only in the strongest gusts. Peaks 0.04 (faint) to 0.18 (clear), 0.75 of
/// the prototype's 0.2 for headroom.
#[rustfmt::skip]
pub const WHISTLES: [Whistle; 21] = [
    // Common chirps.
    Whistle { tone: Tone::Steady, pitch: 2600.0, seconds: 0.35, gain: 0.08, odds: Odds::new(0.4, 3.0) },
    Whistle { tone: Tone::Rising, pitch: 3400.0, seconds: 0.3, gain: 0.06, odds: Odds::new(0.4, 3.0) },
    Whistle { tone: Tone::Falling, pitch: 1800.0, seconds: 0.45, gain: 0.09, odds: Odds::new(0.4, 2.5) },
    Whistle { tone: Tone::Pulsing, pitch: 4200.0, seconds: 0.5, gain: 0.05, odds: Odds::new(0.4, 2.0) },
    Whistle { tone: Tone::Steady, pitch: 5000.0, seconds: 0.3, gain: 0.04, odds: Odds::new(0.4, 2.0) },
    Whistle { tone: Tone::Warbling, pitch: 1400.0, seconds: 0.6, gain: 0.09, odds: Odds::new(0.4, 2.0) },
    // Longer calls.
    Whistle { tone: Tone::Steady, pitch: 1150.0, seconds: 1.0, gain: 0.12, odds: Odds::new(0.5, 1.2) },
    Whistle { tone: Tone::Rising, pitch: 1700.0, seconds: 1.2, gain: 0.11, odds: Odds::new(0.5, 1.2) },
    Whistle { tone: Tone::Falling, pitch: 2900.0, seconds: 0.9, gain: 0.08, odds: Odds::new(0.5, 1.2) },
    Whistle { tone: Tone::Warbling, pitch: 2200.0, seconds: 1.4, gain: 0.11, odds: Odds::new(0.5, 1.2) },
    Whistle { tone: Tone::Overblown, pitch: 900.0, seconds: 1.1, gain: 0.12, odds: Odds::new(0.5, 1.2) },
    Whistle { tone: Tone::Beating, pitch: 1600.0, seconds: 1.3, gain: 0.11, odds: Odds::new(0.5, 1.2) },
    Whistle { tone: Tone::Pulsing, pitch: 1250.0, seconds: 1.0, gain: 0.1, odds: Odds::new(0.5, 1.2) },
    Whistle { tone: Tone::Steady, pitch: 3800.0, seconds: 0.8, gain: 0.06, odds: Odds::new(0.5, 1.2) },
    // Strong gusts only.
    Whistle { tone: Tone::Overblown, pitch: 1300.0, seconds: 1.8, gain: 0.15, odds: Odds::new(0.75, 0.8) },
    Whistle { tone: Tone::Rising, pitch: 2400.0, seconds: 1.6, gain: 0.14, odds: Odds::new(0.75, 0.8) },
    Whistle { tone: Tone::Beating, pitch: 3100.0, seconds: 1.5, gain: 0.09, odds: Odds::new(0.75, 0.8) },
    Whistle { tone: Tone::Warbling, pitch: 700.0, seconds: 2.0, gain: 0.17, odds: Odds::new(0.75, 0.8) },
    // Rare long moans in the strongest gusts.
    Whistle { tone: Tone::Steady, pitch: 760.0, seconds: 2.8, gain: 0.18, odds: Odds::new(0.85, 0.3) },
    Whistle { tone: Tone::Falling, pitch: 1050.0, seconds: 2.5, gain: 0.17, odds: Odds::new(0.85, 0.3) },
    Whistle { tone: Tone::Beating, pitch: 880.0, seconds: 2.6, gain: 0.15, odds: Odds::new(0.85, 0.3) },
];

/// A second-order filter from the RBJ cookbook, in transposed direct form
/// II, so it can be retuned between samples.
#[derive(Clone, Copy, Default)]
struct Biquad {
    b: [f32; 3],
    a: [f32; 2],
    z: [f32; 2],
}

#[derive(Clone, Copy)]
enum Pass {
    Low,
    High,
    /// Unit gain at the centre.
    Band,
}

impl Biquad {
    fn new(pass: Pass, frequency: f32, q: f32) -> Self {
        let mut filter = Self::default();
        filter.tune(pass, frequency, q);
        filter
    }

    /// New coefficients; the state stays.
    fn tune(&mut self, pass: Pass, frequency: f32, q: f32) {
        let (sin, cos) = (TAU * frequency / RATE as f32).sin_cos();
        let alpha = sin / (2.0 * q);
        let a0 = 1.0 + alpha;
        let b = match pass {
            Pass::Low => [(1.0 - cos) / 2.0, 1.0 - cos, (1.0 - cos) / 2.0],
            Pass::High => [(1.0 + cos) / 2.0, -(1.0 + cos), (1.0 + cos) / 2.0],
            Pass::Band => [alpha, 0.0, -alpha],
        };
        self.b = b.map(|v| v / a0);
        self.a = [-2.0 * cos / a0, (1.0 - alpha) / a0];
    }

    fn run(&mut self, x: f32) -> f32 {
        let y = self.b[0] * x + self.z[0];
        self.z[0] = self.b[1] * x - self.a[0] * y + self.z[1];
        self.z[1] = self.b[2] * x - self.a[1] * y;
        y
    }
}

/// A band from `low` to `high` Hz: Butterworth high- and low-passes in turn.
struct Band([Biquad; 2]);

impl Band {
    fn new(low: f32, high: f32) -> Self {
        Self([
            Biquad::new(Pass::High, low, FRAC_1_SQRT_2),
            Biquad::new(Pass::Low, high, FRAC_1_SQRT_2),
        ])
    }

    fn run(&mut self, x: f32) -> f32 {
        let [high, low] = &mut self.0;
        low.run(high.run(x))
    }
}

/// Samples in `seconds`.
fn sample_count(seconds: f32) -> usize {
    (seconds * RATE as f32) as usize
}

/// White noise in `[-1, 1)`.
fn white(rng: &mut XorShift64) -> f32 {
    rng.next_f32() * 2.0 - 1.0
}

/// A variant's own seed, from two of its numbers.
fn seed(a: f32, b: f32) -> u64 {
    (u64::from(a.to_bits()) << 32) ^ u64::from(b.to_bits())
}

/// `sound` scaled to peak at 1, so a variant's volume is its peak.
fn to_peak(mut sound: Vec<f32>) -> Vec<f32> {
    let peak = sound.iter().fold(0.0f32, |m, s| m.max(s.abs()));
    if peak > 0.0 {
        sound.iter_mut().for_each(|s| *s /= peak);
    }
    sound
}

impl Puff {
    /// A puff: band-passed noise rising fast and dying away.
    ///
    /// The one-shot, peaking at 1: its volume is the peak it plays at.
    pub fn samples(&self) -> Vec<f32> {
        let count = sample_count(self.seconds);
        let mut rng = XorShift64::new(seed(self.low, self.seconds));
        let mut band = Band::new(self.low, self.low * self.width);
        let sound = (0..count)
            .map(|i| {
                let k = i as f32 / count as f32;
                // Its last twentieth closes it to rest.
                let close = ((1.0 - k) * 20.0).min(1.0);
                let envelope = (1.0 - (-k * self.rise).exp()) * (-k * 4.5).exp() * close;
                band.run(white(&mut rng)) * envelope
            })
            .collect();
        to_peak(sound)
    }
}

impl Flap {
    /// A cluster of cloth's cracks: short band-passed snaps at its flutter,
    /// each a little off the beat and of its own strength.
    ///
    /// The one-shot, peaking at 1: its volume is the peak it plays at. A flap
    /// of no cracks is an empty clip.
    pub fn samples(&self) -> Vec<f32> {
        if self.cracks == 0 {
            return Vec::new();
        }
        let gap = 1.0 / self.flutter;
        let crack = sample_count(self.crack);
        let mut sound = vec![0.0; sample_count((self.cracks - 1) as f32 * gap + self.crack + 0.03)];
        let mut rng = XorShift64::new(seed(self.flutter, self.crack));
        for c in 0..self.cracks {
            let start = sample_count(0.01 + c as f32 * gap + rng.range(-0.01, 0.01));
            let strength = rng.range(0.6, 1.0);
            let mut band = Band::new(self.low, self.high);
            for (i, slot) in sound[start..].iter_mut().take(crack).enumerate() {
                let k = i as f32 / crack as f32;
                let envelope = (-k * 9.0).exp() * (1.0 - (-k * 60.0).exp());
                *slot += band.run(white(&mut rng)) * envelope * strength;
            }
        }
        to_peak(sound)
    }
}

impl Whistle {
    /// A whistle: noise through a narrow resonance at the hole's pitch (and, as
    /// its tone has it, its octave or its twin), wavering, swelling and fading.
    ///
    /// The one-shot, peaking at 1: its volume is the peak it plays at.
    pub fn samples(&self) -> Vec<f32> {
        let count = sample_count(self.seconds);
        let mut rng = XorShift64::new(seed(self.pitch, self.seconds));
        let drift = rng.range(0.0, TAU);
        // A beating pair rings longer, so the two pitches beat audibly.
        let q = if self.tone == Tone::Beating {
            160.0
        } else {
            60.0
        };
        let mut holes = [Biquad::default(); 2];
        let sound = (0..count)
            .map(|i| {
                let t = i as f32 / RATE as f32;
                let k = i as f32 / count as f32;
                // Retuned every 32 samples: often enough for a smooth glide.
                if i % 32 == 0 {
                    let pitches = whistle_pitches(self, k, t, drift);
                    for (hole, pitch) in holes.iter_mut().zip(pitches) {
                        hole.tune(Pass::Band, pitch, q);
                    }
                }
                let noise = white(&mut rng);
                let [first, second] = holes.each_mut().map(|hole| hole.run(noise));
                let swell = (PI * k).sin().powi(2);
                let voice = match self.tone {
                    Tone::Overblown => first * (1.0 - 0.7 * swell) + second * 0.8 * swell,
                    Tone::Beating => (first + second) * 0.5,
                    Tone::Pulsing => first * (0.55 + 0.45 * (TAU * 5.0 * t).sin()),
                    _ => first,
                };
                voice * swell
            })
            .collect();
        to_peak(sound)
    }
}

/// A whistle's two pitches `k` of the way through it, `t` seconds in: the
/// hole's, wavering, and its octave (overblown) or its twin (beating).
fn whistle_pitches(spec: &Whistle, k: f32, t: f32, drift: f32) -> [f32; 2] {
    let waver = 1.0 + 0.02 * (TAU * 3.1 * t).sin() + 0.012 * (TAU * 0.7 * t + drift).sin();
    let glide = match spec.tone {
        Tone::Rising => 0.85 + 0.3 * k,
        Tone::Falling => 1.15 - 0.3 * k,
        Tone::Warbling => 1.0 + 0.05 * (TAU * 6.5 * t).sin(),
        _ => 1.0,
    };
    let pitch = spec.pitch * waver * glide;
    let second = match spec.tone {
        Tone::Overblown => pitch * 2.0,
        Tone::Beating => pitch + 6.0,
        _ => pitch,
    };
    [pitch, second]
}

impl Rustle {
    /// A rustle: grains of weed, leaf or seed head, each a tiny click through the
    /// band, bunched at the rustle's rhythm and swelling and fading over the
    /// clip. Sparse enough to stay crackle, never a smooth hiss.
    ///
    /// The one-shot, peaking at 1: its volume is the peak it plays at.
    pub fn samples(&self) -> Vec<f32> {
        let count = sample_count(self.seconds);
        let mut rng = XorShift64::new(seed(self.grains, self.seconds));
        let phase = rng.range(0.0, TAU);
        let mut band = Band::new(self.low, self.high);
        let sound = (0..count)
            .map(|i| {
                let t = i as f32 / RATE as f32;
                let swell = (PI * i as f32 / count as f32).sin().powi(2);
                let bunch = (0.5 + 0.5 * (TAU * self.bunch * t + phase).sin()).powi(2);
                let odds = self.grains / RATE as f32 * swell * bunch;
                let grain = if rng.next_f32() < odds {
                    rng.range(-1.0, 1.0) * swell.sqrt()
                } else {
                    0.0
                };
                band.run(grain)
            })
            .collect();
        to_peak(sound)
    }
}

impl Creak {
    /// A creak: a wooden resonance plucked by stick-slip pulses, each a little
    /// off the beat, its pitch gliding, swelling and fading.
    ///
    /// The one-shot, peaking at 1: its volume is the peak it plays at.
    pub fn samples(&self) -> Vec<f32> {
        let count = sample_count(self.seconds);
        let mut rng = XorShift64::new(seed(self.pitch, self.seconds));
        let mut wood = Biquad::default();
        let (mut phase, mut pace) = (0.0f32, 1.0f32);
        let sound = (0..count)
            .map(|i| {
                let k = i as f32 / count as f32;
                if i % 32 == 0 {
                    let pitch = self.pitch * (1.0 + (self.glide - 1.0) * k);
                    wood.tune(Pass::Band, pitch, 14.0);
                }
                phase += self.slips / RATE as f32 * pace;
                let slip = if phase >= 1.0 {
                    phase -= 1.0;
                    pace = rng.range(0.6, 1.4);
                    rng.range(0.5, 1.0)
                } else {
                    0.0
                };
                let swell = (PI * k).sin().powi(2);
                wood.run(slip + 0.02 * white(&mut rng)) * swell
            })
            .collect();
        to_peak(sound)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rms(samples: &[f32]) -> f32 {
        (samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32).sqrt()
    }

    fn peak(samples: &[f32]) -> f32 {
        samples.iter().fold(0.0, |m, s| m.max(s.abs()))
    }

    /// Zero crossings a second: about twice the pitch of a narrow band.
    fn crossings(samples: &[f32]) -> f32 {
        let flips = samples
            .windows(2)
            .filter(|w| (w[0] < 0.0) != (w[1] < 0.0))
            .count();
        flips as f32 * RATE as f32 / samples.len() as f32
    }

    /// The least and the most of `values`.
    fn span(values: Vec<f32>) -> (f32, f32) {
        values
            .iter()
            .fold((f32::MAX, 0.0f32), |(lo, hi), &v| (lo.min(v), hi.max(v)))
    }

    #[test]
    // Whistles of every kind: pitches from 700 Hz to 5 kHz, lengths from a
    // 0.3 s chirp to 2.5 s or longer, every tone, faint to clear, common to
    // rare, some only in the strongest gusts.
    fn the_whistles_are_all_kinds() {
        let (low, high) = span(WHISTLES.iter().map(|w| w.pitch).collect());
        assert!(low <= 760.0 && high >= 4800.0, "{low} {high}");
        let (short, long) = span(WHISTLES.iter().map(|w| w.seconds).collect());
        assert!(short <= 0.3 && long >= 2.5, "{short} {long}");
        let (faint, clear) = span(WHISTLES.iter().map(|w| w.gain).collect());
        assert!(clear >= 4.0 * faint, "{faint} {clear}");
        let (rare, common) = span(WHISTLES.iter().map(|w| w.odds.weight).collect());
        assert!(common >= 6.0 * rare, "{rare} {common}");
        assert!(WHISTLES.iter().any(|w| w.odds.gust >= 0.85));
        for tone in [
            Tone::Steady,
            Tone::Rising,
            Tone::Falling,
            Tone::Warbling,
            Tone::Pulsing,
            Tone::Overblown,
            Tone::Beating,
        ] {
            assert!(WHISTLES.iter().any(|w| w.tone == tone), "{tone:?}");
        }
        // The puffs and the slaps vary too.
        let (small, big) = span(PUFFS.iter().map(|p| p.seconds).collect());
        assert!(small <= 0.25 && big >= 0.7, "{small} {big}");
        let (dark, bright) = span(PUFFS.iter().map(|p| p.low).collect());
        assert!(bright >= 2.0 * dark, "{dark} {bright}");
        let (slow, fast) = span(FLAPS.iter().map(|f| f.flutter).collect());
        assert!(slow <= 7.0 && fast >= 12.0, "{slow} {fast}");
        let (few, many) = span(FLAPS.iter().map(|f| f.cracks as f32).collect());
        assert!(few <= 3.0 && many >= 8.0, "{few} {many}");
    }

    #[test]
    // The weeds and the trees vary too: rustles short and long, sparse and
    // thick, dark and bright; creaks low and high, rising and falling.
    fn the_rustles_and_creaks_are_all_kinds() {
        let (short, long) = span(RUSTLES.iter().map(|r| r.seconds).collect());
        assert!(short <= 0.6 && long >= 2.4, "{short} {long}");
        let (sparse, thick) = span(RUSTLES.iter().map(|r| r.grains).collect());
        assert!(thick >= 8.0 * sparse, "{sparse} {thick}");
        let (dark, bright) = span(RUSTLES.iter().map(|r| r.low).collect());
        assert!(bright >= 4.0 * dark, "{dark} {bright}");
        assert!(RUSTLES.iter().any(|r| r.odds.gust >= 0.5));
        let (low, high) = span(CREAKS.iter().map(|c| c.pitch).collect());
        assert!(high >= 4.0 * low, "{low} {high}");
        assert!(CREAKS.iter().any(|c| c.glide < 0.9));
        assert!(CREAKS.iter().any(|c| c.glide > 1.1));
        assert!(CREAKS.iter().any(|c| c.odds.gust >= 0.7));
    }

    #[test]
    // A steady whistle sings at its hole's pitch: the smaller, the higher.
    fn a_whistle_sings_at_its_pitch() {
        for spec in WHISTLES.iter().filter(|w| w.tone == Tone::Steady) {
            let sound = spec.samples();
            assert_eq!(
                sound.len(),
                (spec.seconds * RATE as f32) as usize,
                "{}",
                spec.pitch
            );
            // The loud middle half, where the envelope holds.
            let middle = &sound[sound.len() / 4..sound.len() * 3 / 4];
            let pitch = crossings(middle) / 2.0;
            assert!(
                (pitch / spec.pitch - 1.0).abs() < 0.1,
                "{} sings at {pitch}",
                spec.pitch
            );
        }
    }

    #[test]
    // A flap of one's own with no cracks is silent, not a panic (debug) or a
    // wrapped length (release).
    fn a_flap_of_no_cracks_is_an_empty_clip() {
        let none = Flap {
            cracks: 0,
            ..FLAPS[0]
        };
        assert!(none.samples().is_empty());
    }

    #[test]
    // Every one-shot starts and ends at rest and peaks at 1 (its gain is
    // its volume); a puff rises within a quarter of its length.
    fn the_one_shots_are_whole() {
        let clips = PUFFS
            .iter()
            .map(Puff::samples)
            .chain(FLAPS.iter().map(Flap::samples))
            .chain(WHISTLES.iter().map(Whistle::samples))
            .chain(RUSTLES.iter().map(Rustle::samples))
            .chain(CREAKS.iter().map(Creak::samples));
        for clip in clips {
            assert!((peak(&clip) - 1.0).abs() < 1e-4, "{}", peak(&clip));
            assert!(clip[0].abs() < 0.05 && clip[clip.len() - 1].abs() < 0.05);
        }
        for spec in &PUFFS {
            let clip = spec.samples();
            let top = clip
                .iter()
                .position(|s| s.abs() > 0.5)
                .expect("a puff rises");
            assert!(top < clip.len() / 4, "{} {top}", spec.seconds);
        }
    }

    /// How spiky `sound` is: its peak over its RMS. Smooth noise (a hiss,
    /// the water that was taken out) has about 4; grains and clicks far more.
    fn crest(sound: &[f32]) -> f32 {
        peak(sound) / rms(sound)
    }

    #[test]
    // A rustle is grains, not a hiss: spiky, with silence between its
    // bursts. A creak is pulses: its loudness rises and falls with each slip.
    fn rustles_are_grainy_and_creaks_are_pulsed() {
        for spec in &RUSTLES {
            let sound = spec.samples();
            assert!(
                crest(&sound) > 6.0,
                "{} grains: {}",
                spec.grains,
                crest(&sound)
            );
        }
        for spec in &CREAKS {
            let sound = spec.samples();
            let middle = &sound[sound.len() / 4..sound.len() * 3 / 4];
            // Loudness over 4 ms windows: it must dip well below its peaks.
            let window = RATE as usize / 250;
            let loud: Vec<f32> = middle.chunks(window).map(rms).collect();
            let (quiet, top) = span(loud);
            assert!(quiet < 0.3 * top, "{} Hz: {quiet} {top}", spec.pitch);
        }
    }
}
