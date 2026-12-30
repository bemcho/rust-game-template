//! The physical pose bridge. The model's animation rig is read, never modified on disk.
//! Physics bodies live outside the scaled skin hierarchy.

use avian3d::prelude::*;
use bevy::prelude::*;

use crate::body::{JointLimit, PartShape, RagdollBody, RagdollPart};
use crate::rules::RagdollRules;

#[derive(Clone, Copy)]
pub(super) struct Pose {
    pub(super) position: Vec3,
    pub(super) rotation: Quat,
}

pub(super) struct Body {
    pub(super) entity: Entity,
    /// Local bind rotation in the physical parent's frame, filled by build_joints.
    pub(super) bind_from_parent: Quat,
    pub(super) center: Vec3,
    pub(super) scale: f32,
    pub(super) previous: Pose,
    pub(super) current: Pose,
}

/// What a fall measured, for logs and tests.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RagdollMetrics {
    /// The highest solved angular speed of any part (rad/s).
    pub raw_angular_peak: f32,
    /// The widest any joint came apart (m).
    pub max_joint_gap: f32,
    /// The deepest a part's lowest point went below the ground given to `measure_floor` (m).
    pub max_floor_penetration: f32,
}

/// A character's ragdoll: its bones, found once in bind pose, and while it is physical,
/// one Avian body per part and one joint per part but the root. The bodies live outside the
/// skin's hierarchy; `write_pose` puts their pose on the bones.
///
/// Collision layers are per part index, so two ragdolls physical at once pass through each
/// other wherever a part would ignore that index of its own body.
pub struct Ragdoll {
    pub(super) units_per_metre: f32,
    pub(super) catch: Option<super::response::Catch>,
    pub(super) root: Entity,
    pub(super) body: RagdollBody,
    pub(super) rules: RagdollRules,
    /// Each bone and its bind-pose local transform, in `body.bones` order.
    pub(super) bind: Vec<(Entity, Transform)>,
    /// Each bone's bind-pose rotation relative to the root.
    pub(super) bind_rotations: Vec<Quat>,
    /// Per bone, the (base, braced) rotation pair of the last brace.
    pub(super) brace: Vec<Option<(Quat, Quat)>>,
    pub(super) bodies: Vec<Body>,
    pub(super) can_inherit_motion: bool,
    pub(super) joints: Vec<Entity>,
    pub(super) metrics: RagdollMetrics,
}

pub(super) fn global(world: &World, mut entity: Entity) -> Option<GlobalTransform> {
    let mut result = GlobalTransform::from(*world.get::<Transform>(entity)?);
    while let Some(parent) = world.get::<ChildOf>(entity) {
        entity = parent.parent();
        result = *world.get::<Transform>(entity)? * result;
    }
    Some(result)
}

pub(super) fn named_descendant(world: &World, entity: Entity, name: &str) -> Option<Entity> {
    if world
        .get::<Name>(entity)
        .is_some_and(|n| n.as_str() == name)
    {
        return Some(entity);
    }
    world
        .get::<Children>(entity)?
        .iter()
        .find_map(|child| named_descendant(world, child, name))
}

pub(super) fn shape(part: &RagdollPart, scale: f32) -> Collider {
    match part.shape {
        PartShape::Box { size } => {
            let v = Vec3::from_array(size);
            Collider::cuboid(v.x * scale, v.y * scale, v.z * scale)
        }
        PartShape::Capsule { radius, length } => {
            Collider::capsule(radius * scale, (length - 2.0 * radius) * scale)
        }
        PartShape::Sphere { radius } => Collider::sphere(radius * scale),
    }
}

pub(super) fn read_body(world: &World, entity: Entity) -> Option<Pose> {
    Some(Pose {
        position: world.get::<Position>(entity)?.0,
        rotation: world.get::<Rotation>(entity)?.0.normalize(),
    })
}

pub(super) fn transfer_velocity(linear: Vec3, angular: Vec3, offset: Vec3) -> Vec3 {
    linear + angular.cross(offset)
}

// Lowest point of a physical proxy in the current skin hierarchy. These analytic support
// extents are the same shapes and dimensions as the bodies.
pub(super) fn part_bottom(pose: Transform, part: &RagdollPart) -> Vec3 {
    let center = pose.translation + pose.rotation * (pose.scale * Vec3::from_array(part.center));
    let scale = pose.scale.x;
    let local_up = pose.rotation.inverse() * Vec3::Y;
    match part.shape {
        PartShape::Box { size } => {
            let size = Vec3::from_array(size);
            let sign = |value: f32| {
                if value.abs() < 1e-6 {
                    0.0
                } else {
                    value.signum()
                }
            };
            let contact = Vec3::new(sign(local_up.x), sign(local_up.y), sign(local_up.z));
            center - pose.rotation * (contact * size * (scale * 0.5))
        }
        PartShape::Capsule { radius, length } => {
            let axis = pose.rotation * Vec3::Y;
            let direction = if axis.y.abs() < 1e-6 {
                0.0
            } else {
                axis.y.signum()
            };
            center
                - axis * (direction * (length * 0.5 - radius) * scale)
                - Vec3::Y * (radius * scale)
        }
        PartShape::Sphere { radius } => center - Vec3::Y * (radius * scale),
    }
}

pub(super) fn spawn_joint(
    world: &mut World,
    [parent, child]: [Entity; 2],
    [anchor1, anchor2]: [Vec3; 2],
    basis1: Quat,
    limit: JointLimit,
    damping: f32,
) -> Entity {
    let basis2 = Quat::IDENTITY;
    match limit {
        JointLimit::Ball { swing, twist } => world
            .spawn((
                SphericalJoint::new(parent, child)
                    .with_local_anchor1(anchor1)
                    .with_local_anchor2(anchor2)
                    .with_local_basis1(basis1)
                    .with_local_basis2(basis2)
                    .with_twist_axis(Vec3::X)
                    .with_swing_limits(-swing, swing)
                    .with_twist_limits(-twist, twist),
                JointCollisionDisabled,
                JointDamping {
                    linear: 0.0,
                    angular: damping,
                },
            ))
            .id(),
        JointLimit::Hinge { min, max } => world
            .spawn((
                RevoluteJoint::new(parent, child)
                    .with_local_anchor1(anchor1)
                    .with_local_anchor2(anchor2)
                    .with_local_basis1(basis1)
                    .with_local_basis2(basis2)
                    .with_hinge_axis(Vec3::X)
                    .with_angle_limits(min, max),
                JointCollisionDisabled,
                JointDamping {
                    linear: 0.0,
                    angular: damping,
                },
            ))
            .id(),
    }
}

impl Ragdoll {
    /// Finds every bone of `body` under `root`, which must be in bind pose (joint axes are
    /// measured from it). `None` when a bone is missing. Panics on a body that is not valid.
    pub fn resolve(
        world: &World,
        root: Entity,
        body: RagdollBody,
        rules: RagdollRules,
    ) -> Option<Self> {
        assert!(body.is_valid(), "gt_ragdoll: invalid RagdollBody");
        let mut bind = Vec::new();
        let mut bind_rotations = Vec::new();
        let root_rotation = global(world, root)?.compute_transform().rotation;
        for name in &body.bones {
            let entity = named_descendant(world, root, name)?;
            bind.push((entity, *world.get::<Transform>(entity)?));
            bind_rotations.push(
                root_rotation.inverse() * global(world, entity)?.compute_transform().rotation,
            );
        }
        let brace = vec![None; body.bones.len()];
        Some(Self {
            units_per_metre: 1.0,
            catch: None,
            root,
            body,
            rules,
            bind,
            bind_rotations,
            brace,
            bodies: Vec::new(),
            can_inherit_motion: false,
            joints: Vec::new(),
            metrics: RagdollMetrics::default(),
        })
    }

    pub fn body(&self) -> &RagdollBody {
        &self.body
    }

    pub fn rules(&self) -> RagdollRules {
        self.rules
    }

    /// The physical parts' entities in part order; empty unless physical.
    pub fn bodies(&self) -> impl ExactSizeIterator<Item = Entity> + '_ {
        self.bodies.iter().map(|body| body.entity)
    }

    pub fn metrics(&self) -> RagdollMetrics {
        self.metrics
    }

    /// Replaces the measurements. `activate` resets them, so a game that counts a second
    /// activation (a blocked rise) as the same fall restores them.
    pub fn set_metrics(&mut self, metrics: RagdollMetrics) {
        self.metrics = metrics;
    }

    /// Every bone's bind-pose local transform, in `body.bones` order.
    pub fn bind_pose(&self) -> Vec<(Entity, Transform)> {
        self.bind.clone()
    }

    /// Snapshot all evaluated local transforms in the resolved bone order.
    /// A partial pose cannot safely start a recovery transition.
    pub fn current_pose(&self, world: &World) -> Option<Vec<(Entity, Transform)>> {
        self.bind
            .iter()
            .map(|(entity, _)| Some((*entity, *world.get::<Transform>(*entity)?)))
            .collect()
    }

    /// Small non-owning anticipatory brace on the animation-led character: with the
    /// humanoid, hands come up and the trunk bends while the legs and root stay
    /// animation-led, so steering and accepted ground motion are not interrupted. Does
    /// nothing while physical.
    pub fn brace_pose(&mut self, world: &mut World, strength: f32) {
        // Cache the base/output pair for an unchanged track to prevent additive drift on
        // bones that did not receive a fresh animation sample this frame.
        if !self.bodies.is_empty() {
            return;
        }
        let strength = strength.clamp(0.0, 1.0);
        for &(index, pitch) in &self.body.brace {
            let Some(mut local) = world.get_mut::<Transform>(self.bind[index].0) else {
                continue;
            };
            let current = local.rotation;
            let base = self.brace[index]
                .filter(|(_, output)| output.dot(current).abs() > 0.999999)
                .map_or(current, |(base, _)| base);
            let result = (base * Quat::from_rotation_x(pitch.to_radians() * strength)).normalize();
            local.rotation = result;
            self.brace[index] = if strength > 0.0 {
                Some((base, result))
            } else {
                None
            };
        }
    }

    /// Becomes physical from the current pose: each part starts with the character's
    /// `linear` and `angular` velocity about the root, then the part nearest `contact`
    /// takes one hit worth `impulse_velocity` of whole-body speed, bounded by the rules.
    /// Does nothing while already physical. Panics if the root or a bone is gone.
    pub fn activate(
        &mut self,
        world: &mut World,
        linear: Vec3,
        angular: Vec3,
        contact: Vec3,
        impulse_velocity: Vec3,
    ) {
        if !self.bodies.is_empty() {
            return;
        }
        self.end_catch(world);
        let root = global(world, self.root)
            .expect("resolved actor")
            .compute_transform();
        // The existing braced source transforms become the first simulated
        // pose; the overlay itself no longer owns anything after handoff.
        self.brace.fill(None);
        self.metrics = RagdollMetrics::default();
        // Avian multiplies a linear sleep threshold by its length unit, and the rules
        // are in world units already.
        let length_unit = world
            .get_resource::<PhysicsLengthUnit>()
            .map_or(1.0, |unit| unit.0);
        for (index, part) in self.body.parts.iter().enumerate() {
            let pose = global(world, self.bind[part.bone].0)
                .expect("resolved bone")
                .compute_transform();
            let center = Vec3::from_array(part.center) * pose.scale;
            let position = pose.translation + pose.rotation * center;
            let rotation = pose.rotation.normalize();
            let collider = shape(part, pose.scale.x);
            let mass = collider.mass_properties(self.rules.density);
            let inertia = AngularInertia::new_with_local_frame(
                mass.principal_angular_inertia * self.rules.inertia_scale,
                mass.local_inertial_frame,
            );
            let entity = world
                .spawn((
                    RigidBody::Dynamic,
                    collider,
                    Position(position),
                    Rotation(rotation),
                    Transform::from_translation(position).with_rotation(rotation),
                    LinearVelocity(transfer_velocity(
                        linear,
                        angular,
                        position - root.translation,
                    )),
                    AngularVelocity(angular),
                    ColliderDensity(self.rules.density),
                    (inertia, NoAutoAngularInertia),
                    LinearDamping(self.rules.linear_damping),
                    AngularDamping(self.rules.angular_damping),
                    SleepThreshold {
                        linear: self.rules.sleep_linear / length_unit,
                        angular: self.rules.sleep_angular,
                    },
                    Friction::new(self.rules.friction),
                    Restitution::new(self.rules.restitution),
                    // Keep distant limb contacts. A fixed layer per physical segment
                    // suffices for one ragdoll.
                    {
                        let (membership, filter) = self.body.layers(index);
                        CollisionLayers::from_bits(membership, filter)
                    },
                ))
                .id();
            let pose_scale = pose.scale.x;
            let pose = Pose { position, rotation };
            self.bodies.push(Body {
                entity,
                bind_from_parent: Quat::IDENTITY,
                center,
                scale: pose_scale,
                previous: pose,
                current: pose,
            });
        }
        self.build_joints(world);
        self.can_inherit_motion = true;
        self.apply_hit(world, contact, impulse_velocity);
    }

    fn build_joints(&mut self, world: &mut World) {
        for (index, part) in self.body.parts.iter().enumerate() {
            let Some(parent_index) = part.parent else {
                continue;
            };
            let parent = &self.bodies[parent_index];
            let child = &self.bodies[index];
            let anchor = global(world, self.bind[part.bone].0)
                .expect("resolved bone")
                .translation();
            let anchor1 = parent.current.rotation.inverse() * (anchor - parent.current.position);
            let anchor2 = child.current.rotation.inverse() * (anchor - child.current.position);
            let parent_bind = self.bind_rotations[self.body.parts[parent_index].bone];
            let child_bind = self.bind_rotations[part.bone];
            // Both frames coincide at bind; X is a transverse axis and Y follows
            // the actual limb. Avian 0.8 XPBD uses any_orthonormal_vector(twist_axis)
            // for the measured limb/twist axis, not twist_axis itself (the
            // `avatar_impact_xpbd_axis_remap` and swing-twist tests probe this).
            let basis1 = parent_bind.inverse() * child_bind;
            let id = spawn_joint(
                world,
                [parent.entity, child.entity],
                [anchor1, anchor2],
                basis1,
                part.limit,
                self.rules.joint_damping,
            );
            self.joints.push(id);
            // Use the authored local rotation without a round trip through two
            // world transforms. A joint spanning skipped bones needs the full basis.
            let (bone, bind) = self.bind[part.bone];
            let above = self.bind[self.body.parts[parent_index].bone].0;
            self.bodies[index].bind_from_parent = if world
                .get::<ChildOf>(bone)
                .is_some_and(|p| p.parent() == above)
            {
                bind.rotation
            } else {
                basis1
            };
        }
    }

    // Apply one bounded point impulse to the closest physical proxy. Convert the
    // requested whole-body delta velocity into momentum, then use that body's
    // mass and inverse inertia to initialize linear and angular velocity.
    pub(super) fn apply_hit(&self, world: &mut World, contact: Vec3, velocity: Vec3) {
        if velocity == Vec3::ZERO {
            return;
        }
        let Some(body) = self.bodies.iter().min_by(|a, b| {
            a.current
                .position
                .distance_squared(contact)
                .total_cmp(&b.current.position.distance_squared(contact))
        }) else {
            return;
        };
        let Some(collider) = world.get::<Collider>(body.entity) else {
            return;
        };
        let mass = collider.mass(self.rules.density);
        let total_mass: f32 = self
            .bodies
            .iter()
            .filter_map(|b| world.get::<Collider>(b.entity))
            .map(|c| c.mass(self.rules.density))
            .sum();
        let impulse = velocity.clamp_length_max(self.rules.hit_max_speed) * total_mass;
        let props = collider.mass_properties(self.rules.density);
        let frame = body.current.rotation * props.local_inertial_frame;
        let lever = (contact - body.current.position).clamp_length_max(self.rules.hit_max_lever);
        let delta_angular = frame
            * ((frame.inverse() * lever.cross(impulse))
                / (props.principal_angular_inertia * self.rules.inertia_scale));
        // Bound the *input impulse*, not the solver's subsequent motion. A
        // glancing hit on a small proxy must not receive the entire mass's
        // momentum and spin violently. Preserve the same force/torque ratio.
        let fraction = self
            .rules
            .hit_fraction(mass, impulse.length(), delta_angular.length());
        if let Some(mut v) = world.get_mut::<LinearVelocity>(body.entity) {
            v.0 += impulse * fraction / mass;
        }
        if let Some(mut w) = world.get_mut::<AngularVelocity>(body.entity) {
            w.0 += delta_angular * fraction;
        }
    }

    /// Takes the solver's latest pose of every part; call once after each physics step.
    pub fn sample(&mut self, world: &World) {
        self.can_inherit_motion = false;
        for body in &mut self.bodies {
            if let Some(pose) = read_body(world, body.entity) {
                body.previous = body.current;
                body.current = pose;
            }
            if let Some(w) = world.get::<AngularVelocity>(body.entity) {
                self.metrics.raw_angular_peak = self.metrics.raw_angular_peak.max(w.0.length());
            }
        }
        self.metrics.max_joint_gap = self.metrics.max_joint_gap.max(self.joint_gap(world));
    }

    fn joint_gap(&self, world: &World) -> f32 {
        let mut peak = 0.0_f32;
        for (index, part) in self.body.parts.iter().enumerate().skip(1) {
            let Some(parent_index) = part.parent else {
                continue;
            };
            let Some(&joint) = self.joints.get(index - 1) else {
                continue;
            };
            let Some(parent) = self.bodies.get(parent_index) else {
                continue;
            };
            let Some(child) = self.bodies.get(index) else {
                continue;
            };
            let anchors = if let Some(ball) = world.get::<SphericalJoint>(joint) {
                ball.local_anchor1().zip(ball.local_anchor2())
            } else if let Some(hinge) = world.get::<RevoluteJoint>(joint) {
                hinge.local_anchor1().zip(hinge.local_anchor2())
            } else {
                None
            };
            if let Some((a, b)) = anchors {
                let p = parent.current;
                let q = child.current;
                peak =
                    peak.max((p.position + p.rotation * a).distance(q.position + q.rotation * b));
            }
        }
        peak
    }

    /// Sample at the physical proxy's lowest world point. `height_at` is the game's ground
    /// height at an (x, z), ideally from the same triangles the player sees. On sloping
    /// ground this is a support-point overlap estimate, not an exact contact manifold
    /// penetration.
    pub fn measure_floor(&mut self, height_at: impl Fn(Vec2) -> f32) {
        for (part, body) in self.body.parts.iter().zip(&self.bodies) {
            let pose = Transform::from_translation(
                body.current.position - body.current.rotation * body.center,
            )
            .with_rotation(body.current.rotation)
            .with_scale(Vec3::splat(body.scale));
            let support = part_bottom(pose, part);
            self.metrics.max_floor_penetration = self
                .metrics
                .max_floor_penetration
                .max(height_at(support.xz()) - support.y);
        }
    }

    /// Puts the simulated pose on the bones, `alpha` of the way from the previous sample
    /// to the current one.
    pub fn write_pose(&self, world: &mut World, alpha: f32) {
        let alpha = alpha.clamp(0.0, 1.0);
        let samples = self.bodies.iter().map(|body| {
            (
                body.previous.position.lerp(body.current.position, alpha),
                body.previous
                    .rotation
                    .slerp(body.current.rotation, alpha)
                    .normalize(),
            )
        });
        self.write_samples(world, samples);
    }

    pub(super) fn write_samples(
        &self,
        world: &mut World,
        samples: impl Iterator<Item = (Vec3, Quat)>,
    ) {
        for ((part, body), (center, rotation)) in
            self.body.parts.iter().zip(&self.bodies).zip(samples)
        {
            let entity = self.bind[part.bone].0;
            let position = center - rotation * body.center;
            let Some(parent) = world
                .get::<ChildOf>(entity)
                .and_then(|p| global(world, p.parent()))
            else {
                continue;
            };
            let parent_transform = parent.compute_transform();
            if let Some(mut t) = world.get_mut::<Transform>(entity) {
                t.translation = parent.affine().inverse().transform_point3(position);
                t.rotation = (parent_transform.rotation.inverse() * rotation).normalize();
                // A model may carry tiny non-uniform bind scales: preserve them.
            }
        }
    }

    /// The root part's solved pose as its bone's world transform (unit scale); `None`
    /// unless physical.
    pub fn hips(&self, world: &World) -> Option<Transform> {
        let body = self.bodies.first()?;
        let pose = read_body(world, body.entity)?;
        Some(
            Transform::from_translation(pose.position - pose.rotation * body.center)
                .with_rotation(pose.rotation),
        )
    }

    /// How the body now lies, as a turn from its bind attitude: +Y toward the head, +Z
    /// out of the chest. See `getup_facing`.
    pub fn body_basis(&self, world: &World) -> Option<Quat> {
        Some((self.hips(world)?.rotation * self.bind_rotations[0].inverse()).normalize())
    }

    /// All physical segments, not just the pelvis. Store a fixed-window
    /// anchor so numerical velocity chatter cannot conceal real drift.
    pub fn rest_pose(&self) -> Vec<(Vec3, Quat)> {
        self.bodies
            .iter()
            .map(|body| (body.current.position, body.current.rotation))
            .collect()
    }

    /// The furthest any point of a core part and of a limb has moved from `anchor`, in
    /// metres; infinite when the anchor is not of this body.
    pub fn rest_pose_change(&self, anchor: &[(Vec3, Quat)]) -> (f32, f32) {
        if self.bodies.len() != anchor.len() || anchor.is_empty() {
            return (f32::INFINITY, f32::INFINITY);
        }
        self.bodies
            .iter()
            .zip(anchor)
            .zip(self.body.parts.iter())
            .fold(
                (0.0_f32, 0.0_f32),
                |(core, limbs), ((body, (position, rotation)), part)| {
                    let radius = match part.shape {
                        PartShape::Box { size } => Vec3::from_array(size).length() * 0.5,
                        PartShape::Capsule { radius, length } => radius + length * 0.5,
                        PartShape::Sphere { radius } => radius,
                    } * body.scale;
                    let angle = body.current.rotation.angle_between(*rotation);
                    // Conservative maximal displacement of a point on the proxy.
                    let distance = body.current.position.distance(*position) + radius * angle;
                    if part.kind.core() {
                        (core.max(distance), limbs)
                    } else {
                        (core, limbs.max(distance))
                    }
                },
            )
    }

    /// Only an actual upward contact with non-dynamic world geometry supports
    /// recovery. Being pinned against a wall or stationary mid-air is not rest.
    pub fn supported(&self, world: &World) -> bool {
        let Some(graph) = world.get_resource::<ContactGraph>() else {
            return false;
        };
        self.bodies.iter().any(|body| {
            graph
                .contact_pairs_with(body.entity)
                .filter(|pair| pair.is_touching())
                .any(|pair| {
                    let (other, direction) = if pair.collider1 == body.entity {
                        (pair.collider2, -1.0)
                    } else {
                        (pair.collider1, 1.0)
                    };
                    world
                        .get::<RigidBody>(other)
                        .is_some_and(|rigid| *rigid != RigidBody::Dynamic)
                        && pair
                            .manifolds
                            .iter()
                            .any(|manifold| direction * manifold.normal.y > 0.5)
                })
        })
    }

    /// Segment-by-segment solver velocity for diagnosing persistent rest chatter: the
    /// bone's name, m/s and rad/s.
    pub fn rest_diagnostics(&self, world: &World) -> Vec<(&str, f32, f32)> {
        self.bodies
            .iter()
            .zip(self.body.parts.iter())
            .map(|(body, part)| {
                let linear = world
                    .get::<LinearVelocity>(body.entity)
                    .map_or(0.0, |v| v.0.length());
                let angular = world
                    .get::<AngularVelocity>(body.entity)
                    .map_or(0.0, |v| v.0.length());
                (self.body.bones[part.bone].as_str(), linear, angular)
            })
            .collect()
    }

    /// The fastest part's speed (m/s) and spin (rad/s).
    pub fn speed(&self, world: &World) -> (f32, f32) {
        self.bodies.iter().fold((0.0_f32, 0.0_f32), |(v, w), b| {
            (
                v.max(
                    world
                        .get::<LinearVelocity>(b.entity)
                        .map_or(0.0, |v| v.0.length()),
                ),
                w.max(
                    world
                        .get::<AngularVelocity>(b.entity)
                        .map_or(0.0, |v| v.0.length()),
                ),
            )
        })
    }

    /// Ends the physical state: despawns the joints and bodies. The bones keep their pose.
    pub fn teardown(&mut self, world: &mut World) {
        self.can_inherit_motion = false;
        self.end_catch(world);
        self.brace.fill(None);
        for entity in self.joints.drain(..) {
            world.despawn(entity);
        }
        for body in self.bodies.drain(..) {
            world.despawn(body.entity);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugin::fixture::{humanoid, humanoid_fixture, physics_app};

    #[test]
    fn avatar_impact_rigid_velocity_transfer() {
        assert_eq!(transfer_velocity(Vec3::X, Vec3::Y, Vec3::Z), 2.0 * Vec3::X);
    }

    #[test]
    fn avatar_recovery_evaluated_snapshot_preserves_all_local_bones() {
        let mut world = World::new();
        let root = humanoid_fixture(&mut world);
        let rig = humanoid(&world, root).expect("fixture rig");
        let entity = rig.bind[0].0;
        let altered =
            Transform::from_xyz(0.01, 0.42, 0.16).with_rotation(Quat::from_rotation_x(0.35));
        *world.get_mut::<Transform>(entity).expect("hips") = altered;
        let pose = rig.current_pose(&world).expect("complete evaluated pose");
        assert_eq!(pose.len(), rig.body.bones.len());
        assert_eq!(pose[0], (entity, altered));
        assert_ne!(pose[0], rig.bind_pose()[0]);
        world.despawn(entity);
        assert!(rig.current_pose(&world).is_none());
    }

    #[test]
    fn avatar_lifecycle_rig_missing_bones_rejected() {
        let mut world = World::new();
        let root = world.spawn(Transform::IDENTITY).id();
        assert!(humanoid(&world, root).is_none());
    }

    #[test]
    fn avatar_impact_xpbd_axis_remap() {
        assert_eq!(Vec3::X.any_orthonormal_vector(), Vec3::Y);
    }

    #[test]
    fn avatar_lifecycle_rig_handoff_and_teardown() {
        let mut app = physics_app();
        let root = humanoid_fixture(app.world_mut());
        let mut rig = humanoid(app.world(), root).expect("all source bones");
        let initial = rig.bind_pose();
        for _ in 0..3 {
            let world = app.world_mut();
            let arm = initial[6].0;
            world.get_mut::<Transform>(arm).expect("arm").rotation *= Quat::from_rotation_z(0.3);
            let before = global(world, arm).expect("bone world").compute_transform();
            rig.activate(world, Vec3::Z, Vec3::Y, Vec3::ZERO, Vec3::ZERO);
            assert_eq!(rig.bodies.len(), 12);
            assert_eq!(rig.joints.len(), 11);
            for body in &rig.bodies {
                assert!(world.get::<Position>(body.entity).is_some());
                let expected = transfer_velocity(Vec3::Z, Vec3::Y, body.current.position - Vec3::Y);
                assert!(
                    world
                        .get::<LinearVelocity>(body.entity)
                        .expect("velocity")
                        .0
                        .distance(expected)
                        < 1e-5
                );
            }
            rig.write_pose(world, 1.0);
            let after = global(world, arm).expect("bone world").compute_transform();
            assert!(before.translation.distance(after.translation) < 1e-5);
            assert!(before.rotation.dot(after.rotation).abs() > 0.99999);
            let bodies: Vec<_> = rig.bodies.iter().map(|b| b.entity).collect();
            let joints = rig.joints.clone();
            rig.teardown(world);
            assert!(
                bodies
                    .iter()
                    .chain(&joints)
                    .all(|&e| world.get_entity(e).is_err())
            );
            for (entity, pose) in &initial {
                *world.get_mut::<Transform>(*entity).expect("bone") = *pose;
            }
        }
    }

    #[test]
    fn avatar_impact_real_bind_fall_metrics() {
        let mut app = physics_app();
        let world = app.world_mut();
        world.insert_resource(Gravity(Vec3::NEG_Y * 9.81));
        world.spawn((
            RigidBody::Static,
            Collider::cuboid(40.0, 0.2, 40.0),
            Transform::from_xyz(0.0, -0.1, 0.0),
        ));
        let root = humanoid_fixture(world);
        let mut rig = humanoid(world, root).expect("rig");
        let start = global(world, rig.bind[0].0).expect("hips").translation();
        rig.activate(world, Vec3::ZERO, Vec3::ZERO, start, 2.5 * Vec3::Z);
        let mut peak_gap = 0.0_f32;
        let mut low = 10.0_f32;
        let mut max_rest = 0.0_f32;
        for tick in 0..960 {
            app.update();
            let world = app.world_mut();
            rig.sample(world);
            rig.measure_floor(|_| 0.0);
            rig.write_pose(world, 1.0);
            for (index, part) in rig.body.parts.iter().enumerate() {
                let body = &rig.bodies[index];
                let pose = read_body(world, body.entity).expect("physical pose");
                let aabb = world.get::<Collider>(body.entity).expect("collider").aabb(
                    pose.position,
                    pose.rotation,
                    0.0,
                );
                low = low.min(aabb.min.y);
                assert!(pose.position.is_finite() && pose.rotation.is_finite());
                let bone = global(world, rig.bind[part.bone].0)
                    .expect("source")
                    .compute_transform();
                assert!(
                    bone.translation
                        .distance(pose.position - pose.rotation * body.center)
                        < 1e-4
                );
                if let Some(parent) = part.parent {
                    let joint = rig.joints[index - 1];
                    let (a, b) = if let Some(j) = world.get::<SphericalJoint>(joint) {
                        (
                            j.local_anchor1().expect("anchor"),
                            j.local_anchor2().expect("anchor"),
                        )
                    } else {
                        let j = world.get::<RevoluteJoint>(joint).expect("hinge");
                        (
                            j.local_anchor1().expect("anchor"),
                            j.local_anchor2().expect("anchor"),
                        )
                    };
                    let parent = rig.bodies[parent].current;
                    let gap = (parent.position + parent.rotation * a)
                        .distance(pose.position + pose.rotation * b);
                    peak_gap = peak_gap.max(gap);
                }
            }
            if tick > 720 {
                max_rest = max_rest.max(rig.speed(world).1);
            }
        }
        let end = rig.hips(app.world()).expect("hips").translation;
        println!(
            "real bind fall: hips {start:?} -> {end:?}, gap {peak_gap:.4}, floor {low:.4}, raw angular peak {:.3}, rest peak {:.3}, final speed {:?}",
            rig.metrics.raw_angular_peak,
            max_rest,
            rig.speed(app.world())
        );
        assert!(end.y < start.y - 0.7 && end.z > 0.15);
        assert!(peak_gap < 0.02);
        assert!((rig.metrics.max_joint_gap - peak_gap).abs() < 1e-5);
        assert!((rig.metrics.max_floor_penetration + low).abs() < 1e-5);
        assert!(low > -0.04);
        assert!(rig.metrics.raw_angular_peak < 35.0);
        assert!(max_rest < 0.8);
        assert!(rig.body_basis(app.world()).expect("body basis").is_finite());
        assert!(rig.speed(app.world()).0 < 0.2);
        rig.teardown(app.world_mut());
    }

    #[test]
    fn avatar_impact_brace_is_bounded_and_does_not_accumulate() {
        let mut world = World::new();
        let root = humanoid_fixture(&mut world);
        let mut rig = humanoid(&world, root).expect("rig");
        let neutral = rig.bind_pose();
        let arm = neutral[6].0;
        rig.brace_pose(&mut world, 0.9);
        let braced = *world.get::<Transform>(arm).expect("arm");
        assert!(braced.rotation.angle_between(neutral[6].1.rotation) > 0.2);
        assert!(braced.rotation.angle_between(neutral[6].1.rotation) < 0.6);
        for _ in 0..120 {
            rig.brace_pose(&mut world, 0.9);
        }
        assert!(
            world
                .get::<Transform>(arm)
                .expect("arm")
                .rotation
                .dot(braced.rotation)
                .abs()
                > 0.99999
        );
        rig.brace_pose(&mut world, 0.0);
        assert!(
            world
                .get::<Transform>(arm)
                .expect("arm")
                .rotation
                .dot(neutral[6].1.rotation)
                .abs()
                > 0.99999
        );
        // A freshly evaluated animation pose becomes the new base.
        let animated = neutral[6].1.rotation * Quat::from_rotation_z(0.12);
        world.get_mut::<Transform>(arm).expect("arm").rotation = animated;
        rig.brace_pose(&mut world, 0.65);
        rig.brace_pose(&mut world, 0.0);
        assert!(
            world
                .get::<Transform>(arm)
                .expect("arm")
                .rotation
                .dot(animated)
                .abs()
                > 0.99999
        );
        assert_eq!(
            world.get::<Transform>(arm).expect("arm").translation,
            neutral[6].1.translation
        );
    }

    #[test]
    fn avatar_impact_independent_xpbd_swing_twist() {
        for (axis, expected) in [(Vec3::Y, 0.6), (Vec3::X, 1.1), (Vec3::Z, 1.1)] {
            let mut app = physics_app();
            let world = app.world_mut();
            let parent = world
                .spawn((
                    RigidBody::Static,
                    Collider::sphere(0.1),
                    Transform::IDENTITY,
                ))
                .id();
            let child = world
                .spawn((
                    RigidBody::Dynamic,
                    Collider::sphere(0.1),
                    Transform::IDENTITY,
                    AngularVelocity::ZERO,
                    AngularDamping(10.0),
                    SleepingDisabled,
                ))
                .id();
            world.spawn((
                SphericalJoint::new(parent, child)
                    .with_twist_axis(Vec3::X)
                    .with_swing_limits(-1.1, 1.1)
                    .with_twist_limits(-0.6, 0.6),
                JointCollisionDisabled,
            ));
            let mut peak = 0.0_f32;
            for _ in 0..180 {
                app.world_mut()
                    .get_mut::<AngularVelocity>(child)
                    .expect("child")
                    .0 = axis * 12.0;
                app.update();
                let rotation = app.world().get::<Rotation>(child).expect("rotation").0;
                let angle = (2.0 * rotation.xyz().dot(axis).atan2(rotation.w)).abs();
                peak = peak.max(angle);
            }
            println!("remapped spherical axis {axis:?}: peak={peak:.5}");
            assert!(
                (expected - 0.05..expected + 0.1).contains(&peak),
                "axis {axis:?}, expected {expected}, measured {peak}"
            );
        }
    }

    #[test]
    fn avatar_impact_rig_hinges_limit_both_directions() {
        for (part, direction, expected) in [
            (5, -1.0, 1.65),
            (5, 1.0, 0.25),
            (9, -1.0, 0.18),
            (9, 1.0, 1.65),
        ] {
            let mut app = physics_app();
            let world = app.world_mut();
            let parent = world
                .spawn((
                    RigidBody::Static,
                    Collider::sphere(0.1),
                    Transform::IDENTITY,
                ))
                .id();
            let child = world
                .spawn((
                    RigidBody::Dynamic,
                    Collider::sphere(0.1),
                    Transform::IDENTITY,
                    AngularVelocity::ZERO,
                    AngularDamping(10.0),
                    SleepingDisabled,
                ))
                .id();
            let JointLimit::Hinge { min, max } = RagdollBody::humanoid().parts[part].limit else {
                panic!("hinge fixture")
            };
            world.spawn((
                RevoluteJoint::new(parent, child)
                    .with_hinge_axis(Vec3::X)
                    .with_angle_limits(min, max),
                JointCollisionDisabled,
            ));
            let mut peak = 0.0_f32;
            for _ in 0..180 {
                app.world_mut()
                    .get_mut::<AngularVelocity>(child)
                    .expect("child")
                    .0 = Vec3::X * direction * 12.0;
                app.update();
                let rotation = app.world().get::<Rotation>(child).expect("rotation").0;
                peak = peak.max((2.0 * rotation.x.atan2(rotation.w)).abs());
            }
            println!("hinge {part} direction {direction} peak={peak:.5}");
            assert!((expected - 0.05..expected + 0.1).contains(&peak));
        }
    }

    #[test]
    fn each_body_has_its_layers() {
        let mut app = physics_app();
        let root = humanoid_fixture(app.world_mut());
        let mut rig = humanoid(app.world(), root).expect("rig");
        rig.activate(
            app.world_mut(),
            Vec3::ZERO,
            Vec3::ZERO,
            Vec3::ZERO,
            Vec3::ZERO,
        );
        assert_eq!(rig.bodies().len(), 12);
        for (index, entity) in rig.bodies().enumerate() {
            let (membership, filter) = rig.body.layers(index);
            assert_eq!(
                app.world().get::<CollisionLayers>(entity),
                Some(&CollisionLayers::from_bits(membership, filter))
            );
        }
        rig.teardown(app.world_mut());
        assert_eq!(rig.bodies().len(), 0);
    }

    #[test]
    #[should_panic(expected = "invalid RagdollBody")]
    fn an_invalid_body_is_refused() {
        let mut world = World::new();
        let root = humanoid_fixture(&mut world);
        let mut body = RagdollBody::humanoid();
        body.parts[0].parent = Some(1);
        Ragdoll::resolve(&world, root, body, RagdollRules::default());
    }
}
