//! The authored get-up: from where the body lies to the idle pose, fitted to the ground,
//! with the samples a game checks against solids.

use bevy::prelude::*;

use super::rig::{Ragdoll, global, part_bottom};
use crate::body::{GetUpKey, PartShape, RagdollPart};
use crate::getup::{ground_lift, plant_weight, smoothstep, stage, support_envelope};

fn blend_local(from: Transform, to: Transform, t: f32) -> Transform {
    let smooth = smoothstep(t);
    Transform {
        translation: from.translation.lerp(to.translation, smooth),
        rotation: from.rotation.slerp(to.rotation, smooth).normalize(),
        scale: from.scale,
    }
}

/// A round bar of the posed body, in world units: everything within `radius` of the line
/// from `from` to `to`, which may be one point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Envelope {
    pub from: Vec3,
    pub to: Vec3,
    pub radius: f32,
}

impl Ragdoll {
    /// Pose-only recovery. Exactly the first and last samples use the live
    /// resting pose (`from`) and evaluated idle (`target`) respectively, both in
    /// `current_pose` order. The intermediate authored stages use source local
    /// axes and are projected onto root-level support.
    pub fn recovery_pose(
        &self,
        world: &mut World,
        fraction: f32,
        face_up: bool,
        from: &[(Entity, Transform)],
        target: &[(Entity, Transform)],
    ) {
        if from.len() != self.bind.len() || target.len() != self.bind.len() {
            return;
        }
        let fraction = fraction.clamp(0.0, 1.0);
        let keys = if face_up {
            &self.body.face_up
        } else {
            &self.body.face_down
        };
        let (previous, following, start, end) = stage(keys, fraction);
        // Authored local positions use the exact idle bone lengths; ragdoll
        // anchor error is eased out only over the first stage.
        for (index, (entity, bind)) in self.bind.iter().enumerate() {
            let pose_at = |key: &GetUpKey| Transform {
                rotation: (bind.rotation * Quat::from_rotation_x(key.pitch[index].to_radians()))
                    .normalize(),
                ..target[index].1
            };
            let a = previous.map_or(from[index].1, |i| pose_at(&keys[i]));
            let b = following.map_or(target[index].1, |i| pose_at(&keys[i]));
            if let Some(mut local) = world.get_mut::<Transform>(*entity) {
                *local = blend_local(a, b, (fraction - start) / (end - start));
            }
        }
        // Fix support using the same physical proxies plus the hands and feet
        // that are not represented by separate rigid bodies. A fixed root
        // means vertical displacement belongs to the pelvis bone.
        if fraction > 0.0 && fraction < 1.0 {
            self.support_recovery(world, fraction);
        }
    }

    fn support_recovery(&self, world: &mut World, fraction: f32) {
        let Some(root) = global(world, self.root).map(|g| g.translation()) else {
            return;
        };
        let hip = self.bind[0].0;
        let Some(parent) = world
            .get::<ChildOf>(hip)
            .and_then(|p| global(world, p.parent()))
        else {
            return;
        };
        let support = self.recovery_points(world);
        let floor = support.iter().map(|v| v.y).fold(f32::INFINITY, f32::min);
        if !floor.is_finite() {
            return;
        }
        let envelope = support_envelope(fraction);
        let mut shift = Vec3::Y * (root.y - floor) * envelope;
        // As the knees gather beneath the torso, hold the midpoint of the
        // foot contact samples near the standing root. The pelvis shifts
        // over them instead of being lifted before weight reaches the feet.
        let plant = plant_weight(fraction);
        if let Some(feet) = self.feet_midpoint(&support) {
            let desired = root - feet;
            shift += Vec3::new(desired.x, 0.0, desired.z) * plant;
        }
        if let Some(mut pose) = world.get_mut::<Transform>(hip) {
            pose.translation += parent.affine().inverse().transform_vector3(shift);
        }
    }

    /// The middle of the foot samples in `recovery_points`' answer, where the contacts'
    /// pairs follow the parts. `None` without feet or with a bone missing.
    fn feet_midpoint(&self, support: &[Vec3]) -> Option<Vec3> {
        let first = self.body.parts.len();
        if support.len() < first + 2 * self.body.contacts.len() {
            return None;
        }
        let feet = self
            .body
            .contacts
            .iter()
            .enumerate()
            .filter(|(_, contact)| contact.foot)
            .flat_map(|(k, _)| [support[first + 2 * k], support[first + 2 * k + 1]]);
        let count = feet.clone().count();
        let sum = feet.reduce(|a, b| a + b)?;
        Some(sum * (1.0 / count as f32))
    }

    /// Correct the root-level authored support plane for the actual sloping
    /// surface without moving the standing root. The caller calculates the
    /// maximum ground-minus-sample height and still checks solid clearance.
    pub fn align_recovery_support(&self, world: &mut World, fraction: f32, height_delta: f32) {
        let Some(correction) = ground_lift(fraction, height_delta / self.units_per_metre) else {
            return;
        };
        let hip = self.bind[0].0;
        let Some(parent) = world
            .get::<ChildOf>(hip)
            .and_then(|p| global(world, p.parent()))
        else {
            return;
        };
        if let Some(mut pose) = world.get_mut::<Transform>(hip) {
            pose.translation += parent
                .affine()
                .inverse()
                .transform_vector3(Vec3::Y * correction * self.units_per_metre);
        }
    }

    /// Fits the rise sample to the ground by lifting or lowering the pelvis. Returns the
    /// largest ground-minus-sample gap, measured before the fit; it is applied (through
    /// `align_recovery_support`) only within 18 cm.
    pub fn align_rise_to_ground(
        &self,
        world: &mut World,
        fraction: f32,
        height_at: impl Fn(&World, Vec2) -> f32,
    ) -> f32 {
        let correction = self
            .recovery_points(world)
            .iter()
            .map(|point| height_at(world, point.xz()) - point.y)
            .fold(f32::NEG_INFINITY, f32::max);
        if correction.abs() <= 0.18 * self.units_per_metre {
            self.align_recovery_support(world, fraction, correction);
        }
        correction
    }

    /// The lowest points of the posed body: one per part in part order, then two per
    /// contact sample. For ground fit and clearance.
    pub fn recovery_points(&self, world: &World) -> Vec<Vec3> {
        let mut points = Vec::with_capacity(self.body.parts.len() + 2 * self.body.contacts.len());
        for part in &self.body.parts {
            if let Some(pose) = global(world, self.bind[part.bone].0) {
                points.push(part_bottom(pose.compute_transform(), part));
            }
        }
        // Hand and foot contact samples supplement the rigid parts; the actual
        // source bone directions and scales determine the endpoints.
        for contact in &self.body.contacts {
            let Some(pose) = global(world, self.bind[contact.bone].0) else {
                continue;
            };
            let t = pose.compute_transform();
            points.push(t.translation - Vec3::Y * (contact.radius * t.scale.x));
            points.push(
                t.translation + t.rotation * Vec3::Y * (contact.length * t.scale.x)
                    - Vec3::Y * (contact.radius * t.scale.x),
            );
        }
        points
    }

    /// Conservative sphere samples of the proxy envelope for testing moving
    /// solids along the authored recovery path. Unlike support points, these
    /// include upper-body volume and carry their clearance radii in meters.
    /// A long thin capsule has gaps between its three spheres, which a narrow solid
    /// fits into: `recovery_envelope` has none.
    pub fn recovery_clearance(&self, world: &World) -> Vec<(Vec3, f32)> {
        let mut samples = Vec::new();
        for part in &self.body.parts {
            let Some(pose) = global(world, self.bind[part.bone].0) else {
                continue;
            };
            let t = pose.compute_transform();
            let center = t.translation + t.rotation * (t.scale * Vec3::from_array(part.center));
            let scale = t.scale.x;
            match part.shape {
                PartShape::Box { size } => {
                    samples.push((center, Vec3::from_array(size).length() * 0.5 * scale));
                }
                PartShape::Sphere { radius } => samples.push((center, radius * scale)),
                PartShape::Capsule { radius, length } => {
                    let reach = t.rotation * Vec3::Y * ((length * 0.5 - radius) * scale);
                    for offset in [-reach, Vec3::ZERO, reach] {
                        samples.push((center + offset, radius * scale));
                    }
                }
            }
        }
        for contact in &self.body.contacts {
            let Some(pose) = global(world, self.bind[contact.bone].0) else {
                continue;
            };
            let t = pose.compute_transform();
            samples.push((t.translation, contact.radius * t.scale.x));
            samples.push((
                t.translation + t.rotation * Vec3::Y * (contact.length * t.scale.x),
                contact.radius * t.scale.x,
            ));
        }
        samples
    }

    /// The whole posed body without gaps, for a clearance check against solids: capsules,
    /// spheres, hands and feet as they are, a box as four bars along its bone. The body
    /// lies and stands on the ground, so the ground is no solid here.
    pub fn recovery_envelope(&self, world: &World) -> Vec<Envelope> {
        let parts = self
            .body
            .parts
            .iter()
            .filter_map(|part| Some((global(world, self.bind[part.bone].0)?, part)))
            .flat_map(|(pose, part)| part_envelopes(pose.compute_transform(), part));
        let contacts = self.body.contacts.iter().filter_map(|contact| {
            let pose = global(world, self.bind[contact.bone].0)?.compute_transform();
            let along = pose.rotation * Vec3::Y * (contact.length * pose.scale.x);
            Some(Envelope {
                from: pose.translation,
                to: pose.translation + along,
                radius: contact.radius * pose.scale.x,
            })
        });
        parts.chain(contacts).collect()
    }
}

/// The bars along the bone's y that cover a part.
fn part_envelopes(pose: Transform, part: &RagdollPart) -> impl Iterator<Item = Envelope> {
    let (across, half, radius) = match part.shape {
        PartShape::Box { size } => {
            // Each bar is the circle around one quarter of the cross-section.
            let quarter = Vec3::from_array(size).xz() * 0.25;
            let sides = [[1.0, 1.0], [1.0, -1.0], [-1.0, 1.0], [-1.0, -1.0]];
            let across = sides.map(|side| quarter * Vec2::from_array(side));
            (across.to_vec(), size[1] * 0.5, quarter.length())
        }
        PartShape::Capsule { radius, length } => (vec![Vec2::ZERO], length * 0.5 - radius, radius),
        PartShape::Sphere { radius } => (vec![Vec2::ZERO], 0.0, radius),
    };
    let reach = pose.rotation * Vec3::Y * (half * pose.scale.x);
    across.into_iter().map(move |across| {
        let offset = Vec3::from_array(part.center) + Vec3::new(across.x, 0.0, across.y);
        let middle = pose.translation + pose.rotation * (pose.scale * offset);
        Envelope {
            from: middle - reach,
            to: middle + reach,
            radius: radius * pose.scale.x,
        }
    })
}

/// From a resting body's basis (`Ragdoll::body_basis`): whether it lies face up, and the yaw
/// to stand at. Face down it pushes up toward the head; face up it sits up toward the feet;
/// on its side it stands the way its chest faces.
pub fn getup_facing(basis: Quat) -> (bool, f32) {
    let front = basis * Vec3::Z;
    let face_up = front.y > 0.0;
    let head = (basis * Vec3::Y).xz().normalize_or_zero();
    let heading = if front.y.abs() > 0.5 {
        if face_up { -head } else { head }
    } else {
        front.xz()
    };
    let yaw = heading.x.atan2(heading.y);
    (face_up, yaw)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugin::fixture::{humanoid, humanoid_fixture};
    use std::f32::consts::FRAC_PI_2;

    #[test]
    fn avatar_recovery_authored_faces_are_distinct_and_supported() {
        for face_up in [true, false] {
            let mut world = World::new();
            let root = humanoid_fixture(&mut world);
            let rig = humanoid(&world, root).expect("rig");
            let target = rig.bind_pose();
            let hip = target[0].0;
            world.get_mut::<Transform>(hip).expect("hip").rotation =
                Quat::from_rotation_x(if face_up { -FRAC_PI_2 } else { FRAC_PI_2 });
            rig.support_recovery(&mut world, 0.5);
            let from: Vec<_> = target
                .iter()
                .map(|(e, _)| (*e, *world.get::<Transform>(*e).expect("rest")))
                .collect();
            for tick in 0..=100 {
                let t = tick as f32 / 100.0;
                rig.recovery_pose(&mut world, t, face_up, &from, &target);
                for (index, (id, bind)) in target.iter().enumerate() {
                    let local = world.get::<Transform>(*id).expect("bone");
                    assert!(
                        local.rotation.is_finite() && (local.rotation.length() - 1.0).abs() < 1e-5
                    );
                    assert_eq!(local.scale, bind.scale);
                    if index == 7 || index == 11 || index == 14 || index == 17 {
                        let flex = bind.rotation.inverse() * local.rotation;
                        assert!(flex.angle_between(Quat::IDENTITY) < 2.1);
                    }
                    if tick == 0 || tick == 100 {
                        let exact = if tick == 0 { from[index].1 } else { *bind };
                        assert!(local.translation.distance(exact.translation) < 1e-5);
                        assert!(local.rotation.dot(exact.rotation).abs() > 0.99999);
                    }
                }
                let floor = rig
                    .recovery_points(&world)
                    .iter()
                    .map(|p| p.y)
                    .fold(f32::INFINITY, f32::min);
                // Actor root is 1m high in this fixture. Stage contacts stay
                // on its support plane; endpoint authored idle may differ
                // by the approximation of the foot/skin proxy.
                assert!(floor >= 0.95, "face_up={face_up}, t={t}, floor={floor}");
                if (12..=88).contains(&tick) {
                    assert!((floor - 1.0).abs() < 1e-4);
                }
                let points = rig.recovery_points(&world);
                let clearance = rig.recovery_clearance(&world);
                assert!(
                    clearance
                        .iter()
                        .all(|(center, radius)| center.is_finite() && *radius > 0.0)
                );
                let closest_hand = (points[13].y.min(points[15].y)) - 1.0;
                let closest_boot = (points[17].y.min(points[19].y)) - 1.0;
                if [25, 52, 76].contains(&tick) {
                    let pose = global(&world, hip).expect("hips").compute_transform();
                    let front = pose.rotation * Vec3::Z;
                    println!(
                        "face_up={face_up}, t={t}, pelvis y={:.3}, hand clearance={closest_hand:.3}, boot clearance={closest_boot:.3}",
                        pose.translation.y - 1.0
                    );
                    if tick == 25 {
                        assert_eq!(front.y > 0.0, face_up);
                    }
                    if face_up && tick == 25 {
                        assert!(points[0].y < 1.03, "seat is supported");
                    }
                    if tick == 52 {
                        assert!(closest_hand < 0.04, "hand supports the transition");
                    }
                    if tick == 76 {
                        assert!(closest_boot < 0.02, "a boot supports the crouch");
                    }
                }
                if (66..=88).contains(&tick) {
                    let boots = (points[16] + points[17] + points[18] + points[19]) * 0.25;
                    assert!(
                        boots.x.abs() < 0.01 && boots.z.abs() < 0.01,
                        "planted boot midpoint"
                    );
                }
            }
        }
    }

    #[test]
    fn avatar_recovery_support_aligns_to_sloping_ground() {
        let mut world = World::new();
        let root = humanoid_fixture(&mut world);
        let rig = humanoid(&world, root).expect("rig");
        let target = rig.bind_pose();
        let terrain = |p: Vec2| 1.0 + 0.25 * p.y;
        for fraction in [0.25, 0.52, 0.76] {
            for face_up in [true, false] {
                rig.recovery_pose(&mut world, fraction, face_up, &target, &target);
                let overlap = |world: &World| {
                    rig.recovery_points(world)
                        .iter()
                        .map(|p| terrain(p.xz()) - p.y)
                        .fold(f32::NEG_INFINITY, f32::max)
                };
                let correction = overlap(&world);
                rig.align_recovery_support(&mut world, fraction, correction);
                assert!(overlap(&world).abs() < 1e-4);
            }
        }
    }

    #[test]
    fn avatar_recovery_early_support_does_not_retry_forever() {
        let mut world = World::new();
        let root = humanoid_fixture(&mut world);
        let rig = humanoid(&world, root).expect("rig");
        let target = rig.bind_pose();
        let hip = target[0].0;
        world.get_mut::<Transform>(hip).expect("hip").rotation = Quat::from_rotation_x(FRAC_PI_2);
        rig.support_recovery(&mut world, 0.5);
        // The physical proxy ends at the wrist/ankle. A loose unrepresented
        // hand or foot tip in the resting skin can be slightly below the
        // proxy's floor (the rear-hit prone case). Model 10cm below the
        // approximate support samples at the transition.
        world.get_mut::<Transform>(hip).expect("hip").translation.y -= 0.10 / 1.84;
        let from: Vec<_> = target
            .iter()
            .map(|(e, _)| (*e, *world.get::<Transform>(*e).expect("rest")))
            .collect();
        let fraction = 0.02;
        rig.recovery_pose(&mut world, fraction, false, &from, &target);
        let overlap = |world: &World| {
            rig.recovery_points(world)
                .iter()
                .map(|p| 1.0 - p.y)
                .fold(f32::NEG_INFINITY, f32::max)
        };
        let correction = overlap(&world);
        assert!(
            correction > 0.05 && correction < 0.18,
            "probe overlap={correction}"
        );
        let before = global(&world, hip).expect("hip").translation();
        rig.align_recovery_support(&mut world, fraction, correction);
        let after = global(&world, hip).expect("hip").translation();
        assert!(
            after.y - before.y <= 0.0801,
            "do not abruptly lift more than 8cm"
        );
        assert!(
            overlap(&world) <= 0.045,
            "first-frame support remains unsafe: {}",
            overlap(&world)
        );
    }

    #[test]
    fn getup_facing_turns_to_the_head_or_the_feet() {
        let turned = Quat::from_rotation_y(0.7);
        for (basis, face_up) in [
            (turned * Quat::from_rotation_x(FRAC_PI_2), false),
            (turned * Quat::from_rotation_x(-FRAC_PI_2), true),
            (turned, false),
        ] {
            let (up, yaw) = getup_facing(basis);
            assert_eq!(up, face_up);
            assert!((yaw - 0.7).abs() < 1e-5, "yaw {yaw}");
        }
    }

    #[test]
    fn the_rise_fits_the_ground_within_eighteen_centimetres() {
        let mut world = World::new();
        let root = humanoid_fixture(&mut world);
        let rig = humanoid(&world, root).expect("rig");
        let target = rig.bind_pose();
        rig.recovery_pose(&mut world, 0.25, true, &target, &target);
        let slope = |_: &World, p: Vec2| 1.0 + 0.25 * p.y;
        let overlap = |world: &World| {
            rig.recovery_points(world)
                .iter()
                .map(|p| slope(world, p.xz()) - p.y)
                .fold(f32::NEG_INFINITY, f32::max)
        };
        let before = overlap(&world);
        assert_eq!(rig.align_rise_to_ground(&mut world, 0.25, slope), before);
        assert!(overlap(&world).abs() < 1e-4);

        // A ground too far off is left alone.
        let posed = rig.current_pose(&world).expect("pose");
        assert!(rig.align_rise_to_ground(&mut world, 0.25, |_, _| 5.0) > 0.18);
        assert_eq!(rig.current_pose(&world).expect("pose"), posed);
    }
}
