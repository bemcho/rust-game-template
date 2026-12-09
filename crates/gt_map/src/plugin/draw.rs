//! Drawing the player's marks: the strokes' ink on its sheet layer, the pins on
//! theirs, the notes in the frame, and the swatches' ring. Everything is
//! rebuilt only when it changes, never on an idle frame: a stroke or a pin
//! changing, the map opening, or for the ink the zoom or the frame's size.

use bevy::prelude::*;
use bevy::text::LineBreak;

use super::full::{FullMapFrame, FullMapOpen};
use super::gestures::laid_out;
use super::marks::{
    LabelOffset, MapDraft, MapInkLayer, MapInkSegment, MapPen, MapPin, MapPinLayer, MapPinNote,
    MapPins, MapStrokes, MapSwatch, MarkImages, ink, spawn_keyline_label,
};
use super::sheet::MapAnchor;
use super::{FullMapView, MapConfig, MarkSettings};
use crate::look::{note_origin, note_width, segment};
use crate::pen::{NOTE_SIZE, PIN, STROKE_KEYLINE, on_sheet, stroke_px};
use crate::strokes::Stroke;
use crate::view::MapView;

/// A note's anchor, as a share of the sheet. The nine copies carry the same
/// anchor and layout; only their keyline translations differ.
#[derive(Component, Clone, Copy)]
pub(super) struct PinNote(Vec2);

/// The strokes as the ink layer draws them, plus the one being drawn.
///
/// The nodes are children of the sheet's ink layer, positioned by share of the
/// sheet, so the sheet's own zoom and slide carry them: the rebuild happens on
/// a change of the strokes, of the stroke in flight, of the map's open state,
/// or of the zoom (the segment lengths and the stroke's width are pixels) or
/// the frame's size; a slide at a constant zoom rebuilds nothing, and an idle
/// frame nothing at all.
pub(super) fn draw_strokes(
    mut commands: Commands,
    open: Option<Res<FullMapOpen>>,
    frames: Query<&ComputedNode, With<FullMapFrame>>,
    ink_layers: Query<Entity, With<MapInkLayer>>,
    drawn: Query<Entity, With<MapInkSegment>>,
    (strokes, pen, view, config): (
        Res<MapStrokes>,
        Res<MapPen>,
        Res<FullMapView>,
        Res<MapConfig>,
    ),
    mut built: Local<Option<(f32, Vec2)>>,
) {
    let (Some(open), Some(settings)) = (open, &config.0.marks) else {
        return;
    };
    let Some(size) = frames.single().ok().and_then(laid_out) else {
        return;
    };
    let view = view.0;
    let now = (view.zoom, size);
    if *built == Some(now) && !(open.is_added() || strokes.is_changed() || pen.is_changed()) {
        return;
    }
    *built = Some(now);
    for segment in &drawn {
        commands.entity(segment).despawn();
    }
    let Ok(layer) = ink_layers.single() else {
        return;
    };
    let thickness = stroke_px(view.zoom, view.zoom_min(), config.0.zoom_max);
    let spawn = |commands: &mut Commands, stroke: &Stroke| {
        spawn_stroke(
            commands,
            layer,
            stroke,
            (&view, &config, settings),
            size,
            thickness,
        );
    };
    for stroke in strokes.strokes() {
        spawn(&mut commands, stroke);
    }
    if let Some(stroke) = pen.stroke() {
        spawn(&mut commands, stroke);
    }
}

/// Spawns one stroke's segments into the ink layer.
fn spawn_stroke(
    commands: &mut Commands,
    layer: Entity,
    stroke: &Stroke,
    (view, config, settings): (&MapView, &MapConfig, &MarkSettings),
    frame: Vec2,
    thickness: f32,
) {
    let Some(&colour) = settings.inks.get(usize::from(stroke.colour)) else {
        return;
    };
    let area = &config.0.area;
    for pair in stroke.points.windows(2) {
        let (from, to) = (area.to_share(pair[0]), area.to_share(pair[1]));
        let Some(bar) = segment(from, to, view, frame.to_array()) else {
            continue;
        };
        commands.spawn((
            MapInkSegment,
            Node {
                position_type: PositionType::Absolute,
                left: Val::Percent(bar.middle[0]),
                top: Val::Percent(bar.middle[1]),
                width: Val::Px(bar.length + thickness),
                height: Val::Px(thickness),
                border: UiRect::all(Val::Px(STROKE_KEYLINE)),
                border_radius: BorderRadius::all(Val::Px(thickness / 2.0)),
                ..default()
            },
            UiTransform {
                translation: Val2::percent(-50.0, -50.0),
                rotation: Rot2::radians(bar.angle),
                ..UiTransform::IDENTITY
            },
            BackgroundColor(ink(colour)),
            BorderColor::all(ink(settings.keyline)),
            ChildOf(layer),
        ));
    }
}

/// Spawns the player's pin at the world point `at`: the cross on its diamond
/// plate.
fn spawn_pin(commands: &mut Commands, layer: Entity, image: Handle<Image>, at: [f32; 2]) {
    commands.spawn((
        MapPin,
        ImageNode::new(image),
        MapAnchor(Vec2::from_array(at)),
        Node {
            position_type: PositionType::Absolute,
            width: Val::Px(PIN),
            height: Val::Px(PIN),
            ..default()
        },
        UiTransform {
            translation: Val2::px(-PIN / 2.0, -PIN / 2.0),
            ..UiTransform::IDENTITY
        },
        ChildOf(layer),
    ));
}

/// Lays out the note against the visible frame, not the zoomed sheet. The
/// width limit (`place_notes`) gives even a long unbroken word room to wrap
/// within the frame.
fn spawn_note(
    commands: &mut Commands,
    frame: Entity,
    (share, text): (Vec2, &str),
    (config, settings): (&MapConfig, &MarkSettings),
) {
    let layout = Node {
        position_type: PositionType::Absolute,
        left: Val::ZERO,
        top: Val::ZERO,
        ..default()
    };
    // One layer above the map overlay's own, so the swatches in the frame's
    // corner, which are chrome at that layer, can never hide a note. A press on
    // a swatch is still the swatch's, and a note is glyphs with a keyline, not
    // an opaque plate, so a swatch under one is still seen and clicked.
    let marked = (
        MapPinNote,
        PinNote(share),
        GlobalZIndex(config.0.full.z + 1),
        TextLayout::linebreak(LineBreak::WordOrCharacter),
    );
    let colours = [settings.keyline, settings.fill];
    spawn_keyline_label(commands, frame, layout, text, NOTE_SIZE, colours, marked);
}

/// What `draw_pins` rebuilds: the pins and the parts of the notes.
type Marks = Or<(With<MapPin>, With<MapPinNote>)>;

/// Draws the pins and the note being typed whenever they change or the map
/// opens.
pub(super) fn draw_pins(
    mut commands: Commands,
    open: Option<Res<FullMapOpen>>,
    (layers, frames): (
        Query<Entity, With<MapPinLayer>>,
        Query<Entity, With<FullMapFrame>>,
    ),
    images: Option<Res<MarkImages>>,
    drawn: Query<Entity, Marks>,
    (pins, draft, config): (Res<MapPins>, Res<MapDraft>, Res<MapConfig>),
) {
    let (Some(open), Some(images), Some(settings)) = (open, images, &config.0.marks) else {
        return;
    };
    let (Ok(layer), Ok(frame)) = (layers.single(), frames.single()) else {
        return;
    };
    if !(open.is_added() || pins.is_changed() || draft.is_changed()) {
        return;
    }
    for mark in &drawn {
        commands.entity(mark).despawn();
    }
    let share = |at: [f32; 2]| Vec2::from_array(config.0.area.to_share(at));
    let mut draw = |at: [f32; 2], text: &str| {
        spawn_pin(&mut commands, layer, images.pin.clone(), at);
        spawn_note(&mut commands, frame, (share(at), text), (&config, settings));
    };
    for pin in pins.pins() {
        draw(pin.at, &pin.note);
    }
    if let Some(draft) = draft.draft() {
        draw(draft.at(), &format!("{}{}", draft.note(), settings.caret));
    }
}

/// Rings the chosen swatch and unrings the rest, only when the choice changes.
pub(super) fn draw_swatches(
    pen: Res<MapPen>,
    config: Res<MapConfig>,
    mut swatches: Query<(&MapSwatch, &mut Node, &mut BorderColor, &mut Outline)>,
) {
    let Some(settings) = &config.0.marks else {
        return;
    };
    if !pen.is_changed() {
        return;
    }
    for (swatch, mut node, mut border, mut outline) in &mut swatches {
        let selected = swatch.0 == pen.colour();
        let width = if selected { 2.0 } else { 1.0 };
        let wanted = UiRect::all(Val::Px(width));
        if node.border != wanted {
            node.border = wanted;
        }
        let colour = BorderColor::all(ink(if selected {
            settings.fill
        } else {
            settings.keyline
        }));
        if *border != colour {
            *border = colour;
        }
        let ring = Outline::new(
            Val::Px(if selected { 2.0 } else { 0.0 }),
            Val::ZERO,
            if selected {
                ink(settings.keyline)
            } else {
                Color::NONE
            },
        );
        if *outline != ring {
            *outline = ring;
        }
    }
}

/// The note labels [`place_notes`] moves.
type PlacedNotes<'w, 's> = Query<
    'w,
    's,
    (
        &'static PinNote,
        &'static LabelOffset,
        &'static ComputedNode,
        &'static mut Node,
        &'static mut UiTransform,
        &'static mut Visibility,
    ),
>;

/// Before Bevy's layout, persists each leaf's placement in `UiTransform`.
/// Layout folds that translation into `UiGlobalTransform` itself; writing the
/// global transform afterward would invalidate all nine copies again every
/// frame. Measurements are from the previous layout, so a new label or a resize
/// (including any resulting rewrap) settles one frame after measurement.
pub(super) fn place_notes(
    open: Option<Res<FullMapOpen>>,
    frame: Query<&ComputedNode, With<FullMapFrame>>,
    view: Res<FullMapView>,
    mut notes: PlacedNotes,
) {
    if open.is_none() {
        return;
    }
    let Ok(frame) = frame.single() else {
        return;
    };
    let scale = frame.inverse_scale_factor;
    let extent = (frame.size() - frame.border.min_inset - frame.border.max_inset) * scale;
    if extent.min_element() <= 0.0 || scale <= 0.0 {
        return;
    }
    let width = Val::Px(note_width(extent.x));
    for (note, offset, measured, mut node, mut transform, mut visibility) in &mut notes {
        if node.max_width != width {
            node.max_width = width;
        }
        let share = view.0.to_frame(note.0.to_array());
        // A pin that has slid out of sight must take its note with it.
        // Visibility hides even an unmeasured or newly rewrapped box.
        if !on_sheet(share) {
            visibility.set_if_neq(Visibility::Hidden);
            continue;
        }
        visibility.set_if_neq(Visibility::Inherited);
        let on_frame = [share[0] * extent.x, share[1] * extent.y];
        let size = (measured.size() * scale).to_array();
        let origin = note_origin(on_frame, size, extent.to_array());
        let translation = [origin[0] + offset.0.x, origin[1] + offset.0.y];
        transform.set_if_neq(UiTransform::from_translation(Val2::px(
            translation[0],
            translation[1],
        )));
    }
}

#[cfg(test)]
mod tests {
    use super::super::MapPlugin;
    use super::super::full::{CloseFullMap, OpenFullMap};
    use super::super::marks::rig::*;
    use super::*;
    use crate::look::{INKS, KEYLINE};
    use crate::pins::NoteKey;

    /// What the open map has drawn: a pin and the nine parts of its note, per
    /// label, in a stable order.
    fn drawn(app: &mut App) -> Vec<Entity> {
        let world = app.world_mut();
        let mut marks = world
            .query_filtered::<Entity, Marks>()
            .iter(world)
            .collect::<Vec<_>>();
        marks.sort_unstable();
        marks
    }

    /// Five frames with no input, each of which must hand back the very same
    /// entities.
    fn idle_frames(app: &mut App, expected: &[Entity], what: &str) {
        for frame in 0..5 {
            app.update();
            assert_eq!(drawn(app), expected, "idle frame {frame}: {what}");
        }
    }

    fn ink_segments(app: &mut App) -> Vec<Entity> {
        let world = app.world_mut();
        let mut segments = world
            .query_filtered::<Entity, With<MapInkSegment>>()
            .iter(world)
            .collect::<Vec<_>>();
        segments.sort_unstable();
        segments
    }

    /// The drawn segments' pixel lengths and thicknesses, which a zoom changes
    /// even when the number of nodes stays the same.
    fn ink_sizes(app: &mut App) -> Vec<(f32, f32)> {
        let world = app.world_mut();
        let mut sizes = world
            .query_filtered::<&Node, With<MapInkSegment>>()
            .iter(world)
            .filter_map(|node| match (node.width, node.height) {
                (Val::Px(width), Val::Px(height)) => Some((width, height)),
                _ => None,
            })
            .collect::<Vec<_>>();
        sizes.sort_by(|a, b| a.0.total_cmp(&b.0));
        sizes
    }

    /// The fill and keyline of every drawn segment.
    fn ink_colours(app: &mut App) -> Vec<(BackgroundColor, BorderColor)> {
        let world = app.world_mut();
        world
            .query_filtered::<(&BackgroundColor, &BorderColor), With<MapInkSegment>>()
            .iter(world)
            .map(|(fill, border)| (*fill, *border))
            .collect()
    }

    /// The text of the fill copy of every note, in a stable order.
    fn note_texts(app: &mut App) -> Vec<String> {
        let world = app.world_mut();
        let mut texts = world
            .query_filtered::<(&Text, &LabelOffset), With<MapPinNote>>()
            .iter(world)
            .filter(|(_, offset)| offset.0 == Vec2::ZERO)
            .map(|(text, _)| text.0.clone())
            .collect::<Vec<_>>();
        texts.sort();
        texts
    }

    fn measured_notes(app: &mut App, size: Vec2) {
        let world = app.world_mut();
        let entities = world
            .query_filtered::<Entity, With<PinNote>>()
            .iter(world)
            .collect::<Vec<_>>();
        assert!(!entities.is_empty());
        for entity in entities {
            world.entity_mut(entity).insert(ComputedNode {
                size,
                inverse_scale_factor: 1.0,
                ..default()
            });
        }
    }

    /// Counts the frames on which anything the open map draws from changed.
    #[derive(Resource, Default)]
    struct Touched(usize);

    fn touch_map_resources(
        mut touched: ResMut<Touched>,
        view: Res<FullMapView>,
        pins: Res<MapPins>,
        draft: Res<MapDraft>,
        (pen, strokes): (Res<MapPen>, Res<MapStrokes>),
    ) {
        if view.is_changed()
            || pins.is_changed()
            || draft.is_changed()
            || pen.is_changed()
            || strokes.is_changed()
        {
            touched.0 += 1;
        }
    }

    #[test]
    fn pins_hang_on_the_pin_layer_and_notes_on_the_frame() {
        let mut app = game_app();
        let at = world_under(&app, Vec2::new(0.1, 0.1));
        app.world_mut().resource_mut::<MapPins>().place(at, "well");
        app.update();
        let world = app.world_mut();
        let layer = world
            .query_filtered::<Entity, With<MapPinLayer>>()
            .single(world)
            .unwrap();
        let frame = world
            .query_filtered::<Entity, With<FullMapFrame>>()
            .single(world)
            .unwrap();
        let mut pins = world.query_filtered::<(&ChildOf, &MapAnchor, &Node), With<MapPin>>();
        let pins = pins.iter(world).collect::<Vec<_>>();
        assert_eq!(pins.len(), 1);
        let (parent, anchor, node) = pins[0];
        assert_eq!(parent.parent(), layer);
        assert_eq!(anchor.0, Vec2::from_array(at));
        assert_eq!((node.width, node.height), (Val::Px(22.0), Val::Px(22.0)));
        let mut notes = world.query_filtered::<&ChildOf, With<MapPinNote>>();
        let notes = notes.iter(world).collect::<Vec<_>>();
        assert_eq!(notes.len(), 9, "a note is nine copies of its text");
        assert!(notes.iter().all(|parent| parent.parent() == frame));
        assert_eq!(note_texts(&mut app), ["well"]);
    }

    #[test]
    fn the_note_being_typed_shows_its_caret() {
        let mut app = game_app();
        app.world_mut().resource_mut::<MapDraft>().open([0.0, 0.0]);
        edit(&mut app, &[NoteKey::Text("ab")]);
        app.update();
        assert_eq!(note_texts(&mut app), ["ab_"]);
        // Another caret, from the settings.
        let settings = MarkSettings {
            caret: "|".to_string(),
            ..MarkSettings::default()
        };
        let mut other = open_app(MapPlugin {
            marks: Some(settings),
            ..framed()
        });
        other
            .world_mut()
            .resource_mut::<MapDraft>()
            .open([0.0, 0.0]);
        edit(&mut other, &[NoteKey::Text("ab")]);
        other.update();
        assert_eq!(note_texts(&mut other), ["ab|"]);
    }

    #[test]
    fn the_chosen_swatch_is_ringed_only_on_a_change() {
        let mut app = game_app();
        app.update();
        assert!(app.world_mut().resource_mut::<MapPen>().choose(3));
        app.update();
        let swatches = |app: &mut App| {
            let world = app.world_mut();
            let mut query = world.query::<(&MapSwatch, &Node, &Outline, Ref<Node>, &BorderColor)>();
            let mut found = query
                .iter(world)
                .map(|(swatch, node, outline, tracked, border)| {
                    (
                        swatch.0,
                        node.border,
                        *outline,
                        tracked.last_changed(),
                        *border,
                    )
                })
                .collect::<Vec<_>>();
            found.sort_by_key(|(index, ..)| *index);
            found
        };
        let ringed = swatches(&mut app);
        let settings = MarkSettings::default();
        for (index, border, outline, _, colour) in &ringed {
            if *index == 3 {
                assert_eq!(*border, UiRect::all(Val::Px(2.0)));
                assert_eq!(
                    *outline,
                    Outline::new(Val::Px(2.0), Val::ZERO, ink(settings.keyline))
                );
                assert_eq!(*colour, BorderColor::all(ink(settings.fill)));
            } else {
                assert_eq!(*border, UiRect::all(Val::Px(1.0)), "swatch {index}");
                assert_eq!(
                    *outline,
                    Outline::new(Val::Px(0.0), Val::ZERO, Color::NONE),
                    "swatch {index}"
                );
                assert_eq!(*colour, BorderColor::all(ink(settings.keyline)));
            }
        }
        // An idle update marks no swatch's node changed.
        app.update();
        let idle = swatches(&mut app);
        let stamps = |swatches: &Vec<_>| {
            swatches
                .iter()
                .map(|(_, _, _, tick, _): &(u8, UiRect, Outline, _, BorderColor)| *tick)
                .collect::<Vec<_>>()
        };
        assert_eq!(stamps(&idle), stamps(&ringed));
    }

    #[test]
    fn a_closed_map_draws_nothing() {
        let mut app = game_app();
        app.world_mut().write_message(CloseFullMap);
        app.update();
        assert!(app.world().get_resource::<FullMapOpen>().is_none());
        let at = world_under(&app, Vec2::new(0.1, 0.1));
        let to = world_under(&app, Vec2::new(0.2, 0.1));
        app.world_mut().resource_mut::<MapPins>().place(at, "p");
        app.world_mut()
            .resource_mut::<MapStrokes>()
            .place(0, &[at, to]);
        app.update();
        app.update();
        assert!(drawn(&mut app).is_empty(), "no pin while the map is shut");
        assert!(ink_segments(&mut app).is_empty(), "no ink either");
        // Opened, it is drawn in that very update.
        app.world_mut().write_message(OpenFullMap);
        app.update();
        assert_eq!(drawn(&mut app).len(), 10, "the pin and its note");
        assert_eq!(ink_segments(&mut app).len(), 1, "the stroke's one bar");
    }

    #[test]
    fn a_note_lies_above_the_swatches() {
        // The palette sits over the sheet's bottom-left corner, so a pin there
        // would put its note under a swatch. The notes are lifted one layer
        // above the whole map overlay instead; a left press on a swatch is
        // still the swatch's, and a note is glyphs with a keyline, not an
        // opaque plate.
        let mut app = game_app();
        right_click(&mut app);
        assert!(typing(&app), "the note is open");
        let z = app.world().resource::<super::super::MapConfig>().0.full.z;
        let world = app.world_mut();
        let lifted: Vec<i32> = world
            .query_filtered::<&GlobalZIndex, With<MapPinNote>>()
            .iter(world)
            .map(|layer| layer.0)
            .collect();
        assert_eq!(lifted.len(), 9, "the note's nine text parts are drawn");
        assert!(
            lifted.iter().all(|layer| *layer == z + 1),
            "the notes lie one above the map overlay and its swatches: {lifted:?}"
        );
    }

    #[test]
    fn an_idle_frame_draws_the_same_pins_and_notes_again() {
        // `draw_pins` redraws when the pins or the open note change, so a frame
        // with no input may not report either as changed: otherwise an idle
        // open map (up to 64 pins, 640 entities) despawns and respawns every
        // pin and note every frame. A game's key capture that took the draft
        // mutably every frame a note is open would mark it changed on its own,
        // so the open-note and typed-letter legs are the regression.
        let mut app = game_app();
        // Off the frame's middle, where the right click below drops its note.
        let (first, second) = (world_under(&app, Vec2::new(-0.3, -0.3)), [1.0, 2.0]);
        app.world_mut()
            .resource_mut::<MapPins>()
            .place(first, "well");
        app.world_mut()
            .resource_mut::<MapPins>()
            .place(second, "the ford");
        app.update();
        let two = drawn(&mut app);
        assert_eq!(two.len(), 2 * (1 + 9), "two pins, each with its note");
        idle_frames(&mut app, &two, "an idle open map");
        // An open note is drawn too, and idle frames leave it alone as well.
        point_at(&mut app, Vec2::new(0.3, 0.2));
        right_click(&mut app);
        assert!(typing(&app));
        let open = drawn(&mut app);
        assert_eq!(open.len(), 3 * (1 + 9), "the note's pin and note too");
        idle_frames(&mut app, &open, "an idle open note");
        // A typed letter is input, so one redraw is right; the frames after it
        // are idle again and must not rebuild the note a second time.
        edit(&mut app, &[NoteKey::Text("a")]);
        app.update();
        let typed = drawn(&mut app);
        assert_eq!(typed.len(), 3 * (1 + 9));
        idle_frames(&mut app, &typed, "after a typed letter");
        assert!(note_texts(&mut app).contains(&"a_".to_string()));
    }

    #[test]
    fn an_idle_frame_with_a_note_open_and_a_stroke_marks_and_spawns_nothing() {
        // The map ended the stroke on every frame a note was open, by taking
        // the pen and the strokes mutably for nothing: with ink on the map, an
        // idle frame with a note open rebuilt every segment and every pin.
        let mut app = game_app();
        app.init_resource::<Touched>();
        app.add_systems(Update, touch_map_resources);
        let from = world_under(&app, Vec2::new(-0.3, -0.1));
        let to = world_under(&app, Vec2::new(-0.2, -0.1));
        app.world_mut()
            .resource_mut::<MapStrokes>()
            .place(0, &[from, to]);
        // A note on clear paper, away from the stroke.
        point_at(&mut app, Vec2::new(-0.3, 0.3));
        right_click(&mut app);
        assert!(typing(&app), "the note is open");
        let ink = ink_segments(&mut app);
        assert_eq!(ink.len(), 1, "the stroke's one segment");
        let pins = drawn(&mut app);
        assert_eq!(pins.len(), 1 + 9, "the open note's pin and note");
        app.world_mut().resource_mut::<Touched>().0 = 0;
        for frame in 0..5 {
            app.update();
            let touched = app.world().resource::<Touched>().0;
            assert_eq!(touched, 0, "idle frame {frame} reported the map changed");
            assert_eq!(
                ink_segments(&mut app),
                ink,
                "idle frame {frame} rebuilt ink"
            );
            assert_eq!(drawn(&mut app), pins, "idle frame {frame} rebuilt pins");
        }
    }

    #[test]
    fn all_nine_note_copies_have_the_same_layout_and_origin() {
        let mut app = game_app();
        let start = view(&app);
        let at = world_under_view(&app, start, Vec2::new(0.45, 0.0));
        let long = "MMMMMMMMMMMMMMMMMMMMMMMMMMMMMMMMMMMMMMMM";
        app.world_mut().resource_mut::<MapPins>().place(at, long);
        app.update();
        let size = Vec2::new(240.0, 22.0);
        measured_notes(&mut app, size);
        app.update();
        let world = app.world_mut();
        let mut notes = world.query::<(&PinNote, &Node, &TextLayout, &LabelOffset, &UiTransform)>();
        let copies = notes.iter(world).collect::<Vec<_>>();
        assert_eq!(copies.len(), 9);
        let (pin, layout, ..) = copies[0];
        let frame = Vec2::new(1000.0, 600.0);
        let origin_of = |note: &PinNote| {
            let on_frame = start.to_frame(note.0.to_array());
            let on_frame = [on_frame[0] * frame.x, on_frame[1] * frame.y];
            note_origin(on_frame, size.to_array(), frame.to_array())
        };
        let origin = origin_of(pin);
        assert!(origin[0] + size.x < 950.0);
        for (other, node, text_layout, offset, transform) in copies {
            assert_eq!(node, layout);
            assert_eq!(node.max_width, Val::Px(992.0));
            assert_eq!(text_layout.linebreak, LineBreak::WordOrCharacter);
            assert_eq!(origin_of(other), origin);
            assert_eq!(
                transform.translation,
                Val2::px(origin[0] + offset.0.x, origin[1] + offset.0.y)
            );
        }
    }

    #[derive(Resource, Default)]
    struct ChangedNotes(Vec<Entity>);

    /// Reads change detection inside the schedule: `App::update` clears the
    /// world's change trackers at the end of the frame.
    fn record_note_changes(
        notes: Query<(Entity, Ref<UiTransform>), With<PinNote>>,
        mut changed: ResMut<ChangedNotes>,
    ) {
        changed.0 = notes
            .iter()
            .filter_map(|(entity, transform)| transform.is_changed().then_some(entity))
            .collect();
        changed.0.sort_unstable();
    }

    fn note_change_app() -> (App, Vec<Entity>) {
        let mut app = game_app();
        app.init_resource::<ChangedNotes>()
            .add_systems(PostUpdate, record_note_changes.after(place_notes));
        let mut zoomed = view(&app);
        zoomed.zoom = 2.0;
        set_view(&mut app, zoomed);
        let area = app.world().resource::<super::super::MapConfig>().0.area;
        let on_screen = area.to_world(zoomed.to_map([0.95, 0.5]));
        let off_screen = area.to_world(zoomed.to_map([1.2, 0.5]));
        app.world_mut()
            .resource_mut::<MapPins>()
            .place(on_screen, "visible");
        app.world_mut()
            .resource_mut::<MapPins>()
            .place(off_screen, "off frame");
        app.update();
        measured_notes(&mut app, Vec2::new(100.0, 22.0));
        app.update();
        let world = app.world_mut();
        let mut visible = world
            .query::<(Entity, &PinNote)>()
            .iter(world)
            .filter_map(|(entity, pin)| {
                on_sheet(zoomed.to_frame(pin.0.to_array())).then_some(entity)
            })
            .collect::<Vec<_>>();
        visible.sort_unstable();
        assert_eq!(visible.len(), 9);
        assert_eq!(world.resource::<ChangedNotes>().0, visible);
        for (entity, shown) in world
            .query_filtered::<(Entity, &Visibility), With<PinNote>>()
            .iter(world)
        {
            assert_eq!(*shown == Visibility::Inherited, visible.contains(&entity));
        }
        (app, visible)
    }

    #[test]
    fn an_idle_second_note_placement_changes_no_transforms() {
        let (mut app, _) = note_change_app();
        app.update();
        assert!(app.world().resource::<ChangedNotes>().0.is_empty());
    }

    #[test]
    fn panning_and_resizing_change_only_the_affected_note_transforms() {
        let (mut app, visible) = note_change_app();
        let mut panned = view(&app);
        panned.centre[0] += 0.02;
        set_view(&mut app, panned);
        app.update();
        assert_eq!(app.world().resource::<ChangedNotes>().0, visible);
        app.update();
        assert!(app.world().resource::<ChangedNotes>().0.is_empty());
        let world = app.world_mut();
        let frame = world
            .query_filtered::<Entity, With<FullMapFrame>>()
            .single(world)
            .expect("frame");
        world
            .get_mut::<ComputedNode>(frame)
            .expect("frame size")
            .size
            .x = 150.0;
        app.update();
        assert_eq!(app.world().resource::<ChangedNotes>().0, visible);
        let world = app.world_mut();
        for node in world
            .query_filtered::<&Node, With<MapPinNote>>()
            .iter(world)
        {
            assert_eq!(node.max_width, Val::Px(142.0));
        }
        app.update();
        assert!(app.world().resource::<ChangedNotes>().0.is_empty());
    }

    #[test]
    fn a_press_move_release_draws_through_the_real_systems_frame_by_frame() {
        // The map's own `PreUpdate` input and its drawing set, with the ink on
        // the sheet: the live stroke is shown as it grows, the release keeps
        // it, and the frames after it are idle.
        let mut app = game_app();
        assert!(
            ink_segments(&mut app).is_empty(),
            "no strokes to begin with"
        );
        point_at(&mut app, Vec2::ZERO);
        press_left(&mut app);
        assert!(pen(&app).drawing(), "the press started a stroke");
        assert!(ink_segments(&mut app).is_empty(), "one point is no segment");
        point_at(&mut app, Vec2::new(0.1, 0.0));
        app.update();
        assert_eq!(ink_segments(&mut app).len(), 1, "the live segment");
        assert_eq!(
            ink_colours(&mut app),
            vec![(
                BackgroundColor(ink(INKS[0])),
                BorderColor::all(ink(KEYLINE))
            )],
            "the pen's default orange over the keyline"
        );
        point_at(&mut app, Vec2::new(0.2, 0.0));
        app.update();
        assert_eq!(ink_segments(&mut app).len(), 2, "the second live segment");
        assert!(strokes(&app).is_empty(), "not kept before the release");
        release_left(&mut app);
        app.update();
        assert!(!pen(&app).drawing(), "the release ends the pen");
        assert_eq!(strokes(&app).strokes().len(), 1);
        assert_eq!(
            strokes(&app).strokes()[0].points.len(),
            2,
            "a straight line"
        );
        let kept = strokes(&app).strokes()[0].clone();
        let first = ink_segments(&mut app);
        assert_eq!(first.len(), 1, "the kept stroke's one segment");
        for frame in 0..4 {
            app.update();
            assert_eq!(ink_segments(&mut app), first, "idle frame {frame}");
            assert_eq!(strokes(&app).strokes()[0], kept, "idle frame {frame}");
        }
    }

    #[test]
    fn an_idle_map_and_a_slide_draw_no_new_stroke_nodes_but_a_zoom_does() {
        // The ink is rebuilt when a stroke changes, the map opens or the zoom
        // changes; a slide at a constant zoom moves the sheet, and the stroke
        // with it, without redrawing a single node.
        let mut app = game_app();
        draw_stroke(&mut app, Vec2::ZERO, Vec2::new(0.1, 0.0));
        app.update();
        let first = ink_segments(&mut app);
        let first_sizes = ink_sizes(&mut app);
        assert_eq!(first.len(), 1);
        for frame in 0..5 {
            app.update();
            assert_eq!(ink_segments(&mut app), first, "idle frame {frame}");
            assert_eq!(ink_sizes(&mut app), first_sizes, "idle frame {frame}");
        }
        let start = view(&app);
        let mut slid = start;
        slid.centre[0] = (slid.centre[0] + 0.01).clamp(0.0, 1.0);
        set_view(&mut app, slid);
        app.update();
        assert_eq!(
            ink_segments(&mut app),
            first,
            "a slide at one zoom redraws nothing"
        );
        assert_eq!(ink_sizes(&mut app), first_sizes);
        let mut closer = start;
        closer.zoom = (start.zoom * 2.0).min(4.0);
        set_view(&mut app, closer);
        app.update();
        let zoomed = ink_segments(&mut app);
        assert_eq!(
            zoomed.len(),
            first.len(),
            "the same stroke, the same one bar"
        );
        assert_ne!(
            ink_sizes(&mut app),
            first_sizes,
            "a zoom rebuilds the pixels longer"
        );
    }
}
