//! How long a new display setting waits to be kept before it is reverted.

/// How long the player has to keep a new display setting.
pub const CONFIRM_SECONDS: f32 = 10.0;

pub(crate) struct RevertCountdown {
    left: f32,
}

impl RevertCountdown {
    pub(crate) fn new(seconds: f32) -> Self {
        Self { left: seconds }
    }

    /// Counts `dt` seconds down. True only in the tick where the time runs out.
    pub(crate) fn tick(&mut self, dt: f32) -> bool {
        let was_running = self.left > 0.0;
        self.left -= dt;
        was_running && self.left <= 0.0
    }

    /// Whole seconds to show, rounded up, so 0 means the time is out.
    pub(crate) fn seconds_left(&self) -> u32 {
        // The cast turns a negative number into 0.
        self.left.ceil() as u32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_countdown_runs_out_once_after_ten_seconds() {
        let mut countdown = RevertCountdown::new(CONFIRM_SECONDS);
        assert_eq!(countdown.seconds_left(), 10);
        for _ in 0..10 {
            assert!(!countdown.tick(0.99));
        }
        assert!(countdown.tick(0.99));
        assert!(!countdown.tick(0.99));
        assert!(!countdown.tick(0.99));
        assert_eq!(countdown.seconds_left(), 0);
    }

    #[test]
    fn seconds_left_rounds_up() {
        let mut countdown = RevertCountdown::new(CONFIRM_SECONDS);
        countdown.tick(0.5);
        assert_eq!(countdown.seconds_left(), 10);
        countdown.tick(9.0);
        assert_eq!(countdown.seconds_left(), 1);
        countdown.tick(0.1);
        assert_eq!(countdown.seconds_left(), 1);
        countdown.tick(0.5);
        assert_eq!(countdown.seconds_left(), 0);
    }
}
