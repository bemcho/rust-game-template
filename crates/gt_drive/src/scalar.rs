//! Two small laws the motor shares with every walker.

/// The share of the way to a target that a rate closes in `dt` seconds: `1 - e^(-rate * dt)`.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "the body that uses it arrives in the next commit")
)]
pub(crate) fn response(rate: f32, dt: f32) -> f32 {
    -(-rate * dt).exp_m1()
}

/// A fall under `gravity` for `dt` seconds from height `y` at vertical speed `vy`: the new
/// height and speed.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "the body that uses it arrives in the next commit")
)]
pub(crate) fn freefall(y: f32, vy: f32, gravity: f32, dt: f32) -> (f32, f32) {
    (y + (vy - 0.5 * gravity * dt) * dt, vy - gravity * dt)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn response_is_one_minus_e_to_the_minus_rate_dt() {
        assert_eq!(response(9.0, 0.02), -(-0.18f32).exp_m1());
        assert!((response(9.0, 0.02) - (1.0 - (-0.18f32).exp())).abs() < 1e-6);
        assert_eq!(response(5.0, 0.0), 0.0);
    }

    #[test]
    fn freefall_matches_the_constant_acceleration_law() {
        let (y, vy) = freefall(10.0, 0.0, 9.81, 0.5);
        // y0 + v0 t - g t^2 / 2, and v0 - g t.
        assert!((y - (10.0 - 0.5 * 9.81 * 0.25)).abs() < 1e-5);
        assert!((vy + 4.905).abs() < 1e-5);
        // The formula's own value, bit for bit.
        assert_eq!(y, 10.0 + (0.0 - 0.5 * 9.81 * 0.5) * 0.5);
        assert_eq!(vy, 0.0 - 9.81 * 0.5);
    }
}
