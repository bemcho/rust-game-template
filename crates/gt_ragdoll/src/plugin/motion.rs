//! Carry relative animation into the newly created bodies once, before the first tick.

use super::rig::{Pose, Ragdoll};
use crate::{MotionRules, RagdollPart};
use avian3d::prelude::*;
use bevy::prelude::*;

impl Ragdoll {
    /// Add each part's swing and spin to the velocities set by [Self::activate].
    /// Call once after configuring masses and before the first physics tick.
    /// `previous` is a [Self::current_pose] from `seconds` ago. Discard history
    /// after a teleport or rig change. Include all animated ancestors in the
    /// bone list. Other ancestors are treated as fixed. Scale must be positive
    /// and uniform, allowing 0.01% relative rounding error on each local frame.
    ///
    /// By default each part uses its Avian mass or its collider's mass at the
    /// current density. For custom weights, supply positive kg in [Self::bodies]
    /// order. These weights only remove linear drift, leaving the accepted
    /// velocity and any hit intact. The game still owns its mass setup.
    ///
    /// Returns false without changing any velocity on invalid input, an old
    /// sample, a second transfer or a call before activation or after [Self::sample].
    /// Ignore the result if ordinary rigid activation is the desired fallback.
    pub fn inherit_motion(
        &mut self,
        world: &mut World,
        previous: &[(Entity, Transform)],
        seconds: f32,
        rules: MotionRules,
        masses: Option<&[f32]>,
    ) -> bool {
        if !self.can_inherit_motion
            || !rules.accepts(seconds)
            || masses.is_some_and(|m| m.len() != self.bodies.len())
            || self.check_pose(previous).is_err()
        {
            return false;
        }
        let Some(velocities) = self.starting_velocities(world, previous, seconds, rules, masses)
        else {
            return false;
        };
        // The entire set was checked before the first write.
        for (entity, (linear, angular)) in self.bodies().zip(velocities) {
            world.get_mut::<LinearVelocity>(entity).unwrap().0 = linear;
            world.get_mut::<AngularVelocity>(entity).unwrap().0 = angular;
        }
        self.can_inherit_motion = false;
        true
    }

    fn starting_velocities(
        &self,
        world: &World,
        previous: &[(Entity, Transform)],
        seconds: f32,
        rules: MotionRules,
        masses: Option<&[f32]>,
    ) -> Option<Vec<(Vec3, Vec3)>> {
        let root = root_frame(world, self.root)?;
        let limit = self.units_per_metre * rules.max_speed;
        let mut velocities = Vec::with_capacity(self.bodies.len());
        let mut momentum = Vec3::ZERO;
        let mut total = 0.0;
        for (i, (part, entity)) in self.body.parts.iter().zip(self.bodies()).enumerate() {
            let mass = match masses {
                Some(kg) => kg[i],
                None => part_mass(world, entity)?,
            };
            if !mass.is_finite() || mass <= 0.0 {
                return None;
            }
            let (old, now) = self.part_poses(world, previous, part)?;
            let swing = (root.rotation
                * ((now.position * root.scale - old.position * root.scale) / seconds))
                .clamp_length_max(limit);
            let delta = (now.rotation * old.rotation.inverse()).normalize();
            // The same orientation can have either quaternion sign.
            let turn = if delta.w < 0.0 { -delta } else { delta };
            let spin = (turn.to_scaled_axis() / seconds).clamp_length_max(rules.max_spin);
            momentum += swing * mass;
            total += mass;
            velocities.push((swing, root.rotation * spin));
        }
        if !total.is_finite() || !limit.is_finite() {
            return None;
        }
        let drift = momentum / total;
        for (entity, (linear, angular)) in self.bodies().zip(&mut velocities) {
            *linear = world.get::<LinearVelocity>(entity)?.0 + (*linear - drift);
            *angular += world.get::<AngularVelocity>(entity)?.0;
            if !linear.is_finite() || !angular.is_finite() {
                return None;
            }
        }
        Some(velocities)
    }

    // Follow the skin hierarchy, which can include bones with no physical part.
    // Work in actor space so a large world translation never enters the difference.
    fn part_poses(
        &self,
        world: &World,
        previous: &[(Entity, Transform)],
        part: &RagdollPart,
    ) -> Option<(Pose, Pose)> {
        let mut entity = self.bind[part.bone].0;
        let mut old = Pose {
            position: Vec3::from_array(part.center),
            rotation: Quat::IDENTITY,
        };
        let mut now = old;
        while entity != self.root {
            let current = world.get::<Transform>(entity)?;
            let last = previous
                .iter()
                .find(|(e, _)| *e == entity)
                .map_or(current, |(_, t)| t);
            for (pose, local) in [(&mut old, last), (&mut now, current)] {
                if !valid_frame(local) {
                    return None;
                }
                pose.position = local.transform_point(pose.position);
                pose.rotation = local.rotation * pose.rotation;
            }
            entity = world.get::<ChildOf>(entity)?.parent();
        }
        old.rotation = old.rotation.normalize();
        now.rotation = now.rotation.normalize();
        Some((old, now))
    }
}

fn valid_frame(t: &Transform) -> bool {
    t.is_finite()
        && t.rotation.is_normalized()
        && t.scale.x > 0.0
        && t.scale
            .abs_diff_eq(Vec3::splat(t.scale.x), t.scale.x * 1e-4)
}

fn root_frame(world: &World, mut entity: Entity) -> Option<Transform> {
    let mut frame = *world.get::<Transform>(entity)?;
    if !valid_frame(&frame) {
        return None;
    }
    while let Some(parent) = world.get::<ChildOf>(entity) {
        entity = parent.parent();
        let local = world.get::<Transform>(entity)?;
        if !valid_frame(local) {
            return None;
        }
        frame = *local * frame;
    }
    Some(frame)
}

fn part_mass(world: &World, entity: Entity) -> Option<f32> {
    if let Some(mass) = world.get::<Mass>(entity) {
        return Some(mass.0);
    }
    let density = world.get::<ColliderDensity>(entity)?.0;
    if !density.is_finite() || density <= 0.0 {
        return None;
    }
    Some(world.get::<Collider>(entity)?.mass(density))
}
