//! Check what the solver receives, including the last tick of a release.
use super::{
    fixture::{humanoid, humanoid_fixture, physics_app},
    response_tests::compact,
};
use crate::{BallArc, JointDriveRules, JointLimit, JointTarget, Ragdoll};
use avian3d::prelude::*;
use bevy::prelude::*;

const GAINS: JointDriveRules = JointDriveRules {
    stiffness: 20.0,
    damping: 4.0,
    reference_torque: 10.0,
    ball_arc: BallArc::Shortest,
};

fn activate(rig: &mut Ragdoll, world: &mut World) {
    rig.activate(world, Vec3::Z, Vec3::ZERO, Vec3::ZERO, Vec3::ZERO);
}

fn torque(rig: &Ragdoll, world: &World, i: usize) -> Vec3 {
    world
        .get::<ConstantTorque>(rig.bodies[i].entity)
        .map_or(Vec3::ZERO, |t| t.0)
}

fn elbow(rig: &Ragdoll, world: &World) -> AngularMotor {
    world.get::<RevoluteJoint>(rig.joints[3]).unwrap().motor
}

fn pose(_: usize, joint: JointLimit) -> JointTarget {
    match joint {
        JointLimit::Ball { .. } => JointTarget::Ball {
            bend: Quat::from_rotation_x(0.25),
            max_torque: 8.0,
        },
        JointLimit::Hinge { .. } => JointTarget::Hinge {
            angle: -0.75,
            max_torque: 6.0,
        },
    }
}

#[test]
fn the_drive_uses_only_this_rigs_joints_and_leaves_velocities_to_the_solver() {
    let mut app = physics_app();
    let world = app.world_mut();
    let mut rig = compact(world, 1.0);
    let mut other = compact(world, 1.0);
    activate(&mut other, world);
    activate(&mut rig, world);
    let mut seen = Vec::new();
    rig.drive_joints(world, GAINS, 0.5, |i, joint| {
        seen.push(i);
        pose(i, joint)
    });
    assert_eq!(seen, (1..rig.bodies.len()).collect::<Vec<_>>());
    let motor = elbow(&rig, world);
    assert!(motor.enabled);
    assert_eq!((motor.target_position, motor.max_torque), (-0.75, 3.0));
    assert!(!elbow(&other, world).enabled);
    assert!(
        other
            .bodies()
            .all(|e| world.get::<ConstantTorque>(e).is_none())
    );
    for e in rig.bodies() {
        assert_eq!(world.get::<LinearVelocity>(e).unwrap().0, Vec3::Z);
        assert_eq!(world.get::<AngularVelocity>(e).unwrap().0, Vec3::ZERO);
    }
    assert_eq!(
        torque(&rig, world, 4),
        Vec3::ZERO,
        "no second drive on a hinge"
    );
}

#[test]
fn two_children_add_their_reactions_to_the_parents_own_torque() {
    let mut app = physics_app();
    let world = app.world_mut();
    let mut rig = compact(world, 1.0);
    activate(&mut rig, world);
    rig.drive_joints(world, GAINS, 0.5, |i, _| {
        let bend = match i {
            1 => Quat::from_rotation_x(0.25),
            2 => Quat::from_rotation_y(0.1),
            3 => Quat::from_rotation_z(-1.0),
            _ => return JointTarget::Free,
        };
        JointTarget::Ball {
            bend,
            max_torque: 8.0,
        }
    });
    let expected = [
        -2.0 * Vec3::X,
        Vec3::new(2.0, -0.8, 4.0),
        0.8 * Vec3::Y,
        -4.0 * Vec3::Z,
    ];
    for (i, value) in expected.iter().enumerate() {
        assert!(torque(&rig, world, i).distance(*value) < 1e-5, "part {i}");
    }
    let sum: Vec3 = (0..rig.bodies.len()).map(|i| torque(&rig, world, i)).sum();
    assert!(sum.length() < 1e-5);
}

#[test]
fn damping_uses_relative_spin_and_both_limits_scale_with_squared_length() {
    for units in [1.0, 10.0] {
        let mut app = physics_app();
        let world = app.world_mut();
        let mut rig = compact(world, units);
        activate(&mut rig, world);
        for e in rig.bodies() {
            world.get_mut::<AngularVelocity>(e).unwrap().0 = Vec3::Y * 7.0;
        }
        let head = rig.bodies[2].entity;
        world.get_mut::<AngularVelocity>(head).unwrap().0 += Vec3::X;
        rig.drive_joints(world, GAINS, 0.25, |i, joint| match joint {
            JointLimit::Ball { .. } => JointTarget::Ball {
                bend: Quat::IDENTITY,
                max_torque: 5.0,
            },
            _ => pose(i, joint),
        });
        let scale = units * units;
        assert_eq!(torque(&rig, world, 2), -0.5 * scale * Vec3::X);
        assert_eq!(torque(&rig, world, 1), 0.5 * scale * Vec3::X);
        assert_eq!(elbow(&rig, world).max_torque, 1.5 * scale);
    }
}

#[test]
fn skipped_bones_and_opposite_quaternion_signs_keep_the_short_bend() {
    let mut app = physics_app();
    let world = app.world_mut();
    let root = humanoid_fixture(world);
    let mut rig = humanoid(world, root).unwrap();
    activate(&mut rig, world);
    // The physical upper arm hangs from the chest across a rotated shoulder.
    let arm = rig.body.parts.iter().position(|p| p.bone == 6).unwrap();
    let child = rig.bodies[arm].entity;
    let rotation = world.get::<Rotation>(child).unwrap().0;
    for sign in [1.0, -1.0] {
        world.get_mut::<Rotation>(child).unwrap().0 = rotation * sign;
        rig.drive_joints(world, GAINS, 1.0, |i, _| {
            if i == arm {
                JointTarget::Ball {
                    bend: Quat::from_rotation_z(0.1),
                    max_torque: 10.0,
                }
            } else {
                JointTarget::Free
            }
        });
        let expected = rotation * Vec3::Z * 2.0;
        let actual = torque(&rig, world, arm);
        assert!(
            actual.distance(expected) < 1e-4,
            "{actual:?} vs {expected:?}"
        );
    }
}

#[test]
fn release_clears_the_previous_tick_and_reactivation_has_no_stale_drives() {
    let mut app = physics_app();
    let world = app.world_mut();
    let mut rig = compact(world, 1.0);
    let idle = |_, _| panic!("inactive rig asked for a target");
    rig.drive_joints(world, GAINS, 1.0, idle);
    activate(&mut rig, world);
    for effort in [0.0, -0.5, f32::NAN, f32::INFINITY] {
        rig.drive_joints(world, GAINS, 4.0, pose);
        assert_eq!(elbow(&rig, world).max_torque, 6.0);
        assert!(torque(&rig, world, 0).length() > 0.0);
        rig.drive_joints(world, GAINS, effort, idle);
        assert!(!elbow(&rig, world).enabled);
        assert!((0..rig.bodies.len()).all(|i| torque(&rig, world, i) == Vec3::ZERO));
    }
    rig.drive_joints(world, GAINS, 1.0, pose);
    rig.teardown(world);
    rig.drive_joints(world, GAINS, 1.0, idle);
    activate(&mut rig, world);
    assert!(!elbow(&rig, world).enabled);
    assert!(
        rig.bodies()
            .all(|e| world.get::<ConstantTorque>(e).is_none())
    );
}

#[test]
fn a_zero_or_invalid_cap_never_asks_avian_for_unlimited_torque() {
    let mut app = physics_app();
    let world = app.world_mut();
    let mut rig = compact(world, 1.0);
    activate(&mut rig, world);
    for max_torque in [0.0, -1.0, f32::NAN, f32::INFINITY, f32::MAX] {
        rig.drive_joints(world, GAINS, 1.0, pose);
        assert!(elbow(&rig, world).enabled);
        rig.drive_joints(world, GAINS, 1.0, |_, joint| match joint {
            JointLimit::Ball { .. } => JointTarget::Ball {
                bend: Quat::from_rotation_x(0.4),
                max_torque,
            },
            JointLimit::Hinge { .. } => JointTarget::Hinge {
                angle: 0.5,
                max_torque,
            },
        });
        assert!(!elbow(&rig, world).enabled);
        assert!((0..rig.bodies.len()).all(|i| torque(&rig, world, i) == Vec3::ZERO));
    }
}

#[test]
fn opposite_quaternion_signs_choose_the_same_axis_even_at_a_half_turn() {
    let mut app = physics_app();
    let world = app.world_mut();
    let mut rig = compact(world, 1.0);
    activate(&mut rig, world);
    let half_turn = |sign| JointTarget::Ball {
        bend: Quat::from_xyzw(0.0, sign, 0.0, 0.0),
        max_torque: 5.0,
    };
    rig.drive_joints(world, GAINS, 1.0, |_, _| half_turn(1.0));
    let first = torque(&rig, world, 2);
    assert_eq!(first.length(), 5.0);
    rig.drive_joints(world, GAINS, 1.0, |_, _| half_turn(-1.0));
    assert_eq!(torque(&rig, world, 2), first);
}

#[test]
fn signed_bends_preserve_the_long_turn_when_a_rig_depends_on_it() {
    let mut app = physics_app();
    let world = app.world_mut();
    let mut rig = compact(world, 1.0);
    activate(&mut rig, world);
    let spine = rig.bodies[1].entity;
    world.get_mut::<Rotation>(spine).unwrap().0 = -Quat::IDENTITY;
    let bend = |i, joint| {
        if i == 1 {
            pose(i, joint)
        } else {
            JointTarget::Free
        }
    };

    rig.drive_joints(world, GAINS, 1.0, bend);
    assert!(torque(&rig, world, 1).distance(4.0 * Vec3::X) < 1e-5);

    rig.drive_joints(
        world,
        JointDriveRules {
            ball_arc: BallArc::Signed,
            ..GAINS
        },
        1.0,
        bend,
    );
    assert!(torque(&rig, world, 1).distance(-8.0 * Vec3::X) < 1e-5);
    assert_eq!(torque(&rig, world, 0), -torque(&rig, world, 1));
}

#[test]
fn a_new_hinge_target_wakes_a_sleeping_character_and_bends_the_elbow() {
    let mut app = physics_app();
    let world = app.world_mut();
    let mut rig = compact(world, 1.0);
    rig.activate(world, Vec3::ZERO, Vec3::ZERO, Vec3::ZERO, Vec3::ZERO);
    app.update();
    let upper = rig.bodies[3].entity;
    let forearm = rig.bodies[4].entity;
    let flex = |world: &World| {
        let a = world.get::<Rotation>(upper).unwrap().0;
        let b = world.get::<Rotation>(forearm).unwrap().0;
        (a.inverse() * b).to_scaled_axis().x
    };
    let elbow_only = |i, joint| {
        if i == 4 {
            pose(i, joint)
        } else {
            JointTarget::Free
        }
    };
    let world = app.world_mut();
    let start = flex(world);
    world.entity_mut(forearm).insert(Sleeping);
    assert!(world.get::<Sleeping>(upper).is_some());
    rig.drive_joints(world, GAINS, 1.0, elbow_only);
    assert!(world.get::<Sleeping>(upper).is_none());
    for _ in 0..24 {
        app.update();
    }
    let world = app.world_mut();
    let end = flex(world);
    assert!(end < start - 0.02, "elbow from {start} to {end}");
    world.entity_mut(forearm).insert(Sleeping);
    rig.drive_joints(world, GAINS, 1.0, elbow_only);
    assert!(world.get::<Sleeping>(upper).is_some());
    rig.drive_joints(world, GAINS, 0.5, elbow_only);
    assert!(world.get::<Sleeping>(upper).is_none());
}

#[test]
fn unrepresentable_squared_limits_do_not_bypass_the_ball_cap() {
    let mut app = physics_app();
    let world = app.world_mut();
    let mut rig = compact(world, 1.0);
    activate(&mut rig, world);
    let limit = 1.0e22;
    rig.drive_joints(world, GAINS, 1.0, |i, _| {
        if i == 1 {
            JointTarget::Ball {
                bend: Quat::from_rotation_x(1.0),
                max_torque: limit,
            }
        } else {
            JointTarget::Free
        }
    });
    let x = torque(&rig, world, 1).x;
    assert!(x.is_finite() && x.abs() <= limit, "{x} exceeds {limit}");
    assert_eq!(torque(&rig, world, 0).x, -x);
}

#[test]
fn unchanged_torques_stay_clean_and_a_lost_body_state_releases_both_sides() {
    let mut app = physics_app();
    let world = app.world_mut();
    let mut rig = compact(world, 1.0);
    activate(&mut rig, world);
    let spine = rig.bodies[1].entity;
    let only_spine = |i, joint| {
        if i == 1 {
            pose(i, joint)
        } else {
            JointTarget::Free
        }
    };
    rig.drive_joints(world, GAINS, 1.0, only_spine);
    assert!(torque(&rig, world, 0).length() > 0.0);
    world.clear_trackers();
    rig.drive_joints(world, GAINS, 1.0, only_spine);
    assert!(!world.get_mut::<ConstantTorque>(spine).unwrap().is_changed());

    world.entity_mut(spine).take::<AngularVelocity>().unwrap();
    rig.drive_joints(world, GAINS, 1.0, only_spine);
    assert_eq!(torque(&rig, world, 1), Vec3::ZERO);
    assert_eq!(torque(&rig, world, 0), Vec3::ZERO);
}

#[test]
fn the_scaled_limit_must_still_be_positive_and_finite() {
    let mut app = physics_app();
    let world = app.world_mut();
    let mut rig = compact(world, 10.0);
    activate(&mut rig, world);
    for (effort, max_torque) in [
        (1.0, f32::MAX / 2.0),
        (f32::MIN_POSITIVE, f32::MIN_POSITIVE),
    ] {
        rig.drive_joints(world, GAINS, 1.0, pose);
        assert!(elbow(&rig, world).enabled);
        rig.drive_joints(world, GAINS, effort, |_, _| JointTarget::Hinge {
            angle: 0.5,
            max_torque,
        });
        assert!(!elbow(&rig, world).enabled);
    }
}

#[test]
fn invalid_inputs_or_wrong_kinds_relax_the_joint_instead_of_reusing_a_target() {
    let mut app = physics_app();
    let world = app.world_mut();
    let mut rig = compact(world, 1.0);
    activate(&mut rig, world);
    for rules in [
        JointDriveRules {
            stiffness: f32::NAN,
            ..GAINS
        },
        JointDriveRules {
            damping: -1.0,
            ..GAINS
        },
        JointDriveRules {
            reference_torque: 0.0,
            ..GAINS
        },
    ] {
        rig.drive_joints(world, GAINS, 1.0, pose);
        assert!(elbow(&rig, world).enabled);
        rig.drive_joints(world, rules, 1.0, pose);
        assert!(!elbow(&rig, world).enabled);
        assert!((0..rig.bodies.len()).all(|i| torque(&rig, world, i) == Vec3::ZERO));
    }
    for swapped in [false, true] {
        rig.drive_joints(world, GAINS, 1.0, pose);
        rig.drive_joints(world, GAINS, 1.0, |_, joint| {
            if matches!(joint, JointLimit::Hinge { .. }) == swapped {
                JointTarget::Ball {
                    bend: if swapped { Quat::IDENTITY } else { Quat::NAN },
                    max_torque: 8.0,
                }
            } else {
                JointTarget::Hinge {
                    angle: if swapped { 1.0 } else { f32::NAN },
                    max_torque: 8.0,
                }
            }
        });
        assert!(!elbow(&rig, world).enabled);
        assert!((0..rig.bodies.len()).all(|i| torque(&rig, world, i) == Vec3::ZERO));
    }
}
