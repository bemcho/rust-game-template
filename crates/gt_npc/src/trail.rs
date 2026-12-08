//! A leader's trail on the ground plane (world x, z), a point every half metre,
//! and the follower that walks it in order, keeping a gap of it between them.
//! A follower does no pathfinding: the trail is where the leader's body could
//! go.

use std::collections::VecDeque;

use crate::route::{distance, lerp};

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

/// How much more than its gap a follower kept to the trail counts as caught up
/// with, metres: rounding would otherwise leave it creeping a hair short for
/// ever.
const CLOSE_ENOUGH: f32 = 1e-3;

/// A leader's trail ahead of its follower, oldest point first.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Trail {
    /// Each point with the mark the leader had there.
    points: VecDeque<([f32; 2], u32)>,
    /// Metres from the first point to the last, kept as a running sum so that
    /// nothing walks the queue.
    length: f32,
}

impl Trail {
    /// Adds where the leader is, and its mark there, once it is a step past
    /// the last point.
    pub fn record(&mut self, at: [f32; 2], mark: u32) {
        let Some(&(last, _)) = self.points.back() else {
            self.points.push_back((at, mark));
            return;
        };
        let step = distance(last, at);
        if step >= STEP {
            self.points.push_back((at, mark));
            self.length += step;
        }
    }

    /// The trail's length from its first point to its last, in metres.
    pub fn length(&self) -> f32 {
        self.length
    }

    /// The points still ahead of the follower, in order.
    pub fn points(&self) -> impl Iterator<Item = [f32; 2]> + '_ {
        self.points.iter().map(|&(point, _)| point)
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
        while self
            .first()
            .is_some_and(|first| distance(at, first) <= reach)
        {
            self.drop_first();
            spent += 1;
        }
        spent
    }

    /// Walks from `from` along the trail, through its points in order, at most
    /// `budget` metres: where that lands, and how many points it spent by
    /// reaching or passing them.
    pub fn walk(&mut self, from: [f32; 2], mut budget: f32) -> ([f32; 2], usize) {
        let mut at = from;
        let mut spent = 0;
        while let Some(next) = self.first() {
            let left = distance(at, next);
            if left > budget {
                return (lerp(at, next, budget / left), spent);
            }
            at = next;
            budget -= left;
            self.drop_first();
            spent += 1;
        }
        (at, spent)
    }

    /// The point the follower heads for.
    pub fn first(&self) -> Option<[f32; 2]> {
        self.points.front().map(|&(point, _)| point)
    }

    /// The leader's mark at the point the follower heads for.
    pub fn first_mark(&self) -> Option<u32> {
        self.points.front().map(|&(_, mark)| mark)
    }

    fn drop_first(&mut self) {
        let Some((first, _)) = self.points.pop_front() else {
            return;
        };
        if let Some(next) = self.first() {
            self.length -= distance(first, next);
        }
        // With one point or none there is no segment, nor what rounding left
        // in the sum.
        if self.points.len() < 2 {
            self.length = 0.0;
        }
    }
}

/// What a follower does this frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum FollowStep {
    /// Stand: no more than the gap and the reach is ahead, or just the gap for
    /// one kept to the trail.
    CaughtUp,
    /// Head for `point` at `speed` m/s.
    Toward { point: [f32; 2], speed: f32 },
    /// Kept to the trail: be at `landing` by the frame's end, which is on
    /// along it at `speed` m/s.
    Along { landing: [f32; 2], speed: f32 },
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
    /// Whether it walks along the trail, rather than straight to its first
    /// point.
    pub keep_to_trail: bool,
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
    /// within reach (or, kept to the trail, those its step walks over), then
    /// says to stand, where to head or to be and how fast (walk to run by how
    /// far it lags), or why following ends. It ends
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
            keep_to_trail,
        } = *limits;
        // A paused frame spends no point and changes no clock.
        let paused = dt == 0.0;
        // One kept to the trail spends its points as it walks over them, below.
        let mut spent = if paused || keep_to_trail {
            0
        } else {
            self.trail.spend(at, reach)
        };
        if self.trail.length() > max_trail {
            return FollowStep::Ended(FollowEnd::FellBehind);
        }

        let ahead = self.trail.ahead(at);
        // The whole reach past the gap is close enough: every walk is then on
        // the clock. One kept to the trail stops at the gap itself. An empty
        // trail has nothing ahead, so it is caught up too.
        let slack = if keep_to_trail { CLOSE_ENOUGH } else { reach };
        let Some(point) = self.trail.first().filter(|_| ahead > gap + slack) else {
            if !paused {
                self.since_spent = 0.0;
            }
            return FollowStep::CaughtUp;
        };

        let lag = ahead - gap;
        let speed = if paused {
            0.0
        } else {
            // Never so fast that one step closes more than the lag. Not
            // `clamp`, which would panic on a `run` below `walk`.
            (CATCH_UP * lag).max(walk).min(run).min(lag / dt)
        };
        let told = if keep_to_trail {
            let (landing, passed) = if paused {
                (at, 0)
            } else {
                self.trail.walk(at, speed * dt)
            };
            spent = passed;
            FollowStep::Along { landing, speed }
        } else {
            FollowStep::Toward { point, speed }
        };

        if spent > 0 {
            self.since_spent = 0.0;
        } else {
            self.since_spent += dt;
        }
        if self.since_spent >= stuck_s {
            return FollowStep::Ended(FollowEnd::Stuck);
        }
        told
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
            keep_to_trail: false,
        }
    }

    /// The same, keeping to the trail.
    fn keeping(gap: f32) -> FollowLimits {
        FollowLimits {
            keep_to_trail: true,
            ..limits(gap)
        }
    }

    /// Metres from `at` to the line through `points`.
    fn off(points: &[[f32; 2]], at: [f32; 2]) -> f32 {
        points
            .windows(2)
            .map(|pair| {
                let (a, b) = (pair[0], pair[1]);
                let (x, y) = (b[0] - a[0], b[1] - a[1]);
                let t = ((at[0] - a[0]) * x + (at[1] - a[1]) * y) / (x * x + y * y);
                distance(at, lerp(a, b, t.clamp(0.0, 1.0)))
            })
            .fold(f32::INFINITY, f32::min)
    }

    /// One frame of `dt` seconds keeping `gap`.
    fn step(follower: &mut Follower, at: [f32; 2], gap: f32, dt: f32) -> FollowStep {
        follower.step(at, &limits(gap), dt)
    }

    /// The leader's walk from `from` to `to` under `mark`, recorded every
    /// 10 cm.
    fn lead(trail: &mut Trail, from: [f32; 2], to: [f32; 2], mark: u32) {
        let steps = (distance(from, to) / 0.1).ceil() as usize;
        for i in 0..=steps {
            let t = i as f32 / steps as f32;
            trail.record(lerp(from, to, t), mark);
        }
    }

    /// A follower of a trail with a point at each of `xs`, along the x axis,
    /// each under `mark`.
    fn follower_of(xs: impl IntoIterator<Item = u16>, mark: u32) -> Follower {
        let mut follower = Follower::default();
        for x in xs {
            follower.trail.record([f32::from(x), 0.0], mark);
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
        lead(&mut follower.trail, [0.0, 0.0], [30.0, 0.0], 0);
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
        lead(&mut follower.trail, [0.0, 0.0], [8.0, 0.0], 0);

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
        let far = speed(&mut follower_of(1..=30, 0), [0.0, 0.0]);
        assert_eq!(far, RUN);

        // 12 m ahead: the lag of 2 m sets the pace.
        let lagging = speed(&mut follower_of(1..=12, 0), [0.0, 0.0]);
        assert!((lagging - 2.0 * CATCH_UP).abs() < 1e-4, "{lagging}");

        // 10.75 m ahead: 0.9 m/s by the lag, lifted to a walk.
        let mut near = follower_of(1..=10, 0);
        near.trail.record([10.75, 0.0], 0);
        assert_eq!(speed(&mut near, [0.0, 0.0]), WALK);

        // A frame of 1 s at 2.4 m/s would step 0.4 m into the gap.
        let told = step(&mut follower_of(1..=12, 0), [0.0, 0.0], GAP, 1.0);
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
        lead(&mut follower.trail, [2.0, 1.0], [2.0, 30.0], 0);

        let (at, told) = follow(&mut follower, [2.0, 0.0]);

        assert_eq!(told, FollowStep::CaughtUp);
        assert!((at[0] - 2.0).abs() < 1e-3, "off the trail: {at:?}");
        assert!((19.0..=20.1).contains(&at[1]), "it stops at {at:?}");
    }

    #[test]
    fn points_are_spent_only_when_reached() {
        let mut follower = follower_of(0..=20, 0);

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
            trail.record([0.7 * f32::from(i), 0.3 * f32::from(i % 3)], 0);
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
        let mut follower = follower_of(1..=20, 0);
        hold(&mut follower, [0.0, 0.0], 5.0, 59);
        assert_eq!(
            step(&mut follower, [0.0, 0.0], 5.0, SLOW_DT),
            FollowStep::Ended(FollowEnd::Stuck)
        );
    }

    #[test]
    fn the_whole_band_past_the_gap_is_caught_up() {
        // 5.5 m ahead: the gap of 5 and all of the reach.
        let mut follower = follower_of(1..=5, 0);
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
            trail.record([x, 0.0], 0);
        }

        assert_eq!(trail.spend([0.7, 0.0], 0.75), 3);

        assert_eq!(trail.points().count(), 1);
        assert_eq!(trail.length(), 0.0);
    }

    #[test]
    fn reaching_a_point_restarts_the_stuck_clock() {
        let mut follower = follower_of(1..=20, 0);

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
        let mut follower = follower_of(1..=20, 0);

        hold(&mut follower, [0.0, 0.0], 5.0, 59);
        assert_eq!(
            step(&mut follower, [0.0, 0.0], 30.0, SLOW_DT),
            FollowStep::CaughtUp
        );
        hold(&mut follower, [0.0, 0.0], 5.0, 59);
    }

    #[test]
    fn a_paused_frame_changes_nothing() {
        let mut follower = follower_of(1..=20, 0);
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
    fn marks_ride_with_their_points() {
        let mut follower = follower_of(0..=4, 1);
        for x in 5..=9u8 {
            follower.trail.record([f32::from(x), 0.0], 2);
        }
        let trail = &mut follower.trail;
        assert_eq!(trail.first_mark(), Some(1));

        // The points at 0 to 3, then the one at 4.
        assert_eq!(trail.spend([1.5, 0.0], 1.6), 4);
        assert_eq!(trail.first_mark(), Some(1));
        assert_eq!(trail.spend([4.0, 0.0], 0.1), 1);
        assert_eq!(trail.first_mark(), Some(2));
        assert_eq!(trail.spend([7.0, 0.0], 3.0), 5);
        assert_eq!(trail.first_mark(), None);
    }

    #[test]
    fn keep_to_trail_stays_on_the_polyline_and_stands_at_the_gap() {
        let mut follower = Follower::default();
        lead(&mut follower.trail, [0.0, 0.0], [20.0, 0.0], 0);
        lead(&mut follower.trail, [20.0, 0.0], [20.0, 20.0], 0);
        let line: Vec<[f32; 2]> = follower.trail.points().collect();

        let mut at = [0.0, 0.0];
        let told = (0..2000).find_map(|_| match follower.step(at, &keeping(GAP), DT) {
            FollowStep::Along { landing, .. } => {
                let off = off(&line, landing);
                assert!(off < 1e-4, "{off} m off the trail at {landing:?}");
                at = landing;
                None
            }
            other => Some(other),
        });

        assert_eq!(told, Some(FollowStep::CaughtUp));
        // Round the corner, with the gap of trail ahead.
        assert!(at[1] > 5.0, "it stops at {at:?}");
        let ahead = follower.trail.ahead(at);
        assert!((ahead - GAP).abs() <= 1e-3, "{ahead}");
    }

    #[test]
    fn walk_lands_on_points_within_the_budget_and_spends_them() {
        let mut follower = follower_of(1..=3, 0);

        let walked = follower.trail.walk([0.0, 0.0], 2.5);

        assert_eq!(walked, ([2.5, 0.0], 2));
        assert_eq!(follower.trail.first(), Some([3.0, 0.0]));
    }

    #[test]
    fn a_paused_frame_keeps_to_trail_without_moving() {
        let mut follower = follower_of(1..=20, 0);
        let before = follower.clone();

        // Standing on a point, which a paused frame does not spend.
        let told = follower.step([1.0, 0.0], &keeping(5.0), 0.0);

        assert_eq!(
            told,
            FollowStep::Along {
                landing: [1.0, 0.0],
                speed: 0.0
            }
        );
        assert_eq!(follower, before);
    }

    #[test]
    fn a_follower_kept_to_the_trail_that_gets_nowhere_ends_stuck() {
        // A step of 1 m, short of the first point 2 m off.
        let mut follower = follower_of(2..=21, 0);
        let walk_on = |follower: &mut Follower| follower.step([0.0, 0.0], &keeping(5.0), SLOW_DT);
        for frame in 1..60 {
            let told = walk_on(&mut follower);
            assert!(
                matches!(told, FollowStep::Along { .. }),
                "frame {frame}: {told:?}"
            );
        }
        assert_eq!(walk_on(&mut follower), FollowStep::Ended(FollowEnd::Stuck));
    }

    #[test]
    fn a_long_trail_ends_fell_behind() {
        let mut follower = follower_of(0..=600, 0);

        // One frame is long enough to be stuck too: falling behind comes first.
        let hasty = FollowLimits {
            stuck_s: SLOW_DT,
            ..limits(GAP)
        };
        let told = follower.step([-10.0, 0.0], &hasty, SLOW_DT);

        assert_eq!(told, FollowStep::Ended(FollowEnd::FellBehind));
    }
}
