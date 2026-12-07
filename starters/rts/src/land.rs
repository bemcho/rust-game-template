//! The map: its height function.

use gt_terrain::noise::{fbm, smoothstep};

/// Octaves of the rolling hills.
const HILL_OCTAVES: u32 = 4;
const HILL_SEED: u32 = 7;
/// The hills' feature size, in metres.
const HILL_SCALE: f32 = 600.0;
const HILL_AMPLITUDE: f32 = 40.0;

const MESA_CENTRE: [f32; 2] = [600.0, -400.0];
const MESA_RADIUS: f32 = 250.0;
const MESA_HEIGHT: f32 = 60.0;
/// Over how many metres inside its radius the mesa's rim climbs: a cliff.
const MESA_RIM: f32 = 15.0;

/// The ridge runs along this x, and is this wide at its foot.
const RIDGE_X: f32 = -900.0;
const RIDGE_WIDTH: f32 = 300.0;
const RIDGE_HEIGHT: f32 = 230.0;

/// Within this radius of the origin the ground is level, for the camera to
/// start on; it blends into the land over the next `PAD_BLEND` metres.
const PAD_RADIUS: f32 = 120.0;
const PAD_BLEND: f32 = 60.0;

/// The ground's height at a world `[x, z]`: hills, a mesa with cliffs, a high
/// ridge, and a level pad at the origin.
pub fn height(at: [f32; 2]) -> f32 {
    let land = hills(at) + mesa(at) + ridge(at);
    let pad = smoothstep(PAD_RADIUS + PAD_BLEND, PAD_RADIUS, at[0].hypot(at[1]));
    // The pad is as high as the hills are at its centre.
    let level = hills([0.0, 0.0]);
    level * pad + land * (1.0 - pad)
}

fn hills(at: [f32; 2]) -> f32 {
    HILL_AMPLITUDE * fbm(at.map(|c| c / HILL_SCALE), HILL_SEED, HILL_OCTAVES)
}

fn mesa(at: [f32; 2]) -> f32 {
    let distance = (at[0] - MESA_CENTRE[0]).hypot(at[1] - MESA_CENTRE[1]);
    MESA_HEIGHT * smoothstep(MESA_RADIUS, MESA_RADIUS - MESA_RIM, distance)
}

fn ridge(at: [f32; 2]) -> f32 {
    let distance = (at[0] - RIDGE_X).abs();
    RIDGE_HEIGHT * smoothstep(RIDGE_WIDTH / 2.0, 0.0, distance)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pad_is_level() {
        assert!((height([0.0, 0.0]) - height([50.0, 30.0])).abs() < 0.01);
    }

    #[test]
    fn the_mesa_has_cliffs() {
        // Along x across the rim, 250 m from the mesa's centre.
        let steepest = (0..200)
            .map(|i| 800.0 + i as f32 * 0.5)
            .map(|x| (height([x + 2.0, -400.0]) - height([x, -400.0])).abs() / 2.0)
            .fold(0.0, f32::max);
        assert!(steepest > 0.9_f32.tan(), "{steepest}");
    }

    #[test]
    fn the_ridge_reaches_the_high_colour() {
        let highest = (-200..=200)
            .map(|i| height([-900.0, i as f32 * 10.0]))
            .fold(f32::MIN, f32::max);
        assert!(highest > 200.0, "{highest}");
    }

    #[test]
    fn heights_are_finite_over_the_map() {
        let coordinate = |i: u32| -2048.0 + i as f32 * 4096.0 / 63.0;
        for (i, j) in (0..64).flat_map(|i| (0..64).map(move |j| (i, j))) {
            let at = [coordinate(i), coordinate(j)];
            let h = height(at);
            assert!((-50.0..=300.0).contains(&h), "{h} at {at:?}");
        }
    }
}
