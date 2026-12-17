use std::time::Duration;

/// Size a picture to cover a window without changing its aspect ratio.
/// Both pairs are (width, height). An empty picture or window has no area to draw.
pub fn cover_size((w, h): (f32, f32), (width, height): (f32, f32)) -> (f32, f32) {
    if w <= 0. || h <= 0. || width <= 0. || height <= 0. {
        return (0., 0.);
    }
    let scale = (width / w).max(height / h);
    ((w * scale).max(width), (h * scale).max(height))
}

#[derive(Default)]
enum Picture {
    #[default]
    Loading,
    Loaded(Duration),
    Failed(Duration),
}

#[derive(Default)]
pub(crate) struct Clock {
    first: Option<Duration>,
    ready: Option<Duration>,
    picture: Picture,
    skipped: Option<Duration>,
    fading: Option<(Duration, f32)>,
}

pub(crate) enum Frame {
    Waiting,
    Fade(f32),
    Close(Duration),
}

impl Clock {
    pub fn skip(&mut self, now: Duration) {
        self.skipped.get_or_insert(now);
    }

    pub fn ready(&mut self, now: Duration) {
        self.ready.get_or_insert(now);
    }

    pub fn loading(&self) -> bool {
        matches!(self.picture, Picture::Loading) && self.fading.is_none()
    }

    pub fn loaded(&mut self, now: Duration) {
        self.picture = Picture::Loaded(now);
    }

    pub fn fail(&mut self, now: Duration) -> bool {
        if !self.loading() {
            return false;
        }
        self.picture = Picture::Failed(now);
        true
    }

    pub fn timeout(&self) -> Option<Duration> {
        self.ready
            .map(|at| at.saturating_add(Duration::from_secs(1)))
    }

    fn fade_start(&self, hold: Duration) -> Option<Duration> {
        let ready = self.ready?;
        let held = match self.picture {
            Picture::Loading => self.timeout()?,
            Picture::Loaded(at) => at.saturating_add(hold),
            Picture::Failed(at) => at,
        };
        Some(ready.max(self.skipped.map_or(held, |at| at.min(held))))
    }

    pub fn advance(&mut self, now: Duration, hold: Duration, fade: Duration) -> Frame {
        let first = *self.first.get_or_insert(now);
        // Keep the part of a long frame that crossed the hold deadline.
        let Some(start) = self.fade_start(hold).filter(|at| *at <= now) else {
            return Frame::Waiting;
        };
        let (start, previous) = self.fading.get_or_insert((start, 1.));
        let elapsed = now - *start;
        if elapsed >= fade {
            Frame::Close(now - first)
        } else {
            let alpha = (fade - elapsed).div_duration_f32(fade).min(*previous);
            let factor = alpha / *previous;
            *previous = alpha;
            Frame::Fade(factor)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cover_size_fills_the_window() {
        for (picture, (w, h)) in [
            ((1672., 941.), (1920., 1080.)),
            ((1672., 941.), (2560., 1080.)),
            ((1536., 1024.), (1920., 1080.)),
        ] {
            let (x, y) = cover_size(picture, (w, h));
            assert!(x >= w && y >= h);
            assert!((x - w).abs() < 0.01 || (y - h).abs() < 0.01);
            assert!((x / y - picture.0 / picture.1).abs() < 0.001);
        }
    }

    #[test]
    fn extending_a_fade_does_not_brighten_the_splash() {
        let mut clock = Clock::default();
        clock.ready(Duration::ZERO);
        clock.loaded(Duration::ZERO);
        let second = Duration::from_secs(1);
        clock.advance(second, Duration::ZERO, second * 2);
        let frame = clock.advance(second * 2, Duration::ZERO, second * 8);
        assert!(matches!(frame, Frame::Fade(1.0)));
    }

    #[test]
    fn failure_is_reported_only_once() {
        let mut clock = Clock::default();
        assert!(clock.fail(Duration::ZERO));
        assert!(!clock.fail(Duration::ZERO));
    }
}
