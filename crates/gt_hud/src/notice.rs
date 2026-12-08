//! A notice's clock and fade, in seconds.

/// The time left after `dt`.
pub(crate) fn tick(left: f32, dt: f32) -> f32 {
    (left - dt).max(0.0)
}

/// The alpha with `left` to go: `full`, fading to 0 over the last `fade`.
pub(crate) fn alpha(full: f32, left: f32, fade: f32) -> f32 {
    if fade > 0.0 {
        full * (left / fade).clamp(0.0, 1.0)
    } else if left > 0.0 {
        full
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_time_runs_down_to_zero() {
        assert_eq!(tick(1.0, 0.25), 0.75);
        assert_eq!(tick(0.1, 0.25), 0.0);
    }

    #[test]
    fn the_alpha_fades_over_the_last_part() {
        assert_eq!(alpha(0.8, 2.0, 0.5), 0.8);
        assert!((alpha(0.8, 0.25, 0.5) - 0.4).abs() < 1e-6);
        assert_eq!(alpha(0.8, 0.0, 0.5), 0.0);
        assert_eq!(alpha(0.8, 0.1, 0.0), 0.8);
    }
}
