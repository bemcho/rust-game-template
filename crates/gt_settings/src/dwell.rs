//! How long the pointer or the selection has rested on one thing.

use std::time::Duration;

#[derive(Debug)]
pub(crate) struct Dwell<T> {
    on: Option<T>,
    rested: Duration,
}

impl<T> Default for Dwell<T> {
    fn default() -> Self {
        Self {
            on: None,
            rested: Duration::ZERO,
        }
    }
}

impl<T: PartialEq> Dwell<T> {
    /// One more frame of `step` on `on`, counting from nothing when it changes.
    /// True once it has rested there for `delay`.
    pub(crate) fn rest(&mut self, on: Option<T>, step: Duration, delay: Duration) -> bool {
        if on == self.on {
            self.rested = self.rested.saturating_add(step);
        } else {
            self.on = on;
            self.rested = Duration::ZERO;
        }
        self.on.is_some() && self.rested >= delay
    }

    /// Forgets the rest, so that the next one counts from nothing.
    pub(crate) fn restart(&mut self) {
        self.on = None;
        self.rested = Duration::ZERO;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STEP: Duration = Duration::from_millis(100);
    const DELAY: Duration = Duration::from_millis(200);

    fn rest(dwell: &mut Dwell<u8>, on: Option<u8>) -> bool {
        dwell.rest(on, STEP, DELAY)
    }

    #[test]
    fn it_is_due_after_the_delay_and_stays_due() {
        let mut dwell = Dwell::default();
        let due: Vec<bool> = (0..4).map(|_| rest(&mut dwell, Some(1))).collect();
        assert_eq!(due, [false, false, true, true]);
    }

    #[test]
    fn another_thing_or_a_restart_counts_from_nothing() {
        let mut dwell = Dwell::default();
        for _ in 0..3 {
            rest(&mut dwell, Some(1));
        }
        assert!(!rest(&mut dwell, Some(2)));
        assert!(!rest(&mut dwell, Some(2)));
        assert!(rest(&mut dwell, Some(2)));
        dwell.restart();
        assert!(!rest(&mut dwell, Some(2)));
    }

    #[test]
    fn nothing_is_never_due() {
        let mut dwell = Dwell::<u8>::default();
        assert!((0..5).all(|_| !rest(&mut dwell, None)));
    }
}
