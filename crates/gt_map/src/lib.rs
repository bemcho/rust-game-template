//! A minimap and a full map: the background, dots for the units, the camera's
//! view, clicks as world positions, and a fog of war over the full map.

mod area;
mod fog;
// The marks' maths is here before the plugin that uses it: dead code until the
// gestures and the drawing are in.
#[allow(dead_code)]
mod look;
mod outline;
mod paint;
#[allow(dead_code)]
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
    KeySlide, LabelOffset, Layers, MapAnchor, MapBackground, MapCamera, MapClicked, MapDot,
    MapDraft, MapFogLayer, MapHit, MapInkLayer, MapInkSegment, MapPen, MapPin, MapPinLayer,
    MapPinNote, MapPins, MapPlugin, MapPointer, MapStats, MapStrokes, MapStyle, MapSurvey,
    MapSwatch, MapSystems, MarkSettings, Minimap, OpenFullMap, SetMapBackground, SheetLayer,
    end_pen_stroke, map_closed, pointer_off_map, spawn_keyline_label,
};
pub use pointer::MapPanel;
pub use strokes::{
    BadStrokeLine, PEN_COLOURS, STROKE_CAP, STROKE_POINTS, STROKE_TOTAL_POINTS, Stroke, Strokes,
    point_to_segment, simplify, spaced,
};
pub use survey::Survey;
pub use view::MapView;
