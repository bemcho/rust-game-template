//! The player's marks on the full map: what holds them, the two sheet layers
//! they hang on, the pin's image, the swatches and the nine-copy label of a
//! note. The pointer is in `gestures`, the drawing in `draw`.

use bevy::prelude::*;

use super::layers::layer_image;
use super::{Config, MarkSettings};
use crate::look::{PIN_IMAGE, pin_image};
use crate::pen::{Pen, SWATCH, SWATCH_GAP, SWATCH_MARGIN};
use crate::pins::{Draft, NoteKey, Pins};
use crate::strokes::{PEN_COLOURS, Strokes};

/// The player's pins and their notes. Save them with `to_lines(key)` and
/// restore them with `from_lines(key, lines)`.
#[derive(Resource, Clone, Debug, Default, PartialEq, Deref, DerefMut)]
pub struct MapPins(pub Pins);

/// The player's strokes. Save them with `to_lines(key)` and restore them with
/// `from_lines(key, lines)`.
#[derive(Resource, Clone, Debug, Default, PartialEq, Deref, DerefMut)]
pub struct MapStrokes(pub Strokes);

/// The pen's chosen colour and the stroke being drawn. [`Pen::choose`] picks a
/// colour from the game's own keys.
#[derive(Resource, Clone, Debug, Default, PartialEq, Deref, DerefMut)]
pub struct MapPen(pub Pen);

/// The note being typed for a new pin, if any. The map opens it with a right
/// click and closes it when the map closes; between, only the game changes it:
/// while [`Self::typing`], the game's key capture takes the keyboard and calls
/// [`Self::edit`], only on a frame with a key press, since taking the resource
/// mutably redraws every pin.
#[derive(Resource, Clone, Debug, Default, PartialEq)]
pub struct MapDraft {
    draft: Option<Draft>,
}

impl MapDraft {
    /// Whether a note is open and takes the keyboard.
    pub fn typing(&self) -> bool {
        self.draft.is_some()
    }

    /// The note and where its pin goes, while one is open.
    pub fn draft(&self) -> Option<&Draft> {
        self.draft.as_ref()
    }

    /// Opens a note for a pin at the world point `at`.
    pub fn open(&mut self, at: [f32; 2]) {
        self.draft = Some(Draft::new(at));
    }

    /// Drops the note, and writes nothing when none is open. Taking the
    /// resource mutably marks it changed whatever this does: call it only
    /// while [`Self::typing`].
    pub fn close(&mut self) {
        if self.draft.is_some() {
            self.draft = None;
        }
    }

    /// Feeds the note the game's keys of a frame (see [`Draft::edit`]), and
    /// closes it when it ends: a pin placed by `Keep`, none by `Drop`.
    pub fn edit<'a>(&mut self, keys: impl IntoIterator<Item = NoteKey<'a>>, pins: &mut Pins) {
        let kept = self
            .draft
            .as_mut()
            .is_some_and(|draft| draft.edit(keys, pins));
        if !kept {
            self.draft = None;
        }
    }
}

/// The full sheet's layer of strokes: over the fog and the game's
/// [`SheetLayer::UnderFog`](super::SheetLayer) nodes, under its `OverFog` ones.
#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MapInkLayer;

/// The full sheet's layer of pins, over everything on the sheet.
#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MapPinLayer;

/// A colour swatch in the full map's frame: the pen's colour it picks.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct MapSwatch(pub u8);

/// One segment of a stroke's ink: a rounded bar in the pen's colour with a
/// keyline round it.
#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MapInkSegment;

/// A pin on the [`MapPinLayer`].
#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MapPin;

/// On each of the nine copies of a note, and of a pin's note being typed.
#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MapPinNote;

/// The immutable keyline offset of a label copy, in logical pixels: a movable
/// label adds its placement to this rather than to last frame's translation.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct LabelOffset(pub Vec2);

/// The pin's image, made at start-up.
#[derive(Resource)]
pub(crate) struct MarkImages {
    pub pin: Handle<Image>,
}

/// Makes the pin's image from the settings' two colours.
pub(super) fn create_pin_image(
    mut commands: Commands,
    config: Res<Config>,
    mut images: ResMut<Assets<Image>>,
) {
    let Some(marks) = &config.0.marks else {
        return;
    };
    let data = pin_image(marks.keyline, marks.pin);
    let pin = images.add(layer_image(PIN_IMAGE as u32, data));
    commands.insert_resource(MarkImages { pin });
}

/// An sRGB triple as a UI colour.
pub(super) fn ink(rgb: [u8; 3]) -> Color {
    Color::srgb_u8(rgb[0], rgb[1], rgb[2])
}

/// The eight directions a label's keyline is stamped in: a `TextShadow` draws
/// one offset copy, so a thick outline around the fill is eight of them.
const KEYLINE_RING: [(f32, f32); 8] = [
    (-1.0, -1.0),
    (0.0, -1.0),
    (1.0, -1.0),
    (-1.0, 0.0),
    (1.0, 0.0),
    (-1.0, 1.0),
    (0.0, 1.0),
    (1.0, 1.0),
];

/// How thick a label's keyline is: about a tenth of its type, never thinner
/// than a pixel.
fn keyline_width(size: f32) -> f32 {
    (size * 0.11).max(1.0)
}

/// Spawns `text` under `parent` as one readable label: the bright fill over a
/// thick dark keyline, eight offset copies of the same text (a `TextShadow`
/// draws one), so it reads over pale paper and black fog alike. `layout` places
/// it, and `colours` are the keyline's and the fill's. Every copy carries
/// `marked` and a [`LabelOffset`]. Returns the fill, the one part a caller can
/// tag further.
///
/// All nine copies share one `Node`: the same spot and the same margin, so
/// every copy is laid out in the same available width and a long note wraps on
/// the same word in its outline as in its fill. The keyline's offsets are
/// `UiTransform` translations applied by layout, which move a node without
/// changing what it wraps at; a margin per copy would give each a different
/// width.
pub fn spawn_keyline_label<M: Bundle + Clone>(
    commands: &mut Commands,
    parent: Entity,
    layout: Node,
    text: &str,
    size: f32,
    [keyline, fill]: [[u8; 3]; 2],
    marked: M,
) -> Entity {
    let font = TextFont {
        font_size: FontSize::Px(size),
        ..default()
    };
    let width = keyline_width(size);
    let parts = KEYLINE_RING
        .into_iter()
        .map(|(dx, dy)| ((dx, dy), keyline, false))
        .chain([((0.0, 0.0), fill, true)]);
    let mut filled = Entity::PLACEHOLDER;
    for ((dx, dy), rgb, is_fill) in parts {
        let part = commands
            .spawn((
                marked.clone(),
                Text::new(text),
                font.clone(),
                TextColor(ink(rgb)),
                layout.clone(),
                LabelOffset(Vec2::new(dx * width, dy * width)),
                UiTransform {
                    translation: Val2::px(dx * width, dy * width),
                    ..UiTransform::IDENTITY
                },
                ChildOf(parent),
            ))
            .id();
        if is_fill {
            filled = part;
        }
    }
    filled
}

/// The five colour swatches in the map frame, along its bottom-left, the
/// chosen one ringed: `chosen` is the pen's colour, which outlives a map that
/// is closed and opened again while the pen keeps it.
pub(super) fn spawn_swatches(
    frame: &mut ChildSpawnerCommands,
    chosen: u8,
    settings: &MarkSettings,
) {
    for index in 0..PEN_COLOURS as u8 {
        let selected = index == chosen;
        frame.spawn((
            MapSwatch(index),
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(SWATCH_MARGIN + index as f32 * (SWATCH + SWATCH_GAP)),
                bottom: Val::Px(SWATCH_MARGIN),
                width: Val::Px(SWATCH),
                height: Val::Px(SWATCH),
                border: UiRect::all(Val::Px(if selected { 2.0 } else { 1.0 })),
                ..default()
            },
            BackgroundColor(ink(settings.inks[index as usize])),
            BorderColor::all(ink(if selected {
                settings.fill
            } else {
                settings.keyline
            })),
            Outline::new(
                Val::Px(if selected { 2.0 } else { 0.0 }),
                Val::ZERO,
                if selected {
                    ink(settings.keyline)
                } else {
                    Color::NONE
                },
            ),
        ));
    }
}

/// The apps and the hand the tests of the marks share: a map shaped like a
/// wide painted one, open under a 1000 x 600 frame, and a pointer to move over
/// it.
#[cfg(test)]
pub(super) mod rig {
    use bevy::input::ButtonState;
    use bevy::input::mouse::{AccumulatedMouseScroll, MouseButtonInput};
    use bevy::ui::RelativeCursorPosition;
    use bevy::window::{CursorLeft, WindowFocused};

    use super::super::full::{FullMapFrame, FullMapOpen, OpenFullMap};
    use super::super::layers::Sheet;
    use super::super::{FullMap, FullMapView, MapHit, MapPlugin, MapSystems, headless};
    use super::*;
    use crate::area::MapArea;
    use crate::view::MapView;

    /// The share of the sheet the frame shows at zoom 1, on each axis: the
    /// painted map's 1408 x 768 pixels of a 1440 pixel sheet.
    pub const SPAN: [f32; 2] = [1408.0 / 1440.0, 768.0 / 1440.0];

    /// A plugin with the marks on, as they need it: the frame's rectangle for
    /// the pointer, no drag to pan.
    pub fn marked() -> MapPlugin {
        MapPlugin {
            hit: MapHit::Bounds,
            full: FullMap {
                drag_pan: None,
                ..FullMap::default()
            },
            marks: Some(MarkSettings::default()),
            background_pixels: 16,
            ..MapPlugin::new(MapArea::centred(256.0))
        }
    }

    /// The same on a turned 3,456 m map whose frame shows [`SPAN`] of it and
    /// opens on a point 2.4 m off the middle: the middle of the painted map.
    pub fn framed() -> MapPlugin {
        MapPlugin {
            area: MapArea {
                turned: true,
                ..MapArea::centred(1440.0 * 2.4)
            },
            full: FullMap {
                span: SPAN,
                home: Some([2.4, -2.4]),
                drag_pan: None,
                ..FullMap::default()
            },
            ..marked()
        }
    }

    /// The `framed` map, open, laid out 1000 x 600 with the pointer at the
    /// frame's middle. Nothing hides the presses from the game: the crate
    /// leaves them as they are.
    pub fn marks_app() -> App {
        open_app(framed())
    }

    /// Any plugin, with its map open under the same frame.
    pub fn open_app(plugin: MapPlugin) -> App {
        let mut app = headless(plugin);
        app.update();
        let world = app.world_mut();
        let frame = world
            .query_filtered::<Entity, With<FullMapFrame>>()
            .single(world)
            .expect("the map's frame");
        world.entity_mut(frame).insert((
            RelativeCursorPosition {
                cursor_over: true,
                normalized: Some(Vec2::ZERO),
            },
            ComputedNode {
                size: Vec2::new(1000.0, 600.0),
                inverse_scale_factor: 1.0,
                ..default()
            },
        ));
        app.world_mut().write_message(OpenFullMap);
        app.update();
        app
    }

    /// The `framed` map under a game that hides what the map took: see
    /// [`game_app_with`].
    pub fn game_app() -> App {
        game_app_with(framed())
    }

    /// Any plugin, open under the same frame, with a game that hides what the
    /// map took, as the crate asks: after `MapSystems::Input`, while the
    /// pointer is over the open map, the left and right presses are reset and
    /// the wheel is zeroed. The headless app has no `InputPlugin`, so without
    /// this a press stays `just_pressed` in every later frame.
    pub fn game_app_with(plugin: MapPlugin) -> App {
        let mut app = open_app(plugin);
        app.add_systems(PreUpdate, hide_the_maps_input.after(MapSystems::Input));
        app
    }

    fn hide_the_maps_input(
        open: Option<Res<FullMapOpen>>,
        frames: Query<&RelativeCursorPosition, With<FullMapFrame>>,
        mut mouse: ResMut<ButtonInput<MouseButton>>,
        mut scroll: ResMut<AccumulatedMouseScroll>,
    ) {
        if open.is_none() || !frames.iter().any(|cursor| cursor.cursor_over) {
            return;
        }
        if scroll.delta.y != 0.0 {
            scroll.delta = Vec2::ZERO;
        }
        for button in [MouseButton::Left, MouseButton::Right] {
            if mouse.just_pressed(button) {
                mouse.reset(button);
            }
        }
    }

    pub fn pen(app: &App) -> &Pen {
        &app.world().resource::<MapPen>().0
    }

    pub fn strokes(app: &App) -> &Strokes {
        &app.world().resource::<MapStrokes>().0
    }

    pub fn pins(app: &App) -> &Pins {
        &app.world().resource::<MapPins>().0
    }

    pub fn typing(app: &App) -> bool {
        app.world().resource::<MapDraft>().typing()
    }

    pub fn view(app: &App) -> MapView {
        app.world().resource::<FullMapView>().0
    }

    /// The points of the stroke in flight, if one is.
    pub fn in_flight(app: &App) -> Option<usize> {
        pen(app).stroke().map(|stroke| stroke.points.len())
    }

    /// The world point under a point of the frame (0 is the middle, as the
    /// pointer reports it) at the view the app shows.
    pub fn world_under(app: &App, normalized: Vec2) -> [f32; 2] {
        world_under_view(app, view(app), normalized)
    }

    pub fn world_under_view(app: &App, view: MapView, normalized: Vec2) -> [f32; 2] {
        let area = app.world().resource::<super::super::Config>().0.area;
        let at = normalized + Vec2::splat(0.5);
        area.to_world(view.to_map(at.to_array()))
    }

    /// Moves the pointer on the frame, keeping it over it.
    pub fn point_at(app: &mut App, normalized: Vec2) {
        let mut cursors = app.world_mut().query::<&mut RelativeCursorPosition>();
        for mut cursor in cursors.iter_mut(app.world_mut()) {
            cursor.normalized = Some(normalized);
        }
    }

    /// Puts the pointer over the frame or off it.
    pub fn hover(app: &mut App, over: bool, normalized: Vec2) {
        let mut cursors = app.world_mut().query::<&mut RelativeCursorPosition>();
        for mut cursor in cursors.iter_mut(app.world_mut()) {
            cursor.cursor_over = over;
            cursor.normalized = Some(normalized);
        }
    }

    pub fn press_left(app: &mut App) {
        app.world_mut()
            .resource_mut::<ButtonInput<MouseButton>>()
            .press(MouseButton::Left);
        app.update();
    }

    /// The left button's release as `bevy_input` forwards it: a message.
    pub fn release_left(app: &mut App) {
        app.world_mut().write_message(MouseButtonInput {
            button: MouseButton::Left,
            state: ButtonState::Released,
            window: Entity::PLACEHOLDER,
        });
    }

    /// The left button's press as `bevy_input` forwards it: a message, so the
    /// frame's backlog holds what a real one would.
    pub fn press_message(app: &mut App) {
        app.world_mut().write_message(MouseButtonInput {
            button: MouseButton::Left,
            state: ButtonState::Pressed,
            window: Entity::PLACEHOLDER,
        });
    }

    pub fn right_click(app: &mut App) {
        let mut mouse = app.world_mut().resource_mut::<ButtonInput<MouseButton>>();
        mouse.release(MouseButton::Right);
        mouse.clear();
        mouse.press(MouseButton::Right);
        app.update();
    }

    /// A press and its release delivered together, as a click shorter than a
    /// frame (or a hitch's backlog) arrives: `ButtonInput` keeps `just_pressed`
    /// after the release has cleared `pressed`, and the release message is in
    /// the same frame. Runs that frame.
    pub fn click_in_one_frame(app: &mut App) {
        {
            let mut mouse = app.world_mut().resource_mut::<ButtonInput<MouseButton>>();
            mouse.clear();
            mouse.press(MouseButton::Left);
            mouse.release(MouseButton::Left);
        }
        release_left(app);
        app.update();
    }

    /// The window gained or lost focus (`bevy_window`'s own message).
    pub fn window_focus(app: &mut App, focused: bool) {
        app.world_mut().write_message(WindowFocused {
            window: Entity::PLACEHOLDER,
            focused,
        });
    }

    /// The pointer left the window (`bevy_window`'s own message).
    pub fn cursor_leaves(app: &mut App) {
        app.world_mut().write_message(CursorLeft {
            window: Entity::PLACEHOLDER,
        });
    }

    /// A left press and the window taking the pointer away in the same frame:
    /// `ButtonInput` reads down and the window's message is written before the
    /// frame runs, as after a hitch or an Alt-Tab mid-click.
    pub fn press_and_lose_in_one_frame(app: &mut App, lose: impl FnOnce(&mut App)) {
        app.world_mut()
            .resource_mut::<ButtonInput<MouseButton>>()
            .press(MouseButton::Left);
        lose(app);
        app.update();
    }

    /// Five wheel notches in, over the frame.
    pub fn zoom_in(app: &mut App) {
        app.world_mut()
            .resource_mut::<AccumulatedMouseScroll>()
            .delta = Vec2::new(0.0, 5.0);
        app.update();
    }

    /// Presses at `from` and moves to `to` (normalized frame positions, 0 the
    /// middle), leaving the button down: a stroke in flight.
    pub fn start_stroke(app: &mut App, from: Vec2, to: Vec2) {
        point_at(app, from);
        press_left(app);
        point_at(app, to);
        app.update();
    }

    /// A whole stroke: press, move, release, a frame at each.
    pub fn draw_stroke(app: &mut App, from: Vec2, to: Vec2) {
        start_stroke(app, from, to);
        release_left(app);
        app.update();
    }

    /// Where and how large the sheet is drawn in the frame.
    pub fn sheet_node(app: &mut App) -> (Val, Val, Val, Val) {
        let world = app.world_mut();
        let sheet = world
            .query_filtered::<Entity, With<Sheet>>()
            .single(world)
            .expect("the sheet");
        let node = world.get::<Node>(sheet).expect("the sheet's node");
        (node.left, node.top, node.width, node.height)
    }

    /// The game's key capture, as far as a test needs it: the note takes the
    /// keys it is given.
    pub fn edit(app: &mut App, keys: &[NoteKey]) {
        let world = app.world_mut();
        world.resource_scope(|world, mut draft: Mut<MapDraft>| {
            let mut pins = world.resource_mut::<MapPins>();
            draft.edit(keys.iter().copied(), &mut pins.0);
        });
    }

    /// A pin with a note of one letter.
    pub fn place_pin(app: &mut App, at: [f32; 2]) {
        app.world_mut().resource_mut::<MapPins>().place(at, "p");
    }

    pub fn pin_at(app: &App, index: usize) -> [f32; 2] {
        pins(app).pins()[index].at
    }

    pub fn set_view(app: &mut App, view: MapView) {
        app.insert_resource(FullMapView(view));
    }
}

#[cfg(test)]
mod tests {
    use bevy::ecs::schedule::ScheduleLabel;
    use bevy::ecs::system::RunSystemOnce;
    use bevy::picking::Pickable;

    use super::super::fog::MapFogLayer;
    use super::super::full::FullMapFrame;
    use super::super::layers::{Sheet, fill_parent};
    use super::super::sheet::SheetLayer;
    use super::super::{MapHit, MapPlugin, MapSystems, headless};
    use super::rig::marked;
    use super::*;
    use crate::area::MapArea;
    use crate::fog::FogStyle;
    use crate::look::{FILL, INKS, KEYLINE, PIN_CROSS};

    fn app(plugin: MapPlugin) -> App {
        let mut app = headless(plugin);
        app.update();
        app
    }

    fn children(app: &App, of: Entity) -> Vec<Entity> {
        let children = app.world().get::<Children>(of);
        children.map(|c| c.to_vec()).unwrap_or_default()
    }

    fn sheet(app: &mut App) -> Entity {
        let mut sheets = app.world_mut().query_filtered::<Entity, With<Sheet>>();
        sheets.single(app.world()).unwrap()
    }

    fn frame(app: &mut App) -> Entity {
        let mut frames = app
            .world_mut()
            .query_filtered::<Entity, With<FullMapFrame>>();
        frames.single(app.world()).unwrap()
    }

    /// The names of what is on the full sheet, in order.
    fn sheet_layers(app: &mut App) -> Vec<&'static str> {
        let sheet = sheet(app);
        let world = app.world();
        children(app, sheet)
            .into_iter()
            .map(|layer| {
                let layer = world.entity(layer);
                if layer.contains::<MapFogLayer>() {
                    "fog"
                } else if layer.contains::<MapInkLayer>() {
                    "ink"
                } else if layer.contains::<MapPinLayer>() {
                    "pins"
                } else {
                    match layer.get::<SheetLayer>() {
                        Some(SheetLayer::UnderFog) => "under",
                        Some(SheetLayer::OverFog) => "over",
                        None => "?",
                    }
                }
            })
            .collect()
    }

    #[test]
    fn without_marks_the_map_is_todays() {
        let plugin = MapPlugin::new(MapArea::centred(256.0));
        assert_eq!(plugin.marks, None);
        let mut app = app(MapPlugin {
            background_pixels: 16,
            ..plugin
        });
        let world = app.world();
        assert!(!world.contains_resource::<MapPins>());
        assert!(!world.contains_resource::<MapStrokes>());
        assert!(!world.contains_resource::<MapPen>());
        assert!(!world.contains_resource::<MapDraft>());
        assert!(!world.contains_resource::<MarkImages>());
        assert_eq!(sheet_layers(&mut app), ["under", "over"]);
        let mut swatches = app.world_mut().query::<&MapSwatch>();
        assert_eq!(swatches.iter(app.world()).count(), 0);
        let frame = frame(&mut app);
        assert_eq!(children(&app, frame).len(), 1, "the panel alone");
    }

    #[test]
    fn the_default_marks_are_the_documented_palette() {
        let MarkSettings {
            keyline,
            fill,
            pin,
            inks,
            caret,
            undo,
        } = MarkSettings::default();
        assert_eq!(keyline, [10, 10, 12]);
        assert_eq!(fill, [245, 243, 235]);
        assert_eq!(pin, [86, 180, 233]);
        assert_eq!(
            inks,
            [
                [0xE6, 0x9F, 0x00],
                [0x56, 0xB4, 0xE9],
                [0x00, 0x9E, 0x73],
                [0xF0, 0xE4, 0x42],
                [0xCC, 0x79, 0xA7],
            ]
        );
        assert_eq!(caret, "_");
        assert_eq!(undo, Some(KeyCode::Backspace));
        assert_eq!((keyline, fill, pin, inks), (KEYLINE, FILL, PIN_CROSS, INKS));
    }

    #[test]
    fn the_sheet_holds_ink_under_and_pins_over_the_games_layer() {
        let fogged = MapPlugin {
            fog: Some(FogStyle {
                dark: [20, 22, 26],
                light: [60, 62, 70],
                seed: 1,
            }),
            ..marked()
        };
        let mut with = app(fogged);
        assert_eq!(
            sheet_layers(&mut with),
            ["under", "fog", "ink", "over", "pins"]
        );
        let mut without = app(marked());
        assert_eq!(sheet_layers(&mut without), ["under", "ink", "over", "pins"]);
        let sheet = sheet(&mut without);
        for layer in children(&without, sheet) {
            let world = without.world();
            assert_eq!(world.get::<Node>(layer), Some(&fill_parent()));
            assert_eq!(world.get::<Pickable>(layer), Some(&Pickable::IGNORE));
        }
    }

    #[test]
    fn five_swatches_sit_in_the_frame_after_the_panel_and_the_first_is_ringed() {
        let mut app = app(marked());
        let frame = frame(&mut app);
        let kids = children(&app, frame);
        assert_eq!(kids.len(), 6, "the panel, then five swatches");
        let inks = MarkSettings::default().inks;
        for (index, &swatch) in kids[1..].iter().enumerate() {
            let entity = app.world().entity(swatch);
            assert_eq!(entity.get::<MapSwatch>(), Some(&MapSwatch(index as u8)));
            let node = entity.get::<Node>().unwrap();
            assert_eq!(node.position_type, PositionType::Absolute);
            assert_eq!(node.left, Val::Px(8.0 + 30.0 * index as f32));
            assert_eq!(node.bottom, Val::Px(8.0));
            assert_eq!((node.width, node.height), (Val::Px(24.0), Val::Px(24.0)));
            assert_eq!(
                entity.get::<BackgroundColor>(),
                Some(&BackgroundColor(ink(inks[index])))
            );
            let ringed = index == 0;
            assert_eq!(
                node.border,
                UiRect::all(Val::Px(if ringed { 2.0 } else { 1.0 }))
            );
            let outline = entity.get::<Outline>().unwrap();
            let wanted = if ringed {
                Outline::new(Val::Px(2.0), Val::ZERO, ink(KEYLINE))
            } else {
                Outline::new(Val::Px(0.0), Val::ZERO, Color::NONE)
            };
            assert_eq!(*outline, wanted);
            let border = if ringed { FILL } else { KEYLINE };
            assert_eq!(
                entity.get::<BorderColor>(),
                Some(&BorderColor::all(ink(border)))
            );
        }
    }

    #[test]
    fn the_pin_image_is_the_shapes_pixels() {
        let app = app(marked());
        let handle = app.world().resource::<MarkImages>().pin.clone();
        let image = app
            .world()
            .resource::<Assets<Image>>()
            .get(&handle)
            .unwrap();
        assert_eq!((image.width(), image.height()), (32, 32));
        let wanted = pin_image(KEYLINE, PIN_CROSS);
        assert_eq!(image.data.as_deref(), Some(wanted.as_slice()));
    }

    #[test]
    fn a_label_is_eight_keyline_copies_and_a_fill_with_one_layout() {
        // The outline is nine copies of one text. Each must be laid out in the
        // same available width, or a note near a wrapping threshold wraps
        // differently per copy and the outline drifts off its fill; the copies
        // are moved by UI transforms, which change nothing they wrap at.
        let mut app = App::new();
        app.add_plugins(MinimalPlugins);
        let parent = app.world_mut().spawn_empty().id();
        let size = 13.0;
        let fill = app
            .world_mut()
            .run_system_once(move |mut commands: Commands| {
                spawn_keyline_label(
                    &mut commands,
                    parent,
                    Node {
                        position_type: PositionType::Absolute,
                        ..default()
                    },
                    "a forty character note along the paper edge ok",
                    size,
                    [KEYLINE, FILL],
                    MapPinNote,
                )
            })
            .expect("spawns the label");
        app.world_mut().flush();
        let world = app.world_mut();
        let parts = world
            .query_filtered::<(Entity, &Node, &UiTransform, &LabelOffset), With<MapPinNote>>()
            .iter(world)
            .map(|(entity, node, transform, offset)| (entity, node.clone(), *transform, *offset))
            .collect::<Vec<_>>();
        assert_eq!(parts.len(), KEYLINE_RING.len() + 1, "a ring and a fill");
        let layout = parts[0].1.clone();
        for (_, node, _, _) in &parts {
            assert_eq!(*node, layout, "every copy shares one layout");
        }
        let width = keyline_width(size);
        let offsets = parts
            .iter()
            .map(|(_, _, transform, _)| transform.translation)
            .collect::<Vec<_>>();
        assert!(
            offsets.contains(&Val2::ZERO),
            "the fill sits at the label's own spot"
        );
        for (index, offset) in offsets.iter().enumerate() {
            for later in offsets.iter().skip(index + 1) {
                assert_ne!(offset, later, "each copy is offset its own way");
            }
            for axis in [offset.x, offset.y] {
                match axis {
                    Val::Px(px) => assert!(
                        px.abs() <= width + 1e-4,
                        "a copy {px} px out, past the {width} px keyline"
                    ),
                    other => panic!("an offset in {other:?}, not in pixels"),
                }
            }
        }
        for (_, _, transform, offset) in &parts {
            assert_eq!(
                transform.translation,
                Val2::px(offset.0.x, offset.0.y),
                "the offset component says where the copy sits"
            );
        }
        let (zero, _) = parts
            .iter()
            .map(|(entity, _, _, offset)| (*entity, offset.0))
            .find(|(_, offset)| *offset == Vec2::ZERO)
            .unwrap();
        assert_eq!(fill, zero, "the fill is the copy that is returned");
        let colour = |entity| app.world().get::<TextColor>(entity).unwrap().0;
        assert_eq!(colour(fill), ink(FILL));
        let ring = parts.iter().filter(|(e, ..)| *e != fill);
        assert!(ring.into_iter().all(|(e, ..)| colour(*e) == ink(KEYLINE)));
    }

    #[test]
    fn bad_marks_settings_name_the_field() {
        let bad = |plugin: MapPlugin| plugin.validate().unwrap_err();
        let picking = MapPlugin {
            hit: MapHit::Picking,
            ..marked()
        };
        assert!(bad(picking).contains("MapPlugin.marks"));
        for button in [MouseButton::Left, MouseButton::Right] {
            let plugin = MapPlugin {
                full: super::super::FullMap {
                    drag_pan: Some(button),
                    ..Default::default()
                },
                ..marked()
            };
            let error = bad(plugin);
            assert!(error.contains("MapPlugin.marks"), "{error}");
            assert!(error.contains(&format!("{button:?}")), "{error}");
        }
        let shallow = MapPlugin {
            zoom_max: 1.0,
            ..marked()
        };
        assert!(bad(shallow).contains("MapPlugin.marks"));
        for pan in [None, Some(MouseButton::Middle)] {
            let plugin = MapPlugin {
                full: super::super::FullMap {
                    drag_pan: pan,
                    ..Default::default()
                },
                ..marked()
            };
            assert_eq!(plugin.validate(), Ok(()), "{pan:?}");
        }
        // Without the marks none of it matters.
        let plain = MapPlugin {
            marks: None,
            zoom_max: 1.0,
            ..MapPlugin::new(MapArea::centred(256.0))
        };
        assert_eq!(plain.validate(), Ok(()));
    }

    #[test]
    fn the_draft_opens_edits_and_closes() {
        let mut app = app(marked());
        let draft = |app: &App| app.world().resource::<MapDraft>().clone();
        assert!(!draft(&app).typing());
        app.world_mut().resource_mut::<MapDraft>().open([1.0, 2.0]);
        assert!(draft(&app).typing());
        assert_eq!(draft(&app).draft().map(|d| d.at()), Some([1.0, 2.0]));

        let world = app.world_mut();
        let mut state =
            bevy::ecs::system::SystemState::<(ResMut<MapDraft>, ResMut<MapPins>)>::new(world);
        let (mut draft_now, mut pins) = state.get_mut(world).unwrap();
        draft_now.edit([NoteKey::Text("ab"), NoteKey::Keep], &mut pins.0);
        assert!(!draft_now.typing(), "Keep ends the note");
        let placed = pins.pins();
        assert_eq!(placed.len(), 1);
        assert_eq!((placed[0].at, placed[0].note.as_str()), ([1.0, 2.0], "ab"));

        // Closing a closed draft writes nothing.
        let mut closed = MapDraft::default();
        closed.close();
        assert_eq!(closed, MapDraft::default());
        let mut open = MapDraft::default();
        open.open([0.0, 0.0]);
        open.close();
        assert_eq!(open, MapDraft::default());
        // A key with no note open is nothing.
        let mut pins = Pins::default();
        closed.edit([NoteKey::Keep], &mut pins);
        assert!(pins.pins().is_empty());
    }

    #[test]
    fn the_marks_set_runs_after_the_slide() {
        #[derive(Resource, Default)]
        struct Order(Vec<&'static str>);
        let plugin = MapPlugin {
            open_schedule: Update.intern(),
            ..marked()
        };
        let mut app = headless(plugin);
        app.init_resource::<Order>().add_systems(
            Update,
            (
                (|mut order: ResMut<Order>| order.0.push("marks")).in_set(MapSystems::Marks),
                (|mut order: ResMut<Order>| order.0.push("slide")).in_set(MapSystems::Slide),
                (|mut order: ResMut<Order>| order.0.push("open")).in_set(MapSystems::Open),
            ),
        );
        app.update();
        assert_eq!(
            app.world().resource::<Order>().0,
            ["open", "slide", "marks"]
        );
    }
}
