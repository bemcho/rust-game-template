use std::fmt::Display;
use std::fs::File;
use std::io::BufWriter;
use std::path::PathBuf;

use bevy::diagnostic::{FrameCount, update_frame_count};
use bevy::input::keyboard::{KeyCode, KeyboardInput};
use bevy::prelude::*;

use crate::args::{flag_value, has_flag};
use crate::trace::{append, create_trace, csv_header, csv_row};
use crate::{DEFAULT_READY_LINE, QUIT_SHORTCUT_LINE};

/// Adds the agent playtest aids: F12 quits while `active_in` is the current
/// state, and `ready_line` is logged on entering it.
///
/// Add after `DefaultPlugins`: `build` logs.
pub struct AgentPlaytestPlugin<S: States> {
    pub enabled: bool,
    pub active_in: S,
    pub ready_line: Option<String>,
}

impl<S: States> AgentPlaytestPlugin<S> {
    /// Not enabled (no F12); the ready line is logged.
    pub fn new(active_in: S) -> Self {
        Self {
            enabled: false,
            active_in,
            ready_line: Some(DEFAULT_READY_LINE.into()),
        }
    }

    /// [`Self::new`], enabled by `--agent-playtest`.
    pub fn from_args(args: impl IntoIterator<Item = String>, active_in: S) -> Self {
        let args: Vec<String> = args.into_iter().collect();
        Self {
            enabled: has_flag(&args, "--agent-playtest"),
            ..Self::new(active_in)
        }
    }
}

impl<S: States> Plugin for AgentPlaytestPlugin<S> {
    fn build(&self, app: &mut App) {
        if self.enabled {
            info!("{QUIT_SHORTCUT_LINE}");
            app.add_systems(Update, agent_quit.run_if(in_state(self.active_in.clone())));
        }
        if let Some(line) = self.ready_line.clone() {
            app.add_systems(OnEnter(self.active_in.clone()), move || info!("{line}"));
        }
    }
}

fn agent_quit(mut keyboard: MessageReader<KeyboardInput>, mut exits: MessageWriter<AppExit>) {
    // Listen to the hardware events so a UI element can still consume normal keys.
    if keyboard
        .read()
        .any(|key| key.key_code == KeyCode::F12 && key.state.is_pressed() && !key.repeat)
    {
        exits.write(AppExit::Success);
    }
}

/// Writes one CSV row per frame spent in `active_in` when `path` is set.
///
/// The game declares its `columns` and fills them through [`TraceColumns`]
/// before [`FrameTraceSystems`]: in any earlier schedule, or in `Last` with
/// `.before(FrameTraceSystems)`. A `frame_ms` column is filled by the plugin.
///
/// Add after `DefaultPlugins`: `build` logs.
pub struct FrameTracePlugin<S: States> {
    pub path: Option<PathBuf>,
    pub columns: Vec<&'static str>,
    pub header: bool,
    pub active_in: S,
    /// Command-line problems, logged by `build` because `from_args` may run
    /// before logging exists.
    pub warnings: Vec<String>,
}

/// The trace writer, in `Last`, before the frame count moves on. Fill
/// [`TraceColumns`] in `Last` with `.before(FrameTraceSystems)`.
#[derive(SystemSet, Clone, PartialEq, Eq, Hash, Debug)]
pub struct FrameTraceSystems;

impl<S: States> FrameTracePlugin<S> {
    /// Traces to the file named by `--trace-frames <FILE>`, with a header.
    pub fn from_args(
        args: impl IntoIterator<Item = String>,
        active_in: S,
        columns: Vec<&'static str>,
    ) -> Self {
        let args: Vec<String> = args.into_iter().collect();
        let path = flag_value(&args, "--trace-frames").map(PathBuf::from);
        let mut warnings = Vec::new();
        if path.is_none() && has_flag(&args, "--trace-frames") {
            warnings.push("--trace-frames needs a file name; frames are not traced".into());
        }
        Self {
            path,
            columns,
            header: true,
            active_in,
            warnings,
        }
    }
}

impl<S: States> Plugin for FrameTracePlugin<S> {
    fn build(&self, app: &mut App) {
        // Present even without a trace, so the game can always fill it.
        app.insert_resource(TraceColumns::new(self.columns.clone()))
            // Rows are numbered by the frame they describe.
            .configure_sets(Last, FrameTraceSystems.before(update_frame_count));
        for warning in &self.warnings {
            warn!("{warning}");
        }
        let Some(path) = &self.path else {
            return;
        };
        let header = self.header.then(|| csv_header(&self.columns));
        let opened = create_trace(path).and_then(|mut file| {
            if let Some(header) = header {
                append(&mut file, &header)?;
            }
            Ok(file)
        });
        match opened {
            Ok(file) => {
                info!("Tracing frames to {}", path.display());
                app.insert_resource(FrameTrace(Some(file))).add_systems(
                    Last,
                    trace_frame
                        .in_set(FrameTraceSystems)
                        .run_if(in_state(self.active_in.clone())),
                );
            }
            Err(error) => warn!("--trace-frames cannot write {}: {error}", path.display()),
        }
    }
}

/// The current frame's values for the game's trace columns.
#[derive(Resource)]
pub struct TraceColumns {
    names: Vec<&'static str>,
    cells: Vec<String>,
}

impl TraceColumns {
    fn new(names: Vec<&'static str>) -> Self {
        let cells = vec![String::new(); names.len()];
        Self { names, cells }
    }

    /// Fills column `name` in this frame's row. The value is written unquoted,
    /// so it must not hold a comma or a newline.
    pub fn set(&mut self, name: &str, value: impl Display) {
        match self.names.iter().position(|column| *column == name) {
            Some(at) => self.cells[at] = value.to_string(),
            None => warn_once!("--trace-frames has no column {name:?}"),
        }
    }
}

/// The open trace file; `None` once a write failed.
#[derive(Resource)]
struct FrameTrace(Option<BufWriter<File>>);

fn trace_frame(
    frames: Res<FrameCount>,
    time: Res<Time<Real>>,
    mut columns: ResMut<TraceColumns>,
    mut trace: ResMut<FrameTrace>,
) {
    let Some(file) = trace.0.as_mut() else {
        return;
    };
    if columns.names.contains(&"frame_ms") {
        let frame_ms = time.delta_secs() * 1000.0;
        columns.set("frame_ms", format_args!("{frame_ms:.2}"));
    }
    let row = csv_row(frames.0, time.elapsed_secs_f64(), &columns.cells);
    columns.cells.iter_mut().for_each(String::clear);
    if let Err(error) = append(file, &row) {
        warn!("--trace-frames stopped: {error}");
        trace.0 = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::input::ButtonState;
    use bevy::state::app::StatesPlugin;

    #[derive(States, Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
    enum TestState {
        #[default]
        A,
        B,
    }

    fn app(enabled: bool) -> App {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, StatesPlugin))
            .init_state::<TestState>()
            .add_message::<KeyboardInput>()
            .add_plugins(AgentPlaytestPlugin {
                enabled,
                active_in: TestState::B,
                ready_line: None,
            });
        app
    }

    fn press_f12(app: &mut App, repeat: bool) {
        app.world_mut().write_message(KeyboardInput {
            key_code: KeyCode::F12,
            logical_key: bevy::input::keyboard::Key::F12,
            state: ButtonState::Pressed,
            text: None,
            repeat,
            window: Entity::PLACEHOLDER,
        });
    }

    fn exits(app: &App) -> usize {
        app.world().resource::<Messages<AppExit>>().len()
    }

    fn enter_b(app: &mut App) {
        app.world_mut()
            .resource_mut::<NextState<TestState>>()
            .set(TestState::B);
        app.update();
    }

    #[test]
    fn f12_quits_only_in_the_active_state() {
        let mut app = app(true);
        press_f12(&mut app, false);
        app.update();
        assert_eq!(exits(&app), 0);
        // The headless app does not age messages out; drop the unread press.
        app.world_mut()
            .resource_mut::<Messages<KeyboardInput>>()
            .clear();

        enter_b(&mut app);
        press_f12(&mut app, false);
        app.update();
        assert_eq!(exits(&app), 1);
    }

    #[test]
    fn disabled_plugin_never_quits() {
        let mut app = app(false);
        enter_b(&mut app);
        press_f12(&mut app, false);
        app.update();
        assert_eq!(exits(&app), 0);
    }

    #[test]
    fn repeated_f12_is_ignored() {
        let mut app = app(true);
        enter_b(&mut app);
        press_f12(&mut app, true);
        app.update();
        assert_eq!(exits(&app), 0);
    }

    #[test]
    fn from_args_reads_only_its_flag() {
        let args = ["game", "--agent-playtest", "--other"].map(String::from);
        assert!(AgentPlaytestPlugin::from_args(args, TestState::A).enabled);
        assert!(!AgentPlaytestPlugin::from_args([], TestState::A).enabled);
    }

    #[test]
    fn new_reads_no_flags_and_logs_the_ready_line() {
        let plugin = AgentPlaytestPlugin::new(TestState::B);
        assert!(!plugin.enabled);
        assert_eq!(plugin.active_in, TestState::B);
        assert_eq!(plugin.ready_line.as_deref(), Some(DEFAULT_READY_LINE));
    }
}

#[cfg(test)]
mod trace_tests {
    use std::fs;
    use std::time::Duration;

    use super::*;
    use bevy::state::app::StatesPlugin;
    use bevy::time::TimeUpdateStrategy;

    #[derive(States, Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
    enum TestState {
        #[default]
        A,
        B,
    }

    /// A fresh trace file path per test.
    fn temp_trace(test: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("gt-trace-{test}-{}.csv", std::process::id()));
        let _ = fs::remove_file(&path);
        path
    }

    fn app(path: Option<PathBuf>, columns: &[&'static str], header: bool) -> App {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, StatesPlugin))
            .init_state::<TestState>()
            .add_plugins(FrameTracePlugin {
                path,
                columns: columns.to_vec(),
                header,
                active_in: TestState::B,
                warnings: Vec::new(),
            });
        app
    }

    fn enter_b(app: &mut App) {
        app.world_mut()
            .resource_mut::<NextState<TestState>>()
            .set(TestState::B);
        app.update();
    }

    fn set(app: &mut App, name: &str, value: u32) {
        app.world_mut()
            .resource_mut::<TraceColumns>()
            .set(name, value);
    }

    /// The trace's lines, removing the file.
    fn take_lines(path: &PathBuf) -> Vec<String> {
        let text = fs::read_to_string(path).expect("trace file");
        fs::remove_file(path).expect("remove trace file");
        text.lines().map(String::from).collect()
    }

    /// The cells after `frame_index,elapsed_s`.
    fn cells(row: &str) -> Vec<&str> {
        row.split(',').skip(2).collect()
    }

    #[test]
    fn rows_are_written_only_in_the_active_state() {
        let path = temp_trace("active-state");
        let mut app = app(Some(path.clone()), &["units"], true);
        app.update();
        app.update();
        enter_b(&mut app);
        app.update();
        app.update();

        let lines = take_lines(&path);
        assert_eq!(lines[0], "frame_index,elapsed_s,units");
        assert_eq!(lines.len(), 4, "{lines:?}");
    }

    #[test]
    fn header_can_be_turned_off() {
        let path = temp_trace("no-header");
        let mut app = app(Some(path.clone()), &[], false);
        enter_b(&mut app);

        let lines = take_lines(&path);
        assert!(
            lines[0].starts_with(|c: char| c.is_ascii_digit()),
            "{lines:?}"
        );
    }

    #[test]
    fn a_set_cell_appears_in_one_row_only() {
        let path = temp_trace("set-cell");
        let mut app = app(Some(path.clone()), &["units", "shots"], false);
        enter_b(&mut app);
        set(&mut app, "shots", 3);
        set(&mut app, "unknown", 9);
        app.update();
        app.update();

        let lines = take_lines(&path);
        assert_eq!(cells(&lines[1]), ["", "3"]);
        assert_eq!(cells(&lines[2]), ["", ""]);
    }

    #[test]
    fn a_column_filled_in_last_before_the_trace_lands_in_the_same_row() {
        let path = temp_trace("last-column");
        let mut app = app(Some(path.clone()), &["late"], false);
        app.add_systems(
            Last,
            (|frames: Res<FrameCount>, mut columns: ResMut<TraceColumns>| {
                columns.set("late", frames.0);
            })
            .before(FrameTraceSystems),
        );
        enter_b(&mut app);
        app.update();

        let lines = take_lines(&path);
        for line in &lines {
            let frame_index = line.split(',').next().expect("frame_index");
            assert_eq!(cells(line), [frame_index], "{lines:?}");
        }
        assert_eq!(lines.len(), 2, "{lines:?}");
    }

    #[test]
    fn the_frame_ms_column_is_filled_by_the_plugin() {
        let path = temp_trace("frame-ms");
        let mut app = app(Some(path.clone()), &["frame_ms"], false);
        app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
            16,
        )));
        app.update();
        enter_b(&mut app);

        let lines = take_lines(&path);
        assert_eq!(cells(&lines[0]), ["16.00"]);
    }

    #[test]
    fn an_unwritable_path_disables_the_trace_without_panicking() {
        let path = PathBuf::from("/nonexistent-dir/x.csv");
        let mut app = app(Some(path.clone()), &["units"], true);
        enter_b(&mut app);
        set(&mut app, "units", 1);
        app.update();

        assert!(!path.exists());
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn a_failed_write_stops_the_trace() {
        // `/dev/full` opens fine and fails every write.
        let mut app = app(Some("/dev/full".into()), &[], false);
        enter_b(&mut app);

        assert!(app.world().resource::<FrameTrace>().0.is_none());
        app.update();
    }

    #[test]
    fn columns_can_be_set_without_a_trace_file() {
        let mut app = app(None, &["units"], true);
        enter_b(&mut app);
        set(&mut app, "units", 1);
        app.update();
    }

    #[test]
    fn from_args_reads_the_trace_file_and_writes_a_header() {
        let args = ["game", "--other", "--trace-frames", "t.csv"].map(String::from);
        let plugin = FrameTracePlugin::from_args(args, TestState::A, vec!["units"]);
        assert_eq!(plugin.path, Some(PathBuf::from("t.csv")));
        assert_eq!(plugin.columns, ["units"]);
        assert!(plugin.header);
        assert_eq!(
            FrameTracePlugin::from_args([], TestState::A, vec![]).path,
            None
        );
    }

    #[test]
    fn from_args_warns_about_a_missing_trace_file() {
        for args in [
            &["--trace-frames"][..],
            &["--trace-frames", "--agent-playtest"][..],
        ] {
            let args = args.iter().map(|arg| arg.to_string());
            let plugin = FrameTracePlugin::from_args(args, TestState::A, vec![]);
            assert_eq!(plugin.path, None);
            assert_eq!(plugin.warnings.len(), 1);
            assert!(plugin.warnings[0].contains("--trace-frames"));
        }
        let plugin = FrameTracePlugin::from_args([], TestState::A, vec![]);
        assert!(plugin.warnings.is_empty());
    }
}
