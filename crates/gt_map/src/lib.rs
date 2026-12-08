//! A minimap and a full map: the background, dots for the units, the camera's
//! view, and clicks as world positions.

mod area;
mod outline;
mod paint;
mod plugin;
mod pointer;
mod view;

pub use area::MapArea;
pub use plugin::{
    CloseFullMap, FullMap, FullMapChrome, FullMapFrame, FullMapKeys, FullMapOpen, FullMapView,
    KeySlide, Layers, MapAnchor, MapBackground, MapCamera, MapClicked, MapDot, MapHit, MapPlugin,
    MapPointer, MapStats, MapStyle, MapSystems, Minimap, OpenFullMap, SetMapBackground, SheetLayer,
    map_closed, pointer_off_map,
};
pub use pointer::MapPanel;
pub use view::MapView;
