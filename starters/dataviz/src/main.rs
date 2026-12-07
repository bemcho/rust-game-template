use bevy::prelude::*;
use bevy::render::RenderPlugin;
use bevy::render::settings::{WgpuFeatures, WgpuSettings};
use dataviz::DatavizPlugin;

fn main() {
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
    let window = WindowPlugin {
        primary_window: Some(Window {
            title: "Dataviz".into(),
            ..default()
        }),
        ..default()
    };
    App::new()
        .add_plugins(DefaultPlugins.set(render).set(window))
        // After `DefaultPlugins`: the template's plugins log while added.
        .add_plugins(DatavizPlugin::from_args(std::env::args()))
        .run();
}
