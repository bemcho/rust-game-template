//! Distance drives the clip and every periodic correction. Time only eases changes.

use crate::{FootCycle, Stance, StrideRules, advance_phase, contact_weight, swing_lift};
use std::f32::consts::{PI, TAU};

/// Seconds without movement before the body counts as stopped.
const STOP_HOLD: f32 = 0.1;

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
    /// The tallest step a swinging foot is lifted over.
    pub max_step: f32,
    /// How far before and after the tallest step the lift begins and ends. A lower step is
    /// cleared from nearer.
    pub step_reach: f32,
    /// A planted foot further than this from where the clip has it steps over to it.
    pub max_stray: f32,
    /// A planted foot turned further than this from where the clip has it steps round.
    pub max_turn: f32,
    /// How long such a step takes. A step of the walk itself follows the distance walked.
    pub step_seconds: f32,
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
            max_step: 0.40,
            step_reach: 0.50,
            max_stray: 0.15,
            max_turn: 0.44,
            step_seconds: 0.40,
            pelvis_speed: 0.60,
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
            self.step_reach,
            self.step_seconds,
        ];
        let nonnegative = [
            self.ankle_width,
            self.stride.lift,
            self.max_sink,
            self.max_step,
            self.max_stray,
            self.max_turn,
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
    heading: [f32; 2],
    /// The velocity as the body's weight follows it, in metres a second.
    followed: [f32; 2],
    lean: [f32; 2],
    /// World units a second at the last movement; zero once stopped.
    velocity: [f32; 2],
    /// Seconds left before a body that does not move counts as stopped.
    hold: f32,
}

/// Where a foot of the clip is between its lift and its landing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Swing {
    /// From the lift, 0, to the landing, 1, whichever way the body walks.
    pub at: f32,
    /// The share of what was left of the swing that this frame walked.
    pub advance: f32,
    /// From the body to the point where the foot lands, in metres along the travel.
    pub landing: f32,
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
    pub(crate) swing: [Option<Swing>; 2],
    /// The unit direction of the last movement; zero before the first.
    pub(crate) heading: [f32; 2],
    /// World units a second at the last movement; zero once stopped.
    pub(crate) velocity: [f32; 2],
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
        let stance = checked_stance(cycle)?;
        let metres = delta.map(|d| d / rules.units_per_metre);
        let walked = metres[0].hypot(metres[1]);
        let velocity = self.carry(delta, dt);
        let moving = stance.is_some() && velocity != [0.0; 2];
        if let Some(stance) = stance
            && moving
            && self.blend == 0.0
        {
            self.phase = nearest_passing(stance, self.phase);
        }
        self.phase = advance_phase(self.phase, rules.cycle_metres, metres, forward);
        if walked > 0.0 {
            self.heading = metres.map(|m| m / walked);
        }
        let step = dt / rules.blend_seconds;
        self.blend = (self.blend + if moving { step } else { -step }).clamp(0.0, 1.0);
        let weight = self.blend * self.blend * (3.0 - 2.0 * self.blend);
        self.lean_into(rules, metres.map(|d| d / dt), step);
        let angle = TAU * (self.phase - stance.map_or(0.0, |s| s.start));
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
        let backward = self.heading[0] * forward[0] + self.heading[1] * forward[1] < 0.0;
        let swing = [0, 1].map(|i| {
            let stance = stance.filter(|_| moving)?;
            let lifted = lifted_share(stance, &rules.stride, self.phase, i)?;
            Some(swing(stance, rules, lifted, walked, backward))
        });
        let within_reason = |lean: f32| lean.clamp(-rules.max_lean, rules.max_lean);
        Ok(WalkFrame {
            phase: self.phase,
            weight,
            contact,
            lift,
            dt,
            swing,
            heading: self.heading,
            velocity,
            sway: rules.sway * angle.sin() * weight,
            bob: rules.bob * (2.0 * angle).cos() * -weight,
            lean: self.lean.map(within_reason),
            twist: rules.chest_twist * opposition,
            arm: rules.arm_swing * opposition,
        })
    }

    /// The velocity the walk goes by. A body that is moved less often than it is drawn does
    /// not move in every picture, so a stop counts only after [`STOP_HOLD`].
    fn carry(&mut self, delta: [f32; 2], dt: f32) -> [f32; 2] {
        if delta == [0.0; 2] {
            self.hold -= dt;
        } else {
            self.velocity = delta.map(|d| d / dt);
            self.hold = STOP_HOLD;
        }
        if self.hold <= 0.0 {
            self.velocity = [0.0; 2];
        }
        self.velocity
    }

    /// The followed velocity trails the real one, their difference is the acceleration, and
    /// the lean trails that. Both are solved over the whole frame, so that one long frame
    /// and many short ones lean alike.
    fn lean_into(&mut self, rules: &WalkRules, velocity: [f32; 2], step: f32) {
        let remains = (-step).exp();
        for (i, v) in velocity.into_iter().enumerate() {
            let behind = v - self.followed[i];
            let pull = behind / rules.blend_seconds * rules.lean_per_acceleration;
            self.lean[i] = (self.lean[i] + pull * step) * remains;
            self.followed[i] = v - behind * remains;
        }
    }
}

fn checked_stance(cycle: FootCycle) -> Result<Option<Stance>, WalkError> {
    match cycle {
        FootCycle::Stride(s)
            if s.start >= 0.0 && s.start < s.end && s.end <= 1.0 && s.end - s.start < 1.0 =>
        {
            Ok(Some(s))
        }
        FootCycle::Stride(_) => Err(WalkError::InvalidInput),
        FootCycle::Planted | FootCycle::Lifted => Ok(None),
    }
}

/// The phase nearest to `phase` at which one foot passes the other under the body, where
/// both already are when someone stands.
fn nearest_passing(stance: Stance, phase: f32) -> f32 {
    let middle = (stance.start + stance.end) * 0.5;
    (middle + ((phase - middle) * 2.0).round() * 0.5).rem_euclid(1.0)
}

fn lifted_span(stance: Stance, stride: &StrideRules) -> f32 {
    (1.0 - (stance.end - stance.start) + 2.0 * stride.fade).min(1.0)
}

/// How much of the time off the ground the clip's foot has behind it, forward through the
/// clip. `None` while the foot is down.
fn lifted_share(stance: Stance, stride: &StrideRules, phase: f32, side: usize) -> Option<f32> {
    let own = phase + if side == 0 { 0.0 } else { 0.5 };
    let since_lift = (own - (stance.end - stride.fade)).rem_euclid(1.0);
    let share = since_lift / lifted_span(stance, stride);
    (share < 1.0).then_some(share)
}

/// The body covers half a stance after the landing before it is over the foot.
fn swing(stance: Stance, rules: &WalkRules, lifted: f32, walked: f32, backward: bool) -> Swing {
    let span = lifted_span(stance, &rules.stride);
    let at = if backward { 1.0 - lifted } else { lifted };
    let step = walked / rules.cycle_metres / span;
    let half_stance = (stance.end - stance.start) * 0.5;
    // Never zero over zero: a held picture walks nothing, also at the landing.
    let left = (1.0 - (at - step).max(0.0)).max(f32::EPSILON);
    Swing {
        at,
        advance: (step / left).min(1.0),
        landing: ((1.0 - at) * span + half_stance) * rules.cycle_metres,
    }
}

/// The distance from the thigh to the ankle, squared, of a leg of two `lengths` whose knee
/// is flexed by `flexion`.
pub(crate) fn span_sq([a, b]: [f32; 2], flexion: f32) -> f32 {
    a * a + b * b + 2.0 * a * b * flexion.cos()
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
    let vertical_sq = |angle: f32| span_sq(lengths, angle) - horizontal_sq;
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

    const WALK: Stance = Stance {
        start: 0.1,
        end: 0.6,
    };

    #[test]
    fn turning_at_constant_speed_leans_inward_and_stopping_preserves_phase() {
        let rules = WalkRules::default();
        let stride = FootCycle::Stride(WALK);
        let mut walk = WalkState::default();
        for _ in 0..100 {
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

    /// The lean every sixth of a second of a start, a quarter turn and a stop.
    fn leans(hz: usize) -> Vec<[f32; 2]> {
        let rules = WalkRules::default();
        let mut walk = WalkState::default();
        let dt = 1.0 / hz as f32;
        (0..3 * hz)
            .map(|tick| {
                let middle = (tick as f32 + 0.5) * dt;
                let turn = (middle - 1.0).clamp(0.0, 0.5) * PI;
                let speed = if middle < 2.0 { 1.4 } else { 0.0 };
                let forward = [turn.sin(), turn.cos()];
                let delta = forward.map(|axis| axis * speed * dt);
                walk.advance(&rules, FootCycle::Stride(WALK), delta, forward, dt)
                    .unwrap()
                    .lean
            })
            .skip(hz / 6 - 1)
            .step_by(hz / 6)
            .collect()
    }

    #[test]
    fn a_start_a_turn_and_a_stop_lean_alike_at_every_frame_rate() {
        let finest = leans(1200);
        let peak = finest.iter().flatten().fold(0.0_f32, |a, b| a.max(b.abs()));
        assert!(peak > 0.05, "{peak}");
        for hz in [30, 60, 144] {
            for (i, (lean, exact)) in leans(hz).iter().zip(&finest).enumerate() {
                let [x, z] = [lean[0] - exact[0], lean[1] - exact[1]];
                assert!(
                    x.hypot(z) < 0.002,
                    "{hz} Hz, sixth {i}: {lean:?}, {exact:?}"
                );
            }
        }
    }

    #[test]
    fn a_walk_starts_with_one_foot_passing_the_other_and_keeps_its_phase_under_way() {
        let rules = WalkRules::default();
        let stride = FootCycle::Stride(WALK);
        let mut walk = WalkState::default();
        for middle in [0.85, 0.35, 0.85] {
            let start = walk
                .advance(&rules, stride, [0.0, 0.013], [0.0, 1.0], 0.01)
                .unwrap();
            let past = (start.phase - middle).rem_euclid(1.0);
            assert!((past - 0.01).abs() < 1e-4, "{} from {middle}", start.phase);
            // Nearly half a cycle, so the next start is nearer the other foot.
            for _ in 0..48 {
                walk.advance(&rules, stride, [0.0, 0.013], [0.0, 1.0], 0.01)
                    .unwrap();
            }
            for _ in 0..40 {
                walk.advance(&rules, stride, [0.0; 2], [0.0, 1.0], 0.01)
                    .unwrap();
            }
        }
    }

    #[test]
    fn a_body_moved_less_often_than_it_is_drawn_walks_on() {
        let rules = WalkRules::default();
        let mut walk = WalkState::default();
        let mut phase = 0.0;
        let mut cycles = 0.0;
        // 1.2 m/s, moved 60 times a second and drawn 144 times.
        for picture in 1..=288 {
            let moves = picture * 60 / 144 - (picture - 1) * 60 / 144;
            let delta = [0.0, moves as f32 * 1.2 / 60.0];
            let frame = walk
                .advance(
                    &rules,
                    FootCycle::Stride(WALK),
                    delta,
                    [0.0, 1.0],
                    1.0 / 144.0,
                )
                .unwrap();
            if picture > 144 {
                cycles += (frame.phase - phase).rem_euclid(1.0);
                assert_eq!(frame.weight, 1.0, "picture {picture}");
                assert!(frame.swing.iter().any(Option::is_some));
                assert_ne!(frame.velocity, [0.0; 2]);
            }
            phase = frame.phase;
        }
        let walked = 1.2 / rules.cycle_metres;
        assert!(
            (cycles - walked).abs() < 1e-3,
            "{cycles} cycles for {walked}"
        );
    }

    #[test]
    fn a_swing_ends_where_the_next_stance_begins_in_both_directions() {
        let rules = WalkRules::default();
        for (delta, share_past_lift) in [(0.0013, 0.25), (-0.0013, 0.75)] {
            let mut walk = WalkState {
                phase: 0.57 + 0.56 * 0.25,
                blend: 1.0,
                ..Default::default()
            };
            let frame = walk
                .advance(
                    &rules,
                    FootCycle::Stride(WALK),
                    [0.0, delta],
                    [0.0, 1.0],
                    0.01,
                )
                .unwrap();
            let swing = frame.swing[0].unwrap();
            assert!((swing.at - share_past_lift).abs() < 0.003, "{swing:?}");
            let left = (1.0 - share_past_lift) * 0.56 + 0.25;
            assert!((swing.landing - left * 1.3).abs() < 0.003, "{swing:?}");
            assert_eq!(frame.swing[1], None);
        }
    }
}
