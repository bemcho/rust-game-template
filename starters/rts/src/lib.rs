//! The ground of a big map under a top-down camera: the skeleton of the RTS
//! starter. Make it your own here; `main.rs` only starts the app.

mod buildings;
mod cues;
mod hud;
mod input;
mod intro;
mod land;
mod minimap;
mod motion;
mod nav;
mod npc;
mod npcs;
mod pause;
mod play;
mod scene;
mod script;
mod select;
mod show;
pub mod sites;
mod sound;
mod spawn;
mod units;
mod walk;

pub use land::height;
pub use minimap::map_colour;

use bevy::camera::Exposure;
use bevy::light::CascadeShadowConfigBuilder;
use bevy::prelude::*;
use bevy::transform::TransformSystems;
use gt_camera::{
    Orbit, OrbitCamera, OrbitCameraAdjust, OrbitCameraMouse, OrbitCameraPlugin, OrbitCameraSystems,
    OrbitControls, PanKeys,
};
use gt_collision::CollisionPlugin;
use gt_cutscene::{CutsceneCamera, CutsceneSystems, cutscene_idle};
use gt_gpu::{DEFAULT_LADDER, GovernorSystems, GpuCheckPlugin, GpuGovernorPlugin, QualityCeiling};
use gt_hud::{keys_on_world, pointer_on_world};
use gt_map::{MapCamera, MapStats, map_closed};
use gt_npc::NpcPlugin;
use gt_path::PathPlugin;
use gt_playtest::{AgentPlaytestPlugin, FrameTracePlugin};
use gt_settings::{
    Actions, Binding, Defaults, DisplayMode, DisplaySettings, PixelSize, PresetChanged,
    SettingsPlugin, settings_closed,
};
use gt_terrain::{Layout, TerrainFocus, TerrainHeights, TerrainPlugin};
use gt_vfx::{BlastLook, VfxPlugin, VfxSystems};

use crate::buildings::add_buildings;
use crate::hud::add_hud;
use crate::input::add_input;
use crate::minimap::ClickedFocus;
use crate::nav::{GridReady, add_nav};
use crate::npc::add_npcs;
use crate::play::add_play;
use crate::scene::add_intro;
use crate::show::{COLUMNS, add_show};
use crate::sound::{CHANNEL, add_sound};
use crate::units::add_units;

/// Names the data folder: `<data>/<GAME_ID>/`, with `settings.txt`.
pub const GAME_ID: &str = "rust-game-template-rts";

/// Turns the start view to the mesa: `atan2(-(m.x - s.x), -(m.z - s.z))` for
/// the mesa's centre `m` and the start `s`.
const START_YAW: f32 = -0.933;
/// A jump moves the view this far along x.
const JUMP_METRES: f32 = 1500.0;
/// A little space around the whole map, in fractions of the view.
const MAP_MARGIN: f32 = 1.05;
/// Fine tiles reach this many times the eye's height above the focus.
const FINE_REACH: f32 = 2.5;
/// Above this eye height no tile is fine.
const FINE_CEILING: f32 = 1500.0;
/// The mouse is at an edge of the window within this many pixels.
const EDGE_PAN_MARGIN: f32 = 8.0;
/// The far plane, past the corner of the map seen from the whole-map view.
const FAR_PLANE: f32 = 20_000.0;

/// What the app is doing: it loads the land, then plays it.
#[derive(States, Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum AppState {
    /// The land and the walk grid are still being built; nothing moves yet.
    #[default]
    Loading,
    /// The land is ready: the camera flies over it and the keys act.
    Playing,
}

/// What the player does with a key, rebindable on the settings screen.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Action {
    /// Moves the view 1.5 km along the map.
    Jump,
    /// Toggles between the whole map and the view before.
    WholeMap,
    /// Opens or closes the full map.
    Map,
    /// Opens the pause menu after the intro and full map have had priority.
    Settings,
    /// Places a building on the ground under the pointer.
    Build,
    /// Removes the building under the pointer.
    Raze,
    /// Stops the selected units.
    Stop,
}

/// The starter's own work that runs before `gt_path` plans a frame: the walk
/// grid's refill, the script's events and the player's input. The trace's path
/// span starts after all of it and ends before anything moves, so `path_ms` is
/// an elapsed scheduling interval, not planning's isolated CPU time.
#[derive(SystemSet, Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) struct BeforePathPlanning;

/// Carries the [`TerrainFocus`]: the point on the ground the camera looks at.
#[derive(Component)]
pub struct FocusMarker;

/// Shows where the camera's view line meets the ground.
#[derive(Component)]
struct Ring;

/// How the camera starts to be moved.
#[derive(Resource)]
struct CameraControls(OrbitControls);

/// The app: the ground, a camera over it, its keys, and the template crates
/// set up for it. Add after `DefaultPlugins`: the crates log while they are
/// added.
pub struct RtsPlugin {
    /// The command line, for the template crates to read their own flags.
    pub args: Vec<String>,
}

impl RtsPlugin {
    /// Builds the plugin from the command line, which it hands on to the
    /// template crates so each reads only its own flags.
    pub fn from_args(args: impl IntoIterator<Item = String>) -> Self {
        Self {
            args: args.into_iter().collect(),
        }
    }
}

impl Plugin for RtsPlugin {
    fn build(&self, app: &mut App) {
        let args = &self.args;
        // First, so that a mistake in a walk's script shows at once.
        let events =
            script::from_args(args).unwrap_or_else(|error| panic!("bad --script: {error}"));
        let playing = AppState::Playing;
        // The demo's walkers, or the baseline without them.
        let cast = !args.iter().any(|arg| arg == "--no-npcs");
        // The terrain's map, which the walk grid covers.
        let map = Layout::default();
        app.init_state::<AppState>()
            .insert_resource(CameraControls(controls(args)))
            .add_plugins((
                AgentPlaytestPlugin::from_args(args.clone(), playing),
                FrameTracePlugin::from_args(args.clone(), playing, COLUMNS.to_vec()),
                GpuCheckPlugin::from_args(args.clone()),
                GpuGovernorPlugin::from_args(args.clone(), playing),
                OrbitCameraPlugin::default(),
                CollisionPlugin::from_args(args),
                PathPlugin::new(map.min_corner(), map.size),
                NpcPlugin::new(),
                settings_plugin(args.clone()),
                TerrainPlugin::new(land::height),
                // The camera in `spawn_scene` takes Bevy's default exposure, so the blast's
                // glows are scaled to it.
                VfxPlugin {
                    look: BlastLook::default().at_exposure(Exposure::default().ev100),
                    ..VfxPlugin::new(land::height)
                },
            ))
            .add_systems(OnEnter(playing), spawn_scene)
            // In any state: the stored preset is announced once, at startup.
            .add_systems(Update, apply_preset.before(GovernorSystems));
        add_view_systems(app);
        add_loading(app);
        add_buildings(app);
        add_nav(app);
        add_units(app);
        add_npcs(app, cast);
        add_play(app, events);
        pause::add_pause(app);
        add_input(app);
        add_hud(app);
        minimap::add_minimap(app, args);
        add_show(app, args);
        add_sound(app, args);
        add_intro(app, args);
        app.configure_sets(PostUpdate, VfxSystems.run_if(in_state(playing)));
        // A layer covering the window takes the mouse and keys, so the camera
        // takes none; over a HUD panel or the minimap the mouse is theirs.
        app.configure_sets(
            PostUpdate,
            (
                OrbitCameraSystems
                    .run_if(settings_closed())
                    .run_if(map_closed())
                    .run_if(pause::gameplay_running)
                    .run_if(keys_on_world()),
                OrbitCameraMouse
                    .run_if(pointer_on_world())
                    .run_if(pause::gameplay_running),
            ),
        );
    }
}

/// The settings: the actions and their default keys, the cues' volume channel,
/// the quality ladder's rungs as graphics presets and the first run's window.
pub(crate) fn settings_plugin(args: Vec<String>) -> SettingsPlugin<Action> {
    SettingsPlugin::from_args(args, GAME_ID)
        .action("jump", Action::Jump, Binding::Key(KeyCode::KeyJ))
        .action("whole_map", Action::WholeMap, Binding::Key(KeyCode::Home))
        .action("map", Action::Map, Binding::Key(KeyCode::KeyM))
        .label("map", "Map")
        .action("settings", Action::Settings, Binding::Key(KeyCode::Escape))
        .action("build", Action::Build, Binding::Key(KeyCode::KeyB))
        .action("raze", Action::Raze, Binding::Key(KeyCode::KeyX))
        .action("stop", Action::Stop, Binding::Key(KeyCode::KeyH))
        .label("stop", "Stop the selection")
        .label("build", "Place a building")
        .label("raze", "Remove a building")
        .label("jump", "Jump 1.5 km")
        .label("whole_map", "Whole map")
        .label("settings", "Pause")
        .volume_channel(CHANNEL, "Effects")
        .graphics_presets(&DEFAULT_LADDER.map(|rung| rung.name))
        .defaults(Defaults {
            display: DisplaySettings {
                mode: DisplayMode::Windowed,
                size: PixelSize {
                    width: 1280,
                    height: 720,
                },
                vsync: true,
            },
            ..default()
        })
}

/// Apply actions, then settle the focus after continuous camera input. Place
/// the ring from this frame's camera pose, before propagating transforms to
/// terrain streaming and rendering.
fn add_view_systems(app: &mut App) {
    app.add_systems(
        Update,
        jump.run_if(settings_closed())
            .run_if(keys_on_world())
            .run_if(cutscene_idle())
            .run_if(pause::gameplay_running)
            .run_if(in_state(AppState::Playing)),
    )
    .add_systems(
        PostUpdate,
        (whole_map, follow_focus)
            .chain()
            .in_set(OrbitCameraAdjust)
            .run_if(pause::gameplay_running)
            .run_if(in_state(AppState::Playing)),
    )
    .add_systems(
        PostUpdate,
        place_ring
            .after(OrbitCameraSystems)
            .after(CutsceneSystems::Roll)
            .before(TransformSystems::Propagate)
            .run_if(cutscene_idle())
            .run_if(pause::gameplay_running)
            .run_if(in_state(AppState::Playing)),
    );
}

/// Waits in `Loading` until the walk grid is filled, which needs the terrain's
/// heights and the sites on them.
fn add_loading(app: &mut App) {
    app.add_systems(
        PreUpdate,
        (|mut next: ResMut<NextState<AppState>>| next.set(AppState::Playing))
            .run_if(in_state(AppState::Loading))
            .run_if(resource_exists::<GridReady>),
    );
}

/// A top-down view: the middle button turns the camera, W, A, S and D and the
/// screen's edges pan it. A walker's mouse rests at the edge of the window, so
/// under the agent playtest the edge does not pan.
fn controls(args: &[String]) -> OrbitControls {
    let agent_playtest = args.iter().any(|arg| arg == "--agent-playtest");
    OrbitControls {
        rotate_button: MouseButton::Middle,
        pan_button: None,
        pan_keys: Some(PanKeys::default()),
        edge_pan: (!agent_playtest).then_some(EDGE_PAN_MARGIN),
        ..default()
    }
}

/// The view at the start: the mesa's rim ahead, the town to the side.
fn start_orbit() -> Orbit {
    let [x, z] = sites::START;
    Orbit {
        focus: [x, land::height(sites::START), z],
        yaw: START_YAW,
        pitch: 0.95,
        distance: 180.0,
        min_distance: 60.0,
        max_distance: 6000.0,
        min_pitch: 0.6,
        max_pitch: 1.45,
        ..default()
    }
}

/// Fine tiles are wanted this far from the focus, for an eye this high above
/// it; none when the view is too high to see them, or the height is not a
/// number.
pub fn fine_radius(eye_height: f32) -> f32 {
    if eye_height.is_finite() && eye_height <= FINE_CEILING {
        FINE_REACH * eye_height
    } else {
        0.0
    }
}

/// Where a jump from `focus` lands: 1.5 km along x, or back the same way when
/// that is off the map.
pub fn jumped(focus: [f32; 2], bounds: ([f32; 2], [f32; 2])) -> [f32; 2] {
    let [x, z] = focus;
    let (_, max) = bounds;
    let forward = x + JUMP_METRES;
    [
        if forward <= max[0] {
            forward
        } else {
            x - JUMP_METRES
        },
        z,
    ]
}

/// A ground-hugging ring for the view line's hit, a sun with shadows that
/// reach as far as the nearest tiles, the camera and the focus marker.
fn spawn_scene(
    controls: Res<CameraControls>,
    map: Option<Res<MapStats>>,
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    commands.insert_resource(ClearColor(Color::srgb(0.05, 0.05, 0.07)));
    commands.spawn((
        DirectionalLight {
            shadow_maps_enabled: true,
            ..default()
        },
        Transform::from_xyz(-3.0, 5.0, 2.0).looking_at(Vec3::ZERO, Vec3::Y),
        CascadeShadowConfigBuilder {
            first_cascade_far_bound: 300.0,
            maximum_distance: 3000.0,
            ..default()
        }
        .build(),
    ));
    let mut camera = commands.spawn((
        Camera3d::default(),
        Projection::Perspective(PerspectiveProjection {
            far: FAR_PLANE,
            ..default()
        }),
        OrbitCamera(start_orbit()),
        CutsceneCamera,
        controls.0,
    ));
    // `MapStats` is there only with `gt_map` installed, not under `--no-map`.
    if map.is_some() {
        camera.insert(MapCamera {
            ground: start_orbit().focus[1],
        });
    }
    commands.spawn((
        FocusMarker,
        Transform::default(),
        TerrainFocus { radius: 0.0 },
    ));
    commands.spawn((
        Ring,
        Mesh3d(meshes.add(Torus::new(2.6, 3.0))),
        MeshMaterial3d(materials.add(StandardMaterial {
            base_color: Color::srgb(1.0, 0.85, 0.2),
            unlit: true,
            ..default()
        })),
        Transform::default(),
        Visibility::Hidden,
    ));
}

/// Keeps the orbit's focus on the map and on the ground, the marker at it, and
/// the fine tiles as far as the eye sees them.
fn follow_focus(
    heights: Res<TerrainHeights>,
    mut cameras: Query<(&mut OrbitCamera, Option<&mut MapCamera>)>,
    mut markers: Query<(&mut Transform, &mut TerrainFocus), With<FocusMarker>>,
) {
    let Ok((mut camera, map)) = cameras.single_mut() else {
        return;
    };
    let orbit = &mut camera.0;
    let (min, max) = heights.bounds();
    let x = orbit.focus[0].clamp(min[0], max[0]);
    let z = orbit.focus[2].clamp(min[1], max[1]);
    let y = heights.height_at([x, z]);
    orbit.focus = [x, y, z];
    if let Some(mut map) = map {
        map.ground = y;
    }
    let eye_height = orbit.distance * orbit.pitch.sin();
    for (mut transform, mut focus) in &mut markers {
        transform.translation = Vec3::new(x, y, z);
        focus.radius = fine_radius(eye_height);
    }
}

fn jump(
    actions: Res<Actions<Action>>,
    heights: Res<TerrainHeights>,
    mut cameras: Query<&mut OrbitCamera>,
) {
    if !actions.just_pressed(Action::Jump) {
        return;
    }
    for mut camera in &mut cameras {
        let focus = &mut camera.0.focus;
        let [x, z] = jumped([focus[0], focus[2]], heights.bounds());
        (focus[0], focus[2]) = (x, z);
    }
}

/// Toggles a centred overview and the view before it. Leaving it restores that
/// whole view, except that a map click made in the overview keeps its focus.
fn whole_map(
    actions: Res<Actions<Action>>,
    heights: Res<TerrainHeights>,
    mut cameras: Query<(&mut OrbitCamera, &mut Projection)>,
    // Not there under `--no-map`.
    clicked: Option<ResMut<ClickedFocus>>,
    mut before: Local<Option<(Orbit, f32)>>,
) {
    if !actions.just_pressed(Action::WholeMap) {
        return;
    }
    let Ok((mut camera, mut projection)) = cameras.single_mut() else {
        return;
    };
    let Projection::Perspective(p) = &mut *projection else {
        return;
    };
    let orbit = &mut camera.0;
    // Taken on entering too, so that an earlier click does not count.
    let clicked = clicked.and_then(|mut clicked| clicked.0.take());
    if let Some((previous, far)) = before.take() {
        *orbit = previous;
        if let Some(at) = clicked {
            (orbit.focus[0], orbit.focus[2]) = (at.x, at.y);
        }
        p.far = far;
        return;
    }
    *before = Some((*orbit, p.far));

    let (min, max) = heights.bounds();
    let centre = (Vec2::from_array(min) + Vec2::from_array(max)) / 2.0;
    orbit.focus = [centre.x, heights.height_at(centre.to_array()), centre.y];
    // Put the map's axes along the screen, as nearly top-down as the rig allows.
    orbit.yaw = 0.0;
    orbit.pitch = orbit.max_pitch;
    let [low, high] = heights.height_range();
    let focus = Vec3::from_array(orbit.focus);
    let (sin, cos) = orbit.pitch.sin_cos();
    let back = Vec3::new(0.0, sin, cos);
    let up = Vec3::new(0.0, cos, -sin);
    let tan_v = (p.fov / 2.0).tan();
    let tan_h = tan_v * p.aspect_ratio;
    let mut distance = orbit.min_distance;
    // A point's depth is distance minus its back offset from the focus.
    // Fit the entire height bounding box, not just the flat map corners.
    for x in [min[0], max[0]] {
        for z in [min[1], max[1]] {
            for y in [low, high] {
                let offset = Vec3::new(x, y, z) - focus;
                let depth = (offset.x.abs() / tan_h)
                    .max(offset.dot(up).abs() / tan_v)
                    .max(p.near);
                distance = distance.max(offset.dot(back) + MAP_MARGIN * depth);
            }
        }
    }
    orbit.distance = distance;
    orbit.max_distance = orbit.max_distance.max(distance);
    // Leave room for the farthest corner even if the player pans/turns while
    // zoomed out. No distance fog is installed on this starter's camera.
    let diagonal = Vec3::new(max[0] - min[0], high - low, max[1] - min[1]).length();
    p.far = p.far.max(orbit.max_distance + diagonal + 1.0);
}

/// Puts the ring where the camera's view line meets the ground, and hides it
/// when that line misses.
fn place_ring(
    heights: Res<TerrainHeights>,
    cameras: Query<(&Transform, &Projection, &OrbitCamera), Without<Ring>>,
    mut rings: Query<(&mut Transform, &mut Visibility), With<Ring>>,
) {
    let (Ok((camera, projection, _)), Ok((mut transform, mut visibility))) =
        (cameras.single(), rings.single_mut())
    else {
        return;
    };
    let Projection::Perspective(p) = projection else {
        return;
    };
    let hit = heights.raycast(
        camera.translation.to_array(),
        camera.forward().to_array(),
        p.far,
    );
    *visibility = match hit {
        Some(at) => {
            transform.translation = Vec3::from_array(at);
            Visibility::Inherited
        }
        None => Visibility::Hidden,
    };
}

/// Where the two crates meet: preset 0, Auto, lets the governor use the whole
/// ladder, and a named preset caps it at that rung.
fn apply_preset(mut changed: MessageReader<PresetChanged>, mut ceiling: ResMut<QualityCeiling>) {
    for &PresetChanged(preset) in changed.read() {
        let rung = preset.checked_sub(1).unwrap_or(DEFAULT_LADDER.len() - 1);
        *ceiling = QualityCeiling(rung);
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use bevy::input::keyboard::{Key, KeyboardInput};
    use bevy::input::{ButtonState, InputPlugin};
    use bevy::input_focus::InputFocus;
    use bevy::state::app::StatesPlugin;
    use gt_hud::HudPlugin;
    use gt_settings::{Bindings, PauseMenu, SettingsOpen};
    use gt_terrain::{Heightfield, Layout};

    use super::*;

    const BOUNDS: ([f32; 2], [f32; 2]) = ([-2048.0, -2048.0], [2048.0, 2048.0]);

    #[test]
    fn fine_radius_follows_the_eye_height() {
        assert_eq!(
            (fine_radius(100.0), fine_radius(300.0), fine_radius(1501.0)),
            (250.0, 750.0, 0.0)
        );
        assert_eq!(fine_radius(f32::NAN), 0.0);
    }

    #[test]
    fn jump_moves_1500_m_and_stays_on_the_map() {
        assert_eq!(jumped([0.0, 5.0], BOUNDS), [1500.0, 5.0]);
        assert_eq!(jumped([1000.0, 5.0], BOUNDS), [-500.0, 5.0]);
    }

    #[test]
    fn the_start_view_looks_at_the_mesa() {
        let orbit = start_orbit();
        let ground = |p: [f32; 3]| Vec2::new(p[0], p[2]);
        let back = ground(orbit.eye()) - ground(orbit.focus);
        let ahead = Vec2::from_array(land::MESA_CENTRE) - Vec2::from_array(sites::START);
        let alignment = back.normalize().dot(ahead.normalize());
        assert!(alignment < -0.99, "{alignment}");
        assert_eq!(ground(orbit.focus), Vec2::from_array(sites::START));
    }

    #[test]
    fn the_edge_does_not_pan_under_the_agent_playtest() {
        let edge = |args: &[&str]| {
            let args: Vec<_> = args.iter().map(|arg| arg.to_string()).collect();
            controls(&args).edge_pan
        };
        assert_eq!(edge(&["rts"]), Some(8.0));
        assert_eq!(edge(&["rts", "--agent-playtest"]), None);
    }

    /// The queue's walks must not play through the speakers, and only the
    /// intro's own walk sits through the intro.
    #[test]
    fn the_queue_walks_are_silent_and_skip_the_intro() {
        let walks: Vec<&str> = include_str!("../../../pwq.json")
            .lines()
            .filter(|line| line.contains("walk.sh") && line.contains("-b target/playtest/rts "))
            .collect();
        assert!(walks.len() >= 9, "{}", walks.len());
        for walk in walks {
            assert!(walk.contains(" -A "), "{walk}");
            let intro = walk.contains(" -t rts-intro ");
            assert_ne!(walk.contains(" --no-intro"), intro, "{walk}");
        }
    }

    fn plane(p: [f32; 2]) -> f32 {
        0.5 * p[0] - 0.25 * p[1] + 3.0
    }

    fn plane_heights() -> TerrainHeights {
        let layout = Layout {
            size: 512.0,
            ..Layout::default()
        };
        TerrainHeights(Heightfield::build(layout, &plane))
    }

    fn orbit_at(focus: [f32; 3]) -> OrbitCamera {
        OrbitCamera(Orbit {
            focus,
            ..start_orbit()
        })
    }

    #[test]
    fn the_focus_marker_follows_the_orbit_onto_the_ground() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, StatesPlugin))
            .insert_state(AppState::Playing)
            .insert_resource(plane_heights())
            .add_systems(Update, follow_focus);
        let camera = app
            .world_mut()
            .spawn((orbit_at([10.0, 0.0, -20.0]), MapCamera { ground: 0.0 }))
            .id();
        let marker = app
            .world_mut()
            .spawn((
                FocusMarker,
                Transform::default(),
                TerrainFocus { radius: 0.0 },
            ))
            .id();
        app.update();

        let at = |app: &App| app.world().get::<Transform>(marker).unwrap().translation;
        let expected = Vec3::new(10.0, plane([10.0, -20.0]), -20.0);
        assert!(at(&app).abs_diff_eq(expected, 1e-4), "{}", at(&app));
        let radius = app.world().get::<TerrainFocus>(marker).unwrap().radius;
        assert_eq!(radius, fine_radius(180.0 * 0.95_f32.sin()));
        let focus = app.world().get::<OrbitCamera>(camera).unwrap().0.focus;
        assert_eq!(focus, expected.to_array());
        assert_eq!(
            app.world().get::<MapCamera>(camera).unwrap().ground,
            expected.y
        );

        app.world_mut()
            .get_mut::<OrbitCamera>(camera)
            .unwrap()
            .0
            .focus = [900.0, 0.0, 0.0];
        app.update();
        let expected = Vec3::new(256.0, plane([256.0, 0.0]), 0.0);
        assert!(at(&app).abs_diff_eq(expected, 1e-4), "{}", at(&app));
    }

    /// A folder of the test's own, removed when the test ends.
    pub(super) struct Scratch(
        /// Directory for the files the test writes.
        pub(super) PathBuf,
    );

    impl Scratch {
        /// A fresh, empty directory named for the test.
        pub(super) fn new(test: &str) -> Self {
            let name = format!("rts-{}-{test}", std::process::id());
            let dir = std::env::temp_dir().join(name);
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).expect("a scratch folder");
            Self(dir)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// The starter's settings and the systems that act on its keys, on a
    /// scratch file.
    fn keys_app(scratch: &Scratch) -> App {
        let file = scratch.0.join("settings.txt");
        let args = ["rts", "--settings", file.to_str().expect("UTF-8")];
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, InputPlugin, StatesPlugin))
            .add_plugins(settings_plugin(args.map(String::from).to_vec()))
            .insert_state(AppState::Playing)
            .insert_resource(plane_heights())
            .add_systems(Update, (jump, whole_map));
        pause::add_pause(&mut app);
        app.world_mut()
            .spawn((orbit_at([0.0; 3]), Camera3d::default()));
        app.update();
        app
    }

    /// The starter's keys and the view's systems, wired as the plugin wires
    /// them, on a scratch settings file, with the camera at the start of a game
    /// and the marker; returns the marker's entity.
    fn view_app(scratch: &Scratch) -> (App, Entity) {
        view_app_with(scratch, |_| {})
    }

    /// [`view_app`] with more added to it before its first update.
    pub(super) fn view_app_with(scratch: &Scratch, add: impl FnOnce(&mut App)) -> (App, Entity) {
        let file = scratch.0.join("settings.txt");
        let args = ["rts", "--settings", file.to_str().expect("UTF-8")];
        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            StatesPlugin,
            InputPlugin,
            TransformPlugin,
            OrbitCameraPlugin::default(),
            HudPlugin,
        ))
        .add_plugins(settings_plugin(args.map(String::from).to_vec()))
        .insert_resource(plane_heights())
        .insert_state(AppState::Playing);
        pause::add_pause(&mut app);
        add_view_systems(&mut app);
        add(&mut app);
        app.configure_sets(PostUpdate, OrbitCameraSystems.run_if(settings_closed()));
        app.world_mut().spawn((
            orbit_at([0.0; 3]),
            Camera3d::default(),
            CutsceneCamera,
            controls(&[]),
        ));
        app.world_mut()
            .spawn((Ring, Transform::default(), Visibility::Hidden));
        let marker = app
            .world_mut()
            .spawn((
                FocusMarker,
                Transform::default(),
                TerrainFocus { radius: 0.0 },
            ))
            .id();
        app.update();
        (app, marker)
    }

    /// Sends one physical key event, as Bevy receives it from the window.
    pub(super) fn key(app: &mut App, key_code: KeyCode, state: ButtonState) {
        app.world_mut().write_message(KeyboardInput {
            key_code,
            logical_key: Key::Dead(None),
            state,
            text: None,
            repeat: false,
            window: Entity::PLACEHOLDER,
        });
    }

    /// Presses `key_code` for a frame and lets it go in the next.
    pub(super) fn tap(app: &mut App, key_code: KeyCode) {
        key(app, key_code, ButtonState::Pressed);
        app.update();
        key(app, key_code, ButtonState::Released);
        app.update();
    }

    pub(super) fn orbit(app: &mut App) -> Orbit {
        let world = app.world_mut();
        let mut cameras = world.query::<&OrbitCamera>();
        cameras.single(world).expect("one camera").0
    }

    #[test]
    fn the_actions_have_their_default_keys() {
        let scratch = Scratch::new("keys");
        let app = keys_app(&scratch);
        let bindings = app.world().resource::<Bindings<Action>>();
        for (action, key_code) in [
            (Action::Jump, KeyCode::KeyJ),
            (Action::WholeMap, KeyCode::Home),
            (Action::Map, KeyCode::KeyM),
            (Action::Settings, KeyCode::Escape),
            (Action::Build, KeyCode::KeyB),
            (Action::Raze, KeyCode::KeyX),
            (Action::Stop, KeyCode::KeyH),
        ] {
            assert_eq!(bindings.binding(action), Binding::Key(key_code));
        }
    }

    #[test]
    fn the_actions_reach_the_marker_in_their_own_frame() {
        let scratch = Scratch::new("order");
        let (mut app, marker) = view_app(&scratch);
        let at = |app: &App| app.world().get::<Transform>(marker).unwrap().translation;
        let radius = |app: &App| app.world().get::<TerrainFocus>(marker).unwrap().radius;

        // Pressed, not let go: the frame the action happens in.
        key(&mut app, KeyCode::KeyJ, ButtonState::Pressed);
        app.update();
        // The jump goes back 1500 m, off this map, so the focus clamps to its
        // edge and the marker is there already.
        assert!(
            at(&app).abs_diff_eq(Vec3::new(-256.0, plane([-256.0, 0.0]), 0.0), 1e-4),
            "{}",
            at(&app)
        );
        key(&mut app, KeyCode::KeyJ, ButtonState::Released);
        app.update();

        key(&mut app, KeyCode::Home, ButtonState::Pressed);
        app.update();
        // This test map is small enough that the overview can still want
        // fine tiles. Streaming must use the new distance in this frame.
        let view = orbit(&mut app);
        assert_eq!(radius(&app), fine_radius(view.distance * view.pitch.sin()));
        key(&mut app, KeyCode::Home, ButtonState::Released);
        app.update();
    }

    #[test]
    fn keys_held_by_a_focused_layer_do_not_reach_the_actions() {
        let scratch = Scratch::new("keys-held");
        let (mut app, _) = view_app(&scratch);
        let layer = app.world_mut().spawn_empty().id();
        app.insert_resource(InputFocus::from_entity(layer));
        tap(&mut app, KeyCode::KeyJ);
        assert_eq!(orbit(&mut app).focus[0], 0.0);

        app.world_mut().resource_mut::<InputFocus>().clear();
        tap(&mut app, KeyCode::KeyJ);
        // Back past the edge of this small map, where the focus stays.
        assert_eq!(orbit(&mut app).focus[0], -256.0);
    }

    #[test]
    fn continuous_pan_clamps_and_places_camera_marker_and_ring_in_the_same_frame() {
        use bevy::time::TimeUpdateStrategy;
        use std::time::Duration;

        let scratch = Scratch::new("pan-order");
        let (mut app, marker) = view_app(&scratch);
        app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
            100,
        )));
        let world = app.world_mut();
        let camera = world
            .query_filtered::<Entity, With<OrbitCamera>>()
            .single(world)
            .unwrap();
        let ring = world
            .query_filtered::<Entity, With<Ring>>()
            .single(world)
            .unwrap();
        key(&mut app, KeyCode::KeyD, ButtonState::Pressed);
        app.update();
        // An interior pan must visibly move the ring to the current focus.
        let moved = Vec3::from_array(orbit(&mut app).focus);
        assert!(moved.x > 0.0);
        let world = app.world_mut();
        assert_eq!(
            *world.get::<Visibility>(ring).unwrap(),
            Visibility::Inherited
        );
        assert!(
            world
                .get::<GlobalTransform>(ring)
                .unwrap()
                .translation()
                .abs_diff_eq(moved, 1e-3)
        );
        {
            let mut orbit = world.get_mut::<OrbitCamera>(camera).unwrap();
            orbit.0.focus = [255.0, 0.0, 0.0];
            orbit.0.yaw = 0.0;
        }
        key(&mut app, KeyCode::KeyD, ButtonState::Pressed);
        for _ in 0..3 {
            app.update();
            let expected = Vec3::new(256.0, plane([256.0, 0.0]), 0.0);
            let orbit = orbit(&mut app);
            assert_eq!(orbit.focus, expected.to_array());
            let world = app.world();
            assert!(
                world
                    .get::<GlobalTransform>(camera)
                    .unwrap()
                    .translation()
                    .abs_diff_eq(Vec3::from_array(orbit.eye()), 1e-4)
            );
            assert_eq!(
                world.get::<GlobalTransform>(marker).unwrap().translation(),
                expected
            );
            let camera_pose = world.get::<GlobalTransform>(camera).unwrap();
            let hit = world.resource::<TerrainHeights>().raycast(
                camera_pose.translation().to_array(),
                camera_pose.forward().to_array(),
                FAR_PLANE,
            );
            assert_eq!(
                *world.get::<Visibility>(ring).unwrap(),
                if hit.is_some() {
                    Visibility::Inherited
                } else {
                    Visibility::Hidden
                }
            );
            if let Some(hit) = hit {
                assert!(
                    world
                        .get::<GlobalTransform>(ring)
                        .unwrap()
                        .translation()
                        .abs_diff_eq(Vec3::from_array(hit), 1e-4)
                );
            }
        }
    }

    #[test]
    fn whole_map_frames_the_bounds_and_restores_the_previous_orbit() {
        let scratch = Scratch::new("frame-map");
        let mut app = keys_app(&scratch);
        app.insert_resource(TerrainHeights(Heightfield::build(
            Layout::default(),
            &land::height,
        )));
        tap(&mut app, KeyCode::KeyJ);
        let previous = orbit(&mut app);
        for aspect in [16.0 / 9.0, 0.6, 0.2] {
            let world = app.world_mut();
            let mut query = world.query::<&mut Projection>();
            let mut projection = query.single_mut(world).unwrap();
            let Projection::Perspective(p) = &mut *projection else {
                panic!("perspective")
            };
            p.aspect_ratio = aspect;
            p.far = FAR_PLANE;
            tap(&mut app, KeyCode::Home);
            let view = orbit(&mut app);
            assert_eq!([view.focus[0], view.focus[2]], [0.0, 0.0]);
            assert!(view.distance <= view.max_distance);
            assert!(view.distance >= view.min_distance);
            assert_eq!(fine_radius(view.distance * view.pitch.sin()), 0.0);
            let world = app.world_mut();
            let mut query = world.query::<&Projection>();
            let Projection::Perspective(p) = query.single(world).unwrap() else {
                panic!("perspective")
            };
            let eye = Vec3::from_array(view.eye());
            let pose =
                Transform::from_translation(eye).looking_at(Vec3::from_array(view.focus), Vec3::Y);
            let tan = (p.fov / 2.0).tan();
            for x in [-2048., 2048.] {
                for z in [-2048., 2048.] {
                    for y in [-50., 300.] {
                        let local = pose.rotation.inverse() * (Vec3::new(x, y, z) - eye);
                        let depth = -local.z;
                        assert!(depth >= p.near && depth <= p.far);
                        assert!(local.x.abs() <= depth * tan * aspect);
                        assert!(local.y.abs() <= depth * tan);
                    }
                }
            }
            tap(&mut app, KeyCode::Home);
            assert_eq!(orbit(&mut app), previous);
            let world = app.world_mut();
            let mut query = world.query::<&Projection>();
            let Projection::Perspective(p) = query.single(world).unwrap() else {
                panic!("perspective")
            };
            assert_eq!(p.far, FAR_PLANE);
        }
    }

    #[test]
    fn rts_pause_blocks_jump_on_the_opening_update() {
        let scratch = Scratch::new("pause-jump");
        let (mut app, _) = view_app(&scratch);
        let before = orbit(&mut app).focus;
        key(&mut app, KeyCode::KeyJ, ButtonState::Pressed);
        key(&mut app, KeyCode::Escape, ButtonState::Pressed);
        app.update();
        assert_eq!(orbit(&mut app).focus, before);
    }

    #[test]
    fn the_keys_jump_toggle_the_whole_map_and_open_pause() {
        let scratch = Scratch::new("acts");
        let mut app = keys_app(&scratch);

        tap(&mut app, KeyCode::KeyJ);
        // The map of these heights is 512 m wide, too small for the jump to
        // stay on it either way: it goes back by 1500 m.
        assert_eq!(orbit(&mut app).focus[0], -1500.0);

        let before = orbit(&mut app);
        tap(&mut app, KeyCode::Home);
        assert_eq!(
            [orbit(&mut app).focus[0], orbit(&mut app).focus[2]],
            [0.0; 2]
        );
        tap(&mut app, KeyCode::Home);
        assert_eq!(orbit(&mut app), before);

        assert!(!app.world().contains_resource::<SettingsOpen>());
        tap(&mut app, KeyCode::Escape);
        let world = app.world_mut();
        let mut menus = world.query::<&PauseMenu>();
        assert!(menus.iter(world).next().is_some());
    }
}
