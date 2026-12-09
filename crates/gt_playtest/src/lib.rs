//! Agent playtest aids: a quit key, a "game ready" log line, a frame trace and
//! golden traces.

mod args;
#[cfg(not(target_arch = "wasm32"))]
pub mod dump;
pub mod golden;
mod plugin;
mod trace;

pub use plugin::{AgentPlaytestPlugin, FrameTracePlugin, FrameTraceSystems, TraceColumns};
pub use trace::{csv_header, csv_row};

/// Logged at startup when the agent playtest aid is enabled.
pub const QUIT_SHORTCUT_LINE: &str = "Agent playtest quit shortcut: F12";
/// Logged when the active state is entered, so a walker knows the game is ready.
pub const DEFAULT_READY_LINE: &str = "Game ready";
