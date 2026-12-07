//! The ground of a big map under a top-down camera: the skeleton of the RTS
//! starter. Make it your own here; `main.rs` only starts the app.

mod land;

pub use land::height;

use bevy::light::CascadeShadowConfigBuilder;
use bevy::prelude::*;
use gt_camera::{
    Orbit, OrbitCamera, OrbitCameraPlugin, OrbitCameraSystems, OrbitControls, PanKeys,
};
use gt_gpu::{
    DEFAULT_LADDER, GovernorSystems, GpuCheckPlugin, GpuFrameTime, GpuGovernorPlugin, GpuQuality,
    QualityCeiling,
};
use gt_playtest::{AgentPlaytestPlugin, FrameTracePlugin, TraceColumns};
use gt_settings::{
    Actions, Binding, Defaults, DisplayMode, DisplaySettings, OpenSettings, PixelSize,
    PresetChanged, SettingsPlugin, settings_closed,
};
use gt_terrain::{TerrainFocus, TerrainHeights, TerrainPlugin, TerrainStats, TerrainSystems};

/// Names the data folder: `<data>/<GAME_ID>/`, with `settings.txt`.
pub const GAME_ID: &str = "rust-game-template-rts";

/// A jump moves the view this far along x.
const JUMP_METRES: f32 = 1500.0;
/// The distance of the whole-map view.
const WHOLE_MAP_DISTANCE: f32 = 5000.0;
/// Fine tiles reach this many times the eye's height above the focus.
const FINE_REACH: f32 = 2.5;
/// Above this eye height no tile is fine.
const FINE_CEILING: f32 = 1500.0;
/// The mouse is at an edge of the window within this many pixels.
const EDGE_PAN_MARGIN: f32 = 8.0;
/// The far plane, past the corner of the map seen from the whole-map view.
const FAR_PLANE: f32 = 20_000.0;
/// How far a ray from the camera looks for the ground.
const RAY_REACH: f32 = 20_000.0;

/// What the app is doing: it loads the land, then plays it.
#[derive(States, Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum AppState {
    /// The land's heights are still being built; nothing moves yet.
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
    /// Opens the settings screen over the view.
    Settings,
}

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
        let playing = AppState::Playing;
        app.init_state::<AppState>()
            .insert_resource(CameraControls(controls(args)))
            .add_plugins((
                AgentPlaytestPlugin::from_args(args.clone(), playing),
                FrameTracePlugin::from_args(
                    args.clone(),
                    playing,
                    vec![
                        "frame_ms",
                        "gpu_ms",
                        "quality",
                        "fine_tiles",
                        "fine_pending",
                    ],
                ),
                GpuCheckPlugin::from_args(args.clone()),
                GpuGovernorPlugin::from_args(args.clone(), playing),
                OrbitCameraPlugin::default(),
                settings_plugin(args.clone()),
                TerrainPlugin::new(land::height),
            ))
            .add_systems(OnEnter(playing), spawn_scene)
            // In any state: the stored preset is announced once, at startup.
            .add_systems(Update, apply_preset.before(GovernorSystems))
            // After the governor has read this frame's GPU time in `Update`,
            // and after the terrain has counted this frame's tiles.
            .add_systems(PostUpdate, fill_trace_columns.after(TerrainSystems));
        add_view_systems(app);
        add_loading(app);
        // The settings screen takes the mouse and keys, so the camera takes none.
        app.configure_sets(PostUpdate, OrbitCameraSystems.run_if(settings_closed()));
    }
}

/// The settings: the actions and their default keys, a volume channel (this
/// starter plays no sound), the quality ladder's rungs as graphics presets and
/// the first run's window.
pub(crate) fn settings_plugin(args: Vec<String>) -> SettingsPlugin<Action> {
    SettingsPlugin::from_args(args, GAME_ID)
        .action("jump", Action::Jump, Binding::Key(KeyCode::KeyJ))
        .action("whole_map", Action::WholeMap, Binding::Key(KeyCode::KeyM))
        .action("settings", Action::Settings, Binding::Key(KeyCode::Escape))
        .label("jump", "Jump 1.5 km")
        .label("whole_map", "Whole map")
        .label("settings", "Settings")
        .volume_channel("effects", "Effects")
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

/// The view's systems while the land is played, in the order they run: the
/// actions move the focus and the distance first, so the follow moves the
/// camera, the marker and the tiles with them in the same frame.
fn add_view_systems(app: &mut App) {
    app.add_systems(
        Update,
        (
            (jump, whole_map, open_settings).run_if(settings_closed()),
            follow_focus,
            place_ring,
        )
            .chain()
            .run_if(in_state(AppState::Playing)),
    );
}

/// Waits in `Loading` until the terrain's heights exist.
fn add_loading(app: &mut App) {
    app.add_systems(
        PreUpdate,
        (|mut next: ResMut<NextState<AppState>>| next.set(AppState::Playing))
            .run_if(in_state(AppState::Loading))
            .run_if(resource_exists::<TerrainHeights>),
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
    }
}

/// The view at the start, over the level pad.
fn start_orbit() -> Orbit {
    Orbit {
        focus: [0.0, land::height([0.0, 0.0]), 0.0],
        yaw: 0.6,
        pitch: 0.95,
        distance: 180.0,
        min_distance: 60.0,
        max_distance: 6000.0,
        min_pitch: 0.6,
        max_pitch: 1.45,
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
    commands.spawn((
        Camera3d::default(),
        Projection::Perspective(PerspectiveProjection {
            far: FAR_PLANE,
            ..default()
        }),
        OrbitCamera(start_orbit()),
        controls.0,
    ));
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
    mut cameras: Query<&mut OrbitCamera>,
    mut markers: Query<(&mut Transform, &mut TerrainFocus), With<FocusMarker>>,
) {
    let Ok(mut camera) = cameras.single_mut() else {
        return;
    };
    let orbit = &mut camera.0;
    let (min, max) = heights.bounds();
    let x = orbit.focus[0].clamp(min[0], max[0]);
    let z = orbit.focus[2].clamp(min[1], max[1]);
    let y = heights.height_at([x, z]);
    orbit.focus = [x, y, z];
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

/// Toggles between the whole map's distance and the one before it.
fn whole_map(
    actions: Res<Actions<Action>>,
    mut cameras: Query<&mut OrbitCamera>,
    mut before: Local<Option<f32>>,
) {
    if !actions.just_pressed(Action::WholeMap) {
        return;
    }
    for mut camera in &mut cameras {
        let orbit = &mut camera.0;
        orbit.distance = before.take().unwrap_or_else(|| {
            *before = Some(orbit.distance);
            WHOLE_MAP_DISTANCE
        });
    }
}

fn open_settings(actions: Res<Actions<Action>>, mut open: MessageWriter<OpenSettings>) {
    if actions.just_pressed(Action::Settings) {
        open.write(OpenSettings);
    }
}

/// Puts the ring where the camera's view line meets the ground, and hides it
/// when that line misses.
fn place_ring(
    heights: Res<TerrainHeights>,
    cameras: Query<&GlobalTransform, With<Camera3d>>,
    mut rings: Query<(&mut Transform, &mut Visibility), With<Ring>>,
) {
    let (Ok(camera), Ok((mut transform, mut visibility))) = (cameras.single(), rings.single_mut())
    else {
        return;
    };
    let hit = heights.raycast(
        camera.translation().to_array(),
        camera.forward().to_array(),
        RAY_REACH,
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

/// The GPU and terrain columns of the `--trace-frames` row.
fn fill_trace_columns(
    gpu: Res<GpuFrameTime>,
    quality: Res<GpuQuality>,
    terrain: Res<TerrainStats>,
    mut columns: ResMut<TraceColumns>,
) {
    // Empty on a frame with no new measurement, so a repeat does not pass
    // for one.
    if let (true, Some(ms)) = (gpu.fresh, gpu.ms) {
        columns.set("gpu_ms", format_args!("{ms:.2}"));
    }
    columns.set("quality", quality.name);
    columns.set("fine_tiles", terrain.fine_tiles);
    columns.set("fine_pending", terrain.fine_pending);
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use bevy::input::keyboard::{Key, KeyboardInput};
    use bevy::input::{ButtonState, InputPlugin};
    use bevy::state::app::StatesPlugin;
    use gt_settings::{Bindings, SettingsOpen};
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
    fn the_edge_does_not_pan_under_the_agent_playtest() {
        let edge = |args: &[&str]| {
            let args: Vec<_> = args.iter().map(|arg| arg.to_string()).collect();
            controls(&args).edge_pan
        };
        assert_eq!(edge(&["rts"]), Some(8.0));
        assert_eq!(edge(&["rts", "--agent-playtest"]), None);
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
        let camera = app.world_mut().spawn(orbit_at([10.0, 0.0, -20.0])).id();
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

        app.world_mut()
            .get_mut::<OrbitCamera>(camera)
            .unwrap()
            .0
            .focus = [900.0, 0.0, 0.0];
        app.update();
        let expected = Vec3::new(256.0, plane([256.0, 0.0]), 0.0);
        assert!(at(&app).abs_diff_eq(expected, 1e-4), "{}", at(&app));
    }

    #[test]
    fn loading_waits_for_terrain_heights() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, StatesPlugin))
            .init_state::<AppState>();
        add_loading(&mut app);
        let state = |app: &App| *app.world().resource::<State<AppState>>().get();
        for _ in 0..5 {
            app.update();
            assert_eq!(state(&app), AppState::Loading);
        }
        app.insert_resource(plane_heights());
        app.update();
        assert_eq!(state(&app), AppState::Playing);
    }

    /// A settings file of the test's own, removed when the test ends.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(test: &str) -> Self {
            let name = format!("rts-{}-{test}", std::process::id());
            let dir = std::env::temp_dir().join(name);
            let _ = std::fs::remove_dir_all(&dir);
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
        app.add_plugins((MinimalPlugins, InputPlugin))
            .add_plugins(settings_plugin(args.map(String::from).to_vec()))
            .insert_resource(plane_heights())
            .add_systems(Update, (jump, whole_map, open_settings));
        app.world_mut().spawn(orbit_at([0.0; 3]));
        app.update();
        app
    }

    /// The starter's keys and the view's systems, wired as the plugin wires
    /// them, on a scratch settings file, with the camera at the start of a game
    /// and the marker; returns the marker's entity.
    fn view_app(scratch: &Scratch) -> (App, Entity) {
        let file = scratch.0.join("settings.txt");
        let args = ["rts", "--settings", file.to_str().expect("UTF-8")];
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, StatesPlugin, InputPlugin))
            .add_plugins(settings_plugin(args.map(String::from).to_vec()))
            .insert_resource(plane_heights())
            .insert_state(AppState::Playing);
        add_view_systems(&mut app);
        app.world_mut().spawn(orbit_at([0.0; 3]));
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

    fn key(app: &mut App, key_code: KeyCode, state: ButtonState) {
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
    fn tap(app: &mut App, key_code: KeyCode) {
        key(app, key_code, ButtonState::Pressed);
        app.update();
        key(app, key_code, ButtonState::Released);
        app.update();
    }

    fn orbit(app: &mut App) -> Orbit {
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
            (Action::WholeMap, KeyCode::KeyM),
            (Action::Settings, KeyCode::Escape),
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

        key(&mut app, KeyCode::KeyM, ButtonState::Pressed);
        app.update();
        // The whole map's eye is above the fine tiles' ceiling: none, in the
        // frame the view went there.
        assert_eq!(radius(&app), 0.0);
        key(&mut app, KeyCode::KeyM, ButtonState::Released);
        app.update();
    }

    #[test]
    fn the_keys_jump_toggle_the_whole_map_and_open_the_settings() {
        let scratch = Scratch::new("acts");
        let mut app = keys_app(&scratch);

        tap(&mut app, KeyCode::KeyJ);
        // The map of these heights is 512 m wide, too small for the jump to
        // stay on it either way: it goes back by 1500 m.
        assert_eq!(orbit(&mut app).focus[0], -1500.0);

        tap(&mut app, KeyCode::KeyM);
        assert_eq!(orbit(&mut app).distance, 5000.0);
        tap(&mut app, KeyCode::KeyM);
        assert_eq!(orbit(&mut app).distance, 180.0);

        assert!(!app.world().contains_resource::<SettingsOpen>());
        tap(&mut app, KeyCode::Escape);
        assert!(app.world().contains_resource::<SettingsOpen>());
    }
}
