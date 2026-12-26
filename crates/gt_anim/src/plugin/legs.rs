//! A two-bone chain turned toward a point, and the legs of a rig found by role.

use bevy::prelude::*;

use crate::{BoneRole, RoleNames};

/// The two world-space joint turns needed to approach an ankle target, which moves the
/// end at most `reach` from where it is.
///
/// See [`solve_two_link`] for what the turns mean.
pub fn solve_leg(
    hip: Vec3,
    knee: Vec3,
    ankle: Vec3,
    target: Vec3,
    forward: Vec3,
    reach: f32,
) -> Option<(Quat, Quat)> {
    let target = ankle + (target - ankle).clamp_length_max(reach);
    solve_two_link(hip, knee, ankle, target, forward)
}

/// Rotate two bones toward a reachable point, keeping both segment lengths.
///
/// The turns are world-space rotations of the upper and the lower bone, about their own
/// start joints; `forward` is the side the middle joint bends to. `None` for a chain with a
/// bone too short to turn or a target that is not finite.
pub fn solve_two_link(
    hip: Vec3,
    knee: Vec3,
    ankle: Vec3,
    target: Vec3,
    forward: Vec3,
) -> Option<(Quat, Quat)> {
    let reach = Reach::toward(hip, knee, ankle, target)?;
    let (upper, old_axis, direction) = (reach.upper, reach.old_axis, reach.direction);
    let mut bend = upper - old_axis * upper.dot(old_axis);
    bend -= direction * bend.dot(direction);
    if bend.length_squared() < 1e-8 {
        bend = forward - direction * forward.dot(direction);
    }
    if bend.length_squared() < 1e-8 {
        let axis = if direction.y.abs() > 0.9 {
            Vec3::Z
        } else {
            Vec3::Y
        };
        bend = axis - direction * axis.dot(direction);
    }
    if bend.dot(forward) < 0.0 {
        bend = -bend;
    }
    Some(reach.turns(hip, bend.normalize()))
}

/// [`solve_two_link`] with the middle joint always on the side of `pole`, whichever way the
/// chain was bent before: a chain that is nearly straight, or bent sideways, cannot flip.
/// `None` also for a chain that points along the pole.
pub(crate) fn solve_toward_pole(
    [hip, knee, ankle]: [Vec3; 3],
    target: Vec3,
    pole: Vec3,
) -> Option<(Quat, Quat)> {
    let reach = Reach::toward(hip, knee, ankle, target)?;
    let bend = pole - reach.direction * pole.dot(reach.direction);
    Some(reach.turns(hip, bend.try_normalize()?))
}

/// A chain of two bones and the reachable point nearest to its target.
struct Reach {
    upper: Vec3,
    lower: Vec3,
    /// From the start to the end of the chain, before it turns.
    old_axis: Vec3,
    direction: Vec3,
    distance: f32,
}

impl Reach {
    fn toward(hip: Vec3, knee: Vec3, ankle: Vec3, target: Vec3) -> Option<Self> {
        let upper = knee - hip;
        let lower = ankle - knee;
        let (a, b) = (upper.length(), lower.length());
        if !a.is_finite() || !b.is_finite() || a < 1e-4 || b < 1e-4 || !target.is_finite() {
            return None;
        }
        let toward = target - hip;
        let old_axis = (ankle - hip).try_normalize().unwrap_or(Vec3::NEG_Y);
        let minimum = (a - b).abs() + 1e-4;
        let maximum = a + b - 1e-4;
        if minimum >= maximum {
            return None;
        }
        Some(Self {
            upper,
            lower,
            old_axis,
            direction: toward.try_normalize().unwrap_or(old_axis),
            distance: toward.length().clamp(minimum, maximum),
        })
    }

    /// The turns that put the middle joint on the side of the unit vector `bend`.
    fn turns(&self, hip: Vec3, bend: Vec3) -> (Quat, Quat) {
        let (a, b) = (self.upper.length(), self.lower.length());
        let (direction, distance) = (self.direction, self.distance);
        let target = hip + direction * distance;
        let along = (a * a + distance * distance - b * b) / (2.0 * distance);
        let height = (a * a - along * along).max(0.0).sqrt();
        let posed_knee = hip + direction * along + bend * height;
        let thigh = Quat::from_rotation_arc(self.upper / a, (posed_knee - hip).normalize());
        let shin = Quat::from_rotation_arc(
            (thigh * self.lower).normalize(),
            (target - posed_knee).normalize(),
        );
        (thigh, shin)
    }
}

/// The new local rotations of a chain's two joints under world turns, from their world
/// rotations and their local rotations before the turns. Both parents come from the old
/// rotations, so the caller writes both results after this returns.
pub fn turn_joints(world: [Quat; 2], local: [Quat; 2], turns: (Quat, Quat)) -> [Quat; 2] {
    let upper_parent = world[0] * local[0].inverse();
    let lower_parent = turns.0 * world[1] * local[1].inverse();
    [
        (upper_parent.inverse() * turns.0 * upper_parent * local[0]).normalize(),
        (lower_parent.inverse() * turns.1 * lower_parent * local[1]).normalize(),
    ]
}

/// The local rotation of the chain's end bone that gives it `aim` in the world once the
/// chain has turned. `end_world` and `end_local` are the end bone's rotations before the
/// turns.
pub fn aim_end(turns: (Quat, Quat), end_world: Quat, end_local: Quat, aim: Quat) -> Quat {
    let parent = turns.1 * turns.0 * end_world * end_local.inverse();
    (parent.inverse() * aim).normalize()
}

/// One leg's bones.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LegBones {
    pub thigh: Entity,
    pub shin: Entity,
    pub foot: Entity,
    /// Bind-pose ankle height over the sole, in world metres.
    pub sole: f32,
}

/// Finds a rig's hips and both legs by the names of `roles`, the left leg first. A bone
/// name that is no role's is skipped (so is a leg bone whose name an earlier role also
/// has); of two bones with one name the later one in the hierarchy wins. `None` when a leg lacks a bone, or its ankle is not finite or not
/// within `max_sole` over the model's origin.
///
/// Call it at scene readiness, before any clip has posed the bind rig: the sole is the
/// ankle's height in the model's space, scaled by the model.
pub fn bind_legs(
    model: Entity,
    roles: &RoleNames,
    max_sole: f32,
    children: &Query<&Children>,
    names: &Query<&Name>,
    transforms: &TransformHelper,
) -> Option<(Option<Entity>, [LegBones; 2])> {
    let mut parts = [[None; 3]; 2];
    let mut hips = None;
    for entity in children.iter_descendants(model) {
        let Ok(name) = names.get(entity) else {
            continue;
        };
        match roles.role(name.as_str()) {
            Some(BoneRole::Hips) => hips = Some(entity),
            Some(BoneRole::ThighL) => parts[0][0] = Some(entity),
            Some(BoneRole::ShinL) => parts[0][1] = Some(entity),
            Some(BoneRole::FootL) => parts[0][2] = Some(entity),
            Some(BoneRole::ThighR) => parts[1][0] = Some(entity),
            Some(BoneRole::ShinR) => parts[1][1] = Some(entity),
            Some(BoneRole::FootR) => parts[1][2] = Some(entity),
            _ => {}
        }
    }
    let model_pose = transforms.compute_global_transform(model).ok()?;
    let (scale, _, _) = model_pose.to_scale_rotation_translation();
    let model_from_world = model_pose.affine().inverse();
    let leg = |parts: [Option<Entity>; 3]| {
        let [Some(thigh), Some(shin), Some(foot)] = parts else {
            return None;
        };
        let ankle = transforms
            .compute_global_transform(foot)
            .ok()?
            .translation();
        let sole = model_from_world.transform_point3(ankle).y * scale.y.abs();
        if !sole.is_finite() || !(0.0..max_sole).contains(&sole) {
            return None;
        }
        Some(LegBones {
            thigh,
            shin,
            foot,
            sole,
        })
    };
    Some((hips, [leg(parts[0])?, leg(parts[1])?]))
}

#[cfg(test)]
mod tests {
    use bevy::ecs::system::SystemState;

    use super::*;

    const NAMES: [&str; BoneRole::COUNT] = [
        "hips",
        "spine",
        "chest",
        "head",
        "upper_arm.L",
        "forearm.L",
        "upper_arm.R",
        "forearm.R",
        "thigh.L",
        "shin.L",
        "foot.L",
        "thigh.R",
        "shin.R",
        "foot.R",
    ];

    fn posed_ankle(hip: Vec3, knee: Vec3, ankle: Vec3, turns: (Quat, Quat)) -> Vec3 {
        let (thigh, shin) = turns;
        let posed_knee = hip + thigh * (knee - hip);
        posed_knee + shin * (thigh * (ankle - knee))
    }

    #[test]
    fn a_bounded_leg_reaches_near_targets_and_stops_short_of_far_ones() {
        let reach = 0.18;
        let hip = Vec3::new(0.0, 0.9, 0.0);
        let knee = Vec3::new(0.0, 0.52, 0.15);
        let ankle = Vec3::new(0.0, 0.15, 0.0);
        let support = Vec3::new(0.0, 0.18, 0.04);
        let turns = solve_leg(hip, knee, ankle, support, Vec3::Z, reach).expect("a reachable foot");
        let solved = posed_ankle(hip, knee, ankle, turns);
        assert!(solved.distance(support) < 1e-4, "{solved:?} != {support:?}");

        let far_below = Vec3::new(0.0, -4.0, 0.0);
        let turns = solve_leg(hip, knee, ankle, far_below, Vec3::Z, reach).expect("clamped foot");
        let solved = posed_ankle(hip, knee, ankle, turns);
        let chain = hip.distance(knee) + knee.distance(ankle);
        assert!(solved.y < ankle.y, "the foot should approach the support");
        assert!(
            hip.distance(solved) < chain,
            "the knee must not hyperextend"
        );
        assert!(
            ankle.distance(solved) <= 0.2,
            "correction must stay bounded"
        );
        assert!(solve_leg(hip, hip, ankle, support, Vec3::Z, reach).is_none());
    }

    /// A xorshift32, so a test's inputs are the same on every run.
    fn random(state: &mut u32) -> f32 {
        *state ^= *state << 13;
        *state ^= *state >> 17;
        *state ^= *state << 5;
        *state as f32 / u32::MAX as f32 * 2.0 - 1.0
    }

    fn random_rotation(state: &mut u32) -> Quat {
        let [x, y, z, w] = [(); 4].map(|()| random(state));
        Quat::from_xyzw(x, y, z, w + 1.5).normalize()
    }

    fn bits(rotation: Quat) -> [u32; 4] {
        rotation.to_array().map(f32::to_bits)
    }

    #[test]
    fn turn_joints_is_the_inline_write() {
        let mut state = 0x2545_F491;
        for _ in 0..100 {
            let world = [random_rotation(&mut state), random_rotation(&mut state)];
            let local = [random_rotation(&mut state), random_rotation(&mut state)];
            let (thigh_turn, shin_turn) =
                (random_rotation(&mut state), random_rotation(&mut state));
            // The write as it was spelled out inline: both parents first.
            let thigh_parent = world[0] * local[0].inverse();
            let shin_parent = thigh_turn * world[1] * local[1].inverse();
            let thigh = (thigh_parent.inverse() * thigh_turn * thigh_parent * local[0]).normalize();
            let shin = (shin_parent.inverse() * shin_turn * shin_parent * local[1]).normalize();

            let [new_thigh, new_shin] = turn_joints(world, local, (thigh_turn, shin_turn));
            assert_eq!(bits(new_thigh), bits(thigh));
            assert_eq!(bits(new_shin), bits(shin));
        }
    }

    #[test]
    fn aim_end_is_the_inline_write() {
        let mut state = 0x9E37_79B9;
        for _ in 0..100 {
            let (thigh_turn, shin_turn) =
                (random_rotation(&mut state), random_rotation(&mut state));
            let foot_rotation = random_rotation(&mut state);
            let ankle_rotation = random_rotation(&mut state);
            let desired_rotation = random_rotation(&mut state);
            let ankle_parent = shin_turn * thigh_turn * foot_rotation * ankle_rotation.inverse();
            let today = (ankle_parent.inverse() * desired_rotation).normalize();

            let aimed = aim_end(
                (thigh_turn, shin_turn),
                foot_rotation,
                ankle_rotation,
                desired_rotation,
            );
            assert_eq!(bits(aimed), bits(today));
        }
    }

    #[test]
    fn a_solved_chain_written_through_turn_joints_puts_the_end_on_the_target() {
        // Three bones as plain parent-child transforms, composed by hand.
        let root = Transform::from_xyz(0.3, 0.1, -0.2).with_rotation(Quat::from_rotation_y(0.4));
        let locals = [
            Transform::from_xyz(0.1, 0.8, 0.0).with_rotation(Quat::from_rotation_x(0.2)),
            Transform::from_xyz(0.0, -0.38, 0.15).with_rotation(Quat::from_rotation_z(-0.3)),
            Transform::from_xyz(0.0, -0.37, -0.15).with_rotation(Quat::from_rotation_y(0.5)),
        ];
        let compose = |locals: &[Transform; 3]| {
            let thigh = root.mul_transform(locals[0]);
            let shin = thigh.mul_transform(locals[1]);
            let foot = shin.mul_transform(locals[2]);
            [thigh, shin, foot]
        };
        let [thigh, shin, foot] = compose(&locals);
        let (hip, knee, ankle) = (thigh.translation, shin.translation, foot.translation);

        let chain = hip.distance(knee) + knee.distance(ankle);
        let toward = (ankle + Vec3::new(0.04, -0.02, 0.03) - hip).normalize();
        let target = hip + toward * chain * 0.9;
        let aim = Quat::from_rotation_y(0.7) * Quat::from_rotation_x(-0.2);

        let turns = solve_two_link(hip, knee, ankle, target, Vec3::Z).expect("a reachable foot");
        let [thigh_rotation, shin_rotation] = turn_joints(
            [thigh.rotation, shin.rotation],
            [locals[0].rotation, locals[1].rotation],
            turns,
        );
        let foot_rotation = aim_end(turns, foot.rotation, locals[2].rotation, aim);
        let mut turned = locals;
        turned[0].rotation = thigh_rotation;
        turned[1].rotation = shin_rotation;
        turned[2].rotation = foot_rotation;

        let [_, _, end] = compose(&turned);
        assert!(
            end.translation.distance(target) < 1e-4,
            "{:?} != {target:?}",
            end.translation
        );
        // A quaternion and its negation are one rotation.
        let sign = end.rotation.dot(aim).signum();
        assert!(
            end.rotation.abs_diff_eq(aim * sign, 1e-5),
            "{:?}",
            end.rotation
        );
    }

    #[test]
    fn degenerate_chains_solve_to_none() {
        let hip = Vec3::new(0.0, 0.9, 0.0);
        let knee = Vec3::new(0.0, 0.52, 0.15);
        let ankle = Vec3::new(0.0, 0.15, 0.0);
        let target = Vec3::new(0.0, 0.18, 0.04);
        assert!(solve_two_link(hip, knee, ankle, target, Vec3::Z).is_some());
        // A zero-length upper bone.
        assert!(solve_two_link(hip, hip, ankle, target, Vec3::Z).is_none());
        assert!(solve_two_link(hip, knee, ankle, Vec3::NAN, Vec3::Z).is_none());
        // Two bones of 1e-4 each: the farthest the chain reaches is its nearest.
        let (hip, knee, ankle) = (Vec3::ZERO, Vec3::X * 1e-4, Vec3::X * 2e-4);
        assert!(solve_two_link(hip, knee, ankle, Vec3::NEG_Y * 0.1, Vec3::Z).is_none());
    }

    #[test]
    fn a_pole_keeps_the_knee_forward_where_the_clip_bends_it_sideways() {
        // A straight leg whose knee joint is a little to the side, as in many scanned figures.
        let hip = Vec3::new(0.118, 0.867, -0.019);
        let ankle = Vec3::new(0.139, 0.090, -0.019);
        let target = ankle + Vec3::Y * 0.02;
        let mut generic = Vec::new();
        for forward in [-0.001, 0.001] {
            let knee = Vec3::new(0.139, 0.478, -0.019 + forward);
            let posed = |(thigh, _): (Quat, Quat)| hip + thigh * (knee - hip);
            let turns = solve_toward_pole([hip, knee, ankle], target, Vec3::Z).unwrap();
            assert!(posed_ankle(hip, knee, ankle, turns).distance(target) < 1e-4);
            let bent = posed(turns);
            let line = (target - hip).normalize();
            let side = Vec3::Z.cross(line).normalize();
            assert!((bent - hip).dot(side).abs() < 1e-4, "{bent:?}");
            assert!(bent.z > hip.z + 0.05, "{bent:?}");
            let kept = solve_two_link(hip, knee, ankle, target, Vec3::Z).unwrap();
            generic.push(posed(kept));
        }
        // The general solver keeps the clip's own plane, which here is sideways.
        assert!(generic[0].distance(generic[1]) > 0.05, "{generic:?}");
        let along = [hip, hip + Vec3::Z * 0.4, hip + Vec3::Z * 0.8];
        assert!(solve_toward_pole(along, hip + Vec3::Z * 0.7, Vec3::Z).is_none());
    }

    /// A thigh, a shin and a foot, `hip_height` over the model's origin.
    fn leg(world: &mut World, model: Entity, x: f32, hip_height: f32) -> [Entity; 3] {
        let thigh = world
            .spawn((Transform::from_xyz(x, hip_height, 0.0), ChildOf(model)))
            .id();
        let shin = world
            .spawn((Transform::from_xyz(0.0, -0.3, 0.16), ChildOf(thigh)))
            .id();
        let foot = world
            .spawn((Transform::from_xyz(0.0, -0.3, -0.16), ChildOf(shin)))
            .id();
        [thigh, shin, foot]
    }

    /// Names a leg's three bones after `side` (`"L"` or `"R"`).
    fn name_leg(world: &mut World, bones: [Entity; 3], side: &str) {
        for (entity, part) in bones.into_iter().zip(["thigh", "shin", "foot"]) {
            world
                .entity_mut(entity)
                .insert(Name::new(format!("{part}.{side}")));
        }
    }

    fn bind(
        world: &mut World,
        model: Entity,
        max_sole: f32,
    ) -> Option<(Option<Entity>, [LegBones; 2])> {
        let mut state: SystemState<(Query<&Children>, Query<&Name>, TransformHelper)> =
            SystemState::new(world);
        let (children, names, transforms) = state.get(world).expect("rig queries");
        bind_legs(
            model,
            &RoleNames::new(NAMES),
            max_sole,
            &children,
            &names,
            &transforms,
        )
    }

    /// A model with both legs named, the feet 0.2 over its origin.
    fn rig(world: &mut World) -> (Entity, [[Entity; 3]; 2]) {
        let model = world.spawn(Transform::default()).id();
        let legs = [("L", 0.15), ("R", -0.15)].map(|(side, x)| {
            let bones = leg(world, model, x, 0.8);
            name_leg(world, bones, side);
            bones
        });
        (model, legs)
    }

    #[test]
    fn the_sole_is_measured_in_model_space_even_when_prone() {
        let mut world = World::new();
        let owner = world.spawn(Transform::default()).id();
        let model = world
            .spawn((
                Transform::from_xyz(0.0, 0.22, 0.0)
                    .with_rotation(Quat::from_rotation_x(1.0))
                    .with_scale(Vec3::splat(1.84)),
                ChildOf(owner),
            ))
            .id();
        for (side, x) in [("L", 0.15), ("R", -0.15)] {
            let bones = leg(&mut world, model, x, 0.8);
            name_leg(&mut world, bones, side);
        }
        let (_, legs) = bind(&mut world, model, 0.5).expect("both legs");
        for leg in legs {
            assert!((leg.sole - 0.368).abs() < 1e-5, "bind height: {}", leg.sole);
        }
    }

    #[test]
    fn a_missing_bone_or_a_far_sole_binds_nothing() {
        let mut world = World::new();
        let (model, legs) = rig(&mut world);
        assert!(bind(&mut world, model, 0.5).is_some());

        world.entity_mut(legs[1][1]).remove::<Name>();
        assert!(bind(&mut world, model, 0.5).is_none(), "no shin.R");

        let mut world = World::new();
        let model = world.spawn(Transform::default()).id();
        for (side, x) in [("L", 0.15), ("R", -0.15)] {
            let bones = leg(&mut world, model, x, 1.2);
            name_leg(&mut world, bones, side);
        }
        assert!(bind(&mut world, model, 0.5).is_none(), "feet 0.6 up");

        let mut world = World::new();
        let (model, legs) = rig(&mut world);
        world
            .entity_mut(legs[0][0])
            .insert(Transform::from_xyz(f32::NAN, 0.8, 0.0));
        assert!(bind(&mut world, model, 0.5).is_none(), "a NaN transform");
    }

    #[test]
    fn binding_reads_exact_names_and_keeps_the_last_of_twins() {
        let mut world = World::new();
        let (model, legs) = rig(&mut world);
        let (hips, bound) = bind(&mut world, model, 0.5).expect("both legs");
        assert_eq!(hips, None, "no hips bone");
        assert_eq!(bound[0].foot, legs[0][2]);
        assert_eq!(bound[1].thigh, legs[1][0]);
        assert!((bound[0].sole - 0.2).abs() < 1e-5);

        // Names that only look like a role's are skipped.
        for name in ["thigh.L.001", "Thigh.L", "thigh.L ", "thigh"] {
            world.spawn((Name::new(name), Transform::default(), ChildOf(model)));
        }
        let hips = world
            .spawn((Name::new("hips"), Transform::default(), ChildOf(model)))
            .id();
        let (found, same) = bind(&mut world, model, 0.5).expect("both legs");
        assert_eq!(found, Some(hips));
        assert_eq!(same, bound);

        // A second "foot.L" below the first, lower by 5 cm, is the one bound.
        let twin = world
            .spawn((
                Name::new("foot.L"),
                Transform::from_xyz(0.0, -0.05, 0.0),
                ChildOf(legs[0][2]),
            ))
            .id();
        let (_, last) = bind(&mut world, model, 0.5).expect("both legs");
        assert_eq!(last[0].foot, twin);
        assert!((last[0].sole - 0.15).abs() < 1e-5);
        assert_eq!(last[1], bound[1]);
    }
}
