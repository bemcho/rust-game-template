use std::sync::Arc;

/// `samples` as a RIFF/WAVE file: mono, 16-bit PCM, each clamped to ±1. The header
/// declares `sample_count` samples: pass the iterator's length.
pub fn encode_wav(
    rate: u32,
    sample_count: usize,
    samples: impl IntoIterator<Item = f32>,
) -> Arc<[u8]> {
    let len = 2 * sample_count as u32;
    let mut out = Vec::with_capacity(44 + len as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(2 * rate).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&len.to_le_bytes());
    for value in samples {
        out.extend_from_slice(&((value.clamp(-1.0, 1.0) * i16::MAX as f32) as i16).to_le_bytes());
    }
    out.into()
}

/// Silent samples that lead a one-shot clip, so that Bevy plays all of it at its pitch.
///
/// Engine fact (Bevy 0.20.1, rodio 0.22.2, any clip whose rate is not 48,000 Hz, as the
/// 22,050 Hz of [`RATE`](crate::RATE), on any output): `bevy_audio` makes a `Player` on the mixer
/// (`Player::connect_new`) and only then appends the decoder. The mixer sets up its rate
/// converter on that moment's span of the still empty queue, whose `Empty` source always says
/// 512 samples at 48,000 Hz (rodio `source/empty.rs`), whatever the output's rate, so the
/// clip's first 512 samples are converted as if they were 48 kHz: about 2.2 times too fast on a
/// 48 kHz output, where they play unconverted. A
/// one-shot shorter than a thousand samples is nearly all of it (the 771-sample `menu_tick`).
/// Leading the clip with 512 zeros puts the unconverted span on silence, for 10.7 ms of latency
/// and 1,024 bytes. A loop is not primed (a lead would be a gap at every seam; only its first
/// 512 samples are fast, for about 10 ms). Found in `audio-rate-investigation.md` of the Roadside reports
/// (see `arch-readme.md`, `gt_synth`).
///
/// It may go once `bevy_audio` appends before the mixer adds the player (`Player::new`, the
/// appends, then `Mixer::add`), upstream or by a `[patch]`: prove it by playing a 22,050 Hz
/// clip on a 48 kHz output and finding its first 512 samples converted.
pub const PRIME_SAMPLES: usize = 512;

/// A one-shot `wav` from [`encode_wav`] with [`PRIME_SAMPLES`] zeros before its samples, the
/// sizes in its header grown to match. Prime a one-shot once, and never a loop; the stock
/// one-shots (`once`, `footstep`, `step`, `door`, `voice`, `boom`, `burst`, the menu and ready
/// cues) are primed already, and `render` is not, for it makes loops too.
///
/// # Panics
///
/// If `wav` is shorter than the 44-byte header of [`encode_wav`], or has no `data` tag where
/// that header has it (a file that did not come from [`encode_wav`]).
pub fn primed(wav: &[u8]) -> Arc<[u8]> {
    assert!(
        wav.len() >= 44 && &wav[36..40] == b"data",
        "primed wants a file from encode_wav"
    );
    let (header, data) = wav.split_at(44);
    let lead = 2 * PRIME_SAMPLES;
    let mut out = Vec::with_capacity(wav.len() + lead);
    out.extend_from_slice(header);
    out.resize(44 + lead, 0);
    out.extend_from_slice(data);
    // The size of the file after its first eight bytes, and of the samples.
    for at in [4, 40] {
        let size = u32::from_le_bytes([out[at], out[at + 1], out[at + 2], out[at + 3]]);
        out[at..at + 4].copy_from_slice(&(size + lead as u32).to_le_bytes());
    }
    out.into()
}

/// A clip's samples as a test reads them: the 16-bit values scaled into ±1.
#[cfg(test)]
pub(crate) fn samples(wav: &[u8]) -> Vec<f32> {
    wav[44..]
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| i16::from_le_bytes([pair[0], pair[1]]) as f32 / i16::MAX as f32)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::RATE;

    fn u16_at(wav: &[u8], at: usize) -> u16 {
        u16::from_le_bytes([wav[at], wav[at + 1]])
    }

    fn u32_at(wav: &[u8], at: usize) -> u32 {
        u32::from_le_bytes([wav[at], wav[at + 1], wav[at + 2], wav[at + 3]])
    }

    #[test]
    fn the_header_is_pcm_mono_16_bit_at_its_rate() {
        let wav = encode_wav(RATE, 1000, [0.0; 1000]);
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(&wav[8..12], b"WAVE");
        assert_eq!(&wav[12..16], b"fmt ");
        assert_eq!(&wav[36..40], b"data");
        // Data chunk size must match the declared length.
        assert_eq!(u32_at(&wav, 40), 2000);

        let wav = encode_wav(48_000, 4, [0.0; 4]);
        // The sizes of the file and of the samples.
        assert_eq!((u32_at(&wav, 4), u32_at(&wav, 40)), (44, 8));
        // PCM, one channel, 16 bits, the rate and the bytes a second.
        assert_eq!(
            (u16_at(&wav, 20), u16_at(&wav, 22), u16_at(&wav, 34)),
            (1, 1, 16)
        );
        assert_eq!((u32_at(&wav, 24), u32_at(&wav, 28)), (48_000, 96_000));
    }

    #[test]
    fn a_primed_clip_is_the_same_clip_after_silence() {
        let raw = encode_wav(RATE, 4, [0.5, -0.5, 1.0, -1.0]);
        let clip = primed(&raw);
        let lead = 2 * PRIME_SAMPLES;
        assert_eq!(clip.len(), raw.len() + lead);
        // The header says what the file holds now, and is otherwise the same.
        assert_eq!(
            (u32_at(&clip, 4), u32_at(&clip, 40)),
            (u32_at(&raw, 4) + lead as u32, 8 + lead as u32)
        );
        assert_eq!(clip[8..40], raw[8..40]);
        assert!(clip[44..44 + lead].iter().all(|&byte| byte == 0));
        assert_eq!(clip[44 + lead..], raw[44..]);
        assert_eq!(
            samples(&clip)[PRIME_SAMPLES..],
            samples(&raw)[..],
            "the samples follow the lead whole"
        );
    }

    #[test]
    fn an_empty_clip_is_primed_to_the_lead_alone() {
        let clip = primed(&encode_wav(RATE, 0, []));
        let lead = 2 * PRIME_SAMPLES as u32;
        assert_eq!(clip.len(), 44 + lead as usize);
        assert_eq!((u32_at(&clip, 4), u32_at(&clip, 40)), (36 + lead, lead));
    }

    #[test]
    #[should_panic(expected = "primed wants a file from encode_wav")]
    fn a_file_that_is_not_from_encode_wav_is_refused() {
        // A WAV with a `LIST` chunk before its `data`: the tag is not where the header has it.
        let mut foreign = encode_wav(RATE, 4, [0.0; 4]).to_vec();
        foreign[36..40].copy_from_slice(b"LIST");
        primed(&foreign);
    }

    #[test]
    fn samples_are_clamped_and_scaled() {
        let wav = encode_wav(RATE, 4, [0.0, 1.0, -1.0, 2.0]);
        assert_eq!(wav.len(), 44 + 8);
        let values = [44, 46, 48, 50].map(|at| i16::from_le_bytes([wav[at], wav[at + 1]]));
        assert_eq!(values, [0, 32767, -32767, 32767]);
    }
}
