//! Limit changes on the displayed skeleton. Never feed the correction into the solver.

use super::rig::{Ragdoll, global};
use crate::{ResponseError, ResponseRules, getup::smoothstep};
use bevy::prelude::*;

type Pose = Vec<(Entity, Transform)>;

/// Created once after rebasing the character root on a clear standing site.
pub struct Rise {
    from: Pose,
    rolled: Option<Pose>,
    idle: Pose,
    face_up: bool,
    rules: ResponseRules,
}

impl Ragdoll {
    fn check_pose(&self, pose: &[(Entity, Transform)]) -> Result<(), ResponseError> {
        if pose.len() != self.bind.len()
            || pose.iter().zip(&self.bind).any(|((e, t), (bone, _))| {
                e != bone
                    || !t.translation.is_finite()
                    || !t.rotation.is_normalized()
                    || !t.scale.is_finite()
            })
        {
            return Err(ResponseError::InvalidPose);
        }
        Ok(())
    }

    /// After a pose write, bound every joint origin's travel since previous,
    /// taken on the same root. False means keep approaching the target next frame.
    pub fn limit_handover(
        &self,
        world: &mut World,
        previous: &[(Entity, Transform)],
        rules: &ResponseRules,
    ) -> Result<bool, ResponseError> {
        rules.validate()?;
        self.check_pose(previous)?;
        let target = self.current_pose(world).ok_or(ResponseError::MissingBone)?;
        self.check_pose(&target)?;
        let apply = |world: &mut World, weight: f32| -> Result<(), ResponseError> {
            for ((entity, a), (_, b)) in previous.iter().zip(&target) {
                let mut local = world
                    .get_mut::<Transform>(*entity)
                    .ok_or(ResponseError::MissingBone)?;
                *local = if weight == 1.0 {
                    *b
                } else if weight == 0.0 {
                    *a
                } else {
                    Transform {
                        translation: a.translation.lerp(b.translation, weight),
                        rotation: a.rotation.slerp(b.rotation, weight).normalize(),
                        scale: a.scale.lerp(b.scale, weight),
                    }
                };
            }
            Ok(())
        };
        apply(world, 0.0)?;
        let position = |world: &World, e| {
            global(world, e)
                .map(|p| p.translation())
                .ok_or(ResponseError::MissingBone)
        };
        let before = previous
            .iter()
            .map(|(e, _)| position(world, *e))
            .collect::<Result<Vec<_>, _>>()?;
        let limit = self.units_per_metre * rules.max_joint_step;
        // A parent's turn sweeps its children along arcs. Check the actual
        // hierarchy again after shortening the step, even for a straight blend.
        let mut weight = 1.0;
        while weight > f32::EPSILON {
            apply(world, weight)?;
            let mut furthest = 0.0_f32;
            for ((e, _), old) in previous.iter().zip(&before) {
                furthest = furthest.max(position(world, *e)?.distance(*old));
            }
            if furthest <= limit {
                return Ok(weight == 1.0);
            }
            weight *= (limit / furthest).min(0.9);
        }
        apply(world, 0.0)?;
        Err(ResponseError::InvalidPose)
    }

    /// Capture after the final physics write, before teardown. Supply the resting
    /// basis used by getup_facing and an evaluated idle in current_pose order.
    pub fn begin_rise(
        &self,
        world: &World,
        basis: Quat,
        idle: Pose,
        rules: ResponseRules,
    ) -> Result<Rise, ResponseError> {
        rules.validate()?;
        self.check_pose(&idle)?;
        if !basis.is_normalized() {
            return Err(ResponseError::InvalidInput);
        }
        let from = self.current_pose(world).ok_or(ResponseError::MissingBone)?;
        let front = basis * Vec3::Z;
        let rolled = if front.y.abs() <= rules.side_threshold {
            let mut pose = from.clone();
            let (hips, t) = &mut pose[0];
            let parent = global(world, *hips)
                .ok_or(ResponseError::MissingBone)?
                .compute_transform()
                .rotation
                * t.rotation.inverse();
            let roll = Quat::from_rotation_arc(front, Vec3::NEG_Y);
            t.rotation = (parent.inverse() * roll * parent * t.rotation).normalize();
            Some(pose)
        } else {
            None
        };
        Ok(Rise {
            from,
            rolled,
            idle,
            face_up: front.y > rules.side_threshold,
            rules,
        })
    }
}

impl Rise {
    /// One displayed frame. Hold the requested fraction when limited, including
    /// at 1.0. Check the resulting pose against scenery before accepting it.
    pub fn sample(
        &self,
        rig: &Ragdoll,
        world: &mut World,
        fraction: f32,
        height_at: impl Fn(&World, Vec2) -> f32,
    ) -> Result<bool, ResponseError> {
        if !(0.0..=1.0).contains(&fraction) {
            return Err(ResponseError::InvalidInput);
        }
        rig.check_pose(&self.from)?;
        let previous = rig.current_pose(world).ok_or(ResponseError::MissingBone)?;
        let roll_end = self.rules.roll_fraction;
        if let Some(rolled) = &self.rolled
            && fraction < roll_end
        {
            let (hip, mut pose) = self.from[0];
            pose.rotation = pose
                .rotation
                .slerp(rolled[0].1.rotation, smoothstep(fraction / roll_end));
            *world
                .get_mut::<Transform>(hip)
                .ok_or(ResponseError::MissingBone)? = pose;
        } else {
            let (start, t) = match &self.rolled {
                Some(rolled) => (rolled, (fraction - roll_end) / (1.0 - roll_end)),
                None => (&self.from, fraction),
            };
            rig.recovery_pose(world, t, self.face_up, start, &self.idle);
        }
        let mut correction = f32::NEG_INFINITY;
        for point in rig.recovery_points(world) {
            let gap = height_at(world, point.xz()) - point.y;
            if !gap.is_finite() {
                for &(entity, pose) in &previous {
                    *world
                        .get_mut::<Transform>(entity)
                        .ok_or(ResponseError::MissingBone)? = pose;
                }
                return Err(ResponseError::InvalidGround);
            }
            correction = correction.max(gap);
        }
        if correction.abs() <= self.rules.max_ground_fit * rig.units_per_metre {
            rig.align_recovery_support(world, fraction, correction);
        }
        rig.limit_handover(world, &previous, &self.rules)
    }
}
