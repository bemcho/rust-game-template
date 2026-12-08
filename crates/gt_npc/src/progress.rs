//! The two clocks of one leg of a route (the way to one point), which end a
//! walk that gets nowhere.

use crate::route::RouteEnd;

/// What counts as getting nearer, and how long a walker may go without.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Limits {
    /// Metres nearer than ever before on the leg that count as progress:
    /// `max(0.1 r, 0.05)` for a walker of radius `r`.
    pub progress: f32,
    /// The longest unbroken wait for the way to clear, seconds.
    pub wait_s: f32,
    /// The longest time without progress, seconds.
    pub stuck_s: f32,
}

/// What a walker on a leg did this frame. A resting one does neither, and its
/// leg is not ticked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Doing {
    Walking,
    Waiting,
}

/// The clocks of the leg being walked.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Leg {
    /// The distance to the point at the last progress, or at the start.
    best: f32,
    since_best: f32,
    waited: f32,
}

impl Leg {
    /// A leg that starts `distance` metres from its point.
    pub fn new(distance: f32) -> Leg {
        Leg {
            best: distance,
            since_best: 0.0,
            waited: 0.0,
        }
    }

    /// One frame of `dt` seconds, `distance` metres from the point. Gives
    /// [`RouteEnd::Blocked`] after an unbroken wait of `wait_s`, checked first,
    /// [`RouteEnd::Stuck`] after `stuck_s` without progress, and else `None`.
    ///
    /// Progress is by the distance to the point, not by displacement, so a
    /// walker shoved to and fro or circling its point still ends.
    pub fn tick(
        &mut self,
        distance: f32,
        doing: Doing,
        dt: f32,
        limits: &Limits,
    ) -> Option<RouteEnd> {
        // A paused frame changes no clock, whatever the walker is doing.
        if dt == 0.0 {
            return None;
        }
        if distance < self.best - limits.progress {
            self.best = distance;
            self.since_best = 0.0;
        } else {
            self.since_best += dt;
        }
        match doing {
            Doing::Walking => self.waited = 0.0,
            Doing::Waiting => self.waited += dt,
        }

        if self.waited >= limits.wait_s {
            Some(RouteEnd::Blocked)
        } else if self.since_best >= limits.stuck_s {
            Some(RouteEnd::Stuck)
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f32 = 0.1;
    const LIMITS: Limits = Limits {
        progress: 0.05,
        wait_s: 10.0,
        stuck_s: 15.0,
    };

    /// `count` frames at one distance: the first end, with its frame from 1.
    fn run(
        leg: &mut Leg,
        distance: f32,
        doing: Doing,
        count: u32,
        limits: &Limits,
    ) -> Option<(u32, RouteEnd)> {
        (1..=count).find_map(|frame| {
            let end = leg.tick(distance, doing, DT, limits);
            end.map(|end| (frame, end))
        })
    }

    #[test]
    fn waiting_alone_ends_blocked_not_stuck() {
        let mut leg = Leg::new(5.0);

        let end = run(&mut leg, 5.0, Doing::Waiting, 200, &LIMITS);

        assert_eq!(end, Some((100, RouteEnd::Blocked)));
    }

    #[test]
    fn blocked_is_checked_first() {
        let both = Limits {
            stuck_s: 10.0,
            ..LIMITS
        };
        let mut leg = Leg::new(5.0);

        let end = run(&mut leg, 5.0, Doing::Waiting, 200, &both);

        assert_eq!(end, Some((100, RouteEnd::Blocked)));
    }

    #[test]
    fn a_walking_frame_breaks_the_wait() {
        // Too long for the stuck clock to fire here: only the wait is judged.
        let limits = Limits {
            stuck_s: 60.0,
            ..LIMITS
        };
        let mut leg = Leg::new(5.0);

        assert_eq!(run(&mut leg, 5.0, Doing::Waiting, 99, &limits), None);
        assert_eq!(run(&mut leg, 5.0, Doing::Walking, 1, &limits), None);
        assert_eq!(run(&mut leg, 5.0, Doing::Waiting, 99, &limits), None);
    }

    #[test]
    fn walking_without_getting_nearer_ends_stuck() {
        let mut leg = Leg::new(5.0);

        let end = run(&mut leg, 5.0, Doing::Walking, 200, &LIMITS);

        assert_eq!(end, Some((150, RouteEnd::Stuck)));
    }

    #[test]
    fn a_circling_walker_ends_stuck() {
        let mut leg = Leg::new(5.0);

        let end = (1..=200).find_map(|frame| {
            let distance = if frame % 2 == 0 { 5.0 } else { 5.3 };
            let end = leg.tick(distance, Doing::Walking, DT, &LIMITS);
            end.map(|end| (frame, end))
        });

        assert_eq!(end, Some((150, RouteEnd::Stuck)));
    }

    #[test]
    fn creeping_nearer_by_less_than_progress_ends_stuck() {
        let mut leg = Leg::new(5.0);

        let end = (1..=200).find_map(|frame| {
            let distance = 5.0 - 0.0001 * frame as f32;
            let end = leg.tick(distance, Doing::Walking, DT, &LIMITS);
            end.map(|end| (frame, end))
        });

        assert_eq!(end, Some((150, RouteEnd::Stuck)));
    }

    #[test]
    fn getting_nearer_resets_the_stuck_clock() {
        let mut leg = Leg::new(5.0);

        assert_eq!(run(&mut leg, 5.0, Doing::Walking, 140, &LIMITS), None);
        assert_eq!(run(&mut leg, 4.9, Doing::Walking, 1, &LIMITS), None);
        // 14.9 s more without an end, and the clock still runs from there.
        let end = run(&mut leg, 4.9, Doing::Walking, 200, &LIMITS);
        assert_eq!(end, Some((150, RouteEnd::Stuck)));
    }

    #[test]
    fn a_crowd_that_comes_and_goes_still_ends() {
        let mut leg = Leg::new(5.0);

        // 5 s waiting, then 1 s walking, over and over.
        let end = (1..=200).find_map(|frame| {
            let doing = if (frame - 1) % 60 < 50 {
                Doing::Waiting
            } else {
                Doing::Walking
            };
            let end = leg.tick(5.0, doing, DT, &LIMITS);
            end.map(|end| (frame, end))
        });

        assert_eq!(end, Some((150, RouteEnd::Stuck)));
    }

    #[test]
    fn zero_dt_changes_nothing() {
        let mut leg = Leg::new(5.0);
        assert_eq!(run(&mut leg, 5.0, Doing::Waiting, 50, &LIMITS), None);
        let before = leg;

        // Neither a walking frame nor a nearer distance counts without time.
        for _ in 0..500 {
            assert_eq!(leg.tick(5.0, Doing::Waiting, 0.0, &LIMITS), None);
            assert_eq!(leg.tick(4.0, Doing::Walking, 0.0, &LIMITS), None);
        }

        assert_eq!(leg, before);
    }
}
