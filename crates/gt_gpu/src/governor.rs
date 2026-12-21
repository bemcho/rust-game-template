//! The GPU governor: steps a quality ladder up while the GPU has time to spare
//! in each frame and down when it overruns, judged by the GPU time the
//! timestamp queries measure against the frame budget.
//!
//! The default ladder sizes the sun's shadow maps, a knob that changes without
//! compiling a pipeline (a texture in Bevy's per-frame texture cache). The
//! game caps the top with a ceiling.

/// One rung of the ladder.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rung {
    pub name: &'static str,
    /// Width and height of each directional shadow cascade's map (a power of two).
    pub shadow_map_size: usize,
}

/// The default ladder, cheapest first. [`DEFAULT_START`] is Bevy's own look
/// (2048 px shadow maps).
pub const DEFAULT_LADDER: [Rung; 5] = [
    Rung {
        name: "Low",
        shadow_map_size: 1024,
    },
    Rung {
        name: "Reduced",
        shadow_map_size: 2048,
    },
    Rung {
        name: "Balanced",
        shadow_map_size: 2048,
    },
    Rung {
        name: "High",
        shadow_map_size: 4096,
    },
    Rung {
        name: "Extended",
        shadow_map_size: 4096,
    },
];
pub const DEFAULT_START: usize = 2;

/// GPU time, as a share of the frame budget, under which a window counts as
/// headroom, and over which as an overrun. Between them the level holds.
const UP_BELOW: f32 = 0.85;
const DOWN_ABOVE: f32 = 1.0;
/// The whole frame, as a share of the budget, up to which frames are on time
/// (vsync jitter stays under it).
const FRAME_ON_TIME: f32 = 1.1;
/// Seconds of samples averaged into one judgement.
const WINDOW_SECONDS: f32 = 1.0;
/// Windows in a row it takes to step up (sustained headroom) or down.
const UP_WINDOWS: u32 = 5;
const DOWN_WINDOWS: u32 = 2;
/// Seconds after a step whose samples are dropped: the new shadow maps are
/// allocated then.
const SETTLE_SECONDS: f32 = 1.0;
/// Seconds a level stepped down from is barred, doubling each time it fails
/// again up to the most; a level that held longer than the most before
/// failing starts over from the least.
const RETRY_SECONDS: f32 = 60.0;
const RETRY_MAX_SECONDS: f32 = 480.0;
/// The frame rate judged when the display's is unknown, higher, or not waited for.
const DEFAULT_TARGET_FPS: f32 = 60.0;

/// Milliseconds the GPU may take per frame: `target_fps`'s interval when
/// given; otherwise the display's refresh interval (`refresh_mhz`, waited for
/// when `vsync`), never shorter than 60 FPS's, lengthened to the CPU's own
/// frame (`cpu_ms`), as GPU work inside it costs no frame rate, but to twice
/// the interval at most (30 FPS on a 60 Hz display), so a hitch is no headroom.
pub fn frame_budget_ms(
    refresh_mhz: Option<u32>,
    vsync: bool,
    target_fps: Option<f32>,
    cpu_ms: f32,
) -> f32 {
    let fastest = 1000.0 / DEFAULT_TARGET_FPS;
    if let Some(fps) = target_fps {
        return 1000.0 / fps;
    }
    let target = refresh_mhz
        .filter(|&mhz| vsync && mhz > 0)
        .map_or(fastest, |mhz| (1_000_000.0 / mhz as f32).max(fastest));
    target.max(cpu_ms.min(2.0 * target))
}

/// A change of level.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Step {
    pub from: usize,
    pub to: usize,
}

/// One window of samples: GPU time and the whole frame as shares of the budget.
#[derive(Default, Debug)]
struct Samples {
    start: f32,
    sum: f32,
    frame_sum: f32,
    count: u32,
}

/// The level on a ladder of `rungs` and the controller that moves it.
#[derive(Debug)]
pub struct Governor {
    level: usize,
    ceiling: usize,
    window: Samples,
    under: u32,
    over: u32,
    settle_until: f32,
    /// When the current level was entered.
    entered: f32,
    /// Per level: barred until, and the next bar's length.
    barred_until: Vec<f32>,
    backoff: Vec<f32>,
}

impl Governor {
    /// Starts at `start` on a ladder of `rungs` (at least one), never above
    /// `ceiling`; both are clamped to the ladder.
    pub fn new(rungs: usize, start: usize, ceiling: usize) -> Self {
        assert!(rungs > 0, "a ladder has at least one rung");
        let ceiling = ceiling.min(rungs - 1);
        Self {
            level: start.min(ceiling),
            ceiling,
            window: Samples::default(),
            under: 0,
            over: 0,
            settle_until: 0.0,
            entered: 0.0,
            barred_until: vec![0.0; rungs],
            backoff: vec![RETRY_SECONDS; rungs],
        }
    }

    pub fn level(&self) -> usize {
        self.level
    }

    /// Takes one frame's `gpu_ms` and whole `frame_ms` against `budget_ms` at
    /// `now` seconds, and returns the step when the level changed.
    pub fn observe(
        &mut self,
        now: f32,
        gpu_ms: f32,
        frame_ms: f32,
        budget_ms: f32,
    ) -> Option<Step> {
        if now < self.settle_until || budget_ms <= 0.0 {
            return None;
        }
        if self.window.count == 0 {
            self.window.start = now;
        } else if now - self.window.start >= WINDOW_SECONDS {
            let count = self.window.count as f32;
            let (gpu, frame) = (self.window.sum / count, self.window.frame_sum / count);
            self.window = Samples {
                start: now,
                ..Samples::default()
            };
            if let Some(step) = self.judge(now, gpu, frame <= FRAME_ON_TIME) {
                return Some(step);
            }
        }
        self.window.sum += gpu_ms / budget_ms;
        self.window.frame_sum += frame_ms / budget_ms;
        self.window.count += 1;
        None
    }

    /// Caps the level at `ceiling` from `now`: below the level it steps down
    /// there at once and bars the old level; above, the level may climb.
    ///
    /// The bar is the one an overrun earns, so it also doubles the level's
    /// back-off: a lowered ceiling says the level did not fit. The governor
    /// this was ported from barred a level it could not reserve memory for
    /// the same way.
    pub fn set_ceiling(&mut self, ceiling: usize, now: f32) -> Option<Step> {
        self.ceiling = ceiling.min(self.barred_until.len() - 1);
        if self.level <= self.ceiling {
            return None;
        }
        self.bar_level(now);
        Some(self.step_to(self.ceiling, now))
    }

    /// [`Self::set_ceiling`] for a pinned level: moves to `pin`, or to the
    /// ceiling while that is lower, in both directions and barring nothing.
    pub fn hold(&mut self, pin: usize, ceiling: usize, now: f32) -> Option<Step> {
        self.ceiling = ceiling.min(self.barred_until.len() - 1);
        let level = pin.min(self.ceiling);
        (level != self.level).then(|| self.step_to(level, now))
    }

    /// Measuring starts afresh from the level held, with no level barred.
    /// Samples taken right after the last step are still dropped.
    pub fn release(&mut self, now: f32) {
        *self = Self {
            settle_until: self.settle_until,
            entered: now,
            ..Self::new(self.barred_until.len(), self.level, self.ceiling)
        };
    }

    /// Counts a closed window whose mean GPU time was `gpu` of the budget,
    /// and steps when enough in a row say so. Headroom counts only while the
    /// frames came `on_time`: when something else makes them late, more
    /// quality costs it too (shadow casters are culled and queued on the CPU).
    fn judge(&mut self, now: f32, gpu: f32, on_time: bool) -> Option<Step> {
        (self.under, self.over) = if gpu < UP_BELOW && on_time {
            (self.under + 1, 0)
        } else if gpu > DOWN_ABOVE {
            (0, self.over + 1)
        } else {
            (0, 0)
        };
        if self.over >= DOWN_WINDOWS && self.level > 0 {
            self.bar_level(now);
            Some(self.step_to(self.level - 1, now))
        } else if self.under >= UP_WINDOWS
            && self.level < self.ceiling
            && now >= self.barred_until[self.level + 1]
        {
            Some(self.step_to(self.level + 1, now))
        } else {
            None
        }
    }

    /// Bars the current level, which overran, from coming back for a while:
    /// twice as long as last time, or the least if it held long before.
    fn bar_level(&mut self, now: f32) {
        let level = self.level;
        let bar = if now - self.entered > RETRY_MAX_SECONDS {
            RETRY_SECONDS
        } else {
            self.backoff[level]
        };
        self.barred_until[level] = now + bar;
        self.backoff[level] = (bar * 2.0).min(RETRY_MAX_SECONDS);
    }

    fn step_to(&mut self, level: usize, now: f32) -> Step {
        let step = Step {
            from: self.level,
            to: level,
        };
        self.level = level;
        self.under = 0;
        self.over = 0;
        self.window = Samples::default();
        self.settle_until = now + SETTLE_SECONDS;
        self.entered = now;
        step
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Five rungs from Balanced, the top allowed.
    fn balanced() -> Governor {
        Governor::new(5, DEFAULT_START, 4)
    }

    /// Feeds `seconds` of 60 FPS samples at `share` of a 16.7 ms budget from
    /// `*now`, and returns the levels it stepped to.
    fn run(governor: &mut Governor, now: &mut f32, seconds: f32, share: f32) -> Vec<usize> {
        let mut steps = Vec::new();
        let end = *now + seconds;
        while *now < end {
            if let Some(step) = governor.observe(*now, share * 16.7, 16.7, 16.7) {
                steps.push(step.to);
            }
            *now += 1.0 / 60.0;
        }
        steps
    }

    #[test]
    fn a_frame_late_for_another_reason_does_not_step_up() {
        // The GPU idles half the budget, but the frames come at 30 FPS:
        // the CPU or the render thread is late, and more shadows cost them.
        let mut governor = balanced();
        let mut now = 0.0;
        let mut stepped = false;
        while now < 30.0 {
            stepped |= governor.observe(now, 0.5 * 16.7, 33.4, 16.7).is_some();
            now += 1.0 / 30.0;
        }
        assert!(!stepped, "now at {}", governor.level());
        assert!(
            run(&mut governor, &mut now, 4.5, 0.5).is_empty(),
            "frames on time again count five windows from zero"
        );
        // The window open when they came back still holds late frames.
        assert_eq!(run(&mut governor, &mut now, 2.0, 0.5), [3]);
    }

    #[test]
    fn a_frame_a_little_late_still_has_headroom() {
        // Vsync jitter: frames 5% over the interval are on time.
        let mut governor = balanced();
        let mut now = 0.0;
        let mut steps = Vec::new();
        while now < 6.5 {
            if let Some(step) = governor.observe(now, 0.5 * 16.7, 17.5, 16.7) {
                steps.push(step.to);
            }
            now += 1.0 / 60.0;
        }
        assert_eq!(steps, [3]);
    }

    #[test]
    fn sustained_headroom_steps_up_after_five_windows_but_not_past_the_ceiling() {
        let mut governor = balanced();
        let mut now = 0.0;
        assert!(
            run(&mut governor, &mut now, 4.5, 0.5).is_empty(),
            "five windows first"
        );
        assert_eq!(run(&mut governor, &mut now, 1.0, 0.5), [3]);
        assert!(
            run(&mut governor, &mut now, 5.3, 0.5).is_empty(),
            "the settle second, then five windows again"
        );
        assert_eq!(run(&mut governor, &mut now, 1.0, 0.5), [4]);
        assert!(
            run(&mut governor, &mut now, 30.0, 0.5).is_empty(),
            "the top holds"
        );

        let mut capped = Governor::new(5, DEFAULT_START, 3);
        let mut now = 0.0;
        assert_eq!(run(&mut capped, &mut now, 60.0, 0.5), [3]);
    }

    #[test]
    fn between_the_thresholds_the_level_holds() {
        let mut governor = balanced();
        let mut now = 0.0;
        assert!(run(&mut governor, &mut now, 60.0, 0.92).is_empty());
        assert_eq!(governor.level(), DEFAULT_START);
    }

    #[test]
    fn sustained_overrun_steps_down_after_two_windows() {
        let mut governor = balanced();
        let mut now = 0.0;
        assert!(
            run(&mut governor, &mut now, 1.5, 1.3).is_empty(),
            "one window is a blip"
        );
        assert_eq!(run(&mut governor, &mut now, 1.0, 1.3), [1]);
        assert_eq!(run(&mut governor, &mut now, 3.5, 1.3), [0]);
        assert!(
            run(&mut governor, &mut now, 30.0, 1.3).is_empty(),
            "no lower than the bottom"
        );
    }

    #[test]
    fn a_single_window_over_between_headroom_resets_the_count() {
        let mut governor = balanced();
        let mut now = 0.0;
        assert!(run(&mut governor, &mut now, 3.5, 0.5).is_empty());
        assert!(run(&mut governor, &mut now, 1.0, 1.3).is_empty());
        assert!(
            run(&mut governor, &mut now, 4.0, 0.5).is_empty(),
            "headroom counts from zero again"
        );
    }

    #[test]
    fn samples_right_after_a_step_are_dropped() {
        let mut governor = balanced();
        let mut now = 0.0;
        assert_eq!(run(&mut governor, &mut now, 2.5, 1.3), [1]);
        // The new maps' allocation spikes the first second; it must not count.
        assert!(run(&mut governor, &mut now, 0.4, 5.0).is_empty());
        assert!(run(&mut governor, &mut now, 1.5, 0.9).is_empty());
        assert_eq!(governor.level(), 1);
    }

    #[test]
    fn a_failed_level_is_barred_for_sixty_seconds_then_doubles() {
        let mut governor = balanced();
        let mut now = 0.0;
        // Up to High, which overruns: back to Balanced, High barred for 60 s.
        assert_eq!(run(&mut governor, &mut now, 5.5, 0.5), [3]);
        assert_eq!(run(&mut governor, &mut now, 3.0, 1.3), [2]);
        assert!(run(&mut governor, &mut now, 59.0, 0.5).is_empty());
        assert_eq!(run(&mut governor, &mut now, 2.0, 0.5), [3]);
        // Fails again: barred for 120 s now.
        assert_eq!(run(&mut governor, &mut now, 3.0, 1.3), [2]);
        assert!(run(&mut governor, &mut now, 118.0, 0.5).is_empty());
        assert_eq!(run(&mut governor, &mut now, 2.5, 0.5), [3]);
    }

    #[test]
    fn a_level_that_held_long_before_failing_is_barred_the_least() {
        let mut governor = balanced();
        let mut now = 0.0;
        assert_eq!(run(&mut governor, &mut now, 5.5, 0.5), [3]);
        assert_eq!(run(&mut governor, &mut now, 3.0, 1.3), [2]);
        assert_eq!(run(&mut governor, &mut now, 62.0, 0.5), [3]);
        // Held for ten minutes: a later failure is a new situation.
        assert!(run(&mut governor, &mut now, 600.0, 0.9).is_empty());
        assert_eq!(run(&mut governor, &mut now, 3.0, 1.3), [2]);
        assert_eq!(run(&mut governor, &mut now, 62.0, 0.5), [3]);
    }

    #[test]
    fn lowering_the_ceiling_below_the_level_steps_down_at_once() {
        let mut governor = Governor::new(5, 3, 4);
        assert_eq!(governor.set_ceiling(4, 0.0), None, "the level is under it");
        assert_eq!(governor.set_ceiling(2, 0.0), Some(Step { from: 3, to: 2 }));
        assert_eq!(governor.level(), 2);
        let mut now = 0.0;
        assert!(
            run(&mut governor, &mut now, 30.0, 0.5).is_empty(),
            "headroom does not climb past the ceiling"
        );
    }

    #[test]
    fn raising_the_ceiling_lets_it_climb_once_the_old_level_is_no_longer_barred() {
        let mut governor = Governor::new(5, 3, 4);
        assert_eq!(governor.set_ceiling(1, 0.0), Some(Step { from: 3, to: 1 }));
        assert_eq!(governor.set_ceiling(4, 0.0), None);
        let mut now = 0.0;
        assert_eq!(
            run(&mut governor, &mut now, 59.0, 0.5),
            [2],
            "Balanced was never barred; High is, for 60 s"
        );
        assert_eq!(run(&mut governor, &mut now, 3.0, 0.5), [3]);
    }

    #[test]
    fn a_release_keeps_the_level_and_forgets_the_bars() {
        let mut governor = balanced();
        let mut now = 0.0;
        // High overruns: back to Balanced, High barred for 60 s.
        assert_eq!(run(&mut governor, &mut now, 5.5, 0.5), [3]);
        assert_eq!(run(&mut governor, &mut now, 3.0, 1.3), [2]);
        governor.release(now);
        assert_eq!(governor.level(), 2);
        assert_eq!(run(&mut governor, &mut now, 7.0, 0.5), [3]);
    }

    #[test]
    fn a_release_starts_measuring_afresh() {
        let mut governor = balanced();
        let mut now = 0.0;
        // One whole window over budget, and a second one open.
        assert!(run(&mut governor, &mut now, 1.5, 1.3).is_empty());
        governor.release(now);
        assert!(
            run(&mut governor, &mut now, 1.5, 1.3).is_empty(),
            "one window is a blip again"
        );
    }

    #[test]
    fn zero_budget_never_steps() {
        let mut governor = balanced();
        let mut now = 0.0;
        while now < 30.0 {
            assert_eq!(governor.observe(now, 50.0, 16.7, 0.0), None);
            now += 1.0 / 60.0;
        }
        assert_eq!(governor.level(), DEFAULT_START);
    }

    #[test]
    fn the_start_and_ceiling_stay_on_the_ladder() {
        assert_eq!(Governor::new(5, 9, 9).level(), 4);
        assert_eq!(Governor::new(5, 3, 1).level(), 1, "never above the ceiling");
    }

    #[test]
    fn the_budget_is_the_refresh_interval_but_never_past_60_fps() {
        let budget = |mhz, vsync| frame_budget_ms(mhz, vsync, None, 5.0);
        assert!((budget(Some(60_000), true) - 16.667).abs() < 0.01);
        assert!(
            (budget(Some(144_000), true) - 16.667).abs() < 0.01,
            "144 Hz: judged at 60"
        );
        assert!((budget(Some(50_000), true) - 20.0).abs() < 0.01);
        assert!(
            (budget(None, true) - 16.667).abs() < 0.01,
            "unknown refresh"
        );
        assert!(
            (budget(Some(30_000), false) - 16.667).abs() < 0.01,
            "not waiting for vsync: 60 FPS"
        );
    }

    #[test]
    fn a_target_frame_rate_replaces_the_display_and_the_cpu_frame() {
        assert!((frame_budget_ms(Some(60_000), true, Some(30.0), 5.0) - 33.333).abs() < 0.01);
        assert!(
            (frame_budget_ms(Some(60_000), true, Some(120.0), 15.0) - 8.333).abs() < 0.01,
            "asked for, it is the budget whatever the CPU takes"
        );
    }

    #[test]
    fn a_cpu_bound_frame_lends_the_gpu_its_time_down_to_30_fps() {
        let budget = |cpu_ms| frame_budget_ms(Some(60_000), true, None, cpu_ms);
        assert!(
            (budget(25.0) - 25.0).abs() < 0.01,
            "the GPU may take what the CPU does"
        );
        assert!(
            (budget(80.0) - 33.333).abs() < 0.01,
            "a hitch is not headroom"
        );
    }
}
