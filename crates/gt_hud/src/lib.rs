//! Whether the world is on top of the UI stack, for systems that poll input.
//!
//! - Pointer: the top-most area under it gets it; the world is below every area.
//! - A press stays where it began until the button is released.
//! - Keys: a layer that covers the window holds them, by taking `InputFocus`.
//!
//! The stack itself is Bevy's: UI picking and input focus.
//!
//! Also [`FrameRatePlugin`], an optional fps and frame time readout,
//! [`Notice`], a line of text that shows when written and fades away, and
//! [`KeepClearPlugin`], which keeps a [`Floating`] panel off the text nodes marked
//! [`KeepClear`].

mod frame_rate;
mod notice;
mod plugin;
mod stack;

pub use plugin::{FanArea, FanError, FanLabel, FanRules, Placed, fan, leader_end};
pub use plugin::{
    Floating, FrameRateCorner, FrameRatePlugin, FrameRateReadout, HudPlugin, HudSystems, KeepClear,
    KeepClearPlugin, KeepClearSystems, Notice, NoticeMotion, NoticeStyle, NoticeSystems,
    WorldInput, clear_of, keys_on_world, pointer_on_world, text_bounds,
};
