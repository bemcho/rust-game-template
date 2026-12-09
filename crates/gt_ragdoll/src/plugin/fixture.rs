//! Test fixtures: a humanoid skeleton and a physics app that steps one tick per update.

use avian3d::prelude::*;
use bevy::prelude::*;

use super::rig::Ragdoll;
use crate::{RagdollBody, RagdollRules};

pub(super) fn humanoid(world: &World, root: Entity) -> Option<Ragdoll> {
    Ragdoll::resolve(
        world,
        root,
        RagdollBody::humanoid(),
        RagdollRules::default(),
    )
}

// Bind transforms of a humanoid GLB, metres at unit scale.
// Deliberately include nonidentity arm and leg rotations.
pub(super) fn humanoid_fixture(world: &mut World) -> Entity {
    let root = world.spawn(Transform::from_xyz(0.0, 1.0, 0.0)).id();
    let model = world
        .spawn((Transform::from_scale(Vec3::splat(1.84)), ChildOf(root)))
        .id();
    let rows: [(Option<usize>, [f32; 3], [f32; 4]); 19] = [
        (None, [0.0, 0.488663, 0.0], [0.0, 0.0, 0.0, 1.0]),
        (Some(0), [0.0, 0.078186, 0.0], [0.0, 0.0, 0.0, 1.0]),
        (Some(1), [0.0, 0.097733, 0.0], [0.0, 0.0, 0.0, 1.0]),
        (Some(2), [0.0, 0.107506, 0.0], [0.0, 0.0, 0.0, 1.0]),
        (Some(3), [0.0, 0.048866, 0.0], [0.0, 0.0, 0.0, 1.0]),
        (
            Some(2),
            [0.03, 0.092846, 0.0],
            [-0.573943, -0.413025, -0.413025, 0.573943],
        ),
        (
            Some(5),
            [0.0, 0.113449, 0.0],
            [-0.541227, -0.389481, 0.319863, 0.673101],
        ),
        (
            Some(6),
            [0.0, 0.144935, 0.0],
            [-0.24796, -0.096009, 0.055908, 0.962379],
        ),
        (
            Some(7),
            [0.0, 0.154683, 0.0],
            [0.214809, -0.049017, 0.038138, 0.974679],
        ),
        (
            Some(2),
            [-0.03, 0.092846, 0.0],
            [-0.573943, 0.413025, 0.413025, 0.573943],
        ),
        (
            Some(9),
            [0.0, 0.113449, 0.0],
            [-0.541227, 0.389481, -0.319863, 0.673101],
        ),
        (
            Some(10),
            [0.0, 0.144935, 0.0],
            [-0.24796, 0.096009, -0.055908, 0.962379],
        ),
        (
            Some(11),
            [0.0, 0.154683, 0.0],
            [0.214809, 0.049017, -0.038138, 0.974679],
        ),
        (
            Some(0),
            [0.072949, 0.0, 0.002909],
            [0.998809, 0.024372, 0.024381, 0.034523],
        ),
        (
            Some(13),
            [0.0, 0.215782, 0.0],
            [0.130561, 0.012403, -0.005413, 0.991348],
        ),
        (
            Some(14),
            [0.0, 0.19462, 0.0],
            [-0.573375, -0.045223, 0.012535, 0.817948],
        ),
        (
            Some(0),
            [-0.072949, 0.0, 0.002909],
            [0.998809, -0.024372, -0.024381, 0.034523],
        ),
        (
            Some(16),
            [0.0, 0.215782, 0.0],
            [0.130561, -0.012403, 0.005413, 0.991348],
        ),
        (
            Some(17),
            [0.0, 0.19462, 0.0],
            [-0.573375, 0.045223, -0.012535, 0.817948],
        ),
    ];
    let mut bones = Vec::new();
    for (name, (parent, translation, rotation)) in
        RagdollBody::humanoid().bones.into_iter().zip(rows)
    {
        let parent = parent.map_or(model, |i| bones[i]);
        bones.push(
            world
                .spawn((
                    Name::new(name),
                    Transform::from_translation(Vec3::from_array(translation))
                        .with_rotation(Quat::from_array(rotation).normalize()),
                    ChildOf(parent),
                ))
                .id(),
        );
    }
    root
}

pub(super) fn physics_app() -> App {
    use bevy::app::{TaskPoolOptions, TaskPoolPlugin};
    use bevy::time::TimeUpdateStrategy;
    use std::time::Duration;
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins.set(TaskPoolPlugin {
            task_pool_options: TaskPoolOptions::with_num_threads(2),
        }),
        TransformPlugin,
        PhysicsPlugins::default(),
    ))
    .insert_resource(Time::<Fixed>::from_hz(120.0))
    .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::ZERO))
    .insert_resource(SubstepCount(6))
    .insert_resource(Gravity(Vec3::ZERO));
    app.finish();
    app.cleanup();
    app.update();
    *app.world_mut().resource_mut::<TimeUpdateStrategy>() =
        TimeUpdateStrategy::ManualDuration(Duration::from_nanos(8_333_334));
    app
}
