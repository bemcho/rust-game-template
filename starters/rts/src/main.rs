use bevy::app::{TaskPoolOptions, TaskPoolPlugin, TaskPoolThreadAssignmentPolicy};
use bevy::prelude::*;
use bevy::render::RenderPlugin;
use rts::{GAME_ID, RtsPlugin};
use std::time::Duration;

/// Threads for the background work: the terrain's tiles now, path planning
/// later.
const ASYNC_THREADS: usize = 4;
/// How long a quit may wait for a pipeline that the driver is still building.
const PIPELINE_BUILDS_LIMIT: Duration = Duration::from_secs(10);

fn main() -> AppExit {
    let tasks = TaskPoolPlugin {
        task_pool_options: TaskPoolOptions {
            async_compute: TaskPoolThreadAssignmentPolicy {
                min_threads: ASYNC_THREADS,
                max_threads: ASYNC_THREADS,
                // Of no effect between equal limits.
                percent: 1.0,
                on_thread_spawn: None,
                on_thread_destroy: None,
            },
            ..default()
        },
    };
    let render = RenderPlugin {
        render_creation: gt_gpu::recommended_wgpu_settings().into(),
        ..default()
    };
    // Opens as the stored settings have it, so it does not change under the
    // player's eyes a moment later.
    let base = Window {
        title: "RTS".into(),
        ..default()
    };
    let window = WindowPlugin {
        primary_window: Some(gt_settings::startup_window(GAME_ID, base)),
        ..default()
    };
    let exit = App::new()
        .add_plugins(DefaultPlugins.set(tasks).set(render).set(window))
        // After `DefaultPlugins`: the template's plugins log while added.
        .add_plugins(RtsPlugin::from_args(std::env::args()))
        .run();
    gt_gpu::finish_pipeline_builds(PIPELINE_BUILDS_LIMIT);
    exit
}
