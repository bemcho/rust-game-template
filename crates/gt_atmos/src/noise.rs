//! The helpers the other modules share. `smoothstep` and `lattice_hash` are copies of
//! `gt_terrain::noise`'s, since no crate depends on another. `mix` is glam's order of
//! blending, `lerp` the monotonic one: each place keeps the one it always had, so the
//! numbers stay bit for bit.

/// Deterministic hash of a lattice point, in `0..=1`: the same three numbers always give
/// the same value. Also a seeded scatter: pick by comparing it with a fraction.
pub(crate) fn lattice_hash(ix: i32, iz: i32, seed: u32) -> f32 {
    let mut h = (ix as u32).wrapping_mul(0x8da6_b343)
        ^ (iz as u32).wrapping_mul(0xd816_3841)
        ^ seed.wrapping_mul(0xcb1a_b31f);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2c1b_3c6d);
    h ^= h >> 12;
    h as f32 / u32::MAX as f32
}

/// 0 at `edge0`, 1 at `edge1` and an S-curve between, clamped outside them.
/// `edge0` may be the larger one, which makes the curve fall. The edges must differ.
pub(crate) fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The monotonic form: the gust's length and peak.
pub(crate) fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// glam's `lerp` order: blends and exposure.
pub(crate) fn mix(a: f32, b: f32, t: f32) -> f32 {
    a * (1.0 - t) + b * t
}

/// [`mix`] of each component.
pub(crate) fn mix3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [0, 1, 2].map(|i| mix(a[i], b[i], t))
}

/// [`mix`] of each component.
pub(crate) fn mix2(a: [f32; 2], b: [f32; 2], t: f32) -> [f32; 2] {
    [0, 1].map(|i| mix(a[i], b[i], t))
}

/// The vector of length `k` at `angle` from the x axis: glam's `from_angle(angle) * k`.
pub(crate) fn from_angle_times(angle: f32, k: f32) -> [f32; 2] {
    let (s, c) = angle.sin_cos();
    [c * k, s * k]
}

/// `v` turned by `angle`: glam's `from_angle(angle).rotate(v)`.
pub(crate) fn rotate_by(angle: f32, v: [f32; 2]) -> [f32; 2] {
    let (s, c) = angle.sin_cos();
    [c * v[0] - s * v[1], s * v[0] + c * v[1]]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lattice_hash_keeps_its_values() {
        assert_eq!(lattice_hash(0, 0, 0), 0.0);
        assert_eq!(lattice_hash(1, -2, 7).to_bits(), 0x3e0a_f3f7);
        assert_eq!(
            lattice_hash(-123_456, 789, 0x1972_2016).to_bits(),
            0x3d67_6f24
        );
    }

    #[test]
    fn smoothstep_clamps() {
        assert_eq!(smoothstep(0.0, 1.0, -1.0), 0.0);
        assert_eq!(smoothstep(0.0, 1.0, 2.0), 1.0);
        assert_eq!(smoothstep(0.0, 1.0, 0.5), 0.5);
        assert_eq!(smoothstep(1.0, 0.0, 0.25), 0.84375); // falling edges
    }

    #[test]
    fn lerp_and_mix_differ_in_order() {
        assert_eq!(lerp(2.0, 6.0, 0.0), 2.0);
        assert_eq!(lerp(2.0, 6.0, 1.0), 6.0);
        assert_eq!(mix(2.0, 6.0, 0.0), 2.0);
        assert_eq!(mix(2.0, 6.0, 1.0), 6.0);
        // Variables, so nothing is folded at compile time.
        let (a, b, t) = (0.1_f32, 0.7_f32, 0.3_f32);
        assert_eq!(lerp(a, b, t).to_bits(), (a + (b - a) * t).to_bits());
        assert_eq!(mix(a, b, t).to_bits(), (a * (1.0 - t) + b * t).to_bits());
    }
}
