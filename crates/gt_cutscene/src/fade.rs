//! The curves a cut scene eases by.

/// Eases `t`, 0 to 1, in and out.
pub(crate) fn smoothstep(t: f32) -> f32 {
    t * t * (3.0 - 2.0 * t)
}

/// The share of the way left that an exponential approach at `rate` per second
/// covers in `dt` seconds.
pub(crate) fn response(rate: f32, dt: f32) -> f32 {
    1.0 - (-rate * dt).exp()
}

/// A caption's alpha: it fades in over `fade` seconds, from its shot's start.
// Nothing but the overlay reads this until Task 3 draws the captions.
#[cfg_attr(not(test), expect(dead_code))]
pub(crate) fn caption_alpha(age: f32, fade: f32) -> f32 {
    if fade <= 0.0 {
        return 1.0;
    }
    (age / fade).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_curves_are_roadsides() {
        assert!((smoothstep(0.25) - 0.15625).abs() < 1e-7);
        assert!((response(4.0, 0.25) - (1.0 - (-1.0f32).exp())).abs() < 1e-7);
        assert_eq!(
            (
                caption_alpha(0.0, 0.5),
                caption_alpha(0.2, 0.5),
                caption_alpha(0.6, 0.5)
            ),
            (0.0, 0.4, 1.0)
        );
        assert_eq!(caption_alpha(0.0, 0.0), 1.0);
    }
}
