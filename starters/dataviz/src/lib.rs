//! A 3D scatter plot of CSV data, and the starter that shows how the
//! template's crates fit together. Make it your own here; `main.rs` only
//! starts the app.

mod data;

pub use data::{Point, bucket, parse_points, value_range};

use std::path::PathBuf;
use std::time::Duration;

use bevy::light::CascadeShadowConfigBuilder;
use bevy::prelude::*;
use gt_camera::{Orbit, OrbitCamera, OrbitCameraPlugin};
use gt_gpu::{GpuCheckPlugin, GpuFrameTime, GpuGovernorPlugin, GpuQuality};
use gt_playtest::{AgentPlaytestPlugin, FrameTracePlugin, TraceColumns};
use gt_save::{LoadFrom, Loaded, RonCodec, SavePlugin, SaveTo, Slot};
use serde::{Deserialize, Serialize};

/// Names the save folder: `<data>/<GAME_ID>/saves/`.
const GAME_ID: &str = "rust-game-template-dataviz";
/// Shown unless `--data FILE` names another CSV.
const SAMPLE: &str = include_str!("../data/sample.csv");
/// F5 saves the view here and F9 loads it.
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
                OrbitCameraPlugin { turn_keys: true },
                save,
            ))
            // Nothing to load yet: a game would wait for its assets here.
            .add_systems(Startup, |mut next: ResMut<NextState<AppState>>| {
                next.set(AppState::Viewing)
            })
            .add_systems(OnEnter(viewing), spawn_scene)
            .add_systems(
                Update,
                (save_and_load_keys, apply_loaded_view).run_if(in_state(viewing)),
            )
            // After the governor has read this frame's GPU time in `Update`.
            .add_systems(PostUpdate, fill_trace_columns);
    }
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

/// F5 saves the view and F9 loads it.
fn save_and_load_keys(
    keys: Res<ButtonInput<KeyCode>>,
    mut saves: MessageWriter<SaveTo>,
    mut loads: MessageWriter<LoadFrom>,
) {
    if keys.just_pressed(KeyCode::F5) {
        saves.write(SaveTo(QUICK_SLOT));
    }
    if keys.just_pressed(KeyCode::F9) {
        loads.write(LoadFrom(QUICK_SLOT));
    }
}

/// Moves the camera to a loaded view, from F9 or `--continue`.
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
    use bevy::camera::primitives::MeshAabb;
    use gt_save::SaveCodec;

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

    #[test]
    fn f5_saves_and_f9_loads_the_first_slot() {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .init_resource::<ButtonInput<KeyCode>>()
            .add_message::<SaveTo>()
            .add_message::<LoadFrom>()
            .add_systems(Update, save_and_load_keys);
        let mut keys = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
        keys.press(KeyCode::F5);
        keys.press(KeyCode::F9);
        app.update();

        let world = app.world_mut();
        let saves: Vec<_> = world.resource_mut::<Messages<SaveTo>>().drain().collect();
        let loads: Vec<_> = world.resource_mut::<Messages<LoadFrom>>().drain().collect();
        assert_eq!(saves, [SaveTo(Slot::Player(1))]);
        assert_eq!(loads, [LoadFrom(Slot::Player(1))]);
    }
}
