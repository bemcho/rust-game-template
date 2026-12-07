//! GPU checks for native games, and a governor that steps quality with the
//! GPU time each frame takes.

mod args;
mod check;
#[cfg(target_os = "linux")]
mod dialog;
mod frame_time;
mod governor;
mod plugin;

pub use check::{Adapter, CheckMessages, Kind, PciGpu, Verdict, machine_gpus, verdict};
pub use governor::{DEFAULT_LADDER, DEFAULT_START, Governor, Rung, Step, frame_budget_ms};
pub use plugin::{
    GovernorSystems, GpuCheckPlugin, GpuFrameTime, GpuGovernorPlugin, GpuQuality, QualityCeiling,
    QualityStart, QualityStepped,
};
