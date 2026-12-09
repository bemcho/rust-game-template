//! What the weather hands the surfaces, and when a material must be rewritten for it. Std only: the game
//! converts its weather's numbers into [`SurfaceWater`] and writes [`SurfaceWater::lanes`] into its
//! material's uniform when [`water_stale`] says so.

/// What water lies on the ground, as the weather hands it to the surfaces: each 0 to 1.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SurfaceWater {
    /// How wet porous ground is.
    pub wet: f32,
    /// How full the hollows are.
    pub puddles: f32,
    /// How hard it rains: the rings on the water.
    pub raining: f32,
}

impl SurfaceWater {
    /// The uniform the library's callers read: x wet, y puddles, z raining, w spare.
    pub fn lanes(self) -> [f32; 4] {
        [self.wet, self.puddles, self.raining, 0.0]
    }
}

/// A change of a lane under this shows nowhere, so a material is not rewritten (and prepared again) for it.
pub const WATER_STEP: f32 = 1.0 / 512.0;

/// Whether a lane of the uniform must be written: it has moved by more than a step, or it should be
/// exactly dry (0) or full (1) and is not, so the last small step is never left in the uniform.
fn lane_stale(current: f32, target: f32) -> bool {
    let moved = (current - target).abs();
    moved > WATER_STEP || (moved > 0.0 && (target == 0.0 || target == 1.0))
}

/// Whether the uniform must be written: a lane moved by more than a step, or should be exactly dry (0) or
/// full (1) and is not, so the last small step is never left in it (a shader's early out tests for 0).
pub fn water_stale(current: [f32; 4], target: [f32; 4]) -> bool {
    current
        .into_iter()
        .zip(target)
        .any(|(current, target)| lane_stale(current, target))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lanes_are_wet_puddles_raining_and_a_spare() {
        let water = SurfaceWater {
            wet: 0.25,
            puddles: 0.5,
            raining: 1.0,
        };
        assert_eq!(water.lanes(), [0.25, 0.5, 1.0, 0.0]);
    }

    #[test]
    fn a_lane_is_written_after_a_step_or_to_snap_it_dry_or_full() {
        let lane = |current, target| water_stale([current, 0.5, 0.5, 0.5], [target, 0.5, 0.5, 0.5]);
        // A step under the limit is not worth a write...
        assert!(!lane(0.5, 0.5 + WATER_STEP / 2.0));
        assert!(lane(0.5, 0.5 + WATER_STEP * 2.0));
        // ...unless the target is the end of the range, where the shader's early out and its
        // full-strength cover wait for the exact value.
        assert!(lane(WATER_STEP / 2.0, 0.0));
        assert!(lane(1.0 - WATER_STEP / 2.0, 1.0));
        assert!(!lane(0.0, 0.0) && !lane(1.0, 1.0));
        assert!(water_stale([0.0, 0.001, 0.0, 0.0], [0.0; 4]));
    }

    #[test]
    fn any_lane_makes_the_uniform_stale() {
        let still = [0.1, 0.2, 0.3, 0.0];
        assert!(!water_stale(still, still));
        for lane in 0..4 {
            let mut moved = still;
            moved[lane] += WATER_STEP * 2.0;
            assert!(water_stale(still, moved), "lane {lane}");
        }
    }
}
