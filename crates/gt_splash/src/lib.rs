//! A full-window picture that waits for the game to be ready.
//! The game supplies the window, UI camera, picture and any overlaid children.

mod plugin;
mod timing;

pub use plugin::{Splash, SplashClosed, SplashPlugin, SplashReady, SplashSystems};
pub use timing::cover_size;
