//! A short physical deflection in joint space over an otherwise live clip.

use super::rig::{Ragdoll, global, shape, spawn_joint};
use crate::{RagdollBody, RagdollRules, ResponseError, ResponseRules, getup::smoothstep};
use avian3d::prelude::*;
use bevy::prelude::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Push {
    /// Keep animating and call advance_catch after each fresh pose.
    Catch,
    /// Hand off the displayed pose with activate and the original hit.
    Fall,
    /// The body was physical already and took the hit. Nothing to hand off.
    Struck,
}

#[derive(Clone, Copy, Debug)]
pub struct CatchStep {
    /// Feed this world displacement through the game's movement and clearance checks.
    pub displacement: Vec3,
    pub finished: bool,
}

pub(super) struct Catch {
    entities: [Entity; 3],
    bone: usize,
    start: Quat,
    strength: f32,
    travel: Vec3,
    elapsed: f32,
    previous: Option<(Quat, Quat)>,
    rules: ResponseRules,
}

impl Ragdoll {
    /// Keep model dimensions in model space. The caller also scales world gravity,
    /// geometry and input velocities. Returned rules use world units. The model stands in
    /// its bind pose on the plane through root, and its limbs and feet are fitted to that.
    /// Root itself is no bone: nothing here ever poses the character's own entity.
    pub fn resolve_scaled(
        world: &World,
        root: Entity,
        body: RagdollBody,
        mut rules: RagdollRules,
        units_per_metre: f32,
    ) -> Result<Self, ResponseError> {
        if !body.is_valid() {
            return Err(ResponseError::InvalidBody);
        }
        if !units_per_metre.is_finite() || units_per_metre <= 0.0 {
            return Err(ResponseError::InvalidInput);
        }
        rules.density /= units_per_metre.powi(3);
        rules.hit_max_lever *= units_per_metre;
        rules.hit_max_part_speed *= units_per_metre;
        rules.hit_max_speed *= units_per_metre;
        rules.sleep_linear *= units_per_metre;
        let mut rig = Self::resolve(world, root, body, rules).ok_or(ResponseError::MissingBone)?;
        if rig.bind.iter().any(|&(bone, _)| bone == root) {
            return Err(ResponseError::MissingBone);
        }
        rig.units_per_metre = units_per_metre;
        rig.fit_limbs(world)?;
        Ok(rig)
    }

    /// Classify one world-space delta velocity. A light hit simulates the nearest
    /// articulated segment around its own pivot. The pivot stays in the original
    /// frame so walking cannot inject energy. Only its angular delta reaches the skin.
    /// A body that is already physical takes the hit at once, whatever its strength.
    pub fn push(
        &mut self,
        world: &mut World,
        contact: Vec3,
        velocity: Vec3,
        rules: ResponseRules,
    ) -> Result<Push, ResponseError> {
        rules.validate()?;
        if !velocity.is_finite() || !contact.is_finite() || velocity == Vec3::ZERO {
            return Err(ResponseError::InvalidInput);
        }
        if !self.bodies.is_empty() {
            self.strike(world, contact, velocity)?;
            return Ok(Push::Struck);
        }
        let strength = velocity.length() / (rules.fall_speed * self.units_per_metre);
        if strength >= 1.0 {
            return Ok(Push::Fall);
        }
        if self.catch.is_some() {
            return Err(ResponseError::AlreadyActive);
        }
        let mut nearest = None;
        let mut best = f32::INFINITY;
        for part in self.body.parts.iter().skip(1) {
            let bone = global(world, self.bind[part.bone].0)
                .ok_or(ResponseError::MissingBone)?
                .compute_transform();
            let center = bone.rotation * (bone.scale * Vec3::from_array(part.center));
            let distance = (bone.translation + center).distance_squared(contact);
            if distance < best {
                best = distance;
                nearest = Some((part, bone, center));
            }
        }
        let (part, bone, center) = nearest.ok_or(ResponseError::InvalidBody)?;
        let parent = &self.body.parts[part.parent.ok_or(ResponseError::InvalidBody)?];
        let base = global(world, self.bind[parent.bone].0)
            .ok_or(ResponseError::MissingBone)?
            .compute_transform()
            .rotation
            * self.bind_rotations[parent.bone].inverse()
            * self.bind_rotations[part.bone];
        let anchor = world
            .spawn((
                RigidBody::Static,
                Position(bone.translation),
                Rotation(base),
                Transform::from_translation(bone.translation).with_rotation(base),
            ))
            .id();
        let position = bone.translation + center;
        let spin = (center.cross(velocity) / center.length_squared().max(f32::EPSILON))
            .clamp_length_max(self.rules.hit_max_spin);
        let dynamic = world
            .spawn((
                RigidBody::Dynamic,
                shape(part, bone.scale.x),
                CollisionLayers::NONE,
                GravityScale(0.0),
                ColliderDensity(self.rules.density),
                Position(position),
                Rotation(bone.rotation),
                Transform::from_translation(position).with_rotation(bone.rotation),
                AngularVelocity(spin),
                LinearVelocity(spin.cross(center)),
                AngularDamping(self.rules.angular_damping),
                LinearDamping(self.rules.linear_damping),
            ))
            .id();
        let joint = spawn_joint(
            world,
            [anchor, dynamic],
            [Vec3::ZERO, bone.rotation.inverse() * -center],
            Quat::IDENTITY,
            part.limit,
            self.rules.joint_damping,
        );
        let travel =
            velocity.reject_from_normalized(Vec3::Y) * (rules.catch_step / rules.fall_speed);
        self.catch = Some(Catch {
            entities: [joint, dynamic, anchor],
            bone: part.bone,
            start: bone.rotation,
            strength,
            travel,
            elapsed: 0.0,
            previous: None,
            rules,
        });
        Ok(Push::Catch)
    }

    /// One more hit, bounded like the first. A body at rest wakes for it.
    fn strike(
        &self,
        world: &mut World,
        contact: Vec3,
        velocity: Vec3,
    ) -> Result<(), ResponseError> {
        for entity in self.bodies() {
            world
                .get_entity_mut(entity)
                .map_err(|_| ResponseError::MissingBody)?
                .remove::<Sleeping>();
        }
        self.apply_hit(world, contact, velocity);
        Ok(())
    }

    /// Call once per visible frame over a fresh clip. The existing protective
    /// brace and the physical rotation both disappear at the end of the catch.
    pub fn advance_catch(
        &mut self,
        world: &mut World,
        dt: f32,
    ) -> Result<CatchStep, ResponseError> {
        if !dt.is_finite() || dt < 0.0 {
            return Err(ResponseError::InvalidInput);
        }
        let catch = self.catch.as_mut().ok_or(ResponseError::MissingBody)?;
        let physical = world
            .get::<Rotation>(catch.entities[1])
            .ok_or(ResponseError::MissingBody)?
            .0;
        let entity = self.bind[catch.bone].0;
        let current = world
            .get::<Transform>(entity)
            .ok_or(ResponseError::MissingBone)?
            .rotation;
        // A clip may have no track for this part. Remove the last physical
        // delta before the brace checks whether it, too, needs restoring.
        if let Some((base, shown)) = catch.previous
            && current == shown
        {
            world
                .get_mut::<Transform>(entity)
                .ok_or(ResponseError::MissingBone)?
                .rotation = base;
        }
        let previous = catch.elapsed / catch.rules.catch_seconds;
        catch.elapsed = (catch.elapsed + dt).min(catch.rules.catch_seconds);
        let t = catch.elapsed / catch.rules.catch_seconds;
        let weight = catch.strength * (4.0 * t * (1.0 - t));
        let turn = Quat::IDENTITY.slerp(
            (catch.start.inverse() * physical).normalize(),
            weight * catch.rules.max_blend,
        );
        let step = CatchStep {
            displacement: catch.travel * (smoothstep(t) - smoothstep(previous)),
            finished: t >= 1.0,
        };
        self.brace_pose(world, weight);
        let mut local = world
            .get_mut::<Transform>(entity)
            .ok_or(ResponseError::MissingBone)?;
        let base = local.rotation;
        local.rotation = (base * turn).normalize();
        if let Some(catch) = &mut self.catch {
            catch.previous = Some((base, local.rotation));
        }
        if step.finished {
            self.end_catch(world);
        }
        Ok(step)
    }

    pub(super) fn end_catch(&mut self, world: &mut World) {
        if let Some(catch) = self.catch.take() {
            for entity in catch.entities {
                world.despawn(entity);
            }
        }
    }
}
