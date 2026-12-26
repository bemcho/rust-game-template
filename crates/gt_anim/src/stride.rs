//! When each foot is down and how far a swinging foot lifts, over a stride phase that
//! advances with the distance walked.

/// The share of the stride phase, 0 to 1, from the left foot's landing to its lift. The
/// right foot is half a phase later.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stance {
    pub start: f32,
    pub end: f32,
}

/// How a clip puts the feet down.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FootCycle {
    /// Both feet are down and none lifts: standing.
    Planted,
    /// The feet take turns, each down for the stance.
    Stride(Stance),
    /// Neither foot is down: a jump, a crawl, a climb.
    Lifted,
}

/// The numbers behind the curves; the defaults suit a human.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StrideRules {
    /// The phase over which a contact fades in or out.
    pub fade: f32,
    /// The highest extra lift of a swinging foot, in metres, at full effort.
    pub lift: f32,
    /// The exponent that keeps the lift gentle as the foot leaves.
    pub lift_shape: f32,
}

impl Default for StrideRules {
    fn default() -> Self {
        Self {
            fade: 0.03,
            lift: 0.07,
            lift_shape: 1.3,
        }
    }
}

pub(crate) fn smooth(edge0: f32, edge1: f32, value: f32) -> f32 {
    let t = ((value - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// How much a foot is on the ground, 0 to 1, at a stride phase. `side` is 0 for the left
/// foot and anything else for the right.
pub fn contact_weight(cycle: FootCycle, phase: f32, side: usize, rules: &StrideRules) -> f32 {
    let stance = match cycle {
        FootCycle::Planted => return 1.0,
        FootCycle::Lifted => return 0.0,
        FootCycle::Stride(stance) => stance,
    };
    let p = (phase + if side == 0 { 0.0 } else { 0.5 }).rem_euclid(1.0);
    smooth(stance.start - rules.fade, stance.start + rules.fade, p)
        * (1.0 - smooth(stance.end - rules.fade, stance.end + rules.fade, p))
}

/// Extra lift for sticky ground, starting gently as the foot extracts.
/// It is zero through the authored stance and at both swing boundaries.
/// `effort` is clamped to 0..1; a foot that is not striding does not lift.
pub fn swing_lift(
    cycle: FootCycle,
    phase: f32,
    side: usize,
    effort: f32,
    rules: &StrideRules,
) -> f32 {
    let FootCycle::Stride(stance) = cycle else {
        return 0.0;
    };
    let (start, end) = (stance.start, stance.end);
    let p = (phase + if side == 0 { 0.0 } else { 0.5 }).rem_euclid(1.0);
    let swing = ((p - end).rem_euclid(1.0)) / (1.0 - (end - start));
    if swing >= 1.0 {
        return 0.0;
    }
    let envelope = (std::f32::consts::PI * swing.powf(rules.lift_shape))
        .sin()
        .powi(2);
    rules.lift * effort.clamp(0.0, 1.0) * envelope
}

/// The stride phase after a step. `cycle` is the ground distance one whole clip covers;
/// the phase moves with the distance walked, back when the step runs against `forward`.
/// A displacement that is not finite leaves the phase where it was.
pub fn advance_phase(phase: f32, cycle: f32, displacement: [f32; 2], forward: [f32; 2]) -> f32 {
    let distance = (displacement[0] * displacement[0] + displacement[1] * displacement[1]).sqrt();
    if !distance.is_finite() {
        return phase;
    }
    let along = displacement[0] * forward[0] + displacement[1] * forward[1];
    let direction = if along < 0.0 { -1.0 } else { 1.0 };
    (phase + direction * distance / cycle).rem_euclid(1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const WALK: Stance = Stance {
        start: 0.25,
        end: 0.75,
    };
    const RUN: Stance = Stance {
        start: 0.35,
        end: 0.65,
    };

    fn contact(cycle: FootCycle, phase: f32, side: usize) -> f32 {
        contact_weight(cycle, phase, side, &StrideRules::default())
    }

    fn lift(cycle: FootCycle, phase: f32, side: usize, effort: f32) -> f32 {
        swing_lift(cycle, phase, side, effort, &StrideRules::default())
    }

    #[test]
    fn a_planted_foot_is_down_and_a_crouch_walk_strides() {
        let crouch_walk = FootCycle::Stride(WALK);
        assert_eq!(contact(FootCycle::Planted, 0.0, 0), 1.0);
        assert_eq!(contact(crouch_walk, 0.0, 0), 0.0);
        assert_eq!(contact(crouch_walk, 0.0, 1), 1.0);
        assert_eq!(contact(crouch_walk, 0.5, 0), 1.0);
        assert_eq!(lift(crouch_walk, 0.5, 0, 1.0), 0.0);
    }

    #[test]
    fn the_swing_lift_spares_the_stance_and_stays_bounded() {
        let walk = FootCycle::Stride(WALK);
        // Left walk stance is .25..75; the right is half a cycle later.
        assert_eq!(lift(walk, 0.5, 0, 1.0), 0.0);
        assert_eq!(lift(walk, 0.0, 1, 1.0), 0.0);
        assert_eq!(lift(walk, 0.75, 0, 1.0), 0.0);
        assert!(lift(walk, 0.0, 0, 1.0) > 0.05);
        assert_eq!(lift(walk, 0.0, 0, 0.0), 0.0);
        for cycle in [walk, FootCycle::Stride(RUN)] {
            for tick in 0..1000 {
                let phase = tick as f32 / 1000.0;
                let lifted = lift(cycle, phase, 0, 1.0);
                assert!((0.0..=0.07001).contains(&lifted));
                if contact(cycle, phase, 0) >= 1.0 {
                    assert_eq!(lifted, 0.0);
                }
            }
        }
        for cycle in [FootCycle::Planted, FootCycle::Lifted] {
            assert_eq!(lift(cycle, 0.0, 0, 1.0), 0.0);
        }
    }

    #[test]
    fn each_foot_keeps_its_half_of_the_cycle_and_a_run_flies() {
        let walk = FootCycle::Stride(WALK);
        assert_eq!(contact(walk, 0.0, 0), 0.0);
        assert_eq!(contact(walk, 0.0, 1), 1.0);
        assert_eq!(contact(walk, 0.5, 0), 1.0);
        assert_eq!(contact(walk, 0.5, 1), 0.0);
        let run = FootCycle::Stride(RUN);
        assert_eq!(contact(run, 0.25, 0), 0.0);
        assert_eq!(contact(run, 0.25, 1), 0.0);
        assert_eq!(contact(FootCycle::Lifted, 0.5, 0), 0.0);
    }

    #[test]
    fn the_phase_follows_distance_and_reverses() {
        let (walk, run, crouch_walk) = (1.5, 2.7, 0.9);
        let start = 0.1;
        let forward = [0.0, 1.0];
        let walked = advance_phase(start, walk, [0.0, 0.3], forward);
        assert!((walked - 0.3).abs() < 1e-5, "{walked}");
        assert_eq!(advance_phase(walked, walk, [0.0, 0.0], forward), walked);
        let reverse = advance_phase(walked, walk, [0.0, -0.15], forward);
        assert!((reverse - 0.2).abs() < 1e-5, "{reverse}");
        let running = advance_phase(start, run, [0.0, 0.27], forward);
        assert!((running - 0.2).abs() < 1e-5, "{running}");
        for fps in [30, 60, 120] {
            let mut phase = start;
            for _ in 0..fps {
                phase = advance_phase(phase, walk, [0.0, 0.9 / fps as f32], forward);
            }
            assert!((phase - 0.7).abs() < 2e-5, "{fps} FPS: {phase}");
        }
        let crouched = advance_phase(0.1, crouch_walk, [0.0, 0.18], forward);
        assert!((crouched - 0.3).abs() < 1e-5);
    }

    fn smooth_today(edge0: f32, edge1: f32, value: f32) -> f32 {
        let t = ((value - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    }

    /// The expression of a gait's contact as it was written inline, with its literals.
    fn contact_today(start: f32, end: f32, phase: f32, side: usize) -> f32 {
        let p = (phase + if side == 0 { 0.0 } else { 0.5 }).rem_euclid(1.0);
        let fade = 0.03;
        smooth_today(start - fade, start + fade, p)
            * (1.0 - smooth_today(end - fade, end + fade, p))
    }

    /// The same for the swing's extra lift.
    fn lift_today(start: f32, end: f32, phase: f32, side: usize, effort: f32) -> f32 {
        let p = (phase + if side == 0 { 0.0 } else { 0.5 }).rem_euclid(1.0);
        let swing = ((p - end).rem_euclid(1.0)) / (1.0 - (end - start));
        if swing >= 1.0 {
            return 0.0;
        }
        let envelope = (std::f32::consts::PI * swing.powf(1.3)).sin().powi(2);
        0.07 * effort.clamp(0.0, 1.0) * envelope
    }

    #[test]
    fn contact_and_lift_are_todays_expressions() {
        for stance in [WALK, RUN] {
            let cycle = FootCycle::Stride(stance);
            for side in 0..2 {
                for k in -16..=144 {
                    let phase = k as f32 / 128.0;
                    assert_eq!(
                        contact(cycle, phase, side).to_bits(),
                        contact_today(stance.start, stance.end, phase, side).to_bits(),
                        "contact {stance:?} side {side} phase {phase}"
                    );
                    for effort in [0.0, 0.37, 1.0, 1.5] {
                        assert_eq!(
                            lift(cycle, phase, side, effort).to_bits(),
                            lift_today(stance.start, stance.end, phase, side, effort).to_bits(),
                            "lift {stance:?} side {side} phase {phase} effort {effort}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn advance_phase_is_glams_order() {
        let cycles: [f32; 4] = [1.5, 2.7, 0.9, 0.7 * (40.0 / 30.0)];
        let displacements: [[f32; 2]; 7] = [
            [0.0, 0.3],
            [0.0, -0.15],
            [0.2, 0.1],
            [0.0, 0.0],
            [3.0, 4.0],
            [1e-30, 0.0],
            [-0.07, 0.31],
        ];
        let facings: [[f32; 2]; 3] = [[0.0, 1.0], [0.6, 0.8], [0.0, 0.0]];
        for cycle in cycles {
            for d in displacements {
                for f in facings {
                    for phase in [0.0, 0.1, 0.37, 0.99] {
                        let distance = (d[0] * d[0] + d[1] * d[1]).sqrt();
                        let along = d[0] * f[0] + d[1] * f[1];
                        let direction = if along < 0.0 { -1.0 } else { 1.0 };
                        let today = (phase + direction * distance / cycle).rem_euclid(1.0);
                        assert_eq!(
                            advance_phase(phase, cycle, d, f).to_bits(),
                            today.to_bits(),
                            "{phase} {cycle} {d:?} {f:?}"
                        );
                    }
                }
            }
        }
        for d in [
            [f32::NAN, 0.0],
            [f32::INFINITY, 0.0],
            [0.0, f32::NEG_INFINITY],
        ] {
            assert_eq!(advance_phase(0.4, 1.5, d, [0.0, 1.0]), 0.4);
        }
        // A step against the facing goes back.
        let back = advance_phase(0.5, 1.5, [0.0, -0.3], [0.0, 1.0]);
        assert!((back - 0.3).abs() < 1e-5, "{back}");
    }

    #[test]
    fn the_default_rules_are_the_human_numbers() {
        assert_eq!(
            StrideRules::default(),
            StrideRules {
                fade: 0.03,
                lift: 0.07,
                lift_shape: 1.3
            }
        );
    }
}
