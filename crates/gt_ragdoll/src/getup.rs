//! The rise's scalar maths: which authored keys a moment lies between, and how much of
//! each correction applies then.

use crate::body::GetUpKey;

/// The keys either side of `fraction`: (previous, following, stage start, stage end).
pub(crate) fn stage(keys: &[GetUpKey], fraction: f32) -> (Option<usize>, Option<usize>, f32, f32) {
    let next = keys
        .iter()
        .position(|key| fraction < key.at)
        .unwrap_or(keys.len());
    let previous = next.checked_sub(1);
    let following = (next < keys.len()).then_some(next);
    let start = previous.map_or(0.0, |i| keys[i].at);
    let end = following.map_or(1.0, |i| keys[i].at);
    (previous, following, start, end)
}

/// Clamped to 0..1, then eased: `t * t * (3.0 - 2.0 * t)`.
pub(crate) fn smoothstep(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// How much of the support shift applies: none at the rise's two ends, full from 12 % in.
/// The ends are the captured poses, so the body is never lifted or snapped as it leaves
/// physics.
pub(crate) fn support_envelope(fraction: f32) -> f32 {
    (fraction / 0.12)
        .min((1.0 - fraction) / 0.12)
        .clamp(0.0, 1.0)
}

/// How much the feet are held under the root: from 36 % to 66 % of the rise, fading in the
/// last 12 %.
pub(crate) fn plant_weight(fraction: f32) -> f32 {
    ((fraction - 0.36) / 0.30).clamp(0.0, 1.0) * ((1.0 - fraction) / 0.12).clamp(0.0, 1.0)
}

/// The pelvis lift that fits a rise sample to the ground `height_delta` below it, or `None`
/// at the rise's ends or for a non-finite delta. The first 10 % may lift up to 8 cm more.
pub(crate) fn ground_lift(fraction: f32, height_delta: f32) -> Option<f32> {
    if !(0.0..1.0).contains(&fraction) || fraction == 0.0 || !height_delta.is_finite() {
        return None;
    }
    // Keep exact captured endpoints. Interior corrections follow actual support, tapering
    // only just before the animation regains ownership.
    let envelope = (fraction / 0.10)
        .min((1.0 - fraction) / 0.10)
        .clamp(0.0, 1.0);
    let nominal = height_delta * envelope;
    // At the first non-zero sample, distal skin tips (hands and feet) can still extend a
    // little below their physical support proxy. Tapering twice would reject the same rest
    // pose indefinitely. Lift only enough to clear an ordinary 5 cm ground check, by at
    // most 8 cm beyond the pose-only projection; larger overlaps still fail.
    Some(if fraction < 0.10 && height_delta > 0.0 {
        nominal.max((height_delta - 0.04).clamp(0.0, 0.08))
    } else {
        nominal
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::body::RagdollBody;

    #[test]
    fn stages_split_the_rise_at_the_keys() {
        let keys = RagdollBody::humanoid().face_up;
        assert_eq!(stage(&keys, 0.0), (None, Some(0), 0.0, 0.25));
        assert_eq!(stage(&keys, 0.25), (Some(0), Some(1), 0.25, 0.52));
        assert_eq!(stage(&keys, 0.9), (Some(2), None, 0.76, 1.0));
        assert_eq!(stage(&keys, 1.0), (Some(2), None, 0.76, 1.0));
    }

    #[test]
    fn the_envelopes_fade_at_both_ends() {
        assert_eq!(support_envelope(0.0), 0.0);
        assert!((support_envelope(0.06) - 0.5).abs() < 1e-6);
        assert_eq!(support_envelope(0.5), 1.0);
        assert_eq!(support_envelope(1.0), 0.0);
        assert_eq!(plant_weight(0.36), 0.0);
        assert_eq!(plant_weight(0.7), 1.0);
        assert!((plant_weight(0.94) - 0.5).abs() < 1e-5);
    }

    #[test]
    fn the_first_sample_lifts_at_most_eight_centimetres() {
        assert_eq!(ground_lift(0.0, 0.1), None);
        assert_eq!(ground_lift(1.0, 0.1), None);
        assert_eq!(ground_lift(0.5, f32::NAN), None);
        assert_eq!(ground_lift(0.02, 0.15), Some(0.08));
        let down = ground_lift(0.02, -0.1).expect("inside the rise");
        assert!((down + 0.02).abs() < 1e-6);
        assert_eq!(ground_lift(0.5, 0.1), Some(0.1));
    }
}
