//! Distance drives the clip and every periodic correction. Time only eases changes.

use crate::{FootCycle, StrideRules, advance_phase, contact_weight, swing_lift};
use std::f32::consts::{PI, TAU};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum WalkError {
    InvalidInput,
    MissingBone,
    InvalidGround(usize),
    Unreachable,
}

/// Distances in metres, angles in radians, time in seconds.
#[derive(Clone, Copy, Debug)]
pub struct WalkRules {
    pub units_per_metre: f32,
    pub cycle_metres: f32,
    pub stride: StrideRules,
    pub blend_seconds: f32,
    pub ankle_width: f32,
    pub narrowing: f32,
    /// Fraction of stride.lift to add during swing.
    pub flexion: f32,
    /// Flexion from a straight knee.
    pub knee_range: [f32; 2],
    pub max_sink: f32,
    pub max_slope: f32,
    pub pelvis_speed: f32,
    pub bob: f32,
    pub sway: f32,
    pub arm_swing: f32,
    pub chest_twist: f32,
    pub lean_per_acceleration: f32,
    pub max_lean: f32,
}

impl Default for WalkRules {
    fn default() -> Self {
        Self {
            units_per_metre: 1.0,
            cycle_metres: 1.3,
            stride: StrideRules::default(),
            blend_seconds: 0.22,
            ankle_width: 0.10,
            narrowing: 1.0,
            flexion: 0.65,
            knee_range: [0.20, 2.45],
            max_sink: 0.38,
            max_slope: std::f32::consts::FRAC_PI_4,
            pelvis_speed: 0.45,
            bob: 0.012,
            sway: 0.018,
            arm_swing: 0.14,
            chest_twist: 0.07,
            lean_per_acceleration: 0.04,
            max_lean: 0.19,
        }
    }
}

impl WalkRules {
    pub(crate) fn validate(&self) -> Result<(), WalkError> {
        let [min, max] = self.knee_range;
        let positive = [
            self.units_per_metre,
            self.cycle_metres,
            self.blend_seconds,
            self.stride.fade,
            self.stride.lift_shape,
            self.pelvis_speed,
        ];
        let nonnegative = [
            self.ankle_width,
            self.stride.lift,
            self.max_sink,
            self.max_lean,
            self.bob,
            self.sway,
            self.arm_swing,
            self.chest_twist,
            self.lean_per_acceleration,
        ];
        if positive.iter().all(|v| v.is_finite() && *v > 0.0)
            && nonnegative.iter().all(|v| v.is_finite() && *v >= 0.0)
            && (0.0..=1.0).contains(&self.narrowing)
            && (0.0..=1.0).contains(&self.flexion)
            && (0.0..std::f32::consts::FRAC_PI_2).contains(&self.max_slope)
            && min > 0.0
            && min < max
            && max < PI
        {
            Ok(())
        } else {
            Err(WalkError::InvalidInput)
        }
    }
}

/// Keep one per character. Reset it and the rig's contacts after teleporting.
#[derive(Clone, Copy, Default, Debug)]
pub struct WalkState {
    phase: f32,
    blend: f32,
    velocity: [f32; 2],
    lean: [f32; 2],
}

#[derive(Clone, Copy, Debug)]
pub struct WalkFrame {
    pub phase: f32,
    /// Seek the walk clip to phase and mix it with idle using this weight.
    pub weight: f32,
    pub contact: [f32; 2],
    pub lift: [f32; 2],
    pub sway: f32,
    pub bob: f32,
    pub lean: [f32; 2],
    pub twist: f32,
    pub arm: f32,
    pub(crate) dt: f32,
}

impl WalkState {
    /// Accepted world displacement and heading in XZ. Changes of velocity include
    /// centripetal acceleration even at constant speed around a bend.
    pub fn advance(
        &mut self,
        rules: &WalkRules,
        cycle: FootCycle,
        delta: [f32; 2],
        forward: [f32; 2],
        dt: f32,
    ) -> Result<WalkFrame, WalkError> {
        rules.validate()?;
        if !dt.is_finite()
            || dt <= 0.0
            || !delta.into_iter().chain(forward).all(f32::is_finite)
            || forward == [0.0; 2]
        {
            return Err(WalkError::InvalidInput);
        }
        let offset = match cycle {
            FootCycle::Stride(s)
                if s.start >= 0.0 && s.start < s.end && s.end <= 1.0 && s.end - s.start < 1.0 =>
            {
                s.start
            }
            FootCycle::Stride(_) => return Err(WalkError::InvalidInput),
            _ => 0.0,
        };
        let metres = delta.map(|d| d / rules.units_per_metre);
        self.phase = advance_phase(self.phase, rules.cycle_metres, metres, forward);
        let moving = matches!(cycle, FootCycle::Stride(_)) && delta != [0.0; 2];
        let step = dt / rules.blend_seconds;
        self.blend = (self.blend + if moving { step } else { -step }).clamp(0.0, 1.0);
        let weight = self.blend * self.blend * (3.0 - 2.0 * self.blend);
        for (i, d) in metres.into_iter().enumerate() {
            let v = d / dt;
            let target = ((v - self.velocity[i]) * rules.lean_per_acceleration / dt)
                .clamp(-rules.max_lean, rules.max_lean);
            self.lean[i] += (target - self.lean[i]) * (1.0 - (-step).exp());
            self.velocity[i] = v;
        }
        let angle = TAU * (self.phase - offset);
        let opposition = angle.cos() * weight;
        let contact = [0, 1].map(|i| {
            let down = contact_weight(cycle, self.phase, i, &rules.stride);
            if cycle == FootCycle::Lifted {
                0.0
            } else {
                1.0 - weight * (1.0 - down)
            }
        });
        let lift =
            [0, 1].map(|i| swing_lift(cycle, self.phase, i, rules.flexion, &rules.stride) * weight);
        Ok(WalkFrame {
            phase: self.phase,
            weight,
            contact,
            lift,
            dt,
            sway: rules.sway * angle.sin() * weight,
            bob: rules.bob * (2.0 * angle).cos() * -weight,
            lean: self.lean,
            twist: rules.chest_twist * opposition,
            arm: rules.arm_swing * opposition,
        })
    }
}

/// The vertical interval for the common pelvis offset, given the foot's
/// horizontal distance squared and height relative to its thigh.
pub(crate) fn hip_interval(
    lengths: [f32; 2],
    horizontal_sq: f32,
    height: f32,
    range: [f32; 2],
) -> Result<[f32; 2], WalkError> {
    let [a, b] = lengths;
    let vertical_sq = |angle: f32| a * a + b * b + 2.0 * a * b * angle.cos() - horizontal_sq;
    let top = vertical_sq(range[0]);
    if !top.is_finite() || top < 0.0 || a <= 0.0 || b <= 0.0 {
        return Err(WalkError::Unreachable);
    }
    Ok([
        height + vertical_sq(range[1]).max(0.0).sqrt(),
        height + top.sqrt(),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Stance;

    #[test]
    fn turning_at_constant_speed_leans_inward_and_stopping_preserves_phase() {
        let rules = WalkRules::default();
        let stride = FootCycle::Stride(Stance {
            start: 0.1,
            end: 0.6,
        });
        let mut walk = WalkState::default();
        for _ in 0..30 {
            walk.advance(&rules, stride, [0.0, 0.02], [0.0, 1.0], 0.02)
                .unwrap();
        }
        let turn = walk
            .advance(&rules, stride, [0.02, 0.0], [1.0, 0.0], 0.02)
            .unwrap();
        assert!(turn.lean[0] > 0.0 && turn.lean[1] < 0.0);
        let mut weight = turn.weight;
        for _ in 0..20 {
            let f = walk
                .advance(&rules, stride, [0.0; 2], [1.0, 0.0], 0.02)
                .unwrap();
            assert_eq!(f.phase, turn.phase);
            assert!((weight - f.weight).abs() < 0.15);
            weight = f.weight;
        }
        assert_eq!(weight, 0.0);
    }
}
