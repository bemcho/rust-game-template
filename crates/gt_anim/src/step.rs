//! One step of a foot in time: it rises, travels, then comes down. On uneven ground the foot
//! is up before it travels and has arrived before it comes down, so it never meets an edge.

use crate::stride::smooth;

const RISE: f32 = 0.20;
const FALL: f32 = 0.25;
const TRAVEL: f32 = 0.30;
/// The share of the step after which the landing is settled: nothing pulls toward it before.
pub(crate) const COMMIT: f32 = 1.0 - RISE - TRAVEL;

/// How much the foot is held where it left, 1 at the start of the step. `uneven`, 0 to 1,
/// holds it until it is up.
pub(crate) fn held_back(share: f32, uneven: f32) -> f32 {
    let leaves = RISE * uneven;
    1.0 - smooth(leaves, leaves + TRAVEL, share)
}

/// How much the foot is over its landing, 1 at the end of the step. `uneven`, 0 to 1, brings
/// it there before it comes down.
pub(crate) fn arrived(share: f32, uneven: f32) -> f32 {
    let nears = 1.0 - RISE * uneven - TRAVEL;
    smooth(nears, nears + TRAVEL, share)
}

pub(crate) fn risen(share: f32) -> f32 {
    smooth(0.0, RISE, share)
}

pub(crate) fn lowered(share: f32) -> f32 {
    smooth(1.0 - FALL, 1.0, share)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_step_starts_where_it_left_and_ends_on_its_landing() {
        for uneven in [0.0, 0.5, 1.0] {
            assert_eq!(held_back(0.0, uneven), 1.0);
            assert_eq!(held_back(COMMIT, 1.0), 0.0);
            assert_eq!(arrived(COMMIT, uneven), 0.0);
            assert!((arrived(1.0, uneven) - 1.0).abs() < 1e-6);
        }
        assert_eq!([risen(0.0), risen(1.0)], [0.0, 1.0]);
        assert_eq!([lowered(COMMIT), lowered(1.0)], [0.0, 1.0]);
    }

    #[test]
    fn on_uneven_ground_the_foot_is_up_before_it_leaves_and_over_its_landing_early() {
        for tick in 0..=100 {
            let share = tick as f32 / 100.0;
            if held_back(share, 1.0) < 1.0 {
                assert!(risen(share) > 0.999, "{share}");
            }
            if lowered(share) > 0.2 {
                assert!(arrived(share, 1.0) > 0.99, "{share}");
            }
        }
    }
}
