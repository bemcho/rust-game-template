//! The bends' sizes, in metres.

/// What a pressed box keeps of its height above the plane.
pub(crate) const PANCAKE: f32 = 0.12;
/// How far past the footprint's edge a pressed box still droops (the hook), in meters.
pub(crate) const HOOK_REACH: f32 = 2.5;
/// How far around a sunk point the surface follows it down, in meters.
pub(crate) const SAG_REACH: f32 = 3.0;
/// Size of one scorch blotch, in meters.
pub(crate) const BLOTCH: f32 = 0.6;
/// The darkest a scorched surface gets: soot, never a hole.
pub(crate) const SOOT: f32 = 0.9;

/// Step of the finite differences that carry normals and tangents along, in meters.
pub(crate) const PROBE: f32 = 0.01;

/// 0 up to `x` = 0, 1 from `x` = 1, smooth between.
pub(crate) fn ease(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

pub(crate) fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ease_is_smoothstep_and_clamps() {
        assert_eq!(ease(-1.0), 0.0);
        assert_eq!(ease(2.0), 1.0);
        assert_eq!(ease(0.5), 0.5);
    }

    #[test]
    fn lerp_runs_from_a_to_b() {
        assert_eq!(lerp(2.0, 6.0, 0.0), 2.0);
        assert_eq!(lerp(2.0, 6.0, 1.0), 6.0);
    }
}
