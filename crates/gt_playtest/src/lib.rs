//! Agent playtest aids: a quit key and a "game ready" log line.

mod args;
mod plugin;

pub use plugin::AgentPlaytestPlugin;

/// Logged at startup when the agent playtest aid is enabled.
pub const QUIT_SHORTCUT_LINE: &str = "Agent playtest quit shortcut: F12";
/// Logged when the active state is entered, so a walker knows the game is ready.
pub const DEFAULT_READY_LINE: &str = "Game ready";
