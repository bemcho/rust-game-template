use bevy::prelude::*;
use bevy::render::RenderPlugin;
use dataviz::{DatavizPlugin, GAME_ID};

fn main() {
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
    App::new()
        .add_plugins(DefaultPlugins.set(render).set(window))
        // After `DefaultPlugins`: the template's plugins log while added.
        .add_plugins(DatavizPlugin::from_args(std::env::args()))
        .run();
}
