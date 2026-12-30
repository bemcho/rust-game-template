//! Optional active joints on a physical ragdoll. The solver still owns the motion.
use super::Ragdoll;
use crate::{BallArc, JointDriveRules, JointLimit, body::MAX_PARTS};
use avian3d::prelude::*;
use bevy::prelude::*;

/// One joint's target for a solver tick. Torque limits are in N·m at full effort.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum JointTarget {
    /// Let this joint move passively within its mechanical limits.
    #[default]
    Free,
    /// Position motor about the hinge's local X axis, in radians from bind.
    Hinge { angle: f32, max_torque: f32 },
    /// A unit rotation applied after the child's bind rotation relative to
    /// its physical parent. Identity aims for the bind posture.
    Ball { bend: Quat, max_torque: f32 },
}

impl Ragdoll {
    /// Drive active joints before the solver runs. The callback receives the
    /// physical child index in [Self::bodies] order (starting at 1) and its
    /// joint limit. No callback runs outside a fall or with zero effort.
    ///
    /// Effort is clamped to 0..=1. Non-finite effort or invalid gains relax the
    /// whole rig. A mismatched target or invalid rotation relaxes that joint.
    /// Caps must be positive and below `f32::MAX` before and after scaling.
    /// Ball caps must also have a normal squared magnitude in both unit systems.
    /// Each ball applies equal and opposite torques, capped before accumulation.
    /// Keep the inputs in SI units even with [Self::resolve_scaled].
    ///
    /// This takes ownership of the rig's hinge motors and `ConstantTorque`
    /// components. Avian keeps both between ticks. Call once with zero effort
    /// to release them before you stop driving. Do not mix other persistent
    /// torque writers on these bodies. Changing a hinge command wakes a
    /// sleeping rig. Repeating an unchanged command lets it stay asleep.
    pub fn drive_joints(
        &self,
        world: &mut World,
        rules: JointDriveRules,
        effort: f32,
        mut target: impl FnMut(usize, JointLimit) -> JointTarget,
    ) {
        // Torque scales with squared length when the game keeps mass in kg.
        let power = effort.clamp(0.0, 1.0) * self.units_per_metre.powi(2);
        let active = effort.is_finite() && rules.is_valid() && power.is_finite() && power > 0.0;
        let mut torques = [Vec3::ZERO; MAX_PARTS];
        // build_joints skips only the root. No world-wide joint query.
        for (i, &entity) in (1..).zip(&self.joints) {
            let part = &self.body.parts[i];
            let goal = if active {
                target(i, part.limit)
            } else {
                JointTarget::Free
            };
            match part.limit {
                JointLimit::Hinge { .. } => {
                    let Some(mut hinge) = world.get_mut::<RevoluteJoint>(entity) else {
                        continue;
                    };
                    let next = motor(goal, power);
                    if hinge.motor == next {
                        continue;
                    }
                    hinge.motor = next;
                    // Avian wakes for a changed ConstantTorque, but a motor edit
                    // alone does not wake the island containing this hinge.
                    let child = hinge.body2;
                    if world.get::<Sleeping>(child).is_some() {
                        world.entity_mut(child).remove::<Sleeping>();
                    }
                }
                JointLimit::Ball { .. } => {
                    let parent = part.parent.expect("non-root part");
                    if let Some(torque) = self.ball_torque(world, i, rules, goal, power) {
                        torques[i] += torque;
                        torques[parent] -= torque;
                    }
                }
            }
        }
        for (entity, torque) in self.bodies().zip(torques) {
            if let Some(mut current) = world.get_mut::<ConstantTorque>(entity) {
                current.set_if_neq(ConstantTorque(torque));
            } else if torque != Vec3::ZERO {
                world.entity_mut(entity).insert(ConstantTorque(torque));
            }
        }
    }

    fn ball_torque(
        &self,
        world: &World,
        i: usize,
        rules: JointDriveRules,
        goal: JointTarget,
        power: f32,
    ) -> Option<Vec3> {
        let JointTarget::Ball { bend, max_torque } = goal else {
            return None;
        };
        // clamp_length_max compares squared lengths. An overflowing square
        // would let an over-limit torque through. The last check also leaves
        // headroom to sum the reactions of several children in world units.
        if !bend.is_normalized()
            || !valid_limit(max_torque, power)
            || !max_torque.powi(2).is_normal()
            || !(max_torque * power).powi(2).is_normal()
        {
            return None;
        }
        let joint = world.get::<SphericalJoint>(self.joints[i - 1])?;
        let a = world.get::<Rotation>(joint.body1)?.0;
        let b = world.get::<Rotation>(joint.body2)?.0;
        let spin = world.get::<AngularVelocity>(joint.body2)?.0
            - world.get::<AngularVelocity>(joint.body1)?.0;
        let desired = a * self.bodies[i].bind_from_parent * bend;
        let delta = (desired * b.inverse()).normalize();
        // Prefer a positive scalar for the short arc. At exactly half a turn
        // it is zero, so the first nonzero axis component breaks the tie.
        let flip =
            rules.ball_arc == BallArc::Shortest && [delta.w, delta.x, delta.y, delta.z] < [0.0; 4];
        let error = if flip { -delta } else { delta }.to_scaled_axis();
        let scale = max_torque / rules.reference_torque;
        let torque = ((error * rules.stiffness - spin * rules.damping) * scale)
            .clamp_length_max(max_torque)
            * power;
        torque.is_finite().then_some(torque)
    }
}

// Avian 0.8 treats zero and f32::MAX as uncapped. Check the actual solver
// limit too, since scaling can underflow to zero or overflow to infinity.
fn valid_limit(limit: f32, power: f32) -> bool {
    let scaled = limit * power;
    limit > 0.0 && limit < f32::MAX && scaled > 0.0 && scaled < f32::MAX
}

fn motor(goal: JointTarget, power: f32) -> AngularMotor {
    match goal {
        JointTarget::Hinge { angle, max_torque }
            if angle.is_finite() && valid_limit(max_torque, power) =>
        {
            AngularMotor::new(MotorModel::DEFAULT)
                .with_target_position(angle)
                .with_max_torque(max_torque * power)
        }
        _ => AngularMotor::new_disabled(MotorModel::DEFAULT),
    }
}
