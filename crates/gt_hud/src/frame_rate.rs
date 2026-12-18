use std::time::Duration;

#[derive(Default)]
pub(crate) struct FrameTimes {
    elapsed: Duration,
    frames: u64,
}

impl FrameTimes {
    pub(crate) fn record(&mut self, delta: Duration, window: Duration) -> Option<String> {
        if delta.is_zero() {
            return None;
        }
        self.elapsed = self.elapsed.saturating_add(delta);
        self.frames += 1;
        if self.elapsed < window {
            return None;
        }

        let seconds = self.elapsed.as_secs_f64() / self.frames as f64;
        *self = Self::default();
        Some(format!(
            "{:.0} fps  {:.1} ms",
            seconds.recip(),
            seconds * 1000.0
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WINDOW: Duration = Duration::from_millis(500);

    #[test]
    fn steady_rate_rounds_to_whole_fps_and_tenths_of_a_millisecond() {
        let mut times = FrameTimes::default();
        let delta = Duration::from_secs_f64(1.0 / 60.0);
        for _ in 0..29 {
            assert_eq!(times.record(delta, WINDOW), None);
        }
        assert_eq!(
            times.record(delta, WINDOW).as_deref(),
            Some("60 fps  16.7 ms")
        );
    }

    #[test]
    fn averages_frame_times_and_starts_fresh_at_the_boundary() {
        let mut times = FrameTimes::default();
        assert_eq!(times.record(Duration::from_millis(100), WINDOW), None);
        assert_eq!(
            times.record(Duration::from_millis(400), WINDOW).as_deref(),
            Some("4 fps  250.0 ms")
        );
        assert_eq!(
            times.record(WINDOW, WINDOW).as_deref(),
            Some("2 fps  500.0 ms")
        );
    }

    #[test]
    fn skips_zero_and_counts_a_long_frame_once() {
        let mut times = FrameTimes::default();
        assert_eq!(times.record(Duration::ZERO, WINDOW), None);
        assert_eq!(
            times.record(Duration::from_secs(10), WINDOW).as_deref(),
            Some("0 fps  10000.0 ms")
        );
        assert_eq!(times.record(Duration::from_millis(499), WINDOW), None);
    }
}
