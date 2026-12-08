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
            if let Some(next) = self.first() {
                self.length -= distance(first, next);
            }
            // With one point or none there is no segment, nor what rounding
            // left in the sum.
            if self.points.len() < 2 {
                self.length = 0.0;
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
    /// Stand: no more than the gap and the reach is ahead.
    CaughtUp,
    /// Head for `point` at `speed` m/s.
    Toward { point: [f32; 2], speed: f32 },
    /// Following is over.
    Ended(FollowEnd),
}

/// What a follower goes by.
#[derive(Clone, Copy, Debug)]
pub(crate) struct FollowLimits {
    /// Metres of trail it keeps ahead of itself.
    pub gap: f32,
    /// It reaches a point within this many metres, and counts as caught up
    /// with up to this much more than the gap ahead.
    pub reach: f32,
    /// The longest trail it may lag by, metres.
    pub max_trail: f32,
    /// Its slowest and fastest pace, m/s.
    pub walk: f32,
    pub run: f32,
    /// The longest time on its way without reaching a point, seconds.
    pub stuck_s: f32,
}

/// The trail one follower walks, and the clock that ends a walk along it that
/// gets nowhere.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Follower {
    pub trail: Trail,
    /// Seconds spent walking since a point was last reached.
    since_spent: f32,
}

impl Follower {
    /// Starts its clock for getting nowhere afresh, and keeps the trail.
    pub fn restart_clock(&mut self) {
        self.since_spent = 0.0;
    }

    /// One frame of `dt` seconds for a follower at `at`: spends the points
    /// within reach, then says to stand, where to head and how fast (walk to
    /// run by how far it lags), or why following ends. It ends
    /// [`FollowEnd::FellBehind`] when the trail is too long, checked first, and
    /// [`FollowEnd::Stuck`] when it walks too long without reaching a point.
    pub fn step(&mut self, at: [f32; 2], limits: &FollowLimits, dt: f32) -> FollowStep {
        let FollowLimits {
            gap,
            reach,
            max_trail,
            walk,
            run,
            stuck_s,
        } = *limits;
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
        // The whole reach past the gap is close enough: every walk is then on
        // the clock. An empty trail has nothing ahead, so it is caught up too.
        let Some(point) = self.trail.first().filter(|_| ahead > gap + reach) else {
            if !paused {
                self.since_spent = 0.0;
            }
            return FollowStep::CaughtUp;
        };

        if spent > 0 {
            self.since_spent = 0.0;
        } else {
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

    /// The numbers above and `gap`, reaching `STEP`.
    fn limits(gap: f32) -> FollowLimits {
        FollowLimits {
            gap,
            reach: STEP,
            max_trail: MAX_TRAIL,
            walk: WALK,
            run: RUN,
            stuck_s: STUCK_S,
        }
    }

    /// One frame of `dt` seconds keeping `gap`.
    fn step(follower: &mut Follower, at: [f32; 2], gap: f32, dt: f32) -> FollowStep {
        follower.step(at, &limits(gap), dt)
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

        // 10.75 m ahead: 0.9 m/s by the lag, lifted to a walk.
        let mut near = follower_of(1..=10);
        near.trail.record([10.75, 0.0]);
        assert_eq!(speed(&mut near, [0.0, 0.0]), WALK);

        // A frame of 1 s at 2.4 m/s would step 0.4 m into the gap.
        let told = step(&mut follower_of(1..=12), [0.0, 0.0], GAP, 1.0);
        assert_eq!(
            told,
            FollowStep::Toward {
                point: [1.0, 0.0],
                speed: 2.0
            }
        );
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
    }

    #[test]
    fn the_whole_band_past_the_gap_is_caught_up() {
        // 5.5 m ahead: the gap of 5 and all of the reach.
        let mut follower = follower_of(1..=5);
        for _ in 0..200 {
            assert_eq!(
                step(&mut follower, [-0.5, 0.0], 5.0, SLOW_DT),
                FollowStep::CaughtUp
            );
        }

        // 5.75 m ahead is past it, and on the clock.
        hold(&mut follower, [-0.75, 0.0], 5.0, 59);
        assert_eq!(
            step(&mut follower, [-0.75, 0.0], 5.0, SLOW_DT),
            FollowStep::Ended(FollowEnd::Stuck)
        );
    }

    #[test]
    fn one_point_has_no_length() {
        let mut trail = Trail::default();
        for x in [0.0, 0.7, 1.4, 2.1] {
            trail.record([x, 0.0]);
        }

        assert_eq!(trail.spend([0.7, 0.0], 0.75), 3);

        assert_eq!(trail.points().count(), 1);
        assert_eq!(trail.length(), 0.0);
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
        let hasty = FollowLimits {
            stuck_s: SLOW_DT,
            ..limits(GAP)
        };
        let told = follower.step([-10.0, 0.0], &hasty, SLOW_DT);

        assert_eq!(told, FollowStep::Ended(FollowEnd::FellBehind));
    }
}
