//! Seeded value noise on the ground plane, for height functions.

/// Offset between octaves, so that their lattices do not line up.
const OCTAVE_OFFSET: [f32; 2] = [7.13, 3.17];

/// Smoothly interpolated noise in `0..=1` over a lattice of spacing 1.
///
/// Scale `at` to choose the size of the features. The same input always gives the
/// same value.
pub fn value_noise(at: [f32; 2], seed: u32) -> f32 {
    let [x, z] = at;
    let (ix, iz) = (x.floor(), z.floor());
    let (ux, uz) = (fade(x - ix), fade(z - iz));
    let (ix, iz) = (ix as i32, iz as i32);
    let corner = |dx, dz| lattice_hash(ix.wrapping_add(dx), iz.wrapping_add(dz), seed);

    let near = lerp(corner(0, 0), corner(1, 0), ux);
    let far = lerp(corner(0, 1), corner(1, 1), ux);
    // The clamp only removes rounding error.
    lerp(near, far, uz).clamp(0.0, 1.0)
}

/// Fractal noise in `0..=1`: `octaves` layers of [`value_noise`], each with half
/// the amplitude and twice the frequency of the one before. 0 octaves counts as 1.
pub fn fbm(at: [f32; 2], seed: u32, octaves: u32) -> f32 {
    let mut sum = 0.0;
    let mut norm = 0.0;
    let mut amplitude = 1.0;
    let mut frequency = 1.0;
    for octave in 0..octaves.max(1) {
        let sample = [0, 1].map(|axis| at[axis] * frequency + octave as f32 * OCTAVE_OFFSET[axis]);
        sum += amplitude * value_noise(sample, seed);
        norm += amplitude;
        amplitude *= 0.5;
        frequency *= 2.0;
    }
    sum / norm
}

/// 0 at `edge0`, 1 at `edge1` and an S-curve between, clamped outside them.
/// `edge0` may be the larger one, which makes the curve fall. The edges must differ.
pub fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Deterministic hash of a lattice point, in `0..=1`: the same three numbers always give
/// the same value. Also a seeded scatter: pick by comparing it with a fraction.
pub fn lattice_hash(ix: i32, iz: i32, seed: u32) -> f32 {
    let mut h = (ix as u32).wrapping_mul(0x8da6_b343)
        ^ (iz as u32).wrapping_mul(0xd816_3841)
        ^ seed.wrapping_mul(0xcb1a_b31f);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2c1b_3c6d);
    h ^= h >> 12;
    h as f32 / u32::MAX as f32
}

/// Quintic ease, which keeps curvature continuous across lattice lines.
fn fade(t: f32) -> f32 {
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `count` scattered points within 5000 m of the origin.
    fn points(count: u32) -> impl Iterator<Item = [f32; 2]> {
        (0..count).map(|i| {
            let spread = |step: f32| (i as f32 * step).fract() * 10_000.0 - 5000.0;
            [spread(0.618_034), spread(0.414_214)]
        })
    }

    #[test]
    fn noise_stays_in_range_and_repeats() {
        for p in points(10_000) {
            for noise in [|p| value_noise(p, 7), |p| fbm(p, 7, 6)] {
                let first = noise(p);
                assert!((0.0..=1.0).contains(&first), "{first} at {p:?}");
                assert_eq!(first.to_bits(), noise(p).to_bits(), "at {p:?}");
            }
        }
        assert!((0.0..=1.0).contains(&fbm([1.5, 2.5], 7, 0)));
    }

    #[test]
    fn seeds_differ() {
        let different = points(100)
            .filter(|&p| value_noise(p, 1) != value_noise(p, 2))
            .count();
        assert!(different >= 99, "{different} of 100");
    }

    #[test]
    fn noise_is_continuous() {
        for p in points(1000) {
            let step = (fbm(p, 3, 6) - fbm([p[0] + 1e-3, p[1]], 3, 6)).abs();
            assert!(step < 0.01, "{step} at {p:?}");
        }
    }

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
}
