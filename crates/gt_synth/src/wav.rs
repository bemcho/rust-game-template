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
    fn samples_are_clamped_and_scaled() {
        let wav = encode_wav(RATE, 4, [0.0, 1.0, -1.0, 2.0]);
        assert_eq!(wav.len(), 44 + 8);
        let values = [44, 46, 48, 50].map(|at| i16::from_le_bytes([wav[at], wav[at + 1]]));
        assert_eq!(values, [0, 32767, -32767, 32767]);
    }
}
