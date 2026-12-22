use bevy::prelude::*;
use bevy::render::RenderPlugin;
use dataviz::{DatavizPlugin, GAME_ID};
use std::time::Duration;

/// How long a quit may wait for a pipeline that the driver is still building.
const PIPELINE_BUILDS_LIMIT: Duration = Duration::from_secs(10);

fn main() -> AppExit {
    let render = RenderPlugin {
        render_creation: gt_gpu::recommended_wgpu_settings().into(),
        ..default()
    };
    // Opens as the stored settings have it, so it does not change under the
    // player's eyes a moment later.
    let base = Window {
        title: "Dataviz".into(),
        ..default()
    };
    let window = WindowPlugin {
        primary_window: Some(gt_settings::startup_window(GAME_ID, base)),
        ..default()
    };
    let exit = App::new()
        .add_plugins(DefaultPlugins.set(render).set(window))
        // After `DefaultPlugins`: the template's plugins log while added.
        .add_plugins(DatavizPlugin::from_args(std::env::args()))
        .run();
    gt_gpu::finish_pipeline_builds(PIPELINE_BUILDS_LIMIT);
    exit
}
