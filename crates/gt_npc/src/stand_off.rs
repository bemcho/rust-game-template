//! Keeping a gap from a leader in a straight line: no trail, no waiting. The
//! follower heads for the spot the gap away from the leader on its own side,
//! closing in from far off and backing away when the leader comes nearer than
//! the gap.

use crate::trail::CATCH_UP;

/// What a stand-off follower does this frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum StandOffStep {
    /// Within `arrival` of the point `gap` from the leader on its own side.
    Stand,
    /// Head for `point` at `speed` metres a second.
    Toward { point: [f32; 2], speed: f32 },
}

/// One frame of `dt` seconds for a follower at `at` (world x, z) that keeps
/// `gap` metres from `leader`.
///
/// The spot it keeps is on the line from the leader through the follower,
/// `gap` out from the leader, or east of it when the two coincide. It stands
/// within `arrival` of that spot, and otherwise goes at [`CATCH_UP`] times the
/// lag a second, between `walk` and `run`, and never so fast that a step passes
/// the spot. A frame that passes no time stands.
pub(crate) fn stand_off(
    at: [f32; 2],
    leader: [f32; 2],
    gap: f32,
    arrival: f32,
    walk: f32,
    run: f32,
    dt: f32,
) -> StandOffStep {
    let away = direction([at[0] - leader[0], at[1] - leader[1]]);
    let point = [leader[0] + away[0] * gap, leader[1] + away[1] * gap];
    let lag = length([point[0] - at[0], point[1] - at[1]]);
    if lag <= arrival || dt == 0.0 {
        return StandOffStep::Stand;
    }
    // Not `clamp`, which panics on a `run` below `walk`.
    let speed = (CATCH_UP * lag).max(walk).min(run).min(lag / dt);
    StandOffStep::Toward { point, speed }
}

/// The length of a vector on the ground plane.
fn length([x, z]: [f32; 2]) -> f32 {
    (x * x + z * z).sqrt()
}

/// The unit vector along `offset`, or east when it has no length.
fn direction(offset: [f32; 2]) -> [f32; 2] {
    let scale = length(offset).recip();
    if scale.is_finite() && scale > 0.0 {
        offset.map(|v| v * scale)
    } else {
        [1.0, 0.0]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LEADER: [f32; 2] = [0.0, 0.0];
    const GAP: f32 = 2.0;
    const ARRIVAL: f32 = 0.15;
    const WALK: f32 = 1.6;
    const RUN: f32 = 4.0;
    const FRAME: f32 = 1.0 / 60.0;

    /// The step of a follower at `at`, one 60th of a second on.
    fn step(at: [f32; 2]) -> StandOffStep {
        stand_off(at, LEADER, GAP, ARRIVAL, WALK, RUN, FRAME)
    }

    /// The point and speed of a step that moves, or a failure.
    fn toward(step: StandOffStep) -> ([f32; 2], f32) {
        match step {
            StandOffStep::Toward { point, speed } => (point, speed),
            StandOffStep::Stand => panic!("it stands"),
        }
    }

    fn assert_near(a: [f32; 2], b: [f32; 2]) {
        assert!(length([a[0] - b[0], a[1] - b[1]]) < 1e-5, "{a:?} {b:?}");
    }

    #[test]
    fn it_stands_within_arrival_of_the_point_at_the_gap() {
        assert_eq!(step([2.1, 0.0]), StandOffStep::Stand);
        assert_eq!(step([1.9, 0.0]), StandOffStep::Stand);
        assert_near(toward(step([2.2, 0.0])).0, [2.0, 0.0]);
    }

    #[test]
    fn it_closes_in_from_far_off_to_the_point_on_its_own_side() {
        let (point, speed) = toward(step([10.0, 5.0]));

        let far = length([10.0, 5.0]);
        assert_near(point, [10.0 / far * GAP, 5.0 / far * GAP]);
        assert_eq!(speed, RUN);
    }

    #[test]
    fn it_backs_off_when_nearer_than_the_gap() {
        let (point, speed) = toward(step([1.0, 0.0]));

        assert_near(point, [2.0, 0.0]);
        // A lag of 1 m: 1.2 m/s, which is under a walk.
        assert_eq!(speed, WALK);
    }

    #[test]
    fn on_the_leader_it_goes_east() {
        let (point, _) = toward(step(LEADER));

        assert_near(point, [GAP, 0.0]);
    }

    #[test]
    fn its_pace_is_1_2_a_second_a_metre_clamped_walk_to_run() {
        let speed = |lag: f32| toward(step([GAP + lag, 0.0])).1;

        assert_eq!(speed(0.5), WALK);
        assert!((speed(1.5) - 1.8).abs() < 1e-5, "{}", speed(1.5));
        assert_eq!(speed(5.0), RUN);
    }

    #[test]
    fn no_step_carries_it_past_the_point() {
        let step = stand_off([2.01, 0.0], LEADER, GAP, 0.001, WALK, RUN, FRAME);
        let speed = toward(step).1;

        // The lag in one frame: 0.01 m in a 60th of a second.
        assert!((speed - 0.6).abs() < 1e-3, "{speed}");
    }

    #[test]
    fn a_run_below_walk_does_not_panic() {
        let step = stand_off([8.0, 0.0], LEADER, GAP, ARRIVAL, 4.0, 1.0, FRAME);

        assert_eq!(toward(step).1, 1.0);
    }

    #[test]
    fn a_paused_frame_stands() {
        let step = stand_off([8.0, 0.0], LEADER, GAP, ARRIVAL, WALK, RUN, 0.0);

        assert_eq!(step, StandOffStep::Stand);
    }
}
