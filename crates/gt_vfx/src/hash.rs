//! Stateless hashes that seed the effects.

/// SplitMix64's finalizer: a stateless, well-spread hash.
pub fn mix(x: u64) -> u64 {
    let x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    let x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

/// The top 24 bits of a hash as a float in `[0, 1)`.
pub fn unit(hash: u64) -> f32 {
    (hash >> 40) as f32 / (1u64 << 24) as f32
}

/// A copy of `gt_terrain::noise::lattice_hash` (no crate depends on another): the same three
/// numbers give the same value, in 0..=1.
pub(crate) fn lattice_hash(ix: i32, iz: i32, seed: u32) -> f32 {
    let mut h = (ix as u32).wrapping_mul(0x8da6_b343)
        ^ (iz as u32).wrapping_mul(0xd816_3841)
        ^ seed.wrapping_mul(0xcb1a_b31f);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2c1b_3c6d);
    h ^= h >> 12;
    h as f32 / u32::MAX as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mix_is_splitmix64() {
        // SplitMix64's first output from seed 0.
        assert_eq!(mix(0), 0xE220_A839_7B1D_CDAF);
        assert_ne!(mix(1), mix(0));
    }

    #[test]
    fn unit_lies_in_zero_to_one() {
        assert_eq!(unit(0), 0.0);
        assert!(unit(u64::MAX) < 1.0);
        assert_eq!(unit(1 << 63), 0.5);
    }

    #[test]
    fn lattice_hash_keeps_gt_terrains_values() {
        assert_eq!(lattice_hash(0, 0, 0), 0.0);
        assert_eq!(lattice_hash(1, -2, 7).to_bits(), 0x3e0a_f3f7);
        assert_eq!(
            lattice_hash(-123_456, 789, 0x1972_2016).to_bits(),
            0x3d67_6f24
        );
    }
}
