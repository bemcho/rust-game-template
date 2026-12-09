//! A game adds `end_pen_stroke` by name, from outside the crate: the system's
//! parameters must all be public types.

use bevy::prelude::*;
use gt_map::{
    FullMapView, MapArea, MapConfig, MapPen, MapPlugin, MapStrokes, MarkHand, end_pen_stroke,
};

#[test]
fn a_game_adds_end_pen_stroke_by_name_and_ends_a_stroke_in_flight() {
    let plugin = MapPlugin::new(MapArea::centred(1000.0));
    let mut app = App::new();
    // The resources the plugin adds, by hand: no UI in this app, so the frame
    // is never laid out and the stroke ends with no simplification.
    app.insert_resource(FullMapView(plugin.home_view()))
        .insert_resource(MapConfig(plugin))
        .init_resource::<MapStrokes>()
        .init_resource::<MapPen>()
        .init_resource::<MarkHand>();
    app.add_systems(Update, end_pen_stroke);

    let strokes = MapStrokes::default();
    let mut pen = MapPen::default();
    assert!(pen.begin([0.0, 0.0], &strokes));
    pen.extend([10.0, 0.0], 0);
    assert!(pen.drawing(), "a stroke in flight");
    app.insert_resource(pen);

    app.update();

    assert!(
        !app.world().resource::<MapPen>().drawing(),
        "the stroke ended"
    );
    assert_eq!(
        app.world().resource::<MapStrokes>().strokes().len(),
        1,
        "and is kept"
    );
}
