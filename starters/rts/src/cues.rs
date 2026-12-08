//! The cue clips, synthesized here and WAV-encoded in memory: the starter ships
//! no audio files.

use std::f32::consts::TAU;

/// Samples a second of every clip.
pub const RATE: u32 = 48_000;

/// A clip rises over this many samples, 2 ms.
const FADE_IN: usize = (RATE / 500) as usize;
/// A clip falls this many e-folds from its start to its end.
const DECAY: f32 = 4.0;

/// What a cue says.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CueKind {
    /// The selection changed.
    Select,
    /// Units were ordered off.
    Order,
    /// There was nothing to do it with, or nowhere to do it.
    Refused,
    /// A building was placed.
    Build,
    /// A building was removed.
    Raze,
    /// A unit's order ended.
    Arrive,
}

impl CueKind {
    /// Every kind, so that `kind as usize` is its place here.
    pub const ALL: [CueKind; 6] = [
        Self::Select,
        Self::Order,
        Self::Refused,
        Self::Build,
        Self::Raze,
        Self::Arrive,
    ];

    /// Its clip: mono samples at [`RATE`], the same on every run.
    pub fn samples(self) -> Vec<f32> {
        let mut noise = noise();
        match self {
            Self::Select => shaped(40, 0.7, |t| sine(1200.0, t)),
            Self::Order => [660.0, 880.0]
                .into_iter()
                .flat_map(|pitch| shaped(60, 0.7, |t| sine(pitch, t)))
                .collect(),
            // A sine driven into a near square: a buzz.
            Self::Refused => shaped(150, 0.5, |t| (4.0 * sine(180.0, t)).clamp(-1.0, 1.0)),
            Self::Build => shaped(200, 0.8, |t| 0.7 * sine(90.0, t) + 0.3 * noise()),
            Self::Raze => shaped(300, 0.7, |_| noise()),
            Self::Arrive => shaped(60, 0.6, |t| sine(300.0, t)),
        }
    }
}

/// `samples` as a RIFF/WAVE file: mono, 16-bit PCM, clamped to ±1.
pub fn encode_wav(samples: &[f32], rate: u32) -> Vec<u8> {
    let data = 2 * samples.len() as u32;
    let mut wav = Vec::with_capacity(44 + data as usize);
    wav.extend(b"RIFF");
    wav.extend((36 + data).to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16_u32.to_le_bytes()); // the size of the format
    wav.extend(1_u16.to_le_bytes()); // PCM
    wav.extend(1_u16.to_le_bytes()); // one channel
    wav.extend(rate.to_le_bytes());
    wav.extend((2 * rate).to_le_bytes()); // bytes a second
    wav.extend(2_u16.to_le_bytes()); // bytes a frame
    wav.extend(16_u16.to_le_bytes()); // bits a sample
    wav.extend(b"data");
    wav.extend(data.to_le_bytes());
    for sample in samples {
        let value = (sample.clamp(-1.0, 1.0) * f32::from(i16::MAX)) as i16;
        wav.extend(value.to_le_bytes());
    }
    wav
}

/// `ms` milliseconds of `wave` (of the time in seconds, within ±1) at `level`,
/// with a 2 ms fade in and an exponential fade out, so that it does not click.
fn shaped(ms: u32, level: f32, mut wave: impl FnMut(f32) -> f32) -> Vec<f32> {
    let length = (RATE / 1000 * ms) as usize;
    (0..length)
        .map(|i| {
            // To the fourth power: next to silent for the first millisecond.
            let fade_in = (i as f32 / FADE_IN as f32).min(1.0).powi(4);
            let fade_out = (-DECAY * i as f32 / length as f32).exp();
            level * fade_in * fade_out * wave(i as f32 / RATE as f32)
        })
        .collect()
}

fn sine(pitch: f32, t: f32) -> f32 {
    (TAU * pitch * t).sin()
}

/// White noise within ±1, by Marsaglia's xorshift from a fixed seed.
fn noise() -> impl FnMut() -> f32 {
    let mut state = 0x9E37_79B9_u32;
    move || {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        2.0 * (state as f32 / u32::MAX as f32) - 1.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_clip_is_short_clean_and_audible() {
        for k in CueKind::ALL {
            let s = k.samples();
            let ms = s.len() as f32 * 1000.0 / RATE as f32;
            assert!((30.0..=400.0).contains(&ms), "{k:?} {ms}");
            let peak = s.iter().fold(0.0f32, |m, x| m.max(x.abs()));
            let rms = (s.iter().map(|x| x * x).sum::<f32>() / s.len() as f32).sqrt();
            assert!(
                s.iter().all(|x| x.is_finite()) && (0.3..=0.9).contains(&peak) && rms > 0.05,
                "{k:?} peak {peak} rms {rms}"
            );
            // The first and the last millisecond.
            let mut ends = s[..48].iter().chain(&s[s.len() - 48..]);
            assert!(ends.all(|x| x.abs() < 0.05), "{k:?} clicks");
        }
    }

    #[test]
    fn all_lists_the_kinds_by_their_index() {
        for (index, kind) in CueKind::ALL.into_iter().enumerate() {
            assert_eq!(kind as usize, index);
        }
    }

    #[test]
    fn the_wav_header_is_pcm_mono_16_bit() {
        let w = encode_wav(&[0.0, 1.0, -1.0, 2.0], RATE);
        assert_eq!(w.len(), 44 + 8);
        assert_eq!(
            (&w[0..4], &w[8..12], &w[12..16], &w[36..40]),
            (&b"RIFF"[..], &b"WAVE"[..], &b"fmt "[..], &b"data"[..])
        );
        let u16_at = |at: usize| u16::from_le_bytes([w[at], w[at + 1]]);
        let u32_at = |at: usize| u32::from_le_bytes([w[at], w[at + 1], w[at + 2], w[at + 3]]);
        // The sizes of the file and of the samples.
        assert_eq!((u32_at(4), u32_at(40)), (44, 8));
        // PCM, one channel, its rate and 16 bits.
        assert_eq!((u16_at(20), u16_at(22), u16_at(34)), (1, 1, 16));
        assert_eq!((u32_at(24), u32_at(28)), (48_000, 96_000));
        let samples = [44, 46, 48, 50].map(|at| i16::from_le_bytes([w[at], w[at + 1]]));
        assert_eq!(samples, [0, 32767, -32767, 32767]);
    }
}
