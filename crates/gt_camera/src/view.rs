//! What the camera shows of the orbit: its focus and distance, as they are or
//! trailing behind.

/// The share of a gap that an exponential approach at `rate` per second closes
/// in `dt` seconds, the same however the time is split into frames.
pub fn response(rate: f32, dt: f32) -> f32 {
    -(-rate * dt).exp_m1()
}

/// How a view trails its orbit. Rates are per second, finite and not negative.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lag {
    /// How fast the shown focus closes in, per axis `[x, y, z]`.
    pub focus_rate: [f32; 3],
    /// The farthest the shown focus is ever left behind; not negative.
    pub max_lag: f32,
    /// How fast the shown distance closes in.
    pub distance_rate: f32,
}

/// The focus and distance on screen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Shown {
    pub focus: [f32; 3],
    pub distance: f32,
}

impl Shown {
    /// Closes in on the orbit's `focus` and `distance` over `dt` seconds.
    pub fn ease(&mut self, focus: [f32; 3], distance: f32, lag: &Lag, dt: f32) {
        let mut kept: [f32; 3] = std::array::from_fn(|i| {
            (self.focus[i] - focus[i]) * (1.0 - response(lag.focus_rate[i], dt))
        });
        let length = kept.iter().map(|axis| axis * axis).sum::<f32>().sqrt();
        if length > lag.max_lag {
            kept = kept.map(|axis| axis / length * lag.max_lag);
        }
        self.focus = std::array::from_fn(|i| focus[i] + kept[i]);
        self.distance += (distance - self.distance) * response(lag.distance_rate, dt);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LAG: Lag = Lag {
        focus_rate: [12.0, 7.0, 12.0],
        max_lag: 1.4,
        distance_rate: 14.0,
    };

    fn shown() -> Shown {
        Shown {
            focus: [0.0; 3],
            distance: 30.0,
        }
    }

    #[test]
    fn the_focus_trails_per_axis_and_never_by_more_than_max_lag() {
        let mut shown = shown();
        shown.ease([1.0, 1.0, 0.0], 30.0, &LAG, 0.05);
        assert!(shown.focus[0] > shown.focus[1]); // y trails more slowly
        assert!((shown.focus[0] - response(12.0, 0.05)).abs() < 1e-6);
        assert!((shown.focus[1] - response(7.0, 0.05)).abs() < 1e-6);
        shown.ease([100.0, 0.0, 0.0], 30.0, &LAG, 0.05);
        assert!((100.0 - shown.focus[0]) <= 1.4 + 1e-4);
    }

    #[test]
    fn the_distance_eases_at_its_rate() {
        let mut shown = shown();
        shown.ease([0.0; 3], 12.0, &LAG, 0.05);
        let expected = 30.0 + (12.0 - 30.0) * response(14.0, 0.05);
        assert!((shown.distance - expected).abs() < 1e-5);
    }

    #[test]
    fn a_zero_dt_frame_keeps_the_view() {
        let mut view = shown();
        view.ease([0.5, 0.25, -0.5], 12.0, &LAG, 0.0);
        assert_eq!(view, shown());
    }
}
