//! The Bevy side: the plugin and its config, the system sets and the stats.
//! The images and panels are in `layers`, the background in `background`, the
//! dots and the camera's outline in `repaint`, the pointer and clicks in
//! `input`, the full map, its opening and its key slide in `full`, the game's
//! nodes on it in `sheet`, its fog of war in `fog`, the player's pins and pen in
//! `marks`.

mod background;
mod draw;
mod fog;
mod full;
mod gestures;
mod input;
mod layers;
mod marks;
mod repaint;
mod sheet;

use std::ops::RangeInclusive;
use std::time::Duration;

use bevy::asset::AssetEventSystems;
use bevy::camera::CameraUpdateSystems;
use bevy::camera::visibility::VisibilitySystems;
use bevy::ecs::schedule::{InternedScheduleLabel, ScheduleLabel};
use bevy::input::InputSystems;
use bevy::input::mouse::MouseButtonInput;
use bevy::picking::PickingSystems;
use bevy::prelude::*;
use bevy::transform::TransformSystems;
use bevy::ui::UiSystems;
use bevy::window::{CursorLeft, WindowFocused};

use crate::area::MapArea;
use crate::fog::FogStyle;
use crate::look;
use crate::strokes::PEN_COLOURS;
use crate::survey::Survey;
use crate::view::MapView;

pub use background::{MapBackground, SetMapBackground};
pub use fog::MapFogLayer;
pub use full::{CloseFullMap, FullMapChrome, FullMapFrame, FullMapOpen, OpenFullMap, map_closed};
pub use gestures::{MarkHand, end_pen_stroke};
pub use input::{MapClicked, MapPointer, pointer_off_map};
pub use layers::Minimap;
pub use marks::{
    LabelOffset, MapDraft, MapInkLayer, MapInkSegment, MapPen, MapPin, MapPinLayer, MapPinNote,
    MapPins, MapStrokes, MapSwatch, spawn_keyline_label,
};
pub use repaint::{MapCamera, MapDot};
pub use sheet::{MapAnchor, SheetLayer};

/// The sides a layer or the background may have, in pixels.
const PIXELS: RangeInclusive<u32> = 16..=4096;
/// The sides a dot may have, in layer pixels.
const DOT: RangeInclusive<u32> = 1..=16;

/// A minimap in every [`Minimap`] node and a full map on [`OpenFullMap`], both
/// showing the square `area`. Add it after `DefaultPlugins`. The game needs
/// Bevy's `ui_picking` feature whatever `hit` says: with [`MapHit::Bounds`] the
/// pointer is not read through picking, but its `HoverMap` must still exist.
#[derive(Clone, Debug, PartialEq)]
pub struct MapPlugin {
    /// The world square the map shows.
    pub area: MapArea,
    /// The dots' tick.
    pub repaint_every: Duration,
    /// The side of the background painted from a colour function; both views
    /// share it.
    pub background_pixels: u32,
    /// The minimap's dot and outline images.
    pub minimap: Layers,
    /// The full map's dot and outline images.
    pub full_map: Layers,
    /// How far the full map zooms in: 1 is the whole map.
    pub zoom_max: f32,
    /// The map's own colours.
    pub style: MapStyle,
    /// How the full map is framed and driven.
    pub full: FullMap,
    /// Where [`MapSystems::Open`] and [`MapSystems::Slide`] run: `PostUpdate`,
    /// or earlier for a game whose own systems must see the map open or closed
    /// the same frame.
    pub open_schedule: InternedScheduleLabel,
    /// How the map under the pointer is found.
    pub hit: MapHit,
    /// A fog of war over the full map, painted from [`MapSurvey`]; `None` has
    /// none.
    pub fog: Option<FogStyle>,
    /// The player's pins with notes, free pen strokes and their undo on the full
    /// map; `None` has none, and nothing of them exists. It needs
    /// [`MapHit::Bounds`], a `full.drag_pan` of neither `Left` nor `Right` (the
    /// pen draws with the left button and the pins take the right) and a
    /// `zoom_max` above 1. The map reads the presses and clears none: see
    /// [`MapSystems::Input`].
    pub marks: Option<MarkSettings>,
}

/// What the player's marks look like, and the key that undoes a stroke.
#[derive(Clone, Debug, PartialEq)]
pub struct MarkSettings {
    /// The near-black outline of notes, strokes and swatches, and the plate
    /// under a pin.
    pub keyline: [u8; 3],
    /// The bright fill of notes, and the border of the chosen swatch.
    pub fill: [u8; 3],
    /// The pin's cross.
    pub pin: [u8; 3],
    /// The five colours of the pen, one a swatch.
    pub inks: [[u8; 3]; PEN_COLOURS],
    /// What shows after the text of a note being typed.
    pub caret: String,
    /// The key that takes back the last stroke while the map is open and no
    /// note is; `None` undoes nothing.
    pub undo: Option<KeyCode>,
}

impl Default for MarkSettings {
    /// A near-black keyline, a bright fill, a sky blue cross and Okabe and
    /// Ito's colour-blind-safe inks that read over pale paper and black fog.
    fn default() -> Self {
        Self {
            keyline: look::KEYLINE,
            fill: look::FILL,
            pin: look::PIN_CROSS,
            inks: look::INKS,
            caret: "_".to_string(),
            undo: Some(KeyCode::Backspace),
        }
    }
}

/// What has been seen, for the fog of war. The game inserts it and reveals; the
/// map only reads it. Removing it leaves the fog's last picture on the map.
#[derive(Resource, Clone, Debug, PartialEq, Deref, DerefMut)]
pub struct MapSurvey(pub Survey);

/// How the map under the pointer is found.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MapHit {
    /// Through picking: whatever covers a map takes the pointer from it.
    #[default]
    Picking,
    /// By the rectangle of the full map's frame or of a [`Minimap`] node, border
    /// included: nothing over it takes the pointer.
    Bounds,
}

/// How the full map is framed and driven.
#[derive(Clone, Debug, PartialEq)]
pub struct FullMap {
    /// The share of the map the frame shows at zoom 1, on each axis, above 0
    /// and at most 1. The frame has its shape, and zooming out stops where the
    /// whole map fits.
    pub span: [f32; 2],
    /// The world point (x, z) the view opens on at first; `None` is the area's
    /// middle.
    pub home: Option<[f32; 2]>,
    /// The button whose drag pans; `None` never pans.
    pub drag_pan: Option<MouseButton>,
    /// The frame's height, border included; `span` gives its width.
    pub height: Val,
    /// The space between the frame and the slots above and below, in pixels.
    pub gap: f32,
    /// The full map's `GlobalZIndex`.
    pub z: i32,
    /// Who has the keys while it is open.
    pub keys: FullMapKeys,
    /// The keys that slide the open map; `None` slides with none.
    pub slide: Option<KeySlide>,
}

impl Default for FullMap {
    /// The whole square map over the window, panned by a left drag, holding the
    /// keys.
    fn default() -> Self {
        Self {
            span: [1.0, 1.0],
            home: None,
            drag_pan: Some(MouseButton::Left),
            height: Val::VMin(90.0),
            gap: 0.0,
            // Over the game's UI, and under a settings screen at 1000.
            z: 900,
            keys: FullMapKeys::Hold,
            slide: None,
        }
    }
}

/// Who has the keys while the full map is open.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FullMapKeys {
    /// The map: it takes `InputFocus` and gives it back, Escape closes it and
    /// focused keys stop at it.
    #[default]
    Hold,
    /// The game: the map never writes `InputFocus`, and no key closes it.
    Pass,
}

/// Keys that slide the open full map while they are held.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KeySlide {
    /// Slides the view towards the left of the map.
    pub left: KeyCode,
    /// Slides the view towards the right of the map.
    pub right: KeyCode,
    /// Slides the view towards the top of the map.
    pub up: KeyCode,
    /// Slides the view towards the bottom of the map.
    pub down: KeyCode,
    /// Either of these held slides faster.
    pub fast: [KeyCode; 2],
    /// Visible frames slid a second.
    pub per_second: f32,
    /// How many times faster with a `fast` key.
    pub fast_times: f32,
    /// The longest frame taken at its word, in seconds.
    pub max_step: f32,
}

impl KeySlide {
    /// The arrow keys, half a frame a second, three times that with Shift.
    pub fn arrows() -> Self {
        Self {
            left: KeyCode::ArrowLeft,
            right: KeyCode::ArrowRight,
            up: KeyCode::ArrowUp,
            down: KeyCode::ArrowDown,
            fast: [KeyCode::ShiftLeft, KeyCode::ShiftRight],
            per_second: 0.5,
            fast_times: 3.0,
            max_step: 0.1,
        }
    }
}

/// What the full map shows of the map. A game may read it, and write it to move
/// the view.
#[derive(Resource, Clone, Copy, Debug, PartialEq)]
pub struct FullMapView(pub MapView);

/// The dot and outline images of one view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layers {
    /// The side of each image, in pixels.
    pub pixels: u32,
    /// The side of a dot, in those pixels.
    pub dot: u32,
}

/// The map's own colours.
#[derive(Clone, Debug, PartialEq)]
pub struct MapStyle {
    /// The map before it has a background.
    pub empty: Color,
    /// What the camera sees.
    pub outline: Color,
    /// The border round the full map.
    pub frame: Color,
    /// What covers the window behind the full map.
    pub backdrop: Color,
}

impl Default for MapStyle {
    fn default() -> Self {
        Self {
            empty: Color::srgb(0.08, 0.08, 0.09),
            outline: Color::WHITE,
            frame: Color::srgb(0.6, 0.6, 0.6),
            backdrop: Color::srgba(0.0, 0.0, 0.0, 0.7),
        }
    }
}

impl MapPlugin {
    /// The defaults for a map of `area`.
    pub fn new(area: MapArea) -> Self {
        Self {
            area,
            repaint_every: Duration::from_millis(100),
            background_pixels: 1024,
            minimap: Layers {
                pixels: 256,
                dot: 2,
            },
            full_map: Layers {
                pixels: 1024,
                dot: 4,
            },
            zoom_max: 4.0,
            style: MapStyle::default(),
            full: FullMap::default(),
            open_schedule: PostUpdate.intern(),
            hit: MapHit::Picking,
            fog: None,
            marks: None,
        }
    }

    /// The full map's view before the game or the player moves it, for a game
    /// that wants to put it back.
    pub fn home_view(&self) -> MapView {
        let MapArea { min, size, .. } = self.area;
        let home = self.full.home.unwrap_or(min.map(|v| v + size / 2.0));
        MapView::new(self.full.span, 1.0, self.area.to_share(home)).on_map()
    }

    /// An error names the field that is not usable, and its value.
    pub fn validate(&self) -> Result<(), String> {
        self.area
            .validate()
            .map_err(|error| format!("MapPlugin.area: {error}"))?;
        let within = |field: &str, value: u32, range: RangeInclusive<u32>| {
            if range.contains(&value) {
                return Ok(());
            }
            let (low, high) = range.into_inner();
            Err(format!(
                "MapPlugin.{field} must be {low} to {high}, not {value}"
            ))
        };
        within("background_pixels", self.background_pixels, PIXELS)?;
        within("minimap.pixels", self.minimap.pixels, PIXELS)?;
        within("minimap.dot", self.minimap.dot, DOT)?;
        within("full_map.pixels", self.full_map.pixels, PIXELS)?;
        within("full_map.dot", self.full_map.dot, DOT)?;
        if !(self.zoom_max.is_finite() && self.zoom_max >= 1.0) {
            return Err(format!(
                "MapPlugin.zoom_max must be finite and at least 1, not {}",
                self.zoom_max
            ));
        }
        if self.repaint_every.is_zero() {
            return Err(format!(
                "MapPlugin.repaint_every must be above zero, not {:?}",
                self.repaint_every
            ));
        }
        let FullMap {
            span,
            home,
            gap,
            slide,
            ..
        } = self.full;
        if !span.iter().all(|&share| share > 0.0 && share <= 1.0) {
            return Err(format!(
                "MapPlugin.full.span must be above 0 and at most 1, not {span:?}"
            ));
        }
        if let Some(home) = home
            && !self.area.contains(home)
        {
            return Err(format!(
                "MapPlugin.full.home must be a point on the map, not {home:?}"
            ));
        }
        if !(gap.is_finite() && gap >= 0.0) {
            return Err(format!(
                "MapPlugin.full.gap must be finite and at least 0, not {gap}"
            ));
        }
        if let Some(slide) = slide {
            let slid = |field: &str, value: f32, ok: bool, wants: &str| {
                if value.is_finite() && ok {
                    return Ok(());
                }
                Err(format!(
                    "MapPlugin.full.slide.{field} must be finite and {wants}, not {value}"
                ))
            };
            let KeySlide {
                per_second,
                fast_times,
                max_step,
                ..
            } = slide;
            slid("per_second", per_second, per_second > 0.0, "above 0")?;
            slid("fast_times", fast_times, fast_times >= 1.0, "at least 1")?;
            slid("max_step", max_step, max_step > 0.0, "above 0")?;
        }
        self.validate_marks()
    }

    /// The marks read the frame's rectangle, and take the left and right
    /// buttons and the width law's `zoom_max - 1`.
    fn validate_marks(&self) -> Result<(), String> {
        if self.marks.is_none() {
            return Ok(());
        }
        if self.hit != MapHit::Bounds {
            return Err("MapPlugin.marks needs hit: MapHit::Bounds, not Picking".to_string());
        }
        let pan = self.full.drag_pan;
        if matches!(pan, Some(MouseButton::Left | MouseButton::Right)) {
            return Err(format!(
                "MapPlugin.marks needs full.drag_pan other than Left or Right \
                 (the pen and the pins use them), not {pan:?}"
            ));
        }
        if self.zoom_max <= 1.0 {
            return Err(format!(
                "MapPlugin.marks needs zoom_max above 1, not {}",
                self.zoom_max
            ));
        }
        Ok(())
    }
}

/// When the map's systems run.
#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MapSystems {
    /// In `PreUpdate`, after picking and the UI have found what is under the
    /// pointer:
    /// [`MapPointer`], clicks, the wheel and drags. While a game holds it,
    /// [`MapPointer`] keeps its value and nothing is sent. The player's marks
    /// read the left and right presses here and clear none: a game that wants
    /// the open map to keep them from its own world hides them after this set.
    Input,
    /// In [`MapPlugin::open_schedule`]: [`OpenFullMap`] and [`CloseFullMap`]
    /// take effect. The map never holds it, so a close always goes through.
    Open,
    /// In [`MapPlugin::open_schedule`], after `Open`: the [`KeySlide`] moves the
    /// view. Hold it while the keys are for something else.
    Slide,
    /// In [`MapPlugin::open_schedule`], after `Slide`: the undo and the drawing
    /// of the pins, notes, strokes and swatches. Hold it outside the running
    /// game.
    Marks,
    /// In `PostUpdate`: the panels and what they show.
    Paint,
}

/// What painting cost, for a game's trace.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq)]
pub struct MapStats {
    /// Dots drawn in the last minimap repaint, or 0 with no minimap.
    pub dots: usize,
    /// This frame's painting time, 0 in a frame without one.
    pub paint_ms: f32,
}

/// An app with the map and what its systems read, with no window or renderer.
#[cfg(test)]
fn headless(plugin: MapPlugin) -> App {
    use bevy::input::mouse::{AccumulatedMouseScroll, MouseScrollPixelsPerLine};
    use bevy::input_focus::InputFocus;
    use bevy::picking::hover::HoverMap;

    let mut app = App::new();
    app.add_plugins((MinimalPlugins, AssetPlugin::default()))
        .init_asset::<Image>()
        .init_resource::<ButtonInput<KeyCode>>()
        .init_resource::<ButtonInput<MouseButton>>()
        .init_resource::<AccumulatedMouseScroll>()
        .init_resource::<MouseScrollPixelsPerLine>()
        .init_resource::<HoverMap>()
        .init_resource::<InputFocus>()
        .add_plugins(plugin);
    app
}

/// The validated plugin, as the systems read it: the resource that
/// [`MapPlugin`] inserts, and one of the two parameters of [`end_pen_stroke`] a
/// game does not already own (the other is [`MarkHand`]). A game need not touch it.
#[derive(Resource, Clone)]
pub struct MapConfig(pub MapPlugin);

impl Plugin for MapPlugin {
    fn build(&self, app: &mut App) {
        if let Err(error) = self.validate() {
            panic!("MapPlugin: {error}");
        }
        app.add_message::<SetMapBackground>()
            .add_message::<OpenFullMap>()
            .add_message::<CloseFullMap>()
            .add_message::<MapClicked>()
            .init_resource::<MapPointer>()
            .insert_resource(MapConfig(self.clone()))
            .init_resource::<MapStats>()
            .insert_resource(FullMapView(self.home_view()))
            .configure_sets(
                PreUpdate,
                MapSystems::Input
                    .after(InputSystems)
                    .after(PickingSystems::Hover)
                    // Where `RelativeCursorPosition` is written.
                    .after(UiSystems::Focus),
            )
            .add_systems(
                PreUpdate,
                (
                    input::drive_full_map,
                    input::track_pointer,
                    input::click_minimap,
                )
                    .chain()
                    .in_set(MapSystems::Input),
            )
            .configure_sets(
                self.open_schedule,
                (MapSystems::Open, MapSystems::Slide, MapSystems::Marks).chain(),
            )
            .add_systems(
                self.open_schedule,
                (
                    full::open_and_close.in_set(MapSystems::Open),
                    full::slide_full_map.in_set(MapSystems::Slide),
                ),
            )
            // These matter when `open_schedule` is `PostUpdate`.
            .configure_sets(
                PostUpdate,
                (MapSystems::Open, MapSystems::Slide, MapSystems::Marks)
                    .before(MapSystems::Paint)
                    .before(UiSystems::Layout),
            )
            .add_systems(
                Startup,
                (layers::create_images, full::spawn_full_map).chain(),
            )
            .add_systems(
                PostUpdate,
                (
                    background::receive_background,
                    layers::add_minimap_panels,
                    background::show_background,
                    full::place_sheet.before(UiSystems::Layout),
                    sheet::place_anchors.before(UiSystems::Layout),
                    layers::warn_stretched_minimaps,
                )
                    .chain()
                    .in_set(MapSystems::Paint),
            )
            .add_systems(
                PostUpdate,
                (repaint::repaint_dots, repaint::repaint_outline)
                    .chain()
                    .after(TransformSystems::Propagate)
                    // This frame's viewport, and the upload the same frame.
                    .after(CameraUpdateSystems)
                    .before(AssetEventSystems)
                    .after(layers::add_minimap_panels)
                    .in_set(MapSystems::Paint),
            )
            .add_systems(
                PostUpdate,
                fog::paint_fog_layer
                    .before(AssetEventSystems)
                    .in_set(MapSystems::Paint),
            );
        if self.marks.is_some() {
            self.build_marks(app);
        }
    }
}

impl MapPlugin {
    /// What the player's marks add: their resources, the pin's image and, in
    /// the sections below, the systems.
    fn build_marks(&self, app: &mut App) {
        // The crate reads these streams to end a stroke or a drag that lost its
        // button; `DefaultPlugins` has them, and adding one twice is harmless.
        app.add_message::<MouseButtonInput>()
            .add_message::<WindowFocused>()
            .add_message::<CursorLeft>()
            // `init_resource`: a game's own, inserted before the plugin, wins.
            .init_resource::<MapPins>()
            .init_resource::<MapStrokes>()
            .init_resource::<MapPen>()
            .init_resource::<MapDraft>()
            .init_resource::<gestures::MarkHand>()
            .add_systems(
                Startup,
                marks::create_pin_image
                    .after(layers::create_images)
                    .before(full::spawn_full_map),
            )
            // Round the crate's wheel and clicks: a drag or a stroke follows
            // the view as the pointer last saw it, a press lands on the zoomed
            // one.
            .add_systems(
                PreUpdate,
                (
                    gestures::follow_marks.before(input::drive_full_map),
                    gestures::press_marks.after(input::click_minimap),
                )
                    .in_set(MapSystems::Input),
            )
            .add_systems(
                self.open_schedule,
                (gestures::end_pen_on_close, gestures::undo_stroke)
                    .chain()
                    .in_set(MapSystems::Marks),
            )
            .add_systems(
                self.open_schedule,
                (draw::draw_strokes, draw::draw_pins, draw::draw_swatches)
                    .chain()
                    .in_set(MapSystems::Marks)
                    .after(gestures::undo_stroke),
            )
            // Before the layout and the visibility pass, which read what the
            // notes' placement writes.
            .add_systems(
                PostUpdate,
                draw::place_notes
                    .in_set(MapSystems::Paint)
                    .before(UiSystems::Layout)
                    .before(VisibilitySystems::VisibilityPropagate),
            );
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::thread;
    use std::time::Duration;

    use bevy::picking::Pickable;
    use wgpu_types::{Extent3d, TextureDimension, TextureFormat};

    use super::layers::{Layer, MapImages, Panel};
    use super::*;
    use crate::pointer::MapPanel;

    fn app(plugin: MapPlugin) -> App {
        let mut app = headless(plugin);
        app.update();
        app
    }

    fn small() -> MapPlugin {
        MapPlugin {
            background_pixels: 16,
            ..MapPlugin::new(MapArea::centred(256.0))
        }
    }

    fn minimap(app: &mut App) -> Entity {
        let entity = app.world_mut().spawn((Minimap, Node::default())).id();
        app.update();
        entity
    }

    fn children(app: &App, of: Entity) -> Vec<Entity> {
        let children = app.world().get::<Children>(of);
        children.map(|c| c.to_vec()).unwrap_or_default()
    }

    /// The minimap's background layer.
    fn background(app: &App, minimap: Entity) -> ImageNode {
        let panel = children(app, minimap)[0];
        let layer = children(app, panel)[0];
        app.world().get::<ImageNode>(layer).unwrap().clone()
    }

    fn image<'a>(app: &'a App, handle: &Handle<Image>) -> &'a Image {
        app.world().resource::<Assets<Image>>().get(handle).unwrap()
    }

    fn send(app: &mut App, background: MapBackground) {
        app.world_mut().write_message(SetMapBackground(background));
    }

    fn colour(f: impl Fn([f32; 2]) -> [u8; 4] + Send + Sync + 'static) -> MapBackground {
        MapBackground::Colour(Arc::new(f))
    }

    /// A colour whose painting takes a while: it sleeps on its first call.
    fn slow(rgba: [u8; 4]) -> MapBackground {
        let slept = AtomicBool::new(false);
        colour(move |_| {
            if !slept.swap(true, Ordering::Relaxed) {
                thread::sleep(Duration::from_millis(200));
            }
            rgba
        })
    }

    /// Updates until the minimap shows a background image.
    fn shown_background(app: &mut App, minimap: Entity) -> Handle<Image> {
        for _ in 0..500 {
            app.update();
            let shown = background(app, minimap).image;
            if shown != Handle::default() {
                return shown;
            }
            // Leaves the task its time on a busy machine.
            thread::sleep(Duration::from_millis(1));
        }
        panic!("no background after 500 updates");
    }

    /// Lets a dropped task finish, then updates: its result must go unread.
    fn outlast_slow_paint(app: &mut App) {
        thread::sleep(Duration::from_millis(300));
        for _ in 0..5 {
            app.update();
        }
    }

    fn assert_all_pixels(app: &App, handle: &Handle<Image>, rgba: [u8; 4]) {
        let data = image(app, handle).data.as_ref().unwrap();
        assert!(data.chunks(4).all(|pixel| pixel == rgba));
    }

    #[test]
    fn a_minimap_node_gets_a_panel_with_three_layers() {
        let mut app = app(small());
        let minimap = minimap(&mut app);
        let world = app.world();
        let panels = children(&app, minimap);
        assert_eq!(panels.len(), 1);
        let panel = world.entity(panels[0]);
        assert_eq!(panel.get::<Panel>(), Some(&Panel(MapPanel::Minimap)));
        // The panel is what picking hits: its layers let the pointer through.
        assert!(panel.get::<Pickable>().is_none());

        let layers = children(&app, panels[0]);
        for &layer in &layers {
            assert_eq!(world.get::<Pickable>(layer), Some(&Pickable::IGNORE));
        }
        let kinds: Vec<_> = layers
            .iter()
            .map(|&layer| *world.get::<Layer>(layer).unwrap())
            .collect();
        assert_eq!(kinds, [Layer::Background, Layer::Dots, Layer::Outline]);
        let shown: Vec<_> = layers
            .iter()
            .map(|&layer| world.get::<ImageNode>(layer).unwrap().image.clone())
            .collect();
        let images = world.resource::<MapImages>();
        assert_eq!(
            shown[1..],
            [images.mini_dots.clone(), images.mini_outline.clone()]
        );
        for handle in &shown[1..] {
            let image = image(&app, handle);
            assert_eq!((image.width(), image.height()), (256, 256));
            assert_eq!(
                image.texture_descriptor.format,
                TextureFormat::Rgba8UnormSrgb
            );
            assert_eq!(image.data.as_ref().unwrap().len(), 256 * 256 * 4);
        }
    }

    #[test]
    fn removing_and_readding_minimap_replaces_only_its_panel() {
        let mut app = app(small());
        let minimap = minimap(&mut app);
        let panel = children(&app, minimap)[0];
        let layers = children(&app, panel);
        let other = app
            .world_mut()
            .spawn((Node::default(), ChildOf(minimap)))
            .id();
        app.world_mut().entity_mut(minimap).remove::<Minimap>();
        app.update();
        assert_eq!(children(&app, minimap), [other]);
        assert!(app.world().get_entity(panel).is_err());
        assert!(
            layers
                .iter()
                .all(|&layer| app.world().get_entity(layer).is_err())
        );

        app.world_mut().entity_mut(minimap).insert(Minimap);
        app.update();
        let current_children = children(&app, minimap);
        assert_eq!(current_children.len(), 2);
        assert!(current_children.contains(&other));
        let panels: Vec<_> = current_children
            .iter()
            .filter(|&&entity| app.world().get::<Panel>(entity) == Some(&Panel(MapPanel::Minimap)))
            .collect();
        assert_eq!(panels.len(), 1);

        // A remove and reinsert before the next update must not duplicate it.
        app.world_mut()
            .entity_mut(minimap)
            .remove::<Minimap>()
            .insert(Minimap);
        app.update();
        assert_eq!(children(&app, minimap).len(), 2);
    }

    #[test]
    fn an_explicit_default_background_loses_the_empty_tint() {
        let mut app = app(small());
        let minimap = minimap(&mut app);
        let handle = Handle::<Image>::default();
        app.world_mut()
            .resource_mut::<Assets<Image>>()
            .insert(handle.id(), layers::layer_image(1, vec![255; 4]))
            .unwrap();
        assert_eq!(background(&app, minimap).image, handle);
        assert_ne!(background(&app, minimap).color, Color::WHITE);
        send(&mut app, MapBackground::Image(handle.clone()));
        app.update();
        assert_eq!(background(&app, minimap).image, handle);
        assert_eq!(background(&app, minimap).color, Color::WHITE);
    }

    #[test]
    fn before_a_background_the_map_shows_the_empty_colour() {
        let mut app = app(small());
        let minimap = minimap(&mut app);
        assert_eq!(background(&app, minimap).color, MapStyle::default().empty);
    }

    #[test]
    fn a_colour_background_is_painted_off_thread() {
        let mut app = app(small());
        let minimap = minimap(&mut app);
        send(&mut app, colour(|_| [10, 20, 30, 255]));
        let shown = shown_background(&mut app, minimap);
        let painted = image(&app, &shown);
        assert_eq!((painted.width(), painted.height()), (16, 16));
        assert_all_pixels(&app, &shown, [10, 20, 30, 255]);
        assert_eq!(background(&app, minimap).color, Color::WHITE);
    }

    #[test]
    fn an_image_background_is_used_as_is() {
        let mut app = app(small());
        let minimap = minimap(&mut app);
        let own = add_pixel(&mut app);
        send(&mut app, MapBackground::Image(own.clone()));
        app.update();
        assert_eq!(background(&app, minimap).image, own);
        assert_eq!(background(&app, minimap).color, Color::WHITE);
    }

    /// A 1 x 1 image of the game's own.
    fn add_pixel(app: &mut App) -> Handle<Image> {
        let pixel = Image::new_fill(
            Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
            TextureDimension::D2,
            &[9, 9, 9, 255],
            TextureFormat::Rgba8UnormSrgb,
            bevy::asset::RenderAssetUsages::default(),
        );
        app.world_mut().resource_mut::<Assets<Image>>().add(pixel)
    }

    #[test]
    fn a_panel_spawned_later_gets_the_background() {
        let mut app = app(small());
        let own = add_pixel(&mut app);
        send(&mut app, MapBackground::Image(own.clone()));
        app.update();
        let minimap = minimap(&mut app);
        assert_eq!(background(&app, minimap).image, own);
        assert_eq!(background(&app, minimap).color, Color::WHITE);
    }

    #[test]
    fn a_newer_background_replaces_one_being_painted() {
        let mut app = app(small());
        let minimap = minimap(&mut app);
        send(&mut app, slow([1, 1, 1, 255]));
        app.update();
        send(&mut app, colour(|_| [2, 2, 2, 255]));
        let shown = shown_background(&mut app, minimap);
        assert_all_pixels(&app, &shown, [2, 2, 2, 255]);
        outlast_slow_paint(&mut app);
        assert_eq!(background(&app, minimap).image, shown);
    }

    #[test]
    fn an_image_replaces_a_colour_being_painted() {
        let mut app = app(small());
        let minimap = minimap(&mut app);
        send(&mut app, slow([1, 1, 1, 255]));
        app.update();
        let own = add_pixel(&mut app);
        send(&mut app, MapBackground::Image(own.clone()));
        app.update();
        outlast_slow_paint(&mut app);
        assert_eq!(background(&app, minimap).image, own);
    }

    #[test]
    fn the_default_full_map_is_todays() {
        let todays = FullMap {
            span: [1.0, 1.0],
            home: None,
            drag_pan: Some(MouseButton::Left),
            height: Val::VMin(90.0),
            gap: 0.0,
            z: 900,
            keys: FullMapKeys::Hold,
            slide: None,
        };
        let plugin = MapPlugin::new(MapArea::centred(256.0));
        assert_eq!(plugin.full, todays);
        assert_eq!(plugin.open_schedule, PostUpdate.intern());
        assert_eq!(plugin.hit, MapHit::Picking);
        assert_eq!(plugin.fog, None);
    }

    #[test]
    fn the_full_view_opens_at_home() {
        let view = |span| {
            let app = app(MapPlugin {
                full: FullMap {
                    span,
                    home: Some([64.0, -64.0]),
                    ..FullMap::default()
                },
                ..small()
            });
            app.world().resource::<FullMapView>().0
        };
        // At zoom 1 a square frame shows the whole map, so it stays centred.
        assert_eq!(view([1.0, 1.0]), MapView::default());
        assert_eq!(
            view([0.5, 0.5]),
            MapView::new([0.5, 0.5], 1.0, [0.75, 0.25])
        );
    }

    #[test]
    fn bad_full_map_settings_name_the_field() {
        let bad = |full: FullMap, needle: &str| {
            let plugin = MapPlugin { full, ..small() };
            assert!(plugin.validate().unwrap_err().contains(needle), "{needle}")
        };
        for span in [[0.0, 1.0], [1.5, 1.0], [f32::NAN, 1.0]] {
            let full = FullMap {
                span,
                ..FullMap::default()
            };
            bad(full, "MapPlugin.full.span");
        }
        for home in [[f32::NAN, 0.0], [999.0, 0.0]] {
            let full = FullMap {
                home: Some(home),
                ..FullMap::default()
            };
            bad(full, "MapPlugin.full.home");
        }
    }

    #[test]
    fn bad_config_names_the_field() {
        let bad = |p: MapPlugin, needle: &str| {
            assert!(p.validate().unwrap_err().contains(needle), "{needle}")
        };
        let d = || MapPlugin::new(MapArea::centred(256.0));
        bad(
            MapPlugin {
                minimap: Layers { pixels: 8, dot: 2 },
                ..d()
            },
            "MapPlugin.minimap.pixels",
        );
        bad(
            MapPlugin {
                full_map: Layers {
                    pixels: 1024,
                    dot: 0,
                },
                ..d()
            },
            "MapPlugin.full_map.dot",
        );
        bad(
            MapPlugin {
                background_pixels: 5000,
                ..d()
            },
            "MapPlugin.background_pixels",
        );
        bad(
            MapPlugin {
                zoom_max: 0.5,
                ..d()
            },
            "MapPlugin.zoom_max",
        );
        bad(
            MapPlugin {
                zoom_max: f32::NAN,
                ..d()
            },
            "MapPlugin.zoom_max",
        );
        bad(
            MapPlugin {
                repaint_every: Duration::ZERO,
                ..d()
            },
            "MapPlugin.repaint_every",
        );
        let full = |full| MapPlugin { full, ..d() };
        for gap in [-1.0, f32::NAN] {
            let spaced = FullMap {
                gap,
                ..FullMap::default()
            };
            bad(full(spaced), "MapPlugin.full.gap");
        }
        let slid = |slide| {
            full(FullMap {
                slide: Some(slide),
                ..FullMap::default()
            })
        };
        let arrows = KeySlide::arrows();
        bad(
            slid(KeySlide {
                per_second: 0.0,
                ..arrows
            }),
            "MapPlugin.full.slide.per_second",
        );
        bad(
            slid(KeySlide {
                fast_times: 0.5,
                ..arrows
            }),
            "MapPlugin.full.slide.fast_times",
        );
        bad(
            slid(KeySlide {
                max_step: 0.0,
                ..arrows
            }),
            "MapPlugin.full.slide.max_step",
        );
        assert_eq!(slid(arrows).validate(), Ok(()));
        bad(MapPlugin::new(MapArea::centred(-1.0)), "MapArea.size");
        assert_eq!(d().validate(), Ok(()));
    }

    #[test]
    #[should_panic(expected = "MapPlugin.zoom_max")]
    fn a_bad_config_panics_in_build() {
        let _ = app(MapPlugin {
            zoom_max: 0.5,
            ..small()
        });
    }
}
