//! GPU checks for native games, a governor that steps quality with the GPU
//! time each frame takes, and the pipelines still compiling, with a warm-up
//! rule for a loading screen and a wait for them at the end of `main`.

mod args;
mod check;
#[cfg(target_os = "linux")]
mod dialog;
mod frame_time;
mod governor;
mod picture;
mod plugin;
mod warm_up;

pub use check::{Adapter, CheckMessages, Kind, PciGpu, Verdict, machine_gpus, verdict};
pub use governor::{DEFAULT_LADDER, DEFAULT_START, Governor, Rung, Step, frame_budget_ms};
pub use picture::{PictureError, PictureSize, RenderScaleRules};
pub use plugin::{
    GovernorSystems, GpuCheckPlugin, GpuFrameTime, GpuGovernorPlugin, GpuQuality, PipelineBacklog,
    PipelineBacklogPlugin, QualityCeiling, QualityPin, QualityStart, QualityStepped,
    finish_pipeline_builds, recommended_wgpu_settings,
};
pub use warm_up::{WarmUp, WarmUpRules};
