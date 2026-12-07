//! GPU checks for native games.

mod args;
mod check;
#[cfg(target_os = "linux")]
mod dialog;
mod plugin;

pub use check::{Adapter, CheckMessages, Kind, PciGpu, Verdict, machine_gpus, verdict};
pub use plugin::GpuCheckPlugin;
