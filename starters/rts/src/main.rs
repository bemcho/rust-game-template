use bevy::app::{TaskPoolOptions, TaskPoolPlugin, TaskPoolThreadAssignmentPolicy};
use bevy::prelude::*;
use bevy::render::RenderPlugin;
use bevy::render::settings::{WgpuFeatures, WgpuSettings};
use rts::{GAME_ID, RtsPlugin};

/// Threads for the background work: the terrain's tiles now, path planning
/// later.
const ASYNC_THREADS: usize = 4;

fn main() {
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
        render_creation: WgpuSettings {
            // The GPU governor reads only the passes' timestamps; without this
            // `RenderDiagnosticsPlugin` would also count every pass's shader
            // invocations, each frame, for nobody.
            disabled_features: Some(WgpuFeatures::PIPELINE_STATISTICS_QUERY),
            ..default()
        }
        .into(),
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
    App::new()
        .add_plugins(DefaultPlugins.set(tasks).set(render).set(window))
        // After `DefaultPlugins`: the template's plugins log while added.
        .add_plugins(RtsPlugin::from_args(std::env::args()))
        .run();
}
