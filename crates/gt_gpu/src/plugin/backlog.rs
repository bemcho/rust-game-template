//! The count of render pipelines still compiling, read from the render world.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use bevy::prelude::*;
use bevy::render::render_resource::PipelineCache;
use bevy::render::{Render, RenderApp};

/// Render pipelines still compiling, as the render world last counted them; a
/// clone shares the count.
#[derive(Resource, Clone, Default)]
pub struct PipelineBacklog(Arc<AtomicUsize>);

impl PipelineBacklog {
    /// The pipelines the render world last found waiting.
    pub fn pending(&self) -> usize {
        self.0.load(Ordering::Relaxed)
    }

    /// Stores the count: the render world's, and a test's.
    pub fn publish(&self, waiting: usize) {
        self.0.store(waiting, Ordering::Relaxed);
    }
}

/// Inserts [`PipelineBacklog`] and keeps it up to date from the render world.
/// Add it after `DefaultPlugins`; without a renderer the count stays 0.
pub struct PipelineBacklogPlugin;

impl Plugin for PipelineBacklogPlugin {
    fn build(&self, app: &mut App) {
        let backlog = PipelineBacklog::default();
        app.insert_resource(backlog.clone());
        if let Some(render_app) = app.get_sub_app_mut(RenderApp) {
            render_app
                .insert_resource(backlog)
                .add_systems(Render, publish_pipeline_backlog);
        }
    }
}

fn publish_pipeline_backlog(pipelines: Res<PipelineCache>, backlog: Res<PipelineBacklog>) {
    backlog.publish(pipelines.waiting_pipelines().count());
}

#[cfg(test)]
mod tests {
    use bevy::app::SubApp;

    use super::*;

    #[test]
    fn without_a_renderer_the_backlog_is_zero() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, PipelineBacklogPlugin));
        app.update();
        assert_eq!(app.world().resource::<PipelineBacklog>().pending(), 0);
    }

    #[test]
    fn a_clone_shares_the_count() {
        let backlog = PipelineBacklog::default();
        let clone = backlog.clone();
        backlog.publish(3);
        assert_eq!(clone.pending(), 3);
    }

    #[test]
    fn the_render_world_shares_the_backlog() {
        let mut app = App::new();
        app.insert_sub_app(RenderApp, SubApp::new());
        app.add_plugins(PipelineBacklogPlugin);
        app.world().resource::<PipelineBacklog>().publish(5);

        let render_app = app.sub_app(RenderApp);
        assert_eq!(
            render_app.world().resource::<PipelineBacklog>().pending(),
            5
        );
        let schedules = render_app.world().resource::<Schedules>();
        let render = schedules.get(Render).expect("the Render schedule exists");
        assert_eq!(render.systems_len(), 1);
    }
}
