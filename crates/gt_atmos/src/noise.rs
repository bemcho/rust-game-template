//! The helpers the other modules share. `smoothstep` and `lattice_hash` are copies of
//! `gt_terrain::noise`'s, since no crate depends on another. `mix` is glam's order of
//! blending, `lerp` the monotonic one: each place keeps the one it always had, so the
//! numbers stay bit for bit.

/// 0 at `edge0`, 1 at `edge1` and an S-curve between, clamped outside them.
/// `edge0` may be the larger one, which makes the curve fall. The edges must differ.
pub(crate) fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// glam's `lerp` order: blends and exposure.
pub(crate) fn mix(a: f32, b: f32, t: f32) -> f32 {
    a * (1.0 - t) + b * t
}

/// [`mix`] of each component.
pub(crate) fn mix3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [0, 1, 2].map(|i| mix(a[i], b[i], t))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smoothstep_clamps() {
        assert_eq!(smoothstep(0.0, 1.0, -1.0), 0.0);
        assert_eq!(smoothstep(0.0, 1.0, 2.0), 1.0);
        assert_eq!(smoothstep(0.0, 1.0, 0.5), 0.5);
        assert_eq!(smoothstep(1.0, 0.0, 0.25), 0.84375); // falling edges
    }
}
