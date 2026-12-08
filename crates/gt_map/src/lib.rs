//! A minimap and a full map: one conversion between world metres and the map,
//! and the rules for who owns the pointer.

mod area;
mod outline;
mod paint;
mod plugin;
// The plugin does not use all of these yet.
#[cfg_attr(not(test), expect(dead_code))]
mod pointer;
#[cfg_attr(not(test), expect(dead_code))]
mod view;

pub use area::MapArea;
pub use plugin::{
    Layers, MapBackground, MapCamera, MapDot, MapPlugin, MapStats, MapStyle, MapSystems, Minimap,
    SetMapBackground,
};
pub use pointer::MapPanel;
