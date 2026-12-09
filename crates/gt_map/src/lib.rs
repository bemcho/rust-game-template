//! A minimap and a full map: the background, dots for the units, the camera's
//! view, clicks as world positions, and a fog of war over the full map. The
//! full map can also carry the player's own marks: pins with notes, free pen
//! strokes in a few colours, and the undo of a stroke.

mod area;
mod fog;
mod look;
mod outline;
mod paint;
mod pen;
mod pins;
mod plugin;
mod pointer;
mod strokes;
mod survey;
mod view;

pub use area::MapArea;
pub use fog::FogStyle;
pub use pen::{Pen, PenStep};
pub use pins::{Draft, NOTE_CHARS, NoteKey, PIN_CAP, Pin, Pins, clean_note};
pub use plugin::{
    CloseFullMap, FullMap, FullMapChrome, FullMapFrame, FullMapKeys, FullMapOpen, FullMapView,
    KeySlide, LabelOffset, Layers, MapAnchor, MapBackground, MapCamera, MapClicked, MapConfig,
    MapDot, MapDraft, MapFogLayer, MapHit, MapInkLayer, MapInkSegment, MapPen, MapPin, MapPinLayer,
    MapPinNote, MapPins, MapPlugin, MapPointer, MapStats, MapStrokes, MapStyle, MapSurvey,
    MapSwatch, MapSystems, MarkHand, MarkSettings, Minimap, OpenFullMap, SetMapBackground,
    SheetLayer, end_pen_stroke, map_closed, pointer_off_map, spawn_keyline_label,
};
pub use pointer::MapPanel;
pub use strokes::{
    BadStrokeLine, PEN_COLOURS, STROKE_CAP, STROKE_POINTS, STROKE_TOTAL_POINTS, Stroke, Strokes,
    point_to_segment, simplify, spaced,
};
pub use survey::Survey;
pub use view::MapView;
