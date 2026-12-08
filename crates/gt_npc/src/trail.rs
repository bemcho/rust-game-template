//! A leader's trail on the ground plane (world x, z), a point every half metre,
//! and the follower that walks it in order, keeping a gap of it between them.
//! A follower does no pathfinding: the trail is where the leader's body could
//! go.

use std::collections::VecDeque;

use crate::route::distance;

/// Why following a leader ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FollowEnd {
    /// The leader no longer exists, or has no position.
    LeaderGone,
    /// The trail grew longer than the follower may lag.
    FellBehind,
    /// It went too long without reaching another point of the trail.
    Stuck,
}

/// Metres between the trail's points.
pub(crate) const STEP: f32 = 0.5;

/// The pace a follower catches up at: m/s for every metre it lags behind its
/// gap.
pub(crate) const CATCH_UP: f32 = 1.2;

/// A leader's trail ahead of its follower, oldest point first.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Trail {
    points: VecDeque<[f32; 2]>,
    /// Metres from the first point to the last, kept as a running sum so that
    /// nothing walks the queue.
    length: f32,
}

impl Trail {
    /// Adds where the leader is, once it is a step past the last point.
    pub fn record(&mut self, at: [f32; 2]) {
        let Some(&last) = self.points.back() else {
            self.points.push_back(at);
            return;
        };
        let step = distance(last, at);
        if step >= STEP {
            self.points.push_back(at);
            self.length += step;
        }
    }

    /// The trail's length from its first point to its last, in metres.
    pub fn length(&self) -> f32 {
        self.length
    }

    /// The points still ahead of the follower, in order.
    pub fn points(&self) -> impl Iterator<Item = [f32; 2]> + '_ {
        self.points.iter().copied()
    }

    /// Metres from `from` along the trail to its end; 0 when it is empty.
    pub fn ahead(&self, from: [f32; 2]) -> f32 {
        self.first()
            .map_or(0.0, |first| distance(from, first) + self.length)
    }

    /// Drops the points within `reach` of `at`, in order up to the first one
    /// farther off, and gives how many.
    pub fn spend(&mut self, at: [f32; 2], reach: f32) -> usize {
        let mut spent = 0;
        while let Some(first) = self.first().filter(|&first| distance(at, first) <= reach) {
            self.points.pop_front();
            match self.first() {
                Some(next) => self.length -= distance(first, next),
                // No segment is left, nor what rounding left in the sum.
                None => self.length = 0.0,
            }
            spent += 1;
        }
        spent
    }

    /// The point the follower heads for.
    pub fn first(&self) -> Option<[f32; 2]> {
        self.points.front().copied()
    }
}

/// What a follower does this frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum FollowStep {
    /// Stand: no more than the gap is ahead.
    CaughtUp,
    /// Head for `point` at `speed` m/s.
    Toward { point: [f32; 2], speed: f32 },
    /// Following is over.
    Ended(FollowEnd),
}

/// The trail one follower walks, and the clock that ends a walk along it that
/// gets nowhere.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Follower {
    pub trail: Trail,
    /// Seconds spent lagging since a point was last reached.
    since_spent: f32,
}

impl Follower {
    /// One frame of `dt` seconds for a follower at `at` that keeps `gap` metres
    /// of the trail ahead of it: spends the points within `reach`, then says to
    /// stand, where to head and how fast (`walk` to `run` by how far it lags),
    /// or why following ends. It ends [`FollowEnd::FellBehind`] when the trail
    /// is longer than `max_trail`, checked first, and [`FollowEnd::Stuck`] when
    /// it lags more than `reach` past the gap for `stuck_s` without reaching a
    /// point.
    #[expect(clippy::too_many_arguments, reason = "one number each, from one call")]
    pub fn step(
        &mut self,
        at: [f32; 2],
        gap: f32,
        reach: f32,
        max_trail: f32,
        walk: f32,
        run: f32,
        stuck_s: f32,
        dt: f32,
    ) -> FollowStep {
        // A paused frame spends no point and changes no clock.
        let paused = dt == 0.0;
        let spent = if paused {
            0
        } else {
            self.trail.spend(at, reach)
        };
        if self.trail.length() > max_trail {
            return FollowStep::Ended(FollowEnd::FellBehind);
        }

        let ahead = self.trail.ahead(at);
        // An empty trail has nothing ahead, so it is caught up too.
        let Some(point) = self.trail.first().filter(|_| ahead > gap) else {
            if !paused {
                self.since_spent = 0.0;
            }
            return FollowStep::CaughtUp;
        };

        if spent > 0 {
            self.since_spent = 0.0;
        } else if ahead > gap + reach {
            self.since_spent += dt;
        }
        if self.since_spent >= stuck_s {
            return FollowStep::Ended(FollowEnd::Stuck);
        }

        let lag = ahead - gap;
        let speed = if paused {
            0.0
        } else {
            // Never so fast that one step closes more than the lag. Not
            // `clamp`, which would panic on a `run` below `walk`.
            (CATCH_UP * lag).max(walk).min(run).min(lag / dt)
        };
        FollowStep::Toward { point, speed }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f32 = 0.05;
    /// A frame that `f32` adds up exactly: 60 of them are `STUCK_S`.
    const SLOW_DT: f32 = 0.25;
    const GAP: f32 = 10.0;
    const MAX_TRAIL: f32 = 500.0;
    const WALK: f32 = 1.0;
    const RUN: f32 = 4.0;
    const STUCK_S: f32 = 15.0;

    /// One frame of `dt` seconds with the numbers above, reaching `STEP`.
    fn step(follower: &mut Follower, at: [f32; 2], gap: f32, dt: f32) -> FollowStep {
        follower.step(at, gap, STEP, MAX_TRAIL, WALK, RUN, STUCK_S, dt)
    }

    /// The leader's walk from `from` to `to`, recorded every 10 cm.
    fn lead(trail: &mut Trail, from: [f32; 2], to: [f32; 2]) {
        let steps = (distance(from, to) / 0.1).ceil() as usize;
        for i in 0..=steps {
            let t = i as f32 / steps as f32;
            trail.record([
                from[0] + (to[0] - from[0]) * t,
                from[1] + (to[1] - from[1]) * t,
            ]);
        }
    }

    /// A follower of a trail with a point at each of `xs`, along the x axis.
    fn follower_of(xs: impl IntoIterator<Item = u16>) -> Follower {
        let mut follower = Follower::default();
        for x in xs {
            follower.trail.record([f32::from(x), 0.0]);
        }
        follower
    }

    /// Steers the follower from `at` until it is told something other than to
    /// walk on, which it gives with where it then is.
    fn follow(follower: &mut Follower, mut at: [f32; 2]) -> ([f32; 2], FollowStep) {
        for _ in 0..2000 {
            match step(follower, at, GAP, DT) {
                FollowStep::Toward { point, speed } => {
                    let way = speed * DT / distance(at, point);
                    at = [
                        at[0] + (point[0] - at[0]) * way,
                        at[1] + (point[1] - at[1]) * way,
                    ];
                }
                other => return (at, other),
            }
        }
        panic!("still walking at {at:?}");
    }

    /// The speed it is told to walk at.
    fn speed(follower: &mut Follower, at: [f32; 2]) -> f32 {
        match step(follower, at, GAP, DT) {
            FollowStep::Toward { speed, .. } => speed,
            other => panic!("not walking: {other:?}"),
        }
    }

    /// `count` slow frames held at `at`, each of which must say to walk on.
    fn hold(follower: &mut Follower, at: [f32; 2], gap: f32, count: u32) {
        for frame in 1..=count {
            let told = step(follower, at, gap, SLOW_DT);
            assert!(
                matches!(told, FollowStep::Toward { .. }),
                "frame {frame}: {told:?}"
            );
        }
    }

    #[test]
    fn the_trail_keeps_the_gap() {
        let mut follower = Follower::default();
        lead(&mut follower.trail, [0.0, 0.0], [30.0, 0.0]);
        let length = follower.trail.length();
        assert!((length - 30.0).abs() < STEP, "{length}");

        let (at, told) = follow(&mut follower, [0.0, 0.0]);

        assert_eq!(told, FollowStep::CaughtUp);
        assert!(
            (19.5..=20.1).contains(&at[0]) && at[1].abs() < 1e-3,
            "it stops at {at:?}"
        );
    }

    #[test]
    fn it_stands_when_caught_up() {
        let mut follower = Follower::default();
        lead(&mut follower.trail, [0.0, 0.0], [8.0, 0.0]);

        assert_eq!(
            step(&mut follower, [0.0, 0.0], GAP, DT),
            FollowStep::CaughtUp
        );
        // And with no trail at all.
        assert_eq!(
            step(&mut Follower::default(), [0.0, 0.0], 0.0, DT),
            FollowStep::CaughtUp
        );
    }

    #[test]
    fn no_step_is_faster_than_allowed() {
        // 30 m ahead, 20 m behind its gap.
        let far = speed(&mut follower_of(1..=30), [0.0, 0.0]);
        assert_eq!(far, RUN);

        // 12 m ahead: the lag of 2 m sets the pace.
        let lagging = speed(&mut follower_of(1..=12), [0.0, 0.0]);
        assert!((lagging - 2.0 * CATCH_UP).abs() < 1e-4, "{lagging}");

        // 10.5 m ahead: 0.6 m/s by the lag, lifted to a walk.
        let mut near = follower_of(1..=10);
        near.trail.record([10.5, 0.0]);
        assert_eq!(speed(&mut near, [0.0, 0.0]), WALK);

        // 10.02 m ahead: a walk would step into the gap.
        let nearly = speed(&mut follower_of(1..=10), [-0.02, 0.0]);
        assert!((nearly * DT - 0.02).abs() < 1e-4, "{nearly}");
    }

    #[test]
    fn a_fresh_trail_starts_from_the_leader() {
        let mut follower = Follower::default();
        lead(&mut follower.trail, [2.0, 1.0], [2.0, 30.0]);

        let (at, told) = follow(&mut follower, [2.0, 0.0]);

        assert_eq!(told, FollowStep::CaughtUp);
        assert!((at[0] - 2.0).abs() < 1e-3, "off the trail: {at:?}");
        assert!((19.0..=20.1).contains(&at[1]), "it stops at {at:?}");
    }

    #[test]
    fn points_are_spent_only_when_reached() {
        let mut follower = follower_of(0..=20);

        // 2 s beside the middle of the trail, past its first points.
        for _ in 0..40 {
            step(&mut follower, [10.0, 1.0], 5.0, DT);
        }
        assert_eq!(follower.trail.points().count(), 21);
        assert_eq!(follower.trail.first(), Some([0.0, 0.0]));

        step(&mut follower, [0.0, 0.0], 5.0, DT);
        assert_eq!(follower.trail.points().count(), 20);
        assert_eq!(follower.trail.first(), Some([1.0, 0.0]));

        // A longer reach takes several, and the last leaves no length.
        assert_eq!(follower.trail.spend([2.0, 0.0], 1.5), 3);
        assert_eq!(follower.trail.length(), 16.0);
        assert_eq!(follower.trail.spend([12.0, 0.0], 10.0), 17);
        assert_eq!(follower.trail.length(), 0.0);
        assert_eq!(follower.trail.first(), None);
        assert_eq!(follower.trail.ahead([0.0, 0.0]), 0.0);
    }

    #[test]
    fn the_running_length_matches_the_points() {
        let mut trail = Trail::default();
        for i in 0..500u16 {
            trail.record([0.7 * f32::from(i), 0.3 * f32::from(i % 3)]);
        }
        for _ in 0..300 {
            let first = trail.first().unwrap();
            assert_eq!(trail.spend(first, 0.1), 1);
        }

        let points: Vec<[f32; 2]> = trail.points().collect();
        assert_eq!(points.len(), 200);
        let summed: f64 = points
            .windows(2)
            .map(|pair| f64::from(distance(pair[0], pair[1])))
            .sum();
        let off = f64::from(trail.length()) - summed;
        assert!(off.abs() < 1e-3, "{off} off {summed}");
    }

    #[test]
    fn a_held_follower_ends_stuck() {
        // 20 m ahead of it, and a gap of 5.
        let mut follower = follower_of(1..=20);
        hold(&mut follower, [0.0, 0.0], 5.0, 59);
        assert_eq!(
            step(&mut follower, [0.0, 0.0], 5.0, SLOW_DT),
            FollowStep::Ended(FollowEnd::Stuck)
        );

        // 5.25 m ahead is within reach of the gap: close enough, not stuck.
        let mut near = follower_of(1..=5);
        hold(&mut near, [-0.25, 0.0], 5.0, 200);
    }

    #[test]
    fn reaching_a_point_restarts_the_stuck_clock() {
        let mut follower = follower_of(1..=20);

        hold(&mut follower, [0.0, 0.0], 5.0, 59);
        // Onto the first point, then held there.
        hold(&mut follower, [1.0, 0.0], 5.0, 1);
        hold(&mut follower, [1.0, 0.0], 5.0, 59);
        assert_eq!(
            step(&mut follower, [1.0, 0.0], 5.0, SLOW_DT),
            FollowStep::Ended(FollowEnd::Stuck)
        );
    }

    #[test]
    fn catching_up_restarts_the_stuck_clock() {
        let mut follower = follower_of(1..=20);

        hold(&mut follower, [0.0, 0.0], 5.0, 59);
        assert_eq!(
            step(&mut follower, [0.0, 0.0], 30.0, SLOW_DT),
            FollowStep::CaughtUp
        );
        hold(&mut follower, [0.0, 0.0], 5.0, 59);
    }

    #[test]
    fn a_paused_frame_changes_nothing() {
        let mut follower = follower_of(1..=20);
        hold(&mut follower, [0.0, 0.0], 5.0, 59);
        let before = follower.clone();

        // Standing on a point, and then with a gap that would catch it up.
        let told = step(&mut follower, [1.0, 0.0], 5.0, 0.0);
        assert_eq!(
            told,
            FollowStep::Toward {
                point: [1.0, 0.0],
                speed: 0.0
            }
        );
        assert_eq!(
            step(&mut follower, [1.0, 0.0], 30.0, 0.0),
            FollowStep::CaughtUp
        );
        assert_eq!(follower, before);
    }

    #[test]
    fn a_long_trail_ends_fell_behind() {
        let mut follower = follower_of(0..=600);

        // One frame is long enough to be stuck too: falling behind comes first.
        let told = follower.step(
            [-10.0, 0.0],
            GAP,
            STEP,
            MAX_TRAIL,
            WALK,
            RUN,
            SLOW_DT,
            SLOW_DT,
        );

        assert_eq!(told, FollowStep::Ended(FollowEnd::FellBehind));
    }
}
