//! The Bevy side of the GPU governor (see [`crate::governor`]).

use std::str::FromStr;

use bevy::diagnostic::DiagnosticsStore;
use bevy::ecs::system::SystemParam;
use bevy::light::DirectionalLightShadowMap;
use bevy::platform::time::Instant;
use bevy::prelude::*;
use bevy::render::diagnostic::RenderDiagnosticsPlugin;
use bevy::window::{Monitor, PresentMode, PrimaryMonitor, PrimaryWindow};

use super::gpu_time::{GpuFrameTime, read_gpu_frame_time};
use crate::args::{flag_value, has_flag};
use crate::governor::{DEFAULT_LADDER, DEFAULT_START, Governor, Rung, Step, frame_budget_ms};

/// The quality level in use and its rung's name. Output: a game steers it
/// with [`QualityStart`], [`QualityCeiling`] and [`QualityPin`].
/// Writing here only re-sizes the shadow maps; the governor ignores it.
#[derive(Resource, Clone, Copy, Debug, PartialEq, Eq)]
pub struct GpuQuality {
    pub level: usize,
    pub name: &'static str,
}

/// Holds the level, whatever the GPU time. [`GpuGovernorPlugin`] inserts it
/// from its `pin`, and the game may change it at any time, in any state.
///
/// `Some(level)` holds that level, or [`QualityCeiling`] while that is lower; a
/// level past the ladder means its top rung. `None` after `Some` leaves the
/// level where it is, under the ceiling, and judging starts afresh with no
/// level barred.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct QualityPin(pub Option<usize>);

/// Where the governor starts, for a game that knows only after its plugins
/// are built (say, once it has judged the GPU). Insert it by the end of
/// `Startup`: in `PostStartup` the governor starts over from it, and its
/// `ceiling` replaces [`QualityCeiling`]. Without it the plugin's `start` and
/// `ceiling` stand. A pinned governor ignores it, with a warning.
///
/// Applying it sends no [`QualityStepped`]: a game that starts high does the
/// starting rung's side effects by reading [`GpuQuality`] in `PostStartup`,
/// after [`GovernorSystems`].
#[derive(Resource, Clone, Copy, Debug, PartialEq, Eq)]
pub struct QualityStart {
    /// Clamped to the ladder, and to the ceiling.
    pub start: usize,
    /// Clamped to the ladder; `None` is the top rung.
    pub ceiling: Option<usize>,
}

/// Every system of the governor, in each schedule it has one (`First`,
/// `PostStartup`, `Update`, `PostUpdate` and `Last`), to order against.
#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct GovernorSystems;

/// The highest level the governor may use. The game may change it at any
/// time: lowering it under the level steps down at once (and bars the old
/// level for a while), raising it lets the level climb. A pinned level stays at
/// the lower of the pin and the ceiling.
#[derive(Resource, Clone, Copy, Debug, PartialEq, Eq)]
pub struct QualityCeiling(pub usize);

/// Sent when the level changes.
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct QualityStepped {
    pub from: usize,
    pub to: usize,
}

/// Steps a quality ladder with the GPU's measured headroom while in `run_in`.
///
/// Read [`GpuQuality`] for the level, cap it with [`QualityCeiling`], hold it
/// with [`QualityPin`], and listen for [`QualityStepped`]. A level known only
/// at run time comes as [`QualityStart`], and the plugin's systems are in
/// [`GovernorSystems`]. The start level is logged in `PostStartup`. With
/// `size_shadow_maps` the plugin itself gives `DirectionalLightShadowMap` the
/// rung's size. GPU time comes from `RenderDiagnosticsPlugin` (added when
/// missing); without timestamp queries the level stays where it started. Add
/// it after `DefaultPlugins`.
///
/// Use [`crate::recommended_wgpu_settings`] in `RenderPlugin` to skip the
/// shader invocation counts the governor never reads.
#[derive(Clone, Debug)]
pub struct GpuGovernorPlugin<S: States> {
    /// Cheapest first; at least one rung.
    pub ladder: Vec<Rung>,
    pub start: usize,
    pub ceiling: usize,
    /// Holds the level here, or at the ceiling while that is lower: GPU time
    /// never moves it. It is the first [`QualityPin`].
    pub pin: Option<usize>,
    /// The frame rate judged instead of the display's.
    pub target_fps: Option<f32>,
    pub run_in: S,
    pub size_shadow_maps: bool,
    /// What the start, step and ceiling log lines call the level.
    pub log_noun: &'static str,
    /// Whether `log_noun` is a plural, so the start line says "start" instead
    /// of "starts".
    pub log_noun_plural: bool,
    /// Command-line problems, logged by `build` because `from_args` may run
    /// before logging exists.
    pub warnings: Vec<String>,
}

impl<S: States> GpuGovernorPlugin<S> {
    /// The default ladder from Balanced up to its top, sizing shadow maps.
    pub fn new(run_in: S) -> Self {
        Self {
            ladder: DEFAULT_LADDER.to_vec(),
            start: DEFAULT_START,
            ceiling: DEFAULT_LADDER.len() - 1,
            pin: None,
            target_fps: None,
            run_in,
            size_shadow_maps: true,
            log_noun: "quality",
            log_noun_plural: false,
            warnings: Vec::new(),
        }
    }

    /// [`Self::new`], with `--target-fps N` and `--gpu-quality N` (a pinned
    /// level) read from `args`.
    pub fn from_args(args: impl IntoIterator<Item = String>, run_in: S) -> Self {
        let args: Vec<String> = args.into_iter().collect();
        let mut warnings = Vec::new();
        let positive = |fps: &f32| fps.is_finite() && *fps > 0.0;
        let target_fps = parsed_flag(
            &args,
            "--target-fps",
            "a positive number",
            positive,
            &mut warnings,
        );
        let pin = parsed_flag(
            &args,
            "--gpu-quality",
            "a level number",
            |_| true,
            &mut warnings,
        );
        Self {
            target_fps,
            pin,
            warnings,
            ..Self::new(run_in)
        }
    }
}

/// `flag`'s value parsed, or `None` with a warning when it is given without
/// one or with one that does not parse or is not `valid`.
fn parsed_flag<T: FromStr>(
    args: &[String],
    flag: &str,
    expected: &str,
    valid: impl Fn(&T) -> bool,
    warnings: &mut Vec<String>,
) -> Option<T> {
    if !has_flag(args, flag) {
        return None;
    }
    let value = flag_value(args, flag)
        .and_then(|value| value.parse().ok())
        .filter(valid);
    if value.is_none() {
        warnings.push(format!("{flag} needs {expected}; ignored"));
    }
    value
}

impl<S: States> Plugin for GpuGovernorPlugin<S> {
    fn build(&self, app: &mut App) {
        for warning in &self.warnings {
            warn!("{warning}");
        }
        assert!(!self.ladder.is_empty(), "GpuGovernorPlugin needs a ladder");
        let governor = Governor::new(
            self.ladder.len(),
            self.pin.unwrap_or(self.start),
            self.ceiling,
        );
        let level = governor.level();
        let name = self.ladder[level].name;
        if let Some(pin) = self.pin.filter(|&pin| pin != level) {
            warn!("pin {pin} is past the ladder or its ceiling; pinned at {level}");
        }
        if !app.is_plugin_added::<RenderDiagnosticsPlugin>() {
            app.add_plugins(RenderDiagnosticsPlugin);
        }
        app.init_resource::<DiagnosticsStore>()
            .init_resource::<GpuFrameTime>()
            .init_resource::<MainCpuTime>()
            .insert_resource(GpuQuality { level, name })
            .insert_resource(QualityCeiling(self.ceiling.min(self.ladder.len() - 1)))
            .insert_resource(QualityPin(self.pin))
            .insert_resource(Governed {
                governor,
                ladder: self.ladder.clone(),
                pin: self.pin,
                target_fps: self.target_fps,
                log_noun: self.log_noun,
                log_noun_plural: self.log_noun_plural,
            })
            .add_message::<QualityStepped>()
            .add_systems(First, note_main_frame_start.in_set(GovernorSystems))
            .add_systems(PostStartup, start_quality.in_set(GovernorSystems))
            .add_systems(Last, note_main_cpu_time.in_set(GovernorSystems))
            .add_systems(
                Update,
                (
                    read_gpu_frame_time,
                    apply_quality_limits.run_if(
                        resource_changed::<QualityCeiling>.or_eager(resource_changed::<QualityPin>),
                    ),
                    govern_gpu_quality
                        .run_if(in_state(self.run_in.clone()))
                        .run_if(unpinned),
                )
                    .chain()
                    .in_set(GovernorSystems),
            );
        if self.size_shadow_maps {
            app.add_systems(
                PostUpdate,
                size_shadow_maps
                    .run_if(resource_changed::<GpuQuality>)
                    .in_set(GovernorSystems),
            );
        }
    }
}

/// The governor and the ladder it moves on.
#[derive(Resource)]
struct Governed {
    governor: Governor,
    ladder: Vec<Rung>,
    /// The pin in force, which tells a release from no pin.
    pin: Option<usize>,
    target_fps: Option<f32>,
    log_noun: &'static str,
    log_noun_plural: bool,
}

impl Governed {
    fn start_line(&self, level_name: &str) -> String {
        let verb = if self.log_noun_plural {
            "start"
        } else {
            "starts"
        };
        format!("GPU: {} {verb} at {level_name}", self.log_noun)
    }

    fn step_line(&self, step: Step, reason: &str) -> String {
        let (from, to) = (self.ladder[step.from].name, self.ladder[step.to].name);
        format!("GPU: {} {from} -> {to} ({reason})", self.log_noun)
    }

    fn ceiling_reason(&self, ceiling: usize) -> String {
        format!("{} ceiling {ceiling}", self.log_noun)
    }

    /// Why a new pin or ceiling moved the level.
    fn limit_reason(&self, newly_pinned: Option<usize>, ceiling: usize) -> String {
        match newly_pinned {
            Some(pin) => format!("{} pinned at {pin}", self.log_noun),
            None => self.ceiling_reason(ceiling),
        }
    }

    /// Moves the governor to where the pin and the ceiling allow, and says why
    /// if that is a step.
    fn apply_limits(
        &mut self,
        pin: Option<usize>,
        ceiling: usize,
        now: f32,
    ) -> Option<(Step, String)> {
        let released = self.pin.is_some() && pin.is_none();
        let newly_pinned = pin.filter(|_| pin != self.pin);
        self.pin = pin;
        let step = match pin {
            Some(level) => self.governor.hold(level, ceiling, now),
            None => {
                let step = self.governor.set_ceiling(ceiling, now);
                // After the cap, so that the level it left is not barred either.
                if released {
                    self.governor.release(now);
                }
                step
            }
        };
        step.map(|step| (step, self.limit_reason(newly_pinned, ceiling)))
    }

    /// Makes a step public: the level, the message and the log.
    fn announce(
        &self,
        step: Step,
        reason: &str,
        quality: &mut GpuQuality,
        stepped: &mut MessageWriter<QualityStepped>,
    ) {
        info!("{}", self.step_line(step, reason));
        *quality = GpuQuality {
            level: step.to,
            name: self.ladder[step.to].name,
        };
        stepped.write(QualityStepped {
            from: step.from,
            to: step.to,
        });
    }
}

/// The main app's CPU time per frame (`First` to `Last`), smoothed: the
/// frame the CPU takes whatever the GPU does.
#[derive(Resource, Default, Debug)]
struct MainCpuTime {
    ms: f32,
    started: Option<Instant>,
}

fn note_main_frame_start(mut cpu: ResMut<MainCpuTime>) {
    cpu.started = Some(Instant::now());
}

fn note_main_cpu_time(mut cpu: ResMut<MainCpuTime>) {
    if let Some(started) = cpu.started.take() {
        let ms = started.elapsed().as_secs_f32() * 1000.0;
        cpu.ms += (ms - cpu.ms) * 0.1;
    }
}

/// Starts over from the game's [`QualityStart`], if it inserted one, and logs
/// the level the game starts at.
fn start_quality(
    wanted: Option<Res<QualityStart>>,
    pin: Res<QualityPin>,
    mut governed: ResMut<Governed>,
    mut quality: ResMut<GpuQuality>,
    mut ceiling: ResMut<QualityCeiling>,
) {
    match (wanted, pin.0) {
        (Some(_), Some(_)) => warn!("QualityStart is ignored: the level is pinned"),
        (Some(wanted), None) => {
            let rungs = governed.ladder.len();
            let top = wanted.ceiling.unwrap_or(rungs - 1).min(rungs - 1);
            governed.governor = Governor::new(rungs, wanted.start, top);
            let level = governed.governor.level();
            *quality = GpuQuality {
                level,
                name: governed.ladder[level].name,
            };
            *ceiling = QualityCeiling(top);
        }
        (None, _) => {}
    }
    info!("{}", governed.start_line(quality.name));
}

/// The game moved the pin or the ceiling: go where they allow at once.
fn apply_quality_limits(
    ceiling: Res<QualityCeiling>,
    pin: Res<QualityPin>,
    time: Res<Time<Real>>,
    mut governed: ResMut<Governed>,
    mut quality: ResMut<GpuQuality>,
    mut stepped: MessageWriter<QualityStepped>,
) {
    if let Some((step, reason)) = governed.apply_limits(pin.0, ceiling.0, time.elapsed_secs()) {
        governed.announce(step, &reason, &mut quality, &mut stepped);
    }
}

fn unpinned(pin: Res<QualityPin>) -> bool {
    pin.0.is_none()
}

/// The display the frames are paced by.
#[derive(SystemParam)]
struct DisplayPacing<'w, 's> {
    monitors: Query<'w, 's, &'static Monitor, With<PrimaryMonitor>>,
    windows: Query<'w, 's, &'static Window, With<PrimaryWindow>>,
}

impl DisplayPacing<'_, '_> {
    fn refresh_mhz(&self) -> Option<u32> {
        self.monitors
            .iter()
            .next()
            .and_then(|monitor| monitor.refresh_rate_millihertz)
    }

    fn vsync(&self) -> bool {
        self.windows.single().is_ok_and(|window| {
            matches!(
                window.present_mode,
                PresentMode::AutoVsync | PresentMode::Fifo | PresentMode::FifoRelaxed
            )
        })
    }
}

/// Feeds each frame's GPU time, once reported, to the governor against the
/// frame budget, and announces a step.
fn govern_gpu_quality(
    gpu: Res<GpuFrameTime>,
    cpu: Res<MainCpuTime>,
    time: Res<Time<Real>>,
    display: DisplayPacing,
    mut governed: ResMut<Governed>,
    mut quality: ResMut<GpuQuality>,
    mut stepped: MessageWriter<QualityStepped>,
) {
    let (true, Some(gpu_ms)) = (gpu.fresh, gpu.ms) else {
        return;
    };
    let budget = frame_budget_ms(
        display.refresh_mhz(),
        display.vsync(),
        governed.target_fps,
        cpu.ms,
    );
    let frame_ms = time.delta_secs() * 1000.0;
    let now = time.elapsed_secs();
    if let Some(step) = governed.governor.observe(now, gpu_ms, frame_ms, budget) {
        let reason = format!("frame budget {budget:.1} ms");
        governed.announce(step, &reason, &mut quality, &mut stepped);
    }
}

/// Gives the sun's shadow maps the level's size. Bevy allocates them in its
/// per-frame texture cache, so the new size takes one allocation.
fn size_shadow_maps(
    quality: Res<GpuQuality>,
    governed: Res<Governed>,
    map: Option<ResMut<DirectionalLightShadowMap>>,
) {
    if let Some(mut map) = map {
        map.size = governed.ladder[quality.level].shadow_map_size;
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use bevy::state::app::StatesPlugin;
    use bevy::time::TimeUpdateStrategy;

    use super::super::gpu_time::record;
    use super::*;

    #[derive(States, Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
    enum TestState {
        #[default]
        Running,
        Paused,
    }

    const FRAME: Duration = Duration::from_micros(16_667);

    /// A headless app with `plugin`, 60 frames to the second, in `Running`.
    fn app_with(plugin: GpuGovernorPlugin<TestState>) -> App {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, StatesPlugin))
            .insert_resource(TimeUpdateStrategy::ManualDuration(FRAME))
            .init_state::<TestState>()
            .add_plugins(plugin);
        app
    }

    /// When the next frame's GPU timing is stored: a later run of frames stays
    /// newer than an earlier one, or its timings would not count.
    #[derive(Resource)]
    struct NextTiming(Instant);

    /// Runs `seconds` of frames whose passes take `gpu_ms` on the GPU, and
    /// returns the steps sent meanwhile.
    fn run_frames(app: &mut App, seconds: u32, gpu_ms: f64) -> Vec<QualityStepped> {
        let start = app
            .world_mut()
            .get_resource_or_insert_with(|| NextTiming(Instant::now()))
            .0;
        app.insert_resource(NextTiming(start + FRAME * (seconds * 60)));
        let mut sent = Vec::new();
        for frame in 0..seconds * 60 {
            let time = start + FRAME * frame;
            let mut store = app.world_mut().resource_mut::<DiagnosticsStore>();
            record(&mut store, "render/main_pass/elapsed_gpu", time, gpu_ms);
            app.update();
            sent.extend(steps(app));
        }
        sent
    }

    fn level(app: &App) -> usize {
        app.world().resource::<GpuQuality>().level
    }

    fn steps(app: &mut App) -> Vec<QualityStepped> {
        let mut messages = app.world_mut().resource_mut::<Messages<QualityStepped>>();
        messages.drain().collect()
    }

    #[test]
    fn no_gpu_timings_never_step() {
        let mut app = app_with(GpuGovernorPlugin::new(TestState::Running));
        for _ in 0..100 {
            app.update();
        }
        assert_eq!(app.world().resource::<GpuFrameTime>().ms, None);
        assert_eq!(level(&app), DEFAULT_START);
        assert!(steps(&mut app).is_empty());
    }

    #[test]
    fn sustained_overrun_while_running_steps_down() {
        let mut app = app_with(GpuGovernorPlugin::new(TestState::Running));
        assert_eq!(
            run_frames(&mut app, 4, 30.0),
            [QualityStepped { from: 2, to: 1 }]
        );
        assert_eq!(level(&app), 1);
        assert_eq!(app.world().resource::<GpuQuality>().name, "Reduced");
    }

    #[test]
    fn outside_the_run_state_nothing_is_judged() {
        let mut app = app_with(GpuGovernorPlugin::new(TestState::Running));
        app.world_mut()
            .resource_mut::<NextState<TestState>>()
            .set(TestState::Paused);
        assert!(run_frames(&mut app, 10, 30.0).is_empty());
        assert_eq!(level(&app), DEFAULT_START);
    }

    #[test]
    fn pinned_quality_never_moves() {
        let mut app = app_with(GpuGovernorPlugin {
            pin: Some(1),
            ..GpuGovernorPlugin::new(TestState::Running)
        });
        assert_eq!(level(&app), 1);
        assert!(run_frames(&mut app, 10, 30.0).is_empty(), "overrun");
        assert!(run_frames(&mut app, 10, 1.0).is_empty(), "headroom");
        assert_eq!(level(&app), 1);
    }

    #[test]
    fn ceiling_change_sends_quality_stepped() {
        let mut app = app_with(GpuGovernorPlugin {
            start: 3,
            ..GpuGovernorPlugin::new(TestState::Running)
        });
        app.update();
        assert!(steps(&mut app).is_empty());
        app.insert_resource(QualityCeiling(1));
        app.update();
        assert_eq!(steps(&mut app), [QualityStepped { from: 3, to: 1 }]);
        assert_eq!(level(&app), 1);
    }

    #[test]
    fn a_pin_survives_a_ceiling_dip() {
        let mut app = app_with(GpuGovernorPlugin {
            pin: Some(3),
            ..GpuGovernorPlugin::new(TestState::Running)
        });
        app.update();
        app.insert_resource(QualityCeiling(1));
        app.update();
        assert_eq!(steps(&mut app), [QualityStepped { from: 3, to: 1 }]);
        assert_eq!(level(&app), 1);
        app.insert_resource(QualityCeiling(DEFAULT_LADDER.len() - 1));
        app.update();
        assert_eq!(steps(&mut app), [QualityStepped { from: 1, to: 3 }]);
        assert_eq!(level(&app), 3);
    }

    /// An app whose game inserts `start` in `Startup`, after its first frame.
    fn started_with(plugin: GpuGovernorPlugin<TestState>, start: QualityStart) -> App {
        let mut app = app_with(plugin);
        app.add_systems(Startup, move |mut commands: Commands| {
            commands.insert_resource(start)
        });
        app.update();
        app
    }

    fn ceiling(app: &App) -> usize {
        app.world().resource::<QualityCeiling>().0
    }

    #[test]
    fn a_quality_start_inserted_at_startup_sets_the_level_and_ceiling() {
        // The plugin's own ceiling is lower: the governor starts over.
        let plugin = GpuGovernorPlugin {
            start: 0,
            ceiling: 1,
            ..GpuGovernorPlugin::new(TestState::Running)
        };
        let start = QualityStart {
            start: 3,
            ceiling: Some(3),
        };
        let mut app = started_with(plugin.clone(), start);
        assert_eq!(level(&app), 3);
        assert_eq!(app.world().resource::<GpuQuality>().name, "High");
        assert_eq!(ceiling(&app), 3);
        assert!(run_frames(&mut app, 10, 1.0).is_empty(), "no climb past 3");

        let start = QualityStart {
            start: 3,
            ceiling: None,
        };
        let mut app = started_with(plugin, start);
        assert_eq!(ceiling(&app), DEFAULT_LADDER.len() - 1);
        assert_eq!(
            run_frames(&mut app, 8, 1.0),
            [QualityStepped { from: 3, to: 4 }]
        );
    }

    #[test]
    fn a_quality_start_is_clamped_to_the_ladder() {
        let start = QualityStart {
            start: 9,
            ceiling: Some(9),
        };
        let app = started_with(GpuGovernorPlugin::new(TestState::Running), start);
        let top = DEFAULT_LADDER.len() - 1;
        assert_eq!((level(&app), ceiling(&app)), (top, top));
    }

    #[test]
    fn a_pinned_governor_ignores_quality_start() {
        let plugin = GpuGovernorPlugin {
            pin: Some(1),
            ..GpuGovernorPlugin::new(TestState::Running)
        };
        let start = QualityStart {
            start: 3,
            ceiling: Some(3),
        };
        let mut app = started_with(plugin, start);
        assert_eq!(level(&app), 1);
        assert_eq!(ceiling(&app), DEFAULT_LADDER.len() - 1);
        assert!(steps(&mut app).is_empty());
    }

    #[test]
    fn the_log_noun_names_the_start_and_step_lines() {
        let app = app_with(GpuGovernorPlugin {
            log_noun: "shadows",
            log_noun_plural: true,
            ..GpuGovernorPlugin::new(TestState::Running)
        });
        let governed = app.world().resource::<Governed>();
        assert_eq!(
            governed.start_line("Balanced"),
            "GPU: shadows start at Balanced"
        );
        let step = Step { from: 2, to: 1 };
        assert_eq!(
            governed.step_line(step, "why"),
            "GPU: shadows Balanced -> Reduced (why)"
        );
        assert_eq!(governed.ceiling_reason(1), "shadows ceiling 1");
        let plain = app_with(GpuGovernorPlugin::new(TestState::Running));
        assert_eq!(
            plain.world().resource::<Governed>().start_line("Balanced"),
            "GPU: quality starts at Balanced"
        );
    }

    #[test]
    fn governor_systems_hold_the_whole_governor() {
        let mut app = app_with(GpuGovernorPlugin::new(TestState::Running));
        let never = || false;
        app.configure_sets(First, GovernorSystems.run_if(never))
            .configure_sets(PostStartup, GovernorSystems.run_if(never))
            .configure_sets(Update, GovernorSystems.run_if(never))
            .configure_sets(PostUpdate, GovernorSystems.run_if(never))
            .configure_sets(Last, GovernorSystems.run_if(never))
            .insert_resource(QualityStart {
                start: 3,
                ceiling: None,
            })
            .insert_resource(DirectionalLightShadowMap { size: 512 });
        assert!(run_frames(&mut app, 4, 30.0).is_empty());
        app.insert_resource(QualityCeiling(0));
        assert!(run_frames(&mut app, 1, 30.0).is_empty());
        assert_eq!(level(&app), DEFAULT_START);
        let world = app.world();
        assert_eq!(world.resource::<DirectionalLightShadowMap>().size, 512);
        assert_eq!(world.resource::<GpuFrameTime>().ms, None);
        assert_eq!(world.resource::<MainCpuTime>().ms, 0.0);
        assert!(world.resource::<MainCpuTime>().started.is_none());
    }

    #[test]
    fn shadow_maps_take_the_levels_size() {
        let mut app = app_with(GpuGovernorPlugin {
            start: 3,
            ..GpuGovernorPlugin::new(TestState::Running)
        });
        app.init_resource::<DirectionalLightShadowMap>();
        app.update();
        let size = |app: &App| app.world().resource::<DirectionalLightShadowMap>().size;
        assert_eq!(size(&app), 4096);
        app.insert_resource(QualityCeiling(0));
        app.update();
        assert_eq!(size(&app), 1024);
    }

    #[test]
    fn the_default_start_is_bevys_shadow_map_size() {
        assert_eq!(
            DEFAULT_LADDER[DEFAULT_START].shadow_map_size,
            DirectionalLightShadowMap::default().size
        );
    }

    #[test]
    fn from_args_reads_its_flags_and_ignores_the_rest() {
        let args = ["game", "--target-fps", "30", "--gpu-quality", "1", "--x"].map(String::from);
        let plugin = GpuGovernorPlugin::from_args(args, TestState::Running);
        assert_eq!(plugin.target_fps, Some(30.0));
        assert_eq!(plugin.pin, Some(1));
        assert!(plugin.warnings.is_empty());
        let plugin = GpuGovernorPlugin::from_args([], TestState::Running);
        assert_eq!((plugin.target_fps, plugin.pin), (None, None));
    }

    #[test]
    fn from_args_warns_about_bad_values_and_ignores_them() {
        let args = ["--target-fps", "-5", "--gpu-quality", "high"].map(String::from);
        let plugin = GpuGovernorPlugin::from_args(args, TestState::Running);
        assert_eq!((plugin.target_fps, plugin.pin), (None, None));
        assert_eq!(plugin.warnings.len(), 2, "{:?}", plugin.warnings);
        let missing = GpuGovernorPlugin::from_args(["--gpu-quality".into()], TestState::Running);
        assert!(missing.warnings[0].contains("--gpu-quality"));
    }

    fn pinned(level: usize) -> GpuGovernorPlugin<TestState> {
        GpuGovernorPlugin {
            pin: Some(level),
            ..GpuGovernorPlugin::new(TestState::Running)
        }
    }

    /// An app past its first frame, at the start level and not pinned.
    fn running() -> App {
        let mut app = app_with(GpuGovernorPlugin::new(TestState::Running));
        app.update();
        app
    }

    /// Changes the pin and runs a frame.
    fn pin(app: &mut App, level: Option<usize>) {
        app.world_mut().resource_mut::<QualityPin>().0 = level;
        app.update();
    }

    fn cap(app: &mut App, ceiling: usize) {
        app.insert_resource(QualityCeiling(ceiling));
        app.update();
    }

    fn pause(app: &mut App) {
        app.world_mut()
            .resource_mut::<NextState<TestState>>()
            .set(TestState::Paused);
        app.update();
    }

    #[test]
    fn the_plugins_pin_is_the_quality_pin() {
        let app = app_with(pinned(1));
        assert_eq!(*app.world().resource::<QualityPin>(), QualityPin(Some(1)));
        let app = app_with(GpuGovernorPlugin::new(TestState::Running));
        assert_eq!(*app.world().resource::<QualityPin>(), QualityPin(None));
    }

    #[test]
    fn a_pin_set_at_startup_sends_no_step() {
        let mut app = app_with(pinned(1));
        app.update();
        app.update();
        assert!(steps(&mut app).is_empty());
    }

    #[test]
    fn a_pin_set_at_run_time_moves_at_once_and_sends_quality_stepped() {
        let mut app = running();
        pin(&mut app, Some(4));
        assert_eq!(steps(&mut app), [QualityStepped { from: 2, to: 4 }]);
        assert_eq!(level(&app), 4);
    }

    #[test]
    fn a_pin_applies_outside_the_run_state() {
        let mut app = running();
        pause(&mut app);
        pin(&mut app, Some(0));
        assert_eq!(steps(&mut app), [QualityStepped { from: 2, to: 0 }]);
        assert_eq!(level(&app), 0);
    }

    #[test]
    fn a_pin_set_at_run_time_sizes_the_shadow_maps() {
        let mut app = running();
        app.init_resource::<DirectionalLightShadowMap>();
        pause(&mut app);
        pin(&mut app, Some(3));
        let size = app.world().resource::<DirectionalLightShadowMap>().size;
        assert_eq!(size, 4096);
    }

    #[test]
    fn gpu_time_never_moves_a_level_pinned_at_run_time() {
        let mut app = running();
        pin(&mut app, Some(3));
        steps(&mut app);
        assert!(run_frames(&mut app, 10, 30.0).is_empty(), "overrun");
        assert!(run_frames(&mut app, 10, 1.0).is_empty(), "headroom");
        assert_eq!(level(&app), 3);
    }

    #[test]
    fn a_pin_above_the_ceiling_is_held_at_the_ceiling() {
        let mut app = running();
        cap(&mut app, 1);
        steps(&mut app);
        pin(&mut app, Some(4));
        assert_eq!(level(&app), 1);
        assert!(steps(&mut app).is_empty());
        cap(&mut app, 4);
        assert_eq!(steps(&mut app), [QualityStepped { from: 1, to: 4 }]);
    }

    #[test]
    fn a_pin_past_the_ladder_at_run_time_means_its_top_rung() {
        let mut app = running();
        pin(&mut app, Some(9));
        assert_eq!(level(&app), DEFAULT_LADDER.len() - 1);
    }

    #[test]
    fn a_released_pin_keeps_the_level_and_gpu_time_moves_it_again() {
        let mut app = app_with(pinned(3));
        app.update();
        pin(&mut app, None);
        assert_eq!(level(&app), 3);
        assert!(steps(&mut app).is_empty());
        assert_eq!(
            run_frames(&mut app, 4, 30.0),
            [QualityStepped { from: 3, to: 2 }]
        );
    }

    #[test]
    fn a_released_pin_stays_under_the_ceiling() {
        let mut app = app_with(pinned(3));
        app.update();
        cap(&mut app, 1);
        steps(&mut app);
        pin(&mut app, None);
        assert_eq!(level(&app), 1);
        assert!(run_frames(&mut app, 8, 1.0).is_empty());
    }

    #[test]
    fn a_released_pin_bars_nothing() {
        let mut app = running();
        // Balanced overruns and is barred for a minute.
        assert_eq!(
            run_frames(&mut app, 4, 30.0),
            [QualityStepped { from: 2, to: 1 }]
        );
        pin(&mut app, Some(1));
        pin(&mut app, None);
        assert_eq!(
            run_frames(&mut app, 8, 1.0),
            [QualityStepped { from: 1, to: 2 }]
        );
    }

    #[test]
    fn a_pin_set_in_startup_ignores_quality_start() {
        let mut app = app_with(GpuGovernorPlugin::new(TestState::Running));
        app.add_systems(
            Startup,
            |mut commands: Commands, mut pin: ResMut<QualityPin>| {
                pin.0 = Some(1);
                commands.insert_resource(QualityStart {
                    start: 3,
                    ceiling: Some(3),
                });
            },
        );
        app.update();
        assert_eq!(level(&app), 1);
        assert_eq!(ceiling(&app), DEFAULT_LADDER.len() - 1);
    }

    #[test]
    fn a_move_by_a_pin_logs_that_it_is_pinned() {
        let mut app = app_with(GpuGovernorPlugin {
            log_noun: "shadows",
            ..GpuGovernorPlugin::new(TestState::Running)
        });
        let mut governed = app.world_mut().resource_mut::<Governed>();
        let mut reason = |pin, ceiling| {
            let moved = governed.apply_limits(pin, ceiling, 0.0);
            moved.map(|(_, reason)| reason)
        };
        assert_eq!(reason(Some(3), 4).as_deref(), Some("shadows pinned at 3"));
        assert_eq!(reason(Some(3), 1).as_deref(), Some("shadows ceiling 1"));
    }

    #[test]
    fn a_pin_past_the_ladder_is_clamped() {
        let app = app_with(GpuGovernorPlugin {
            pin: Some(9),
            ..GpuGovernorPlugin::new(TestState::Running)
        });
        assert_eq!(level(&app), DEFAULT_LADDER.len() - 1);
    }
}
