use super::{fixture::physics_app, rig::global};
use crate::{
    JointLimit, Push, Ragdoll, RagdollBody, RagdollRules, ResponseRules, RestRules, RestWindow,
};
use avian3d::prelude::*;
use bevy::prelude::*;
use std::f32::consts::FRAC_PI_2;

fn compact(world: &mut World, scale: f32) -> Ragdoll {
    let root = world
        .spawn((Name::new("Root"), Transform::from_scale(Vec3::splat(scale))))
        .id();
    let body = RagdollBody::compact_humanoid();
    let mut joints = vec![root];
    for (name, (parent, x, y)) in body.bones.iter().zip([
        (0, 0.0, 0.98),
        (1, 0.0, 0.16),
        (2, 0.0, 0.42),
        (2, 0.25, 0.29),
        (4, 0.0, -0.30),
        (5, 0.0, -0.27),
        (2, -0.25, 0.29),
        (7, 0.0, -0.30),
        (8, 0.0, -0.27),
        (1, 0.11, 0.0),
        (10, 0.0, -0.45),
        (11, 0.0, -0.45),
        (1, -0.11, 0.0),
        (13, 0.0, -0.45),
        (14, 0.0, -0.45),
    ]) {
        joints.push(
            world
                .spawn((
                    Name::new(name.clone()),
                    Transform::from_xyz(x, y, 0.0),
                    ChildOf(joints[parent]),
                ))
                .id(),
        );
    }
    Ragdoll::resolve_scaled(world, root, body, RagdollRules::default(), scale).unwrap()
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

#[test]
fn a_moving_body_falls_down_treads_and_stays_supported() {
    for scale in [1.0, 3.0] {
        let mut app = physics_app();
        let world = app.world_mut();
        let gravity = 9.81 * scale;
        world.insert_resource(Gravity(Vec3::NEG_Y * gravity));
        for (z, top, depth) in [
            (0.0, 0.51, 0.36),
            (0.36, 0.34, 0.36),
            (0.72, 0.17, 0.36),
            (0.0, 0.0, 30.0),
        ] {
            world.spawn((
                RigidBody::Static,
                Collider::cuboid(12.0 * scale, 0.2 * scale, depth * scale),
                Transform::from_xyz(0.0, (top - 0.1) * scale, z * scale),
            ));
        }
        let mut rig = compact(world, scale);
        world.get_mut::<Transform>(rig.root).unwrap().translation.y = 0.52 * scale;
        let idle = rig.current_pose(world).unwrap();
        let old = positions(&rig, world);
        rig.activate(
            world,
            Vec3::Z * scale * 2.0,
            Vec3::X,
            Vec3::ZERO,
            Vec3::ZERO,
        );
        rig.write_pose(world, 0.0);
        check_frame(&rig, world, old);
        let initial = energy(&rig, world, gravity);
        let mut rest = RestWindow::new(RestRules::default().scaled(scale).unwrap());
        let mut held = None;
        for tick in 0..1200 {
            app.update();
            let world = app.world_mut();
            rig.sample(world);
            rig.measure_floor(|p| {
                let z = p.y / scale;
                if (-0.18..0.18).contains(&z) {
                    0.51 * scale
                } else if (0.18..0.54).contains(&z) {
                    0.34 * scale
                } else if (0.54..0.90).contains(&z) {
                    0.17 * scale
                } else {
                    0.0
                }
            });
            check_limits(&rig);
            assert!(energy(&rig, world, gravity) <= initial + 0.01);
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
        let end = rig.hips(app.world()).unwrap().translation / scale;
        assert!(end.z > 0.9 && end.y < 0.51, "{end:?}");
        assert!(held.is_some() && rest.elapsed() >= 0.6);
        assert!(rig.metrics().max_floor_penetration / scale < 0.01);
        assert!(rig.metrics().max_joint_gap / scale < 0.02);
    }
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
            let mut sample = 0;
            for _ in 0..900 {
                let old = positions(&rig, world);
                let reached = rise
                    .sample(&rig, world, sample as f32 / 60.0, |_, _| 0.0)
                    .unwrap();
                check_frame(&rig, world, old);
                if reached {
                    if sample == 60 {
                        break;
                    }
                    sample += 1;
                }
            }
            assert_eq!(rig.current_pose(world).unwrap(), idle);
        }
    }
}
