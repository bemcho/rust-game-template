use super::{
    fixture::physics_app,
    rig::{global, named_descendant},
};
use crate::{
    Envelope, JointLimit, PartShape, Push, Ragdoll, RagdollBody, RagdollRules, ResponseError,
    ResponseRules, RestRules, RestWindow, Rise, RiseStep,
};
use avian3d::prelude::*;
use bevy::prelude::*;
use std::f32::consts::FRAC_PI_2;

/// The joints of a scanned figure standing on the plane through its root, each hung from
/// the joint named before it.
const FIGURE: [(&str, &str, [f32; 3]); 16] = [
    ("", "Root", [0.0; 3]),
    ("Root", "Hips", [0.0, 0.86652, 0.0]),
    ("Hips", "Spine", [0.0, 0.13224, 0.0]),
    ("Spine", "Head", [0.0, 0.47502, 0.0]),
    ("Spine", "Arm.L", [0.17922, 0.39672, 0.0]),
    ("Arm.L", "Forearm.L", [0.08287, -0.2958, -0.00696]),
    ("Forearm.L", "Hand.L", [0.08927, -0.23838, 0.04542]),
    ("Spine", "Arm.R", [-0.17922, 0.39672, 0.0]),
    ("Arm.R", "Forearm.R", [-0.06684, -0.2958, -0.0095]),
    ("Forearm.R", "Hand.R", [-0.10287, -0.23838, 0.05142]),
    ("Hips", "Thigh.L", [0.11818, 0.0, -0.01878]),
    ("Thigh.L", "Shin.L", [0.02086, -0.38802, 0.0]),
    ("Shin.L", "Foot.L", [0.0, -0.38802, 0.0]),
    ("Hips", "Thigh.R", [-0.14079, 0.0, -0.0075]),
    ("Thigh.R", "Shin.R", [-0.02484, -0.38802, 0.0]),
    ("Shin.R", "Foot.R", [0.0, -0.38802, 0.0]),
];

fn figure(world: &mut World, scale: f32) -> Entity {
    let character = world.spawn(Transform::from_scale(Vec3::splat(scale))).id();
    for (parent, name, at) in FIGURE {
        let parent = named_descendant(world, character, parent).unwrap_or(character);
        world.spawn((
            Name::new(name),
            Transform::from_translation(Vec3::from_array(at)),
            ChildOf(parent),
        ));
    }
    character
}

pub(super) fn compact(world: &mut World, scale: f32) -> Ragdoll {
    let character = figure(world, scale);
    ragdoll_of(world, character, scale)
}

/// A figure whose arms hang straight, so that no arm reaches far beyond its trunk.
fn narrow(world: &mut World, scale: f32) -> Ragdoll {
    let character = figure(world, scale);
    for name in ["Forearm.L", "Hand.L", "Forearm.R", "Hand.R"] {
        let joint = named_descendant(world, character, name).unwrap();
        world.get_mut::<Transform>(joint).unwrap().translation.x = 0.0;
    }
    ragdoll_of(world, character, scale)
}

fn ragdoll_of(world: &mut World, character: Entity, scale: f32) -> Ragdoll {
    let body = RagdollBody::compact_humanoid();
    Ragdoll::resolve_scaled(world, character, body, RagdollRules::default(), scale).unwrap()
}

fn solid(world: &mut World, scale: f32, size: Vec3, center: Vec3) {
    let size = size * scale;
    world.spawn((
        RigidBody::Static,
        Collider::cuboid(size.x, size.y, size.z),
        Transform::from_translation(center * scale),
    ));
}

fn positions(rig: &Ragdoll, world: &World) -> Vec<Vec3> {
    rig.bind
        .iter()
        .map(|(e, _)| global(world, *e).unwrap().translation())
        .collect()
}

fn check_frame(rig: &Ragdoll, world: &World, old: Vec<Vec3>) {
    for (i, (a, b)) in positions(rig, world).into_iter().zip(old).enumerate() {
        let travel = a.distance(b) / rig.units_per_metre;
        assert!(travel <= 0.03001, "joint {i} moved {travel} m");
    }
}

#[test]
fn one_arm_deflects_and_recovers_while_the_legs_keep_the_clip() {
    for scale in [1.0, 3.0] {
        let mut app = physics_app();
        let world = app.world_mut();
        let mut rig = compact(world, scale);
        let idle = rig.bind_pose();
        let contact = Vec3::new(0.25, 1.28, 0.0) * scale;
        assert_eq!(
            rig.push(world, contact, Vec3::X * scale, ResponseRules::default()),
            Ok(Push::Catch)
        );
        assert_eq!(
            rig.push(world, contact, Vec3::X * scale, ResponseRules::default()),
            Err(ResponseError::AlreadyActive)
        );
        let mut travel = Vec3::ZERO;
        let mut peak = 0.0_f32;
        for _ in 0..120 {
            app.update();
            let world = app.world_mut();
            // The struck arm has no animation track this frame.
            for &(e, t) in &idle {
                if e != idle[3].0 {
                    *world.get_mut::<Transform>(e).unwrap() = t;
                }
            }
            let step = rig.advance_catch(world, 1.0 / 120.0).unwrap();
            travel += step.displacement;
            let posed = rig.current_pose(world).unwrap();
            assert_eq!(posed[9..], idle[9..]);
            // Brace is symmetric. Only the struck upper arm also deflects sideways.
            peak = peak.max(posed[3].1.rotation.angle_between(posed[6].1.rotation));
            if step.finished {
                break;
            }
        }
        let world = app.world_mut();
        assert!(peak > 0.01);
        assert!(travel.x / scale > 0.1 && travel.x / scale < 0.3);
        assert!(rig.catch.is_none());
        assert_eq!(rig.current_pose(world).unwrap(), idle);
        assert_eq!(
            rig.push(
                world,
                contact,
                Vec3::X * scale * 3.0,
                ResponseRules::default()
            ),
            Ok(Push::Fall)
        );
    }
}

#[test]
fn the_character_itself_is_no_bone_of_its_body() {
    let mut world = World::new();
    let character = figure(&mut world, 1.0);
    let joint = named_descendant(&world, character, "Root").unwrap();
    let refused = Ragdoll::resolve_scaled(
        &world,
        joint,
        RagdollBody::compact_humanoid(),
        RagdollRules::default(),
        1.0,
    );
    assert_eq!(refused.err(), Some(ResponseError::MissingBone));
}

/// Resolves the figure after `change` to its joints.
fn resolve_changed(
    change: impl FnOnce(&mut World, &dyn Fn(&World, &str) -> Entity),
) -> Result<Ragdoll, ResponseError> {
    let mut world = World::new();
    let character = figure(&mut world, 1.0);
    let joint = |world: &World, name: &str| named_descendant(world, character, name).unwrap();
    change(&mut world, &joint);
    let body = RagdollBody::compact_humanoid();
    Ragdoll::resolve_scaled(&world, character, body, RagdollRules::default(), 1.0)
}

#[test]
fn a_twist_bone_above_the_foot_leaves_the_shin_fitted() {
    let plain = resolve_changed(|_, _| {}).unwrap();
    let twisted = resolve_changed(|world, joint| {
        let [shin, foot] = [joint(world, "Shin.L"), joint(world, "Foot.L")];
        let twist = world.spawn((Transform::IDENTITY, ChildOf(shin))).id();
        world.entity_mut(foot).insert(ChildOf(twist));
    })
    .unwrap();
    assert_eq!(twisted.body.parts, plain.body.parts);
}

#[test]
fn a_foot_that_hangs_from_no_leg_is_refused() {
    let refused = resolve_changed(|world, joint| {
        let [hips, foot] = [joint(world, "Hips"), joint(world, "Foot.L")];
        world.entity_mut(foot).insert(ChildOf(hips));
    });
    assert_eq!(refused.err(), Some(ResponseError::UnfittedFoot));
}

#[test]
fn a_root_above_the_feet_is_refused() {
    // As under a character entity at the middle of its capsule.
    let refused = resolve_changed(|world, joint| {
        let root = joint(world, "Root");
        world.get_mut::<Transform>(root).unwrap().translation.y = -0.9;
    });
    assert_eq!(refused.err(), Some(ResponseError::FootBelowRoot));
}

#[test]
fn a_standing_figure_becomes_physical_on_the_ground_without_a_kick() {
    for scale in [1.0, 3.0] {
        let mut app = physics_app();
        let world = app.world_mut();
        solid(world, scale, Vec3::new(9.0, 0.2, 9.0), Vec3::NEG_Y * 0.1);
        let mut rig = compact(world, scale);
        rig.activate(world, Vec3::ZERO, Vec3::ZERO, Vec3::ZERO, Vec3::ZERO);
        rig.measure_floor(|_| 0.0);
        let inside = rig.metrics().max_floor_penetration / scale;
        assert!(inside < 0.001, "{inside} m under the ground");
        for _ in 0..5 {
            app.update();
            for part in rig.bodies() {
                let speed = app.world().get::<LinearVelocity>(part).unwrap().length() / scale;
                assert!(speed < 0.05, "kicked to {speed} m/s");
            }
        }
    }
}

#[test]
fn a_second_push_strikes_the_same_body_awake_or_asleep() {
    for scale in [1.0, 3.0] {
        let mut app = physics_app();
        let world = app.world_mut();
        let mut rig = compact(world, scale);
        rig.activate(world, Vec3::ZERO, Vec3::ZERO, Vec3::ZERO, Vec3::ZERO);
        app.update();
        let parts: Vec<Entity> = rig.bodies().collect();
        for asleep in [false, true] {
            let world = app.world_mut();
            if asleep {
                world.entity_mut(parts[0]).insert(Sleeping);
                assert!(parts.iter().all(|&e| world.get::<Sleeping>(e).is_some()));
            }
            rig.sample(world);
            let velocities = |world: &World| -> Vec<Vec3> {
                let velocity = |&e: &Entity| world.get::<LinearVelocity>(e).unwrap().0;
                parts.iter().map(velocity).collect()
            };
            let places = |world: &World| -> Vec<Vec3> {
                let place = |&e: &Entity| world.get::<Position>(e).unwrap().0;
                parts.iter().map(place).collect()
            };
            let (before, pose) = (velocities(world), places(world));
            let contact = Vec3::new(0.0, 1.2, 0.1) * scale;
            assert_eq!(
                rig.push(world, contact, Vec3::X * scale, ResponseRules::default()),
                Ok(Push::Struck)
            );
            let gained = velocities(world)
                .iter()
                .zip(&before)
                .map(|(after, before)| after.distance(*before) / scale)
                .fold(0.0, f32::max);
            assert!((0.5..=7.001).contains(&gained), "{gained} m/s gained");
            assert_eq!(places(world), pose);
            assert!(rig.bodies().eq(parts.iter().copied()));
            assert!(parts.iter().all(|&e| world.get::<Sleeping>(e).is_none()));
            app.update();
            assert_ne!(places(app.world()), pose);
        }
    }
}

#[test]
fn the_sleep_speed_stays_the_rules_under_a_games_length_unit() {
    let mut app = physics_app();
    let world = app.world_mut();
    world.insert_resource(PhysicsLengthUnit(3.0));
    let mut rig = compact(world, 3.0);
    // 0.3 m/s: faster than a part may sleep at, slower than three times that.
    rig.activate(world, Vec3::X * 0.9, Vec3::ZERO, Vec3::ZERO, Vec3::ZERO);
    for _ in 0..120 {
        app.update();
    }
    let asleep = |part| app.world().get::<Sleeping>(part).is_some();
    assert!(!rig.bodies().any(asleep));
}

fn energy(rig: &Ragdoll, world: &World, gravity: f32) -> f32 {
    rig.bodies()
        .map(|e| {
            let collider = world.get::<Collider>(e).unwrap();
            let props = collider.mass_properties(rig.rules.density);
            let v = world.get::<LinearVelocity>(e).unwrap().0;
            let frame = world.get::<Rotation>(e).unwrap().0 * props.local_inertial_frame;
            let w = frame.inverse() * world.get::<AngularVelocity>(e).unwrap().0;
            let height = world.get::<Position>(e).unwrap().0.y;
            let inertia = props.principal_angular_inertia * rig.rules.inertia_scale;
            collider.mass(rig.rules.density) * (0.5 * v.length_squared() + gravity * height)
                + 0.5 * w.dot(inertia * w)
        })
        .sum::<f32>()
        / rig.units_per_metre.powi(2)
}

#[test]
fn free_coasting_dissipates_energy_each_tick() {
    for scale in [1.0, 3.0] {
        let mut app = physics_app();
        let world = app.world_mut();
        let mut rig = compact(world, scale);
        rig.activate(world, Vec3::Z * scale, Vec3::ZERO, Vec3::ZERO, Vec3::ZERO);
        let mut previous = energy(&rig, world, 0.0);
        let initial = previous;
        for _ in 0..120 {
            app.update();
            let next = energy(&rig, app.world(), 0.0);
            assert!(
                next <= previous + 1e-4,
                "energy rose from {previous} to {next}"
            );
            previous = next;
        }
        assert!(previous < initial * 0.6);
    }
}

fn check_limits(rig: &Ragdoll) {
    for (part, body) in rig.body.parts.iter().zip(&rig.bodies).skip(1) {
        let parent = &rig.bodies[part.parent.unwrap()];
        let relative = parent.current.rotation.inverse() * body.current.rotation;
        // The compact rig has coincident bind axes. Allow XPBD angular solver error.
        let tolerance = 0.10;
        match part.limit {
            JointLimit::Hinge { min, max } => {
                let angle = relative.to_scaled_axis();
                assert!(
                    (min - tolerance..=max + tolerance).contains(&angle.x),
                    "{angle:?}"
                );
                assert!(angle.yz().length() < tolerance);
            }
            JointLimit::Ball { swing, twist } => {
                let arc = Vec3::Y.angle_between(relative * Vec3::Y);
                let roll = 2.0 * relative.y.abs().atan2(relative.w.abs());
                assert!(
                    arc <= swing + tolerance && roll <= twist + tolerance,
                    "{arc} {roll}"
                );
            }
        }
    }
}

/// The weight of the whole body, in newtons.
fn weight(rig: &Ragdoll, world: &World) -> f32 {
    let mass = |part| world.get::<Collider>(part).unwrap().mass(rig.rules.density);
    9.81 * rig.bodies().map(mass).sum::<f32>()
}

/// How deep a part was in something solid as the last tick began, in metres.
fn contact_depth(rig: &Ragdoll, world: &World, part: Entity) -> f32 {
    world
        .resource::<ContactGraph>()
        .contact_pairs_with(part)
        .flat_map(|pair| &pair.manifolds)
        .flat_map(|manifold| &manifold.points)
        .map(|point| point.penetration / rig.units_per_metre)
        .fold(0.0, f32::max)
}

/// Treads 0.36 m deep and 0.17 m high, down to the floor.
const TREADS: [(f32, f32); 3] = [(0.0, 0.51), (0.36, 0.34), (0.72, 0.17)];

fn treads(world: &mut World, scale: f32) {
    solid(world, scale, Vec3::new(12.0, 0.2, 30.0), Vec3::NEG_Y * 0.1);
    for (middle, top) in TREADS {
        let center = Vec3::new(0.0, top - 0.1, middle);
        solid(world, scale, Vec3::new(12.0, 0.2, 0.36), center);
    }
}

#[test]
fn a_moving_body_falls_down_treads_and_stays_supported() {
    // Just over the top tread, and with the soles 1 cm inside it.
    for (start, scale) in [(0.52, 1.0), (0.52, 3.0), (0.50, 1.0), (0.50, 3.0)] {
        let dips = fall_down_treads(scale, start);
        assert!(
            brief_and_shallow(&dips),
            "start {start}, scale {scale}: {dips:#?}"
        );
    }
}

/// A hard landing at 5 m/s presses a part into the stone for a few ticks: 17.6 mm of a
/// forearm and 39.6 mm of the pelvis were measured, for at most 9 ticks of 120 a second.
/// The bounds are 5 cm and a tenth of a second.
fn brief_and_shallow(dips: &[Dip]) -> bool {
    let lasting = dips.iter().any(|first| {
        (0..=12).all(|later| {
            dips.iter()
                .any(|dip| dip.part == first.part && dip.tick == first.tick + later)
        })
    });
    !lasting && dips.iter().all(|dip| dip.depth < 0.05)
}

/// A tick in which a part was more than 5 mm inside something solid.
#[derive(Debug)]
struct Dip {
    tick: i32,
    part: usize,
    depth: f32,
}

fn dips(rig: &Ragdoll, world: &World, tick: i32) -> Vec<Dip> {
    rig.bodies()
        .enumerate()
        .map(|(part, body)| Dip {
            tick,
            part,
            depth: contact_depth(rig, world, body),
        })
        .filter(|dip| dip.depth > 0.005)
        .collect()
}

fn fall_down_treads(scale: f32, start: f32) -> Vec<Dip> {
    let mut app = physics_app();
    let world = app.world_mut();
    let gravity = 9.81 * scale;
    world.insert_resource(Gravity(Vec3::NEG_Y * gravity));
    treads(world, scale);
    let mut rig = compact(world, scale);
    world.get_mut::<Transform>(rig.root).unwrap().translation.y = start * scale;
    let idle = rig.current_pose(world).unwrap();
    let old = positions(&rig, world);
    rig.activate(
        world,
        Vec3::Z * scale * 2.0,
        Vec3::X,
        Vec3::new(0.0, start + 1.2, -0.1) * scale,
        Vec3::new(0.3, 0.0, 0.5) * scale,
    );
    rig.write_pose(world, 0.0);
    check_frame(&rig, world, old);
    let weight = weight(&rig, world);
    let mut last_energy = energy(&rig, world, gravity);
    let mut rest = RestWindow::new(RestRules::default().scaled(scale).unwrap());
    let mut held = None;
    let mut deep = Vec::new();
    let mut risen = 0.0;
    for tick in 0..1200 {
        app.update();
        let world = app.world_mut();
        rig.sample(world);
        check_limits(&rig);
        // Lifting the body out of what it was in is work, and so are the solver's
        // corrections of the joints, under 2 mm a tick. No speed may come of either.
        let contact = rig
            .bodies()
            .map(|part| contact_depth(&rig, world, part))
            .fold(0.0, f32::max);
        deep.extend(dips(&rig, world, tick));
        let lift = contact + 0.002;
        let now = energy(&rig, world, gravity);
        assert!(
            now <= last_energy + weight * lift,
            "tick {tick}: from {last_energy} J to {now} J, {lift} m lifted"
        );
        risen += (now - last_energy).max(0.0);
        last_energy = now;
        let old = positions(&rig, world);
        rest.observe(&rig, world, 1.0 / 120.0);
        if rest
            .write_pose(&rig, world, 1.0, &ResponseRules::default())
            .unwrap()
        {
            let pose = positions(&rig, world);
            assert_eq!(&pose, held.get_or_insert_with(|| pose.clone()));
        } else {
            held = None;
        }
        if tick == 0 {
            rig.limit_handover(world, &idle, &ResponseRules::default())
                .unwrap();
            check_frame(&rig, world, old);
        }
        if rest.elapsed() >= 0.6 {
            break;
        }
    }
    // Each tick's allowance alone would add up to metres: all the rises together may lift
    // the body by 20 cm.
    let lifted = risen / weight;
    assert!(lifted < 0.2, "rises of energy worth a lift of {lifted} m");
    let end = rig.hips(app.world()).unwrap().translation / scale;
    assert!(end.z > 0.9 && end.y < 0.51, "{end:?}");
    assert!(held.is_some() && rest.elapsed() >= 0.6);
    assert!(rig.metrics().max_joint_gap / scale < 0.02);
    assert!(
        dips(&rig, app.world(), 0).is_empty(),
        "the body lies in a tread"
    );
    deep
}

/// Rises on level ground, a sixtieth of the rise at a time. Nothing may block it.
fn rise_to_idle(
    rise: &Rise,
    rig: &Ragdoll,
    world: &mut World,
    clear: impl Fn(&World, &Envelope) -> bool,
) {
    let mut sample = 0;
    for _ in 0..900 {
        let old = positions(rig, world);
        let step = rise
            .sample(rig, world, sample as f32 / 60.0, |_, _| 0.0, &clear)
            .unwrap();
        check_frame(rig, world, old);
        assert_ne!(step, RiseStep::Blocked, "at sample {sample}");
        if step == RiseStep::Reached {
            if sample == 60 {
                return;
            }
            sample += 1;
        }
    }
    panic!("the rise did not end");
}

#[test]
fn back_belly_and_both_sides_reach_idle_with_bounded_joint_travel() {
    for scale in [1.0, 3.0] {
        for basis in [
            Quat::from_rotation_x(FRAC_PI_2),
            Quat::from_rotation_x(-FRAC_PI_2),
            Quat::from_rotation_z(FRAC_PI_2),
            Quat::from_rotation_z(-FRAC_PI_2),
        ] {
            let mut app = physics_app();
            let world = app.world_mut();
            let mut rig = compact(world, scale);
            let idle = rig.bind_pose();
            let mut hip = world.get_mut::<Transform>(idle[0].0).unwrap();
            hip.translation.y = 0.16;
            hip.rotation = basis;
            rig.activate(world, Vec3::ZERO, Vec3::ZERO, Vec3::ZERO, Vec3::ZERO);
            app.update();
            let world = app.world_mut();
            rig.sample(world);
            rig.write_pose(world, 1.0);
            let rise = rig
                .begin_rise(world, basis, idle.clone(), ResponseRules::default())
                .unwrap();
            rig.teardown(world);
            rise_to_idle(&rise, &rig, world, |_, _| true);
            assert_eq!(rig.current_pose(world).unwrap(), idle);
        }
    }
}

/// Lays the figure on its back.
pub(super) fn lie_down(rig: &Ragdoll, world: &mut World) -> Quat {
    let basis = Quat::from_rotation_x(-FRAC_PI_2);
    let mut hip = world.get_mut::<Transform>(rig.bind[0].0).unwrap();
    hip.translation.y = 0.16;
    hip.rotation = basis;
    basis
}

#[test]
fn the_root_a_walk_moved_is_back_at_the_idle_after_the_rise() {
    for scale in [1.0, 3.0] {
        let mut world = World::new();
        let rig = compact(&mut world, scale);
        let idle = rig.bind_pose();
        let root = named_descendant(&world, rig.root, "Root").unwrap();
        // The furthest the walk of the figure has it from the idle.
        world.get_mut::<Transform>(root).unwrap().translation = Vec3::new(0.0204, -0.0661, -0.0262);
        let basis = lie_down(&rig, &mut world);
        let rise = rig
            .begin_rise(&world, basis, idle, ResponseRules::default())
            .unwrap();
        rise_to_idle(&rise, &rig, &mut world, |_, _| true);
        // The idle clip has the pose again, the joint above the hips included.
        let old = positions(&rig, &world);
        *world.get_mut::<Transform>(root).unwrap() = Transform::IDENTITY;
        check_frame(&rig, &world, old);
    }
}

/// The gap between a bar of the body and a beam along x through `beam`, in y and z.
fn gap(bar: &Envelope, beam: Vec2) -> f32 {
    let [from, to] = [bar.from, bar.to].map(|end| end.yz() - beam);
    let along = to - from;
    let nearest = (-from.dot(along) / along.length_squared().max(1e-12)).clamp(0.0, 1.0);
    (from + along * nearest).length() - bar.radius
}

#[test]
fn a_beam_over_a_shin_blocks_the_rise_and_leaves_the_last_clear_pose() {
    for scale in [1.0, 3.0] {
        let mut world = World::new();
        let rig = compact(&mut world, scale);
        let basis = lie_down(&rig, &mut world);
        let rise = rig
            .begin_rise(&world, basis, rig.bind_pose(), ResponseRules::default())
            .unwrap();
        // It passes between the three spheres `recovery_clearance` has for a shin.
        let beam = Vec2::new(0.279, 0.497) * scale;
        let clear = |_: &World, bar: &Envelope| gap(bar, beam) > 0.002 * scale;
        let in_the_clear = |world: &World| {
            let body = rig.recovery_envelope(world);
            body.iter().all(|bar| clear(world, bar))
        };
        assert!(in_the_clear(&world));
        let mut approached = 0;
        loop {
            let before = rig.current_pose(&world).unwrap();
            // One far fraction, so every picture on the way there is a limited one.
            let step = rise
                .sample(&rig, &mut world, 0.3, |_, _| 0.0, clear)
                .unwrap();
            assert!(in_the_clear(&world));
            if step == RiseStep::Blocked {
                assert_eq!(rig.current_pose(&world).unwrap(), before);
                break;
            }
            assert_eq!(step, RiseStep::Approaching);
            approached += 1;
        }
        assert!(approached > 2, "{approached} pictures");
    }
}

#[test]
fn a_body_resting_beside_a_wall_gets_up() {
    for scale in [1.0, 3.0] {
        let mut world = World::new();
        let rig = narrow(&mut world, scale);
        let basis = lie_down(&rig, &mut world);
        let rise = rig
            .begin_rise(&world, basis, rig.bind_pose(), ResponseRules::default())
            .unwrap();
        // 2 cm beside the upper arm, the widest the body is on this side.
        let wall = (0.17922 + 0.06 + 0.02) * scale;
        let clear = |_: &World, bar: &Envelope| bar.from.x.max(bar.to.x) + bar.radius < wall;
        rise_to_idle(&rise, &rig, &mut world, clear);
    }
}

#[test]
fn the_envelope_covers_every_corner_of_a_box_part() {
    let mut world = World::new();
    let rig = compact(&mut world, 3.0);
    let envelope = rig.recovery_envelope(&world);
    for part in &rig.body.parts {
        let PartShape::Box { size } = part.shape else {
            continue;
        };
        let pose = global(&world, rig.bind[part.bone].0)
            .unwrap()
            .compute_transform();
        for corner in 0..8 {
            let side = |bit: usize| if corner & bit == 0 { -0.5 } else { 0.5 };
            let local = Vec3::from_array(part.center)
                + Vec3::from_array(size) * Vec3::new(side(1), side(2), side(4));
            let point = pose.transform_point(local);
            let covered = envelope.iter().any(|bar| {
                let along = bar.to - bar.from;
                let share = (point - bar.from).dot(along) / along.length_squared().max(1e-12);
                point.distance(bar.from + along * share.clamp(0.0, 1.0)) <= bar.radius + 1e-4
            });
            assert!(covered, "corner {corner} of part on bone {}", part.bone);
        }
    }
}
