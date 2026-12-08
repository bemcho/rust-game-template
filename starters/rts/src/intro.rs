//! The views the intro flies between: the whole land, the demo sites and the
//! view the game starts with.

use crate::sites::{COMPOUND_CENTRE, PAD, TOWN_CENTRE};

/// Where a camera stands and what it looks at.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct View {
    /// Where the camera stands.
    pub eye: [f32; 3],
    /// What it looks at.
    pub look: [f32; 3],
}

/// The eye over what it looks at: high over the pad, then low over each site.
pub(crate) const OVERVIEW_RISE: [f32; 3] = [0.0, 2200.0, 1400.0];
pub(crate) const TOWN_RISE: [f32; 3] = [0.0, 140.0, 160.0];
pub(crate) const COMPOUND_RISE: [f32; 3] = [80.0, 120.0, 120.0];

/// Seconds of each shot: the title card, then the flights to the town, to the
/// compound and back to the start.
pub(crate) const SECONDS: [f32; 4] = [3.0, 7.0, 7.0, 6.0];

/// The views in the order the intro shows them: the overview, the town, the
/// compound and `start`.
pub(crate) fn views(height: impl Fn([f32; 2]) -> f32, start: View) -> [View; 4] {
    let over = |site: [f32; 2], rise: [f32; 3]| {
        let look = [site[0], height(site), site[1]];
        View {
            eye: std::array::from_fn(|axis| look[axis] + rise[axis]),
            look,
        }
    };
    [
        over(PAD, OVERVIEW_RISE),
        over(TOWN_CENTRE, TOWN_RISE),
        over(COMPOUND_CENTRE, COMPOUND_RISE),
        start,
    ]
}

#[cfg(test)]
mod tests {
    use gt_terrain::noise::smoothstep;

    use super::*;
    use crate::{land, start_orbit};

    fn start() -> View {
        let orbit = start_orbit();
        View {
            eye: orbit.eye(),
            look: orbit.focus,
        }
    }

    #[test]
    fn the_views_look_at_the_sites_from_above() {
        let [overview, town, compound, last] = views(land::height, start());
        assert_eq!(town.look, [270.0, land::height([270.0, -270.0]), -270.0]);
        assert_eq!([compound.look[0], compound.look[2]], COMPOUND_CENTRE);
        assert_eq!(last, start());
        for view in [overview, town, compound, last] {
            assert!(view.eye[1] - view.look[1] >= 100.0, "{view:?}");
        }
    }

    #[test]
    fn the_flight_keeps_clear_of_the_ground() {
        const SAMPLES: u32 = 200;
        let views = views(land::height, start());
        for (leg, pair) in views.windows(2).enumerate() {
            let (clearance, at) = (0..=SAMPLES)
                .map(|sample| {
                    // The curve `gt_cutscene` eases a shot with.
                    let t = smoothstep(0.0, 1.0, sample as f32 / SAMPLES as f32);
                    let eye: [f32; 3] = std::array::from_fn(|axis| {
                        pair[0].eye[axis] + (pair[1].eye[axis] - pair[0].eye[axis]) * t
                    });
                    (eye[1] - land::height([eye[0], eye[2]]), eye)
                })
                .min_by(|a, b| a.0.total_cmp(&b.0))
                .expect("samples");
            assert!(clearance >= 30.0, "leg {leg}: {clearance} m at {at:?}");
        }
    }
}
