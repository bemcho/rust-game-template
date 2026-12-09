//! A wait that ends once nothing has been busy for a while, or after a cap:
//! for a loading screen over a world whose pipelines, models and spawns are
//! still arriving.

/// When a [`WarmUp`] is over.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WarmUpRules {
    /// How long everything must stay quiet.
    pub settle_s: f32,
    /// Never hold the player longer than this, even if pipelines keep arriving.
    pub max_s: f32,
}

impl Default for WarmUpRules {
    fn default() -> Self {
        Self {
            settle_s: 0.4,
            max_s: 12.0,
        }
    }
}

/// The time a loading screen has been up, and how long it has been quiet.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WarmUp {
    shown: f32,
    settled: f32,
}

impl WarmUp {
    /// Adds one frame of `dt` seconds. `busy` is whether anything is still
    /// arriving: it starts the quiet time again. Returns true once the wait
    /// is over: quiet for `rules.settle_s`, or `rules.max_s` in all.
    pub fn step(&mut self, dt: f32, busy: bool, rules: WarmUpRules) -> bool {
        self.shown += dt;
        self.settled = if busy { 0.0 } else { self.settled + dt };
        self.settled >= rules.settle_s || self.shown >= rules.max_s
    }

    /// Seconds since the first step.
    pub fn shown(&self) -> f32 {
        self.shown
    }

    /// Seconds of quiet so far.
    pub fn settled(&self) -> f32 {
        self.settled
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SETTLE: f32 = 0.4;
    const MAX: f32 = 12.0;

    /// The arithmetic as the game had it, copied verbatim.
    fn reference_step(shown: &mut f32, settled: &mut f32, dt: f32, busy: bool) -> bool {
        *shown += dt;
        *settled = if busy { 0.0 } else { *settled + dt };
        *settled >= SETTLE || *shown >= MAX
    }

    /// A small linear congruential generator: the same sequence every run.
    struct Lcg(u64);

    impl Lcg {
        fn next(&mut self) -> u64 {
            self.0 = self
                .0
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            self.0 >> 33
        }

        fn unit(&mut self) -> f32 {
            (self.next() % 1_000_000) as f32 / 1_000_000.0
        }
    }

    #[test]
    fn the_step_is_todays_arithmetic_bit_for_bit() {
        let rules = WarmUpRules::default();
        let mut random = Lcg(7);
        let mut warm_up = WarmUp::default();
        let (mut shown, mut settled) = (0.0_f32, 0.0_f32);
        for step in 0..10_000 {
            let dt = match random.next() % 6 {
                0 => 1.0 / 60.0,
                1 => 1.0 / 144.0,
                2 => 0.1,
                3 => 0.25,
                4 => 0.0,
                _ => random.unit() * 0.5,
            };
            let busy = random.next().is_multiple_of(3);
            let lifted = warm_up.step(dt, busy, rules);
            let expected = reference_step(&mut shown, &mut settled, dt, busy);
            assert_eq!(lifted, expected, "lifted at step {step}");
            assert_eq!(
                warm_up.shown().to_bits(),
                shown.to_bits(),
                "shown at {step}"
            );
            assert_eq!(
                warm_up.settled().to_bits(),
                settled.to_bits(),
                "settled at {step}"
            );
            if lifted {
                warm_up = WarmUp::default();
                (shown, settled) = (0.0, 0.0);
            }
        }
    }

    #[test]
    fn quiet_for_the_settle_time_lifts() {
        let rules = WarmUpRules::default();
        let mut warm_up = WarmUp::default();
        let lifted: Vec<bool> = (0..4).map(|_| warm_up.step(0.1, false, rules)).collect();
        assert_eq!(lifted, [false, false, false, true]);
    }

    #[test]
    fn busy_starts_the_quiet_time_again() {
        let rules = WarmUpRules::default();
        let mut warm_up = WarmUp::default();
        for _ in 0..3 {
            assert!(!warm_up.step(0.1, false, rules));
        }
        assert!(!warm_up.step(0.1, true, rules));
        assert_eq!(warm_up.settled(), 0.0);
        for _ in 0..3 {
            assert!(!warm_up.step(0.1, false, rules));
        }
        assert!(warm_up.step(0.1, false, rules));
    }

    #[test]
    fn the_cap_lifts_a_warm_up_that_never_settles() {
        let rules = WarmUpRules::default();
        let mut warm_up = WarmUp::default();
        for step in 1..120 {
            assert!(!warm_up.step(0.1, true, rules), "lifted at step {step}");
        }
        assert!(warm_up.step(0.1, true, rules));
    }

    #[test]
    fn the_default_rules_are_four_tenths_and_twelve_seconds() {
        let rules = WarmUpRules::default();
        assert_eq!(rules.settle_s, 0.4);
        assert_eq!(rules.max_s, 12.0);
    }
}
