//! What the frame trace reports: what each frame cost, how far the simulation
//! settled, and, on request, the paths it planned.

use bevy::platform::collections::HashSet;
use bevy::platform::time::Instant;
use bevy::prelude::*;
use gt_collision::{CollisionStats, CollisionSystems};
use gt_gpu::{GpuFrameTime, GpuQuality};
use gt_map::{MapStats, MapSystems};
use gt_npc::{Npc, NpcStats};
use gt_path::{NavOrder, NavStats, PathSystems};
use gt_playtest::{FrameTraceSystems, TraceColumns};
use gt_sound::SoundStats;
use gt_terrain::{TerrainHeights, TerrainStats, TerrainSystems};

use crate::nav::{RefillStats, millis_since};
use crate::units::{MoveStats, UnitKind, move_units};
use crate::{AppState, BeforePathPlanning};

/// The `--trace-frames` columns, in the order they are written: the frame and
/// the GPU first, then what the world held, then what the CPU spent, then what
/// the movement did, then the map, the sound and the NPCs.
pub(crate) const COLUMNS: &[&str] = &[
    "frame_ms",
    "gpu_ms",
    "quality",
    "fine_tiles",
    "fine_pending",
    "units",
    "pair_tests",
    "max_overlap",
    "plans_queued",
    "plan_ms",
    "field_mb",
    "steer_ms",
    "main_ms",
    "sim_ms",
    "collision_ms",
    "path_ms",
    "move_ms",
    "refill_ms",
    "moving",
    "in_blocked",
    "stuck",
    "map_ms",
    "map_dots",
    "sound_ms",
    "sound_requested",
    "voices",
    "npc_ms",
    "npcs",
    "npcs_reacting",
];

/// The flag that draws the paths the units are following.
const SHOW_PATHS: &str = "--show-paths";
/// A path is drawn this far over the ground, in metres.
const PATH_LIFT: f32 = 0.6;
const PATH_COLOUR: Color = Color::srgb(0.2, 0.9, 0.4);

/// One CPU span of a frame: when it began, and how long it took.
#[derive(Default)]
struct Span {
    start: Option<Instant>,
    ms: Option<f32>,
}

impl Span {
    /// Begins the span, forgetting the last frame's.
    fn begin(&mut self) {
        self.start = Some(Instant::now());
        self.ms = None;
    }

    /// Ends the span [`Self::begin`] began, if it did.
    fn end(&mut self) {
        self.ms = self.start.map(millis_since);
    }
}

/// The CPU spans of the frame, from the stamps each pass set.
#[derive(Resource, Default)]
pub(crate) struct Spans {
    /// The main-world update, `First` to `Last`: the render world and its wait
    /// for presentation are not in it.
    main: Span,
    /// [`CollisionSystems`], which run before anything moves.
    collision: Span,
    /// [`PathSystems`]: from the end of the starter's own pre-path work
    /// ([`BeforePathPlanning`]) to the end of planning and steering. The rest
    /// of a frame's work is in it only when the executor runs something else in
    /// between, so it is an elapsed scheduling interval, not the isolated CPU
    /// time of planning.
    path: Span,
    /// The whole per-unit CPU: from the start of [`CollisionSystems`] to the
    /// end of `move_units`, with the NPCs' steering and motor, which run
    /// before it.
    sim: Span,
}

/// Adds the trace columns, their stamps and, with `--show-paths`, the paths
/// drawn on the ground while playing: until then there may be no ground.
///
/// The stamps are ordered so that each span brackets one pass: the path span
/// starts after [`BeforePathPlanning`], where the starter's grid refill, script
/// and input run, and ends before anything moves.
pub(crate) fn add_show(app: &mut App, args: &[String]) {
    app.init_resource::<Spans>()
        .add_systems(First, begin_main)
        .add_systems(PreUpdate, begin_collision.before(CollisionSystems))
        .add_systems(PreUpdate, end_collision.after(CollisionSystems))
        .add_systems(
            Update,
            begin_path.after(BeforePathPlanning).before(PathSystems),
        )
        .add_systems(Update, end_path.after(PathSystems).before(move_units))
        .add_systems(Update, end_sim.after(move_units))
        .add_systems(
            PostUpdate,
            fill_trace_columns
                .after(TerrainSystems)
                .after(MapSystems::Paint),
        )
        .add_systems(Last, end_main.before(FrameTraceSystems));
    if paths_shown(args) {
        // After the end stamp, so that drawing is not charged to `path_ms`.
        app.add_systems(
            Update,
            draw_paths
                .after(end_path)
                .run_if(in_state(AppState::Playing)),
        );
    }
}

/// Whether the command line asks for the paths to be drawn.
fn paths_shown(args: &[String]) -> bool {
    args.iter().any(|arg| arg == SHOW_PATHS)
}

fn begin_main(mut spans: ResMut<Spans>) {
    spans.main.begin();
}

/// Stamps the start of the collision pass, which is also where the whole
/// per-unit CPU of the frame starts.
fn begin_collision(mut spans: ResMut<Spans>) {
    spans.collision.begin();
    spans.sim.begin();
}

fn end_collision(mut spans: ResMut<Spans>) {
    spans.collision.end();
}

fn begin_path(mut spans: ResMut<Spans>) {
    spans.path.begin();
}

fn end_path(mut spans: ResMut<Spans>) {
    spans.path.end();
}

fn end_sim(mut spans: ResMut<Spans>) {
    spans.sim.end();
}

/// Ends the main-world span and reports it, after the rest of the row was
/// filled in `PostUpdate`.
fn end_main(mut spans: ResMut<Spans>, mut columns: ResMut<TraceColumns>) {
    spans.main.end();
    set_ms(&mut columns, "main_ms", spans.main.ms);
}

/// Writes a span's milliseconds, or leaves the cell empty on a frame where the
/// span did not run.
fn set_ms(columns: &mut TraceColumns, name: &str, ms: Option<f32>) {
    if let Some(ms) = ms {
        columns.set(name, format_args!("{ms:.2}"));
    }
}

/// The columns of the `--trace-frames` row: what the passes cost and counted,
/// and what the world holds.
#[expect(
    clippy::too_many_arguments,
    reason = "one group per source of counts and spans"
)]
fn fill_trace_columns(
    gpu: Res<GpuFrameTime>,
    quality: Res<GpuQuality>,
    terrain: Res<TerrainStats>,
    collision: Res<CollisionStats>,
    nav: Res<NavStats>,
    moves: Res<MoveStats>,
    refill: Res<RefillStats>,
    map: Option<Res<MapStats>>,
    sound: Option<Res<SoundStats>>,
    npc_stats: Res<NpcStats>,
    any_npc: Query<(), With<Npc>>,
    ordered: Query<(), (With<UnitKind>, With<NavOrder>)>,
    spans: Res<Spans>,
    mut columns: ResMut<TraceColumns>,
    mut planned: Local<u64>,
) {
    // Empty on a frame with no new measurement, so a repeat does not pass
    // for one.
    if let (true, Some(ms)) = (gpu.fresh, gpu.ms) {
        columns.set("gpu_ms", format_args!("{ms:.2}"));
    }
    columns.set("quality", quality.name);
    columns.set("fine_tiles", terrain.fine_tiles);
    columns.set("fine_pending", terrain.fine_pending);

    columns.set("units", collision.units);
    columns.set("pair_tests", collision.pair_tests);
    columns.set("max_overlap", format_args!("{:.3}", collision.max_overlap));

    columns.set("plans_queued", nav.queued);
    // The last plan's time again is no measurement: only a new plan is one.
    if nav.planned > *planned {
        columns.set("plan_ms", format_args!("{:.2}", nav.last_plan_ms));
    }
    *planned = nav.planned;
    columns.set(
        "field_mb",
        format_args!("{:.2}", nav.field_bytes as f64 / (1024.0 * 1024.0)),
    );
    columns.set("steer_ms", format_args!("{:.2}", nav.steer_ms));

    set_ms(&mut columns, "sim_ms", spans.sim.ms);
    set_ms(&mut columns, "collision_ms", spans.collision.ms);
    set_ms(&mut columns, "path_ms", spans.path.ms);

    columns.set("move_ms", format_args!("{:.2}", moves.ms));
    set_ms(&mut columns, "refill_ms", refill.ms);
    columns.set("moving", ordered.iter().count());
    columns.set("in_blocked", moves.in_blocked);
    columns.set("stuck", moves.stuck);
    let map = map.as_deref().copied().unwrap_or_default();
    columns.set("map_ms", format_args!("{:.2}", map.paint_ms));
    columns.set("map_dots", map.dots);
    // Empty under `--no-sound`.
    if let Some(sound) = sound {
        columns.set("sound_ms", format_args!("{:.3}", sound.pick_ms));
        columns.set("sound_requested", sound.requested);
        columns.set("voices", sound.voices);
    }
    // `NpcSystems` runs only while there is an `Npc`: without one, as under
    // `--no-npcs`, the stats are not of this frame.
    let npcs = if any_npc.is_empty() {
        NpcStats::default()
    } else {
        *npc_stats
    };
    columns.set("npc_ms", format_args!("{:.3}", npcs.ms));
    columns.set("npcs", npcs.npcs);
    columns.set("npcs_reacting", npcs.reacting);
}

/// Draws each planned path once, 0.6 m over the ground: units of one order
/// share their field, and so their path.
fn draw_paths(orders: Query<&NavOrder>, heights: Res<TerrainHeights>, mut gizmos: Gizmos) {
    let mut drawn = HashSet::new();
    for order in &orders {
        let Some(path) = order.path() else {
            continue;
        };
        if !drawn.insert(path.as_ptr() as usize) {
            continue;
        }
        gizmos.linestrip(
            path.iter()
                .map(|&[x, z]| Vec3::new(x, heights.height_at([x, z]) + PATH_LIFT, z)),
            PATH_COLOUR,
        );
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};

    use bevy::gizmos::GizmoPlugin;
    use bevy::mesh::MeshPlugin;
    use bevy::state::app::StatesPlugin;
    use bevy::transform::TransformPlugin;
    use gt_collision::CollisionPlugin;
    use gt_path::{MoveOrder, NavAgent, PathPlugin};
    use gt_playtest::FrameTracePlugin;
    use gt_terrain::{Heightfield, Layout};

    use super::*;
    use crate::tests::Scratch;
    use crate::units::{add_units, unit_bundle};

    /// A headless app that traces [`COLUMNS`] to a scratch file while playing,
    /// with the resources the columns read. `flags` are the command line that
    /// [`add_show`] gets; `extra` adds what the test needs.
    fn trace_app(
        scratch: &Scratch,
        flags: &[&str],
        extra: impl FnOnce(&mut App),
    ) -> (App, PathBuf) {
        let path = scratch.0.join("trace.csv");
        let args = ["rts", "--trace-frames", path.to_str().expect("UTF-8")];
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, StatesPlugin))
            .init_state::<AppState>()
            .add_plugins(FrameTracePlugin::from_args(
                args.map(String::from).to_vec(),
                AppState::Playing,
                COLUMNS.to_vec(),
            ))
            .insert_resource(GpuFrameTime::default())
            .insert_resource(GpuQuality {
                level: 0,
                name: "test",
            })
            .insert_resource(TerrainStats::default())
            .insert_resource(CollisionStats::default())
            .insert_resource(NavStats::default())
            .init_resource::<MoveStats>()
            .init_resource::<NpcStats>()
            .insert_resource(RefillStats::default());
        extra(&mut app);
        let flags: Vec<String> = flags.iter().map(|flag| flag.to_string()).collect();
        add_show(&mut app, &flags);
        app.world_mut()
            .resource_mut::<NextState<AppState>>()
            .set(AppState::Playing);
        (app, path)
    }

    /// Adds the units and what they move by, on a flat map of 128 m.
    fn with_paths_and_units(app: &mut App) {
        let map = Layout {
            size: 128.0,
            ..Layout::default()
        };
        app.add_plugins((
            TransformPlugin,
            CollisionPlugin::new(),
            PathPlugin::new(map.min_corner(), map.size),
        ))
        .insert_resource(TerrainHeights(Heightfield::build(map, &|_| 0.0)));
        add_units(app);
    }

    /// The traced rows, each a cell per [`COLUMNS`] entry.
    fn rows(path: &Path) -> Vec<Vec<String>> {
        fs::read_to_string(path)
            .expect("the trace file")
            .lines()
            .skip(1)
            .map(|row| row.split(',').skip(2).map(String::from).collect())
            .collect()
    }

    /// The cell of `name` in `row`.
    fn cell<'a>(row: &'a [String], name: &str) -> &'a str {
        let at = COLUMNS
            .iter()
            .position(|column| *column == name)
            .expect("a traced column");
        &row[at]
    }

    #[test]
    fn the_trace_columns_are_the_documented_ones() {
        assert_eq!(
            COLUMNS,
            [
                "frame_ms",
                "gpu_ms",
                "quality",
                "fine_tiles",
                "fine_pending",
                "units",
                "pair_tests",
                "max_overlap",
                "plans_queued",
                "plan_ms",
                "field_mb",
                "steer_ms",
                "main_ms",
                "sim_ms",
                "collision_ms",
                "path_ms",
                "move_ms",
                "refill_ms",
                "moving",
                "in_blocked",
                "stuck",
                "map_ms",
                "map_dots",
                "sound_ms",
                "sound_requested",
                "voices",
                "npc_ms",
                "npcs",
                "npcs_reacting",
            ]
        );
    }

    #[test]
    fn moving_counts_only_units() {
        let scratch = Scratch::new("moving-units");
        let (mut app, path) = trace_app(&scratch, &[], with_paths_and_units);
        let unit = app
            .world_mut()
            .spawn(unit_bundle(UnitKind::Small, Vec3::ZERO))
            .id();
        let walker = app
            .world_mut()
            .spawn((
                NavAgent { radius: 0.5 },
                Transform::default(),
                GlobalTransform::default(),
            ))
            .id();
        app.world_mut().write_message(MoveOrder {
            units: vec![unit, walker],
            to: Vec2::new(10.0, 0.0),
        });
        // An order is in the frame it is read; its plan is looked at later.
        app.update();

        for ordered in [unit, walker] {
            assert!(app.world().get::<NavOrder>(ordered).is_some());
        }
        assert_eq!(cell(&rows(&path)[0], "moving"), "1");
    }

    #[test]
    fn npc_columns_report_the_work_and_the_no_npcs_baseline() {
        let scratch = Scratch::new("npc-columns");
        let (mut app, path) = trace_app(&scratch, &[], |_| {});
        app.update();
        let npc = app.world_mut().spawn(Npc::new(1.0, 2.0)).id();
        let worked = NpcStats {
            npcs: 25,
            reacting: 3,
            ms: 0.125,
        };
        app.world_mut().insert_resource(worked);
        app.update();
        // The set ran and steered nobody, every NPC being unusable: its time
        // is still reported.
        app.world_mut().insert_resource(NpcStats {
            npcs: 0,
            reacting: 0,
            ms: 0.031,
        });
        app.update();
        // With no NPC the set does not run, and what it left is not reported.
        app.world_mut().despawn(npc);
        app.world_mut().insert_resource(worked);
        app.update();

        let rows = rows(&path);
        fn npc_cells(row: &[String]) -> [&str; 3] {
            ["npc_ms", "npcs", "npcs_reacting"].map(|name| cell(row, name))
        }
        assert_eq!(npc_cells(&rows[0]), ["0.000", "0", "0"]);
        assert_eq!(npc_cells(&rows[1]), ["0.125", "25", "3"]);
        assert_eq!(npc_cells(&rows[2]), ["0.031", "0", "0"]);
        assert_eq!(npc_cells(&rows[3]), ["0.000", "0", "0"]);
    }

    #[test]
    fn sound_columns_are_empty_without_sound() {
        let scratch = Scratch::new("sound-columns");
        let (mut app, path) = trace_app(&scratch, &[], |_| {});
        app.update();
        app.insert_resource(SoundStats {
            requested: 5000,
            voices: 16,
            pick_ms: 0.25,
            ..default()
        });
        app.update();
        let rows = rows(&path);
        let sound = |row| ["sound_ms", "sound_requested", "voices"].map(|name| cell(row, name));
        assert_eq!(sound(&rows[0]), ["", "", ""]);
        assert_eq!(sound(&rows[1]), ["0.250", "5000", "16"]);
    }

    #[test]
    fn map_columns_report_painting_and_the_no_map_baseline() {
        let scratch = Scratch::new("map-columns");
        let (mut app, path) = trace_app(&scratch, &[], |_| {});
        app.update();
        app.insert_resource(MapStats {
            dots: 42,
            paint_ms: 0.25,
        });
        app.update();
        let rows = rows(&path);
        assert_eq!(cell(&rows[0], "map_ms"), "0.00");
        assert_eq!(cell(&rows[0], "map_dots"), "0");
        assert_eq!(cell(&rows[1], "map_ms"), "0.25");
        assert_eq!(cell(&rows[1], "map_dots"), "42");
    }

    #[test]
    fn plan_ms_is_set_only_on_a_frame_with_a_new_plan() {
        let scratch = Scratch::new("plan-ms");
        let (mut app, path) = trace_app(&scratch, &[], |_| {});
        app.world_mut().insert_resource(NavStats {
            planned: 3,
            last_plan_ms: 12.5,
            ..default()
        });
        app.update();
        app.update();

        let rows = rows(&path);
        assert_eq!(rows.len(), 2, "{rows:?}");
        assert_eq!(cell(&rows[0], "plan_ms"), "12.50");
        assert_eq!(cell(&rows[1], "plan_ms"), "");
    }

    #[test]
    fn field_mb_is_in_mebibytes() {
        let scratch = Scratch::new("field-mb");
        let (mut app, path) = trace_app(&scratch, &[], |_| {});
        app.world_mut().insert_resource(NavStats {
            field_bytes: 2 * 1024 * 1024,
            ..default()
        });
        app.update();

        let rows = rows(&path);
        assert_eq!(cell(&rows[0], "field_mb"), "2.00");
    }

    #[test]
    fn the_spans_are_filled_each_frame() {
        let scratch = Scratch::new("spans");
        let (mut app, path) = trace_app(&scratch, &[], with_paths_and_units);
        for _ in 0..3 {
            app.update();
        }

        let rows = rows(&path);
        assert_eq!(rows.len(), 3, "{rows:?}");
        let ms = |row: &[String], name: &str| {
            let text = cell(row, name);
            text.parse::<f32>()
                .unwrap_or_else(|_| panic!("{name} is not a number: {text:?}"))
        };
        // Every frame, the first one included, fills every span.
        for (index, row) in rows.iter().enumerate() {
            for name in ["main_ms", "sim_ms", "collision_ms", "path_ms"] {
                assert!(
                    ms(row, name) >= 0.0,
                    "row {index}: {name} = {}",
                    ms(row, name)
                );
            }
            assert!(
                ms(row, "sim_ms") <= ms(row, "main_ms"),
                "row {index}: {}",
                row.join(",")
            );
        }
    }

    /// The window opens before the terrain is built.
    #[test]
    fn show_paths_waits_for_the_ground() {
        let scratch = Scratch::new("paths-loading");
        let (mut app, _) = trace_app(&scratch, &[SHOW_PATHS], |app| {
            // What `Gizmos` needs.
            app.add_plugins((
                TransformPlugin,
                AssetPlugin::default(),
                MeshPlugin,
                GizmoPlugin,
            ));
        });
        // Stays in `Loading`, with no `TerrainHeights`.
        app.world_mut()
            .resource_mut::<NextState<AppState>>()
            .reset();
        app.update();
    }

    #[test]
    fn show_paths_reads_its_flag() {
        let args = |arg: &str| vec!["rts".to_string(), arg.to_string()];
        assert!(paths_shown(&args("--show-paths")));
        assert!(!paths_shown(&[]));
        assert!(!paths_shown(&args("--show-path")));
        assert!(!paths_shown(&args("--agent-playtest")));
    }
}
