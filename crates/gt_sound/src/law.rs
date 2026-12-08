//! The one distance law of every positional sound.

/// A reach's floor, inside which the sound is at full volume, is `reach / FLOOR_SHARE`.
pub const FLOOR_SHARE: f32 = 8.0;
/// The cut-off takes the last 30 % of the reach.
pub const CUT_SHARE: f32 = 0.3;

/// Loudness 0..=1 of a sound heard from `distance` metres that is silent at `reach` metres.
///
/// Full inside the floor, inverse distance after it, eased smoothly to 0 at the
/// reach, so it never ends in a cliff. A negative distance counts as 0. A
/// distance that is not finite is silent; a reach that is not finite, or below
/// [`f32::MIN_POSITIVE`], is silent.
pub fn gain(distance: f32, reach: f32) -> f32 {
    if !distance.is_finite() || !reach.is_finite() || reach < f32::MIN_POSITIVE || distance >= reach
    {
        return 0.0;
    }
    let floor = reach / FLOOR_SHARE;
    let inverse = floor / distance.max(floor);
    let t = ((distance / reach - (1.0 - CUT_SHARE)) / CUT_SHARE).clamp(0.0, 1.0);
    inverse * (1.0 - t * t * (3.0 - 2.0 * t))
}

#[cfg(test)]
mod tests {
    use super::*;

    const REACHES: [f32; 4] = [10.0, 38.0, 400.0, 900.0];

    #[test]
    fn full_inside_the_floor() {
        for r in REACHES {
            assert_eq!(gain(0.0, r), 1.0);
            assert_eq!(gain(r / 8.0, r), 1.0);
            assert_eq!(gain(-3.0, r), 1.0);
        }
    }

    #[test]
    fn silent_at_and_past_the_reach() {
        for r in REACHES {
            assert_eq!(gain(r, r), 0.0);
            assert_eq!(gain(r * 3.0, r), 0.0);
        }
    }

    #[test]
    fn pinned_values() {
        for r in REACHES {
            assert!((gain(r * 0.5, r) - 0.25).abs() < 1e-6);
            assert!((gain(r * 0.7, r) - 1.0 / 5.6).abs() < 1e-6);
            assert!(gain(r * 0.99, r) < 0.01 && gain(r * 0.99, r) > 0.0);
        }
    }

    #[test]
    fn falls_strictly_from_the_floor_and_never_rises() {
        for r in REACHES {
            let mut last = gain(0.0, r);
            for step in 1..=400 {
                let distance = r * step as f32 / 400.0;
                let now = gain(distance, r);
                assert!(now <= last, "reach {r} rises at step {step}");
                if distance > r / FLOOR_SHARE && now > 0.0 {
                    assert!(now < last, "reach {r} does not fall at step {step}");
                }
                last = now;
            }
        }
    }

    #[test]
    fn bad_input_is_silent() {
        assert_eq!(gain(f32::NAN, 100.0), 0.0);
        assert_eq!(gain(f32::INFINITY, 100.0), 0.0);
        assert_eq!(gain(f32::NEG_INFINITY, 100.0), 0.0);
        for r in [0.0, -5.0, f32::NAN, f32::INFINITY] {
            assert_eq!(gain(1.0, r), 0.0, "{r}");
        }
        // A subnormal reach: at distance 0 its floor can round to 0 (0 / 0).
        for r in [f32::from_bits(1), f32::MIN_POSITIVE / 2.0] {
            assert_eq!(gain(0.0, r), 0.0, "{r}");
        }
    }
}
