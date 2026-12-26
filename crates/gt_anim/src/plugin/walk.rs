//! Correct an evaluated Y-up, +Z-facing walk. All terrain queries are in world units.

use crate::{
    BoneRole, LegBones, RoleNames, WalkError, WalkFrame, WalkRules, aim_end, bind_legs, posed_bone,
    solve_two_link, turn_joints, walk::hip_interval,
};
use bevy::prelude::*;

#[derive(Clone, Copy, Debug)]
pub struct Ground {
    pub height: f32,
    pub normal: Vec3,
}

#[derive(Clone, Copy)]
struct Plant {
    point: Vec3,
    aim: Quat,
}

pub struct WalkRig {
    model: Entity,
    hips: Entity,
    legs: [LegBones; 2],
    upper: [Entity; 3],
    foot_bind: [Quat; 2],
    plants: [Option<Plant>; 2],
    height: Option<f32>,
}

fn global(helper: &TransformHelper, entity: Entity) -> Result<Transform, WalkError> {
    helper
        .compute_global_transform(entity)
        .map(|pose| pose.compute_transform())
        .map_err(|_| WalkError::MissingBone)
}

impl WalkRig {
    /// Bind once before animation. max_sole is in world units, as in bind_legs.
    pub fn bind(
        model: Entity,
        roles: &RoleNames,
        max_sole: f32,
        children: &Query<&Children>,
        names: &Query<&Name>,
        helper: &TransformHelper,
    ) -> Result<Self, WalkError> {
        let (hips, legs) = bind_legs(model, roles, max_sole, children, names, helper)
            .ok_or(WalkError::MissingBone)?;
        let find = |role| {
            children
                .iter_descendants(model)
                .find(|&e| names.get(e).is_ok_and(|n| n.as_str() == roles.name(role)))
        };
        let spine = find(BoneRole::Chest).or_else(|| find(BoneRole::Spine));
        let base = global(helper, model)?.rotation.inverse();
        let foot = |leg: LegBones| -> Result<_, WalkError> {
            Ok(base * global(helper, leg.foot)?.rotation)
        };
        Ok(Self {
            model,
            hips: hips.ok_or(WalkError::MissingBone)?,
            legs,
            upper: [
                spine.ok_or(WalkError::MissingBone)?,
                find(BoneRole::UpperArmL).ok_or(WalkError::MissingBone)?,
                find(BoneRole::UpperArmR).ok_or(WalkError::MissingBone)?,
            ],
            foot_bind: [foot(legs[0])?, foot(legs[1])?],
            plants: [None; 2],
            height: None,
        })
    }

    pub fn reset(&mut self) {
        self.plants = [None; 2];
        self.height = None;
    }

    /// Read all ten bones before any write. Apply the returned local transforms together.
    /// On error leave the clip and previous anchors intact. For flight, reset and skip IK.
    pub fn pose(
        &mut self,
        rules: &WalkRules,
        frame: &WalkFrame,
        helper: &TransformHelper,
        locals: &Query<&Transform>,
        ground: impl Fn(Vec2) -> Option<Ground>,
    ) -> Result<[(Entity, Transform); 10], WalkError> {
        rules.validate()?;
        let scale = rules.units_per_metre;
        let model = global(helper, self.model)?;
        let forward = (model.rotation * Vec3::Z)
            .reject_from_normalized(Vec3::Y)
            .try_normalize()
            .ok_or(WalkError::InvalidInput)?;
        let left = Vec3::Y.cross(forward);
        let yaw = Quat::from_rotation_y(forward.x.atan2(forward.z));
        let local = |e| locals.get(e).copied().map_err(|_| WalkError::MissingBone);
        let world = |e| global(helper, e);
        let chain = |leg: LegBones| -> Result<_, WalkError> {
            Ok([world(leg.thigh)?, world(leg.shin)?, world(leg.foot)?])
        };
        let chains = [chain(self.legs[0])?, chain(self.legs[1])?];
        let lateral = left * (frame.sway * scale);
        let mut plants = self.plants;
        let mut targets = [Plant {
            point: Vec3::ZERO,
            aim: Quat::IDENTITY,
        }; 2];
        let mut low = -rules.max_sink * scale;
        let mut high = rules.bob * scale;
        for (i, [thigh, shin, foot]) in chains.iter().copied().enumerate() {
            let contact = frame.contact[i];
            let width = (if i == 0 { 0.5 } else { -0.5 }) * rules.ankle_width * scale;
            let across = (foot.translation - model.translation).dot(left);
            let mut point =
                foot.translation + left * ((width - across) * rules.narrowing * frame.weight);
            let clearance = (point.y - model.translation.y - self.legs[i].sole).max(0.0)
                + frame.lift[i] * scale;
            if contact == 0.0 {
                plants[i] = None;
            }
            if let Some(lock) = plants[i] {
                point = point.lerp(lock.point, contact);
            }
            let support = ground(point.xz()).ok_or(WalkError::InvalidGround(i))?;
            let normal = support
                .normal
                .try_normalize()
                .ok_or(WalkError::InvalidGround(i))?;
            if !support.height.is_finite() || normal.y < rules.max_slope.cos() - 1e-6 {
                return Err(WalkError::InvalidGround(i));
            }
            let floor = support.height + self.legs[i].sole;
            let flat = Quat::from_rotation_arc(Vec3::Y, normal) * yaw * self.foot_bind[i];
            let aim = foot
                .rotation
                .slerp(plants[i].map_or(flat, |p| p.aim), contact);
            point.y = floor + clearance * (1.0 - contact);
            targets[i] = Plant { point, aim };
            if contact == 1.0 {
                plants[i] = Some(targets[i]);
            }

            let delta = point - thigh.translation - lateral;
            let lengths = [
                thigh.translation.distance(shin.translation),
                shin.translation.distance(foot.translation),
            ];
            let [bottom, top] = hip_interval(
                lengths,
                delta.xz().length_squared(),
                delta.y,
                rules.knee_range,
            )?;
            low = low.max(bottom);
            high = high.min(top);
        }
        if low > high {
            return Err(WalkError::Unreachable);
        }
        // Ease the return from a low step, but never let a filter pull a stance
        // foot out of reach. The interval is shared by both legs.
        let hips = world(self.hips)?;
        let hips_y = hips.translation.y;
        let wanted = frame.bob * scale;
        let step = rules.pelvis_speed * scale * frame.dt;
        let height = self
            .height
            .map_or(wanted, |y| {
                let old = y - hips_y;
                wanted.clamp(old - step, old + step)
            })
            .clamp(low, high);
        let shift = lateral + Vec3::Y * height;
        let mut pelvis = local(self.hips)?;
        let parent = hips.rotation * pelvis.rotation.inverse();
        pelvis.translation += (parent.inverse() * shift) * pelvis.scale / hips.scale;
        let mut output = [(self.hips, pelvis); 10];
        for (i, [thigh, shin, foot]) in chains.into_iter().enumerate() {
            let leg = self.legs[i];
            let [mut a, mut b, mut c] = [local(leg.thigh)?, local(leg.shin)?, local(leg.foot)?];
            let turns = solve_two_link(
                thigh.translation + shift,
                shin.translation + shift,
                foot.translation + shift,
                targets[i].point,
                forward,
            )
            .ok_or(WalkError::Unreachable)?;
            [a.rotation, b.rotation] = turn_joints(
                [thigh.rotation, shin.rotation],
                [a.rotation, b.rotation],
                turns,
            );
            c.rotation = aim_end(turns, foot.rotation, c.rotation, targets[i].aim);
            output[1 + i * 3..4 + i * 3].copy_from_slice(&[
                (leg.thigh, a),
                (leg.shin, b),
                (leg.foot, c),
            ]);
        }
        let [x, z] = frame.lean;
        let chest = Quat::from_scaled_axis(Vec3::new(z, frame.twist, -x));
        let arm = Quat::from_axis_angle(left, frame.arm);
        for (i, turn) in [chest, arm, arm.inverse()].into_iter().enumerate() {
            let entity = self.upper[i];
            let mut bone = local(entity)?;
            let parent = world(entity)?.rotation * bone.rotation.inverse();
            bone.rotation = posed_bone(parent, bone.rotation, turn).normalize();
            output[7 + i] = (entity, bone);
        }
        self.height = Some(hips_y + height);
        self.plants = plants;
        Ok(output)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{FootCycle, Stance, WalkState};
    use bevy::ecs::system::SystemState;

    fn joint(world: &mut World, parent: Entity, name: &str, position: Vec3) -> Entity {
        world
            .spawn((
                Name::new(name.to_owned()),
                Transform::from_translation(position),
                ChildOf(parent),
            ))
            .id()
    }

    fn fixture(world: &mut World, scale: f32) -> WalkRig {
        let model = world.spawn(Transform::from_scale(Vec3::splat(scale))).id();
        let hips = joint(world, model, "Hips", Vec3::Y * 0.98);
        let spine = joint(world, hips, "Spine", Vec3::Y * 0.18);
        joint(world, spine, "Head", Vec3::Y * 0.40);
        for (suffix, x) in [("L", 0.15), ("R", -0.15)] {
            let arm = joint(
                world,
                spine,
                &format!("Arm.{suffix}"),
                Vec3::new(x, 0.25, 0.0),
            );
            let elbow = joint(world, arm, &format!("Forearm.{suffix}"), Vec3::NEG_Y * 0.3);
            joint(world, elbow, &format!("Hand.{suffix}"), Vec3::NEG_Y * 0.25);
            let thigh = joint(world, hips, &format!("Thigh.{suffix}"), Vec3::X * x);
            let shin = joint(world, thigh, &format!("Shin.{suffix}"), Vec3::NEG_Y * 0.45);
            joint(world, shin, &format!("Foot.{suffix}"), Vec3::NEG_Y * 0.45);
        }
        let roles = RoleNames::new([
            "Hips",
            "Spine",
            "Chest",
            "Head",
            "Arm.L",
            "Forearm.L",
            "Arm.R",
            "Forearm.R",
            "Thigh.L",
            "Shin.L",
            "Foot.L",
            "Thigh.R",
            "Shin.R",
            "Foot.R",
        ]);
        let mut state: SystemState<(Query<&Children>, Query<&Name>, TransformHelper)> =
            SystemState::new(world);
        let (children, names, helper) = state.get(world).unwrap();
        WalkRig::bind(model, &roles, 0.2 * scale, &children, &names, &helper).unwrap()
    }

    #[test]
    fn planted_soles_hold_on_split_treads_and_a_cross_slope() {
        for scale in [1.0, 3.0] {
            for stairs in [true, false] {
                let mut world = World::new();
                let mut rig = fixture(&mut world, scale);
                let mut state: SystemState<(TransformHelper, Query<&Transform>)> =
                    SystemState::new(&mut world);
                let rules = WalkRules {
                    units_per_metre: scale,
                    ..default()
                };
                let support = |p: Vec2| {
                    if stairs {
                        Ground {
                            height: if p.x < 0.0 { -0.17 * scale } else { 0.0 },
                            normal: Vec3::Y,
                        }
                    } else {
                        Ground {
                            height: p.x,
                            normal: Vec3::new(-1.0, 1.0, 0.0).normalize(),
                        }
                    }
                };
                let mut walk = WalkState::default();
                let mut anchors = [None; 2];
                for tick in 0..30 {
                    world.get_mut::<Transform>(rig.model).unwrap().translation.z =
                        tick as f32 * scale * 0.004;
                    let frame = walk
                        .advance(&rules, FootCycle::Planted, [0.0; 2], [0.0, 1.0], 1.0 / 30.0)
                        .unwrap();
                    let (helper, locals) = state.get(&world).unwrap();
                    let pose = rig
                        .pose(&rules, &frame, &helper, &locals, |p| Some(support(p)))
                        .unwrap();
                    let clip = pose.map(|(e, _)| (e, *locals.get(e).unwrap()));
                    for (e, t) in pose {
                        *world.get_mut::<Transform>(e).unwrap() = t;
                    }
                    let (helper, _) = state.get(&world).unwrap();
                    for (i, leg) in rig.legs.iter().enumerate() {
                        let foot = global(&helper, leg.foot).unwrap();
                        let ankle = foot.translation;
                        let ground = support(ankle.xz());
                        assert!((ankle.y - leg.sole - ground.height).abs() / scale < 0.01);
                        assert!(ankle.distance(*anchors[i].get_or_insert(ankle)) / scale < 0.01);
                        assert!((foot.rotation * Vec3::Y).dot(ground.normal) > 0.999);
                        let thigh = global(&helper, leg.thigh).unwrap().translation;
                        let knee = global(&helper, leg.shin).unwrap().translation;
                        let angle = (knee - thigh).angle_between(ankle - knee);
                        let [min, max] = rules.knee_range;
                        assert!(angle >= min - 0.001 && angle <= max + 0.001);
                        assert!(knee.z > (ankle.z + thigh.z) * 0.5);
                    }
                    for (e, t) in clip {
                        *world.get_mut::<Transform>(e).unwrap() = t;
                    }
                }
            }
        }
    }

    #[test]
    fn start_and_stop_ease_the_hips_at_both_frame_rates() {
        for scale in [1.0, 3.0] {
            for hz in [30, 144] {
                let mut world = World::new();
                let mut rig = fixture(&mut world, scale);
                let mut state: SystemState<(TransformHelper, Query<&Transform>)> =
                    SystemState::new(&mut world);
                let mut walk = WalkState::default();
                let rules = WalkRules {
                    units_per_metre: scale,
                    cycle_metres: 0.74,
                    ..default()
                };
                let stride = FootCycle::Stride(Stance {
                    start: 0.25,
                    end: 0.75,
                });
                let mut previous = None;
                let mut anchors = [None; 2];
                let mut narrow = false;
                let mut lifted = false;
                for tick in 0..3 * hz {
                    let dt = 1.0 / hz as f32;
                    let distance = if tick < 2 * hz {
                        0.37 * dt * scale
                    } else {
                        0.0
                    };
                    world.get_mut::<Transform>(rig.model).unwrap().translation.z += distance;
                    let frame = walk
                        .advance(&rules, stride, [0.0, distance], [0.0, 1.0], dt)
                        .unwrap();
                    // An in-place walk with straight knees and no authored lift.
                    let swing = (std::f32::consts::TAU * frame.phase).sin() * 0.18 * frame.weight;
                    for (leg, angle) in rig.legs.into_iter().zip([-swing, swing]) {
                        world.get_mut::<Transform>(leg.thigh).unwrap().rotation =
                            Quat::from_rotation_x(angle);
                    }
                    let (helper, locals) = state.get(&world).unwrap();
                    let pose = rig
                        .pose(&rules, &frame, &helper, &locals, |_| {
                            Some(Ground {
                                height: 0.0,
                                normal: Vec3::Y,
                            })
                        })
                        .unwrap();
                    let clip = pose.map(|(e, _)| (e, *locals.get(e).unwrap()));
                    for (e, t) in pose {
                        *world.get_mut::<Transform>(e).unwrap() = t;
                    }
                    let (helper, _) = state.get(&world).unwrap();
                    let hips = global(&helper, rig.hips).unwrap().translation;
                    if let Some(last) = previous {
                        assert!(hips.distance(last) / scale <= 0.02);
                    }
                    previous = Some(hips);
                    let [a, b] = rig
                        .legs
                        .map(|leg| global(&helper, leg.foot).unwrap().translation / scale);
                    for (i, foot) in [a, b].into_iter().enumerate() {
                        assert!(foot.y >= 0.07);
                        if frame.contact[i] == 1.0 {
                            assert!(foot.distance(*anchors[i].get_or_insert(foot)) < 0.01);
                        } else {
                            anchors[i] = None;
                        }
                    }
                    narrow |= (a.x - b.x - 0.10).abs() < 0.005;
                    lifted |= a.y.max(b.y) > 0.12;
                    for (e, t) in clip {
                        *world.get_mut::<Transform>(e).unwrap() = t;
                    }
                }
                assert!(narrow && lifted);
            }
        }
    }
}
