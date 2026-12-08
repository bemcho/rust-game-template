//! A minimap and a full map: one conversion between world metres and the map,
//! and the rules for who owns the pointer.

mod area;
// Nothing but the tests reads these until the plugin does.
#[cfg_attr(not(test), expect(dead_code))]
mod outline;
#[cfg_attr(not(test), expect(dead_code))]
mod paint;
mod plugin;
#[cfg_attr(not(test), expect(dead_code))]
mod pointer;
#[cfg_attr(not(test), expect(dead_code))]
mod view;

pub use area::MapArea;
pub use plugin::{
    Layers, MapBackground, MapPlugin, MapStats, MapStyle, MapSystems, Minimap, SetMapBackground,
};
pub use pointer::MapPanel;
