//! A 3D scatter plot of CSV data, and the starter that shows how the
//! template's crates fit together. Make it your own here; `main.rs` only
//! starts the app.

mod data;

pub use data::{Point, bucket, parse_points, value_range};

use std::path::PathBuf;
use std::time::Duration;

use bevy::light::CascadeShadowConfigBuilder;
use bevy::prelude::*;
use gt_camera::{Orbit, OrbitCamera, OrbitCameraPlugin, OrbitCameraSystems};
use gt_gpu::{
    DEFAULT_LADDER, GovernorSystems, GpuCheckPlugin, GpuFrameTime, GpuGovernorPlugin, GpuQuality,
    QualityCeiling,
};
use gt_playtest::{AgentPlaytestPlugin, FrameTracePlugin, TraceColumns};
use gt_save::{LoadFrom, Loaded, RonCodec, SavePlugin, SaveTo, Saved, Slot};
use gt_settings::{
    Actions, Binding, Defaults, DisplayMode, DisplaySettings, OpenSettings, PixelSize,
    PresetChanged, SettingsPlugin, settings_closed,
};
use serde::{Deserialize, Serialize};

/// Names the data folder: `<data>/<GAME_ID>/`, with `settings.txt` and `saves/`.
pub const GAME_ID: &str = "rust-game-template-dataviz";
/// Shown unless `--data FILE` names another CSV.
const SAMPLE: &str = include_str!("../data/sample.csv");
/// The save and load actions use this slot.
const QUICK_SLOT: Slot = Slot::Player(1);
const COLOR_BUCKETS: usize = 8;
/// A point's sphere radius, as a share of the data's widest extent.
const POINT_RADIUS_SHARE: f32 = 0.02;

#[derive(States, Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum AppState {
    #[default]
    Loading,
    Viewing,
}

/// What the player does with a key, rebindable on the settings screen.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Action {
    Save,
    Load,
    Settings,
}

/// The view the player saves: the orbit camera's place.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
pub struct ViewSave {
    pub focus: [f32; 3],
    pub yaw: f32,
    pub pitch: f32,
    pub distance: f32,
}

impl From<&Orbit> for ViewSave {
    fn from(orbit: &Orbit) -> Self {
        Self {
            focus: orbit.focus,
            yaw: orbit.yaw,
            pitch: orbit.pitch,
            distance: orbit.distance,
        }
    }
}

impl ViewSave {
    /// Puts `orbit` where the save was, keeping its limits.
    fn apply_to(&self, orbit: &mut Orbit) {
        orbit.focus = self.focus;
        orbit.yaw = self.yaw;
        orbit.pitch = self.pitch.clamp(orbit.min_pitch, orbit.max_pitch);
        orbit.distance = self.distance.clamp(orbit.min_distance, orbit.max_distance);
    }
}

/// The app: the scene, its keys, and the template crates set up for it.
/// Add after `DefaultPlugins`: the crates log while they are added.
pub struct DatavizPlugin {
    /// The CSV shown instead of the bundled sample.
    pub data_file: Option<PathBuf>,
    /// The command line, for the template crates to read their own flags.
    pub args: Vec<String>,
}

impl DatavizPlugin {
    /// Reads `--data FILE`; the crates read their own flags from `args`.
    pub fn from_args(args: impl IntoIterator<Item = String>) -> Self {
        let args: Vec<String> = args.into_iter().collect();
        let data_file = args
            .iter()
            .position(|arg| arg == "--data")
            .and_then(|at| args.get(at + 1))
            .filter(|value| !value.starts_with("--"))
            .map(PathBuf::from);
        Self { data_file, args }
    }

    /// The `--data` file's points, or the bundled sample's when there is no
    /// such file or it does not read.
    fn points(&self) -> Vec<Point> {
        if let Some(path) = &self.data_file {
            let read = std::fs::read_to_string(path).map_err(|error| error.to_string());
            match read.and_then(|text| parse_points(&text)) {
                Ok(points) => return points,
                Err(error) => warn!("--data {}: {error}; showing the sample", path.display()),
            }
        }
        parse_points(SAMPLE).expect("the bundled sample parses")
    }
}

impl Plugin for DatavizPlugin {
    fn build(&self, app: &mut App) {
        let args = &self.args;
        if self.data_file.is_none() && args.iter().any(|arg| arg == "--data") {
            warn!("--data needs a file name; showing the sample");
        }
        let viewing = AppState::Viewing;
        let save = SavePlugin {
            autosave_every: Some(Duration::from_secs(60)),
            ..SavePlugin::from_args(args.clone(), GAME_ID, RonCodec, snapshot_view, viewing)
        };
        app.init_state::<AppState>()
            .insert_resource(Points(self.points()))
            .add_plugins((
                AgentPlaytestPlugin::from_args(args.clone(), viewing),
                FrameTracePlugin::from_args(
                    args.clone(),
                    viewing,
                    vec!["frame_ms", "gpu_ms", "quality"],
                ),
                GpuCheckPlugin::from_args(args.clone()),
                GpuGovernorPlugin::from_args(args.clone(), viewing),
                OrbitCameraPlugin {
                    turn_keys: true,
                    ..default()
                },
                save,
                settings_plugin(args.clone()),
            ))
            // Nothing to load yet: a game would wait for its assets here.
            .add_systems(Startup, |mut next: ResMut<NextState<AppState>>| {
                next.set(AppState::Viewing)
            })
            .add_systems(OnEnter(viewing), spawn_scene)
            .add_systems(
                Update,
                (save_and_load_keys, open_settings, apply_loaded_view).run_if(in_state(viewing)),
            )
            // In any state: the stored preset is announced once, at startup.
            .add_systems(Update, (apply_preset.before(GovernorSystems), log_saves))
            // After the governor has read this frame's GPU time in `Update`.
            .add_systems(PostUpdate, fill_trace_columns);
        hold_camera_under_settings(app);
    }
}

/// The settings: the actions and their default keys, a volume channel (this
/// starter plays no sound), the quality ladder's rungs as graphics presets and
/// the first run's window.
pub(crate) fn settings_plugin(args: Vec<String>) -> SettingsPlugin<Action> {
    SettingsPlugin::from_args(args, GAME_ID)
        .action("save", Action::Save, Binding::Key(KeyCode::F5))
        .action("load", Action::Load, Binding::Key(KeyCode::F9))
        .action("settings", Action::Settings, Binding::Key(KeyCode::Escape))
        .label("save", "Save view")
        .label("load", "Load view")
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

/// The settings screen takes the mouse and keys, so the camera takes none.
fn hold_camera_under_settings(app: &mut App) {
    app.configure_sets(PostUpdate, OrbitCameraSystems.run_if(settings_closed()));
}

/// The points shown.
#[derive(Resource)]
struct Points(Vec<Point>);

/// A ground plane under the points, a sun with shadows, the orbit camera
/// framing the points, and one sphere per point coloured by its value.
fn spawn_scene(
    points: Res<Points>,
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let positions = points
        .0
        .iter()
        .map(|point| Vec3::from_array(point.position));
    let low = positions.clone().reduce(Vec3::min).unwrap_or(Vec3::ZERO);
    let high = positions.reduce(Vec3::max).unwrap_or(Vec3::ZERO);
    let center = (low + high) / 2.0;
    let size = (high - low).max_element().max(1.0);
    let radius = size * POINT_RADIUS_SHARE;

    // At y = 0, or under the lowest point.
    let ground_y = 0.0_f32.min(low.y - radius);
    let ground = Plane3d::default()
        .mesh()
        .size(high.x - low.x + size, high.z - low.z + size);
    commands.spawn((
        Mesh3d(meshes.add(ground)),
        MeshMaterial3d(materials.add(Color::srgb(0.35, 0.36, 0.38))),
        Transform::from_xyz(center.x, ground_y, center.z),
    ));

    commands.spawn((
        DirectionalLight {
            shadow_maps_enabled: true,
            ..default()
        },
        Transform::from_xyz(4.0, 10.0, 6.0).looking_at(Vec3::ZERO, Vec3::Y),
        // Bevy's default cascades reach 150 m; these fit the data.
        CascadeShadowConfigBuilder {
            first_cascade_far_bound: size,
            maximum_distance: size * 5.0,
            ..default()
        }
        .build(),
    ));

    let orbit = Orbit {
        focus: center.to_array(),
        distance: size * 1.8,
        ..default()
    };
    commands.spawn((Camera3d::default(), OrbitCamera(orbit)));

    let sphere = meshes.add(Sphere::new(radius));
    // Blue for the lowest values through to red for the highest.
    let palette: Vec<_> = (0..COLOR_BUCKETS)
        .map(|at| {
            let share = at as f32 / (COLOR_BUCKETS - 1) as f32;
            materials.add(Color::hsl(240.0 * (1.0 - share), 0.8, 0.55))
        })
        .collect();
    let range = value_range(&points.0).unwrap_or_default();
    for point in &points.0 {
        let color = &palette[bucket(point.value, range, COLOR_BUCKETS)];
        commands.spawn((
            Mesh3d(sphere.clone()),
            MeshMaterial3d(color.clone()),
            Transform::from_translation(Vec3::from_array(point.position)),
        ));
    }
}

/// The save's snapshot: the first orbit camera's view.
fn snapshot_view(world: &mut World) -> Option<ViewSave> {
    let mut cameras = world.query::<&OrbitCamera>();
    let orbit = cameras.iter(world).next().map(|camera| camera.0);
    Some(ViewSave::from(&orbit.unwrap_or_default()))
}

/// The save action saves the view and the load action loads it.
fn save_and_load_keys(
    actions: Res<Actions<Action>>,
    mut saves: MessageWriter<SaveTo>,
    mut loads: MessageWriter<LoadFrom>,
) {
    if actions.just_pressed(Action::Save) {
        saves.write(SaveTo(QUICK_SLOT));
    }
    if actions.just_pressed(Action::Load) {
        loads.write(LoadFrom(QUICK_SLOT));
    }
}

fn open_settings(actions: Res<Actions<Action>>, mut open: MessageWriter<OpenSettings>) {
    if actions.just_pressed(Action::Settings) {
        open.write(OpenSettings);
    }
}

/// Where the two crates meet: preset 0, Auto, lets the governor use the whole
/// ladder, and a named preset caps it at that rung.
fn apply_preset(mut changed: MessageReader<PresetChanged>, mut ceiling: ResMut<QualityCeiling>) {
    for &PresetChanged(preset) in changed.read() {
        let rung = preset.checked_sub(1).unwrap_or(DEFAULT_LADDER.len() - 1);
        *ceiling = QualityCeiling(rung);
    }
}

fn log_saves(mut saved: MessageReader<Saved>) {
    for &Saved(slot) in saved.read() {
        info!("Saved the view to {slot:?}");
    }
}

/// Moves the camera to a loaded view, from the load action or `--continue`.
fn apply_loaded_view(
    mut loaded: MessageReader<Loaded<ViewSave>>,
    mut cameras: Query<&mut OrbitCamera>,
) {
    for Loaded { data, .. } in loaded.read() {
        for mut camera in &mut cameras {
            data.apply_to(&mut camera.0);
        }
    }
}

/// The GPU columns of the `--trace-frames` row.
fn fill_trace_columns(
    gpu: Res<GpuFrameTime>,
    quality: Res<GpuQuality>,
    mut columns: ResMut<TraceColumns>,
) {
    // Empty on a frame with no new measurement, so a repeat does not pass
    // for one.
    if let (true, Some(ms)) = (gpu.fresh, gpu.ms) {
        columns.set("gpu_ms", format_args!("{ms:.2}"));
    }
    columns.set("quality", quality.name);
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use bevy::camera::primitives::MeshAabb;
    use bevy::input::keyboard::{Key, KeyboardInput};
    use bevy::input::{ButtonState, InputPlugin};
    use gt_save::SaveCodec;
    use gt_settings::{Rebind, SetPreset, Settings, SettingsOpen};

    use super::*;

    const VIEW: ViewSave = ViewSave {
        focus: [1.0, 2.0, -3.0],
        yaw: 0.25,
        pitch: 0.75,
        distance: 12.5,
    };

    fn plugin(args: &[&str]) -> DatavizPlugin {
        DatavizPlugin::from_args(args.iter().map(|arg| arg.to_string()))
    }

    #[test]
    fn data_flag_names_the_file() {
        let file = |args: &[&str]| plugin(args).data_file;
        assert_eq!(
            file(&["dataviz", "--data", "a.csv", "--new"]),
            Some(PathBuf::from("a.csv"))
        );
        assert_eq!(file(&["dataviz", "--new"]), None);
        assert_eq!(file(&["dataviz", "--data"]), None);
        assert_eq!(file(&["dataviz", "--data", "--new"]), None);
    }

    #[test]
    fn an_unreadable_or_invalid_data_file_shows_the_sample() {
        let sample = parse_points(SAMPLE).expect("the bundled sample parses");
        let points = |path: &str| plugin(&["dataviz", "--data", path]).points();
        assert_eq!(points("no/such/file.csv"), sample);
        // Readable, but not CSV.
        let manifest = concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml");
        assert_eq!(points(manifest), sample);

        // A good file is shown, so the above are fallbacks.
        let path = std::env::temp_dir().join(format!("dataviz-{}.csv", std::process::id()));
        std::fs::write(&path, "x,y,z,value\n1,2,3,4\n").expect("written");
        let shown = points(path.to_str().expect("a UTF-8 temp path"));
        std::fs::remove_file(&path).expect("removed");
        assert_eq!(
            shown,
            [Point {
                position: [1.0, 2.0, 3.0],
                value: 4.0
            }]
        );
    }

    #[test]
    fn spheres_and_ground_scale_with_the_data() {
        for scale in [1.0, 100.0] {
            let low = Vec3::new(0.0, -1.0, 0.0) * scale;
            let high = Vec3::new(10.0, 1.0, 5.0) * scale;
            let mut app = App::new();
            app.insert_resource(Points(
                [low, high]
                    .map(|at| Point {
                        position: at.to_array(),
                        value: at.y,
                    })
                    .to_vec(),
            ))
            .init_resource::<Assets<Mesh>>()
            .init_resource::<Assets<StandardMaterial>>()
            .add_systems(Update, spawn_scene);
            app.update();

            // Half extents and height of every mesh; only the ground is flat.
            let world = app.world_mut();
            let mut query = world.query::<(&Mesh3d, &Transform)>();
            let shapes: Vec<_> = query
                .iter(world)
                .map(|(mesh, transform)| {
                    let mesh = world.resource::<Assets<Mesh>>().get(&mesh.0).unwrap();
                    let half = mesh.get_aabb().unwrap().half_extents;
                    (half, transform.translation.y)
                })
                .collect();
            let radius = 10.0 * scale * 0.02;
            let (ground, spheres): (Vec<_>, Vec<_>) =
                shapes.iter().partition(|(half, _)| half.y == 0.0);
            assert_eq!(spheres.len(), 2);
            for (half, _) in spheres {
                assert!(
                    (half.x - radius).abs() < radius * 0.01,
                    "scale {scale}: radius {} not {radius}",
                    half.x
                );
            }
            // Under the lowest sphere.
            assert!((ground[0].1 - (low.y - radius)).abs() < 1e-3 * scale);
        }
    }

    #[test]
    fn view_save_round_trips_through_ron() {
        let text = RonCodec.encode(&VIEW).expect("written");
        assert_eq!(RonCodec.decode(&text), Ok(VIEW));
    }

    #[test]
    fn a_loaded_view_moves_the_orbit_and_a_snapshot_reads_it() {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .add_message::<Loaded<ViewSave>>()
            .add_systems(Update, apply_loaded_view);
        let camera = app.world_mut().spawn(OrbitCamera::default()).id();
        app.world_mut().write_message(Loaded {
            slot: Slot::Player(1),
            data: VIEW,
        });
        app.update();

        let orbit = app.world().get::<OrbitCamera>(camera).unwrap().0;
        assert_eq!(
            (orbit.focus, orbit.yaw, orbit.pitch, orbit.distance),
            (VIEW.focus, VIEW.yaw, VIEW.pitch, VIEW.distance)
        );
        // Zoom and pitch limits are the game's, not the save's.
        assert_eq!(orbit.max_distance, Orbit::default().max_distance);
        assert_eq!(snapshot_view(app.world_mut()), Some(VIEW));
    }

    /// A settings file of the test's own, removed when the test ends.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(test: &str) -> Self {
            let name = format!("dataviz-{}-{test}", std::process::id());
            let dir = std::env::temp_dir().join(name);
            let _ = std::fs::remove_dir_all(&dir);
            Self(dir)
        }

        fn file(&self) -> PathBuf {
            self.0.join("settings.txt")
        }

        /// The file's text; empty if there is none.
        fn text(&self) -> String {
            std::fs::read_to_string(self.file()).unwrap_or_default()
        }

        fn put(&self, text: &str) {
            std::fs::create_dir_all(&self.0).expect("made");
            std::fs::write(self.file(), text).expect("written");
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// Dataviz's settings and key systems, on the scratch file. Never the whole
    /// `DatavizPlugin`: its saves would go to the real save folder.
    fn settings_app(file: &Path) -> App {
        let args = ["dataviz", "--settings", file.to_str().expect("UTF-8")];
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, InputPlugin))
            .add_plugins(settings_plugin(args.map(String::from).to_vec()))
            .insert_resource(QualityCeiling(DEFAULT_LADDER.len() - 1))
            .add_message::<SaveTo>()
            .add_message::<LoadFrom>()
            .add_systems(Update, (save_and_load_keys, open_settings, apply_preset));
        app.update();
        app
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

    /// The saves and loads asked for since the last call.
    fn asked(app: &mut App) -> (Vec<SaveTo>, Vec<LoadFrom>) {
        let world = app.world_mut();
        let saves = world.resource_mut::<Messages<SaveTo>>().drain().collect();
        let loads = world.resource_mut::<Messages<LoadFrom>>().drain().collect();
        (saves, loads)
    }

    #[test]
    fn the_save_and_load_actions_use_the_first_slot() {
        let scratch = Scratch::new("actions");
        let mut app = settings_app(&scratch.file());
        key(&mut app, KeyCode::F5, ButtonState::Pressed);
        key(&mut app, KeyCode::F9, ButtonState::Pressed);
        app.update();
        assert_eq!(
            asked(&mut app),
            (
                vec![SaveTo(Slot::Player(1))],
                vec![LoadFrom(Slot::Player(1))]
            )
        );
    }

    #[test]
    fn a_rebound_save_key_saves() {
        let scratch = Scratch::new("rebound");
        let mut app = settings_app(&scratch.file());
        app.world_mut().write_message(Rebind {
            action: Action::Save,
            binding: Binding::Key(KeyCode::F6),
        });
        app.update();
        key(&mut app, KeyCode::F5, ButtonState::Pressed);
        app.update();
        assert_eq!(asked(&mut app).0, []);
        key(&mut app, KeyCode::F6, ButtonState::Pressed);
        app.update();
        assert_eq!(asked(&mut app).0, [SaveTo(Slot::Player(1))]);
    }

    #[test]
    fn auto_preset_lifts_the_ceiling_and_a_named_one_caps_it() {
        let scratch = Scratch::new("preset");
        // The stored preset caps from the start.
        scratch.put("graphics.preset = Reduced\n");
        let mut app = settings_app(&scratch.file());
        let ceiling = |app: &App| app.world().resource::<QualityCeiling>().0;
        assert_eq!(ceiling(&app), 1);

        let labels = app.world().resource::<Settings>().preset_labels().to_vec();
        assert_eq!(labels[0], "Auto");
        assert_eq!(labels[1..], DEFAULT_LADDER.map(|rung| rung.name));

        for (preset, rung) in [(0, DEFAULT_LADDER.len() - 1), (1, 0), (4, 3)] {
            app.world_mut().write_message(SetPreset(preset));
            app.update();
            assert_eq!(ceiling(&app), rung, "preset {preset}");
        }
    }

    #[test]
    fn the_settings_action_opens_the_screen() {
        let scratch = Scratch::new("opens");
        let mut app = settings_app(&scratch.file());
        assert!(!app.world().contains_resource::<SettingsOpen>());
        tap(&mut app, KeyCode::Escape);
        assert!(app.world().contains_resource::<SettingsOpen>());
    }

    /// The keys of `pwq verify`'s walk: save is rebound to F6 on the Controls
    /// tab, and then only F6 saves.
    #[test]
    fn the_walks_keys_rebind_save_to_f6() {
        let scratch = Scratch::new("walk");
        let mut app = settings_app(&scratch.file());
        use KeyCode::{ArrowDown, Enter, Escape, F5, F6, KeyA, Tab};
        for key_code in [
            Escape, KeyA, Tab, Tab, Tab, Enter, F6, ArrowDown, ArrowDown, ArrowDown, ArrowDown,
            Enter, Escape,
        ] {
            tap(&mut app, key_code);
        }
        assert!(!app.world().contains_resource::<SettingsOpen>());
        assert!(scratch.text().lines().any(|line| line == "keys.save = F6"));
        assert_eq!(asked(&mut app).0, []);

        let mut saves = Vec::new();
        for key_code in [F5, F6] {
            key(&mut app, key_code, ButtonState::Pressed);
            app.update();
            saves.extend(asked(&mut app).0);
        }
        assert_eq!(saves, [SaveTo(Slot::Player(1))]);
    }

    #[test]
    fn the_orbit_camera_is_held_while_the_settings_are_open() {
        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            InputPlugin,
            OrbitCameraPlugin {
                turn_keys: true,
                ..default()
            },
        ));
        hold_camera_under_settings(&mut app);
        let camera = app.world_mut().spawn(OrbitCamera::default()).id();
        let yaw = |app: &App| app.world().get::<OrbitCamera>(camera).unwrap().0.yaw;
        let start = yaw(&app);

        app.insert_resource(SettingsOpen);
        key(&mut app, KeyCode::KeyA, ButtonState::Pressed);
        // Two frames: the first has no time to turn in.
        app.update();
        app.update();
        assert_eq!(yaw(&app), start);

        app.world_mut().remove_resource::<SettingsOpen>();
        app.update();
        assert_ne!(yaw(&app), start);
    }
}
