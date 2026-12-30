use super::{fixture::physics_app, response_tests::compact};
use crate::{MotionRules, Ragdoll};
use avian3d::prelude::*;
use bevy::prelude::*;

fn velocities(rig: &Ragdoll, world: &World) -> Vec<(Vec3, Vec3)> {
    rig.bodies()
        .map(|e| {
            (
                world.get::<LinearVelocity>(e).unwrap().0,
                world.get::<AngularVelocity>(e).unwrap().0,
            )
        })
        .collect()
}

fn activate(rig: &mut Ragdoll, world: &mut World) {
    rig.activate(world, Vec3::Z, Vec3::ZERO, Vec3::ZERO, Vec3::ZERO);
}

#[test]
fn moving_one_forearm_preserves_momentum_with_custom_masses_and_a_hit() {
    let mut app = physics_app();
    let world = app.world_mut();
    let mut rig = compact(world, 1.0);
    let mut previous = rig.bind_pose();
    previous[4].1.translation.x -= 0.05;
    let contact = Vec3::new(0.0, 1.3, 0.05);
    rig.activate(world, Vec3::Z, Vec3::Y, contact, Vec3::X);
    let before = velocities(&rig, world);
    let mut masses = vec![1.0; before.len()];
    masses[4] = 4.0;
    let drift = Vec3::X * (2.0 * masses[4] / masses.iter().sum::<f32>());
    assert!(rig.inherit_motion(world, &previous, 0.025, default(), Some(&masses)));
    let after = velocities(&rig, world);
    let mut extra = Vec3::ZERO;
    for (i, (&(v, spin), &(base, turn))) in after.iter().zip(&before).enumerate() {
        let swing = if i == 4 { 2.0 * Vec3::X } else { Vec3::ZERO };
        assert!((v - base).distance(swing - drift) < 1e-5, "part {i}");
        assert_eq!(spin, turn);
        extra += (v - base) * masses[i];
    }
    assert!(extra.length() < 1e-5, "{extra:?}");
    assert!(!rig.inherit_motion(world, &previous, 0.025, default(), Some(&masses)));
    assert_eq!(velocities(&rig, world), after);
}

#[test]
fn actor_rotation_scale_and_part_centres_use_the_local_skeleton() {
    for scale in [1.0, 3.0] {
        let mut app = physics_app();
        let world = app.world_mut();
        let mut rig = compact(world, scale);
        let mut previous = rig.bind_pose();
        let yaw = Quat::from_rotation_y(1.2);
        // A far-away root would erase a small swing if centres were subtracted in world space.
        let mut root = world.get_mut::<Transform>(rig.root).unwrap();
        root.translation = Vec3::splat(1e6);
        root.rotation = yaw;
        let old = Quat::from_rotation_x(-0.09);
        previous[3].1.rotation = old;
        activate(&mut rig, world);
        assert!(rig.inherit_motion(world, &previous, 0.03, default(), None));
        let parts = velocities(&rig, world);
        // Forearm follows the moving upper arm, including the offset to its own centre.
        let offset = previous[4].1.translation + Vec3::from_array(rig.body.parts[4].center);
        let expected = yaw * ((offset - old * offset) * scale / 0.03);
        assert!((parts[4].0 - parts[0].0).distance(expected) < 3e-5);
        assert!(parts[4].1.distance(yaw * Vec3::X * 3.0) < 1e-5);
        assert!(parts[3].1.distance(parts[4].1) < 1e-5);
        assert_eq!(parts[0].1, Vec3::ZERO);
    }
}

#[test]
fn swing_and_spin_are_bounded_before_drift_in_world_units() {
    for scale in [1.0, 4.0] {
        for dt in [0.001, 0.1] {
            let mut app = physics_app();
            let world = app.world_mut();
            let mut rig = compact(world, scale);
            let mut previous = rig.bind_pose();
            previous[4].1.translation.x += 3.0;
            previous[4].1.rotation = Quat::from_rotation_x(2.0);
            activate(&mut rig, world);
            let rules = MotionRules {
                max_speed: 2.0,
                max_spin: 5.0,
                ..default()
            };
            assert!(rig.inherit_motion(world, &previous, dt, rules, None));
            let parts = velocities(&rig, world);
            assert!(((parts[4].0 - parts[0].0).length() - scale * 2.0).abs() < 1e-5);
            assert!(parts[4].1.distance(-Vec3::X * 5.0) < 1e-5);
        }
    }
}

#[test]
fn equivalent_quaternion_signs_give_the_same_short_turn() {
    for sign in [1.0, -1.0] {
        let mut app = physics_app();
        let world = app.world_mut();
        let mut rig = compact(world, 1.0);
        let mut previous = rig.bind_pose();
        previous[4].1.rotation = Quat::from_rotation_z(-0.02) * sign;
        activate(&mut rig, world);
        assert!(rig.inherit_motion(world, &previous, 0.01, default(), None));
        let parts = velocities(&rig, world);
        assert!(parts[4].1.distance(Vec3::Z * 2.0) < 1e-5, "{:?}", parts[4]);
    }
}

#[test]
fn drift_uses_the_masses_at_activation_before_the_first_solver_step() {
    let mut app = physics_app();
    let world = app.world_mut();
    let mut rig = compact(world, 1.0);
    let mut previous = rig.bind_pose();
    previous[4].1.translation.z += 0.03;
    activate(&mut rig, world);
    let entities: Vec<_> = rig.bodies().collect();
    world
        .entity_mut(entities[4])
        .insert(ColliderDensity(2500.0));
    world.entity_mut(entities[1]).insert(Mass(12.0));
    assert!(rig.inherit_motion(world, &previous, 0.02, default(), None));
    let parts = velocities(&rig, world);
    let mut extra = Vec3::ZERO;
    for (i, &e) in entities.iter().enumerate() {
        let mass = match i {
            1 => 12.0,
            4 => world.get::<Collider>(e).unwrap().mass(2500.0),
            _ => world.get::<Collider>(e).unwrap().mass(rig.rules().density),
        };
        extra += (parts[i].0 - Vec3::Z) * mass;
    }
    assert!(parts[4].0.z < 0.0);
    assert!(extra.length() < 1e-4, "{extra:?}");
}

#[test]
fn bad_history_or_mass_never_partly_updates_a_body() {
    let mut app = physics_app();
    let world = app.world_mut();
    let mut rig = compact(world, 1.0);
    let mut previous = rig.bind_pose();
    previous[4].1.rotation = Quat::from_rotation_x(0.4);
    activate(&mut rig, world);
    let before = velocities(&rig, world);
    for dt in [0.0, -1.0, 0.0009, 0.1001, f32::NAN, f32::INFINITY] {
        assert!(!rig.inherit_motion(world, &previous, dt, default(), None));
    }
    let mut wrong = previous.clone();
    wrong.swap(0, 1);
    assert!(!rig.inherit_motion(world, &wrong, 0.01, default(), None));
    assert!(!rig.inherit_motion(world, &previous[1..], 0.01, default(), None));
    let mut bad = previous.clone();
    bad.last_mut().unwrap().1.rotation = Quat::NAN;
    assert!(!rig.inherit_motion(world, &bad, 0.01, default(), None));
    let mut stretched = previous.clone();
    stretched[3].1.scale.y = 2.0;
    assert!(!rig.inherit_motion(world, &stretched, 0.01, default(), None));
    let mut masses = vec![1.0; before.len()];
    assert!(!rig.inherit_motion(world, &previous, 0.01, default(), Some(&masses[1..])));
    for mass in [0.0, -1.0, f32::NAN, f32::INFINITY] {
        *masses.last_mut().unwrap() = mass;
        assert!(!rig.inherit_motion(world, &previous, 0.01, default(), Some(&masses)));
    }
    let bad_rules = MotionRules {
        max_spin: f32::NAN,
        ..default()
    };
    assert!(!rig.inherit_motion(world, &previous, 0.01, bad_rules, None));
    let bad_part = rig.bodies().last().unwrap();
    world.entity_mut(bad_part).insert(ColliderDensity(-1.0));
    assert!(!rig.inherit_motion(world, &previous, 0.01, default(), None));
    assert_eq!(velocities(&rig, world), before);
}

#[test]
fn only_a_new_activation_can_take_motion_before_sampling() {
    let mut app = physics_app();
    let world = app.world_mut();
    let mut rig = compact(world, 1.0);
    let mut previous = rig.bind_pose();
    previous[4].1.translation.y -= 0.02;
    assert!(!rig.inherit_motion(world, &previous, 0.02, default(), None));
    activate(&mut rig, world);
    rig.sample(world);
    assert!(!rig.inherit_motion(world, &previous, 0.02, default(), None));
    rig.teardown(world);
    assert!(!rig.inherit_motion(world, &previous, 0.02, default(), None));
    activate(&mut rig, world);
    assert!(rig.inherit_motion(world, &previous, 0.02, default(), None));
    assert!((velocities(&rig, world)[4].0.y - velocities(&rig, world)[0].0.y - 1.0).abs() < 1e-5);
}

#[test]
fn a_named_shoulder_moves_its_descendants_through_a_fixed_model_container() {
    use super::fixture::{humanoid, humanoid_fixture};
    let mut app = physics_app();
    let world = app.world_mut();
    let root = humanoid_fixture(world);
    let yaw = Quat::from_rotation_y(0.75);
    let parent = world
        .spawn(Transform::from_scale(Vec3::splat(2.0)).with_rotation(yaw))
        .id();
    world.entity_mut(root).insert(ChildOf(parent));
    let mut rig = humanoid(world, root).unwrap();
    let mut previous = rig.current_pose(world).unwrap();
    // Shoulder.L has no physical part. The fixture also has a 1.84x model
    // transform that is absent from the bone list.
    previous[5].1.translation.x -= 0.02;
    activate(&mut rig, world);
    assert!(rig.inherit_motion(world, &previous, 0.02, default(), None));
    let parts = velocities(&rig, world);
    for arm in [4, 5] {
        assert!((parts[arm].0 - parts[0].0).distance(yaw * Vec3::X * 3.68) < 1e-4);
    }
    assert_eq!(parts[6].0, parts[0].0);
}

#[test]
fn a_missing_velocity_on_the_last_part_keeps_every_earlier_one_intact() {
    let mut app = physics_app();
    let world = app.world_mut();
    let mut rig = compact(world, 1.0);
    let mut previous = rig.bind_pose();
    previous[3].1.rotation = Quat::from_rotation_x(0.4);
    activate(&mut rig, world);
    let before = velocities(&rig, world);
    let last = rig.bodies().last().unwrap();
    let saved = world.entity_mut(last).take::<AngularVelocity>().unwrap();
    assert!(!rig.inherit_motion(world, &previous, 0.01, default(), None));
    world.entity_mut(last).insert(saved);
    assert_eq!(velocities(&rig, world), before);
}

#[test]
fn a_custom_sample_window_can_accept_slow_updates_with_spin_disabled() {
    let mut app = physics_app();
    let world = app.world_mut();
    let mut rig = compact(world, 1.0);
    let mut previous = rig.bind_pose();
    previous[4].1.rotation = Quat::from_rotation_x(0.4);
    activate(&mut rig, world);
    let rules = MotionRules {
        min_seconds: 0.02,
        max_seconds: 0.25,
        max_spin: 0.0,
        ..default()
    };
    assert!(!rig.inherit_motion(world, &previous, 0.01, rules, None));
    assert!(rig.inherit_motion(world, &previous, 0.20, rules, None));
    let parts = velocities(&rig, world);
    assert_eq!(parts[4].1, Vec3::ZERO);
    assert!(parts[4].0.distance(parts[0].0) > 0.05);
}

#[test]
fn a_stretched_parent_rejects_motion_but_keeps_rigid_activation() {
    let mut app = physics_app();
    let world = app.world_mut();
    let mut rig = compact(world, 1.0);
    let parent = world
        .spawn(Transform::from_scale(Vec3::new(1.0, 1.3, 1.0)))
        .id();
    world.entity_mut(rig.root).insert(ChildOf(parent));
    let mut previous = rig.bind_pose();
    previous[3].1.rotation = Quat::from_rotation_x(0.25);
    activate(&mut rig, world);
    let before = velocities(&rig, world);
    assert!(!rig.inherit_motion(world, &previous, 0.02, default(), None));
    assert_eq!(velocities(&rig, world), before);
}

#[test]
fn a_blocked_rise_can_restart_without_replaying_motion_or_the_hit() {
    use crate::{ResponseRules, RiseStep};
    let mut app = physics_app();
    let world = app.world_mut();
    let mut rig = compact(world, 1.0);
    let basis = super::response_tests::lie_down(&rig, world);
    let mut previous = rig.current_pose(world).unwrap();
    previous[3].1.rotation = Quat::from_rotation_x(0.2);
    rig.activate(world, Vec3::Z, Vec3::ZERO, Vec3::ZERO, Vec3::X);
    assert!(rig.inherit_motion(world, &previous, 0.02, default(), None));
    assert!(velocities(&rig, world)[3].1.length() > 1.0);
    let rise = rig
        .begin_rise(world, basis, rig.bind_pose(), ResponseRules::default())
        .unwrap();
    rig.teardown(world);
    let clear_pose = rig.current_pose(world).unwrap();
    let step = rise
        .sample(&rig, world, 0.3, |_, _| 0.0, |_, _| false)
        .unwrap();
    assert_eq!(step, RiseStep::Blocked);
    assert_eq!(rig.current_pose(world).unwrap(), clear_pose);
    rig.activate(world, Vec3::ZERO, Vec3::ZERO, Vec3::ZERO, Vec3::ZERO);
    let restarted = velocities(&rig, world);
    assert_eq!(restarted.len(), rig.body().parts.len());
    assert!(restarted.iter().all(|&v| v == (Vec3::ZERO, Vec3::ZERO)));
}
