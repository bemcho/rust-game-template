//! Game time in hours, which a story may hold.

/// Game time, in hours since midnight before the first day.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Clock {
    hours: f32,
    /// Stopped while a story holds it.
    held: bool,
}

impl Clock {
    /// A clock at `hours` since midnight before the first day, running.
    pub fn at(hours: f32) -> Self {
        Self { hours, held: false }
    }

    /// Hours since midnight before the first day.
    pub fn hours(&self) -> f32 {
        self.hours
    }

    /// Hour of the day, from 0.0 up to 24.0.
    pub fn hour(&self) -> f32 {
        self.hours.rem_euclid(24.0)
    }

    /// The day's number: 0 from hour 0.0 on, and negative before it.
    pub fn day(&self) -> i32 {
        (self.hours / 24.0).floor() as i32
    }

    /// Whether a story holds it.
    pub fn held(&self) -> bool {
        self.held
    }

    /// Stops the clock until `release`.
    pub fn hold(&mut self) {
        self.held = true;
    }

    /// Starts it again, `skipped` hours later than it stopped.
    pub fn release(&mut self, skipped: f32) {
        if self.held {
            self.held = false;
            self.hours += skipped;
        }
    }

    /// Moves the clock on to the next `hour` of the day: today's if it is
    /// still to come, else tomorrow's. It never runs back, so the days (and
    /// their weather) keep their order.
    pub fn skip_to(&mut self, hour: f32) {
        self.hours += (hour - self.hour()).rem_euclid(24.0);
    }

    /// Runs the clock on by `hours`, unless it is held. The caller passes
    /// `seconds * rate / seconds_per_hour`, in that order.
    pub fn advance(&mut self, hours: f32) {
        if !self.held {
            self.hours += hours;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skipping_to_an_hour_only_moves_the_clock_on() {
        let mut night = Clock::at(24.0 * 10.0 + 3.5);
        night.skip_to(10.0);
        assert_eq!(night.hours(), 24.0 * 10.0 + 10.0, "the same morning");
        let mut afternoon = Clock::at(24.0 * 10.0 + 15.0);
        afternoon.skip_to(10.0);
        assert_eq!(afternoon.hours(), 24.0 * 11.0 + 10.0, "the next morning");
        let mut already = Clock::at(10.0);
        already.skip_to(10.0);
        assert_eq!(already.hours(), 10.0);
    }

    #[test]
    fn a_held_clock_stands_and_a_release_skips_once() {
        let mut clock = Clock::at(8.0);
        clock.hold();
        assert!(clock.held());
        clock.advance(1.0);
        assert_eq!(clock.hours(), 8.0, "held: it stands");
        clock.release(2.5);
        assert!(!clock.held());
        assert_eq!(clock.hours(), 10.5, "the skipped hours are added");
        clock.release(2.5);
        assert_eq!(
            clock.hours(),
            10.5,
            "a clock that is not held skips nothing"
        );
        clock.advance(0.5);
        assert_eq!(clock.hours(), 11.0);
    }

    #[test]
    fn hours_before_the_first_day_wrap_to_the_day_before() {
        let before = Clock::at(-1.0);
        assert_eq!(before.hour(), 23.0);
        assert_eq!(before.day(), -1);
        let later = Clock::at(48.0);
        assert_eq!(later.hour(), 0.0);
        assert_eq!(later.day(), 2);
    }
}
