//! The display settings on the primary window: applied at startup and on
//! change, and reverted unless the player keeps them.

use std::path::Path;

use bevy::prelude::*;
use bevy::window::{
    Monitor, MonitorSelection, OnMonitor, PresentMode, PrimaryMonitor, PrimaryWindow, VideoMode,
    VideoModeSelection, WindowMode, WindowResized,
};

use super::{AUTO, Dirty, FILE_NAME, Settings};
use crate::countdown::{CONFIRM_SECONDS, RevertCountdown};
use crate::file;
use crate::folder::data_folder;
use crate::resolution::{fit_windowed_size, resolution_choices, windowed_size_choices};
use crate::values::{Defaults, DisplayMode, DisplaySettings, PixelSize, Schema, Values};

/// Try these display settings: they are applied at once, and reverted unless
/// [`KeepDisplay`] comes within [`CONFIRM_SECONDS`].
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct SetDisplay(pub DisplaySettings);

/// Keep the pending display settings and write them to the file.
#[derive(Message, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct KeepDisplay;

/// Go back to the display settings from before the pending change.
#[derive(Message, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RevertDisplay;

/// There while a display change waits to be kept.
#[derive(Resource)]
pub struct PendingDisplay {
    previous: DisplaySettings,
    countdown: RevertCountdown,
}

impl PendingDisplay {
    /// Whole seconds until the change is reverted.
    pub fn seconds_left(&self) -> u32 {
        self.countdown.seconds_left()
    }

    /// What the display goes back to, and what the file holds until then.
    pub fn previous(&self) -> DisplaySettings {
        self.previous
    }
}

/// Whether the primary window has yet to be given `Settings`' display. True at
/// startup.
#[derive(Resource)]
pub(super) struct WindowOutdated(bool);

impl Default for WindowOutdated {
    fn default() -> Self {
        Self(true)
    }
}

/// How long a window that left fullscreen has to report its size before it is
/// given the wanted one anyway.
const RESIZE_FALLBACK_SECONDS: f32 = 0.5;

/// The size of a window that is leaving fullscreen, held until it has left:
/// asked for along with the mode, it is ignored (Wayland) or overridden by the
/// size the window system restores.
#[derive(Resource, Default)]
pub(super) struct HeldSize(Option<Held>);

#[derive(Clone, Copy)]
struct Held {
    size: PixelSize,
    waited: f32,
}

/// The window to open the game with: `base` in the mode, size and vsync that
/// `game_id`'s settings file holds, or `base` if it cannot be read.
///
/// It reads the data folder's file only; the plugin applies the one it reads
/// (`--settings` included) in the first frame. With no settings file, that frame
/// applies the plugin's `.defaults(..)` over `base`'s mode, size and vsync, so
/// give the game's first window size there.
///
/// Borderless and exclusive fullscreen both open borderless on the primary
/// monitor; the first frame switches to exclusive.
pub fn startup_window(game_id: &str, base: Window) -> Window {
    match data_folder(game_id) {
        Ok(folder) => window_from_file(&folder.join(FILE_NAME), base),
        Err(_) => base,
    }
}

/// [`startup_window`] from this file.
pub(crate) fn window_from_file(path: &Path, mut base: Window) -> Window {
    let Ok(text) = file::read(path) else {
        return base;
    };
    // Only the display is taken here, so the game's channels and presets are
    // not needed. The plugin reads the file again and does the warning.
    let schema = Schema {
        channels: Vec::new(),
        presets: vec![AUTO.to_owned()],
        defaults: Defaults::default(),
    };
    let (values, _) = Values::from_entries(file::parse(&text).0, &schema);
    set_window(&mut base, values.display, None);
    // There is no current monitor to name before the window exists.
    if base.mode != WindowMode::Windowed {
        base.mode = WindowMode::BorderlessFullscreen(MonitorSelection::Primary);
    }
    // In fullscreen too, so `Window` holds the stored size. The real window is
    // not given it then; leaving fullscreen sets it.
    let PixelSize { width, height } = values.display.size;
    base.resolution.set_physical_resolution(width, height);
    base
}

/// The window's monitor. It is not known right after the window is created:
/// then the primary one, or any where none is marked so (as on Wayland).
pub(super) fn window_monitor<'a>(
    on_monitor: Option<&OnMonitor>,
    monitors: &'a Query<(&'static Monitor, Has<PrimaryMonitor>)>,
) -> Option<&'a Monitor> {
    on_monitor
        .and_then(|on_monitor| monitors.get(on_monitor.0).ok())
        .or_else(|| monitors.iter().max_by_key(|&(_, primary)| primary))
        .map(|(monitor, _)| monitor)
}

/// The sizes to offer on this monitor: for fullscreen, with `current` among
/// them, and for a window.
pub fn display_choices(monitor: &Monitor, current: PixelSize) -> (Vec<PixelSize>, Vec<PixelSize>) {
    let modes: Vec<_> = monitor
        .video_modes
        .iter()
        .map(|mode| pixel_size(mode.physical_size))
        .collect();
    (
        resolution_choices(&modes, current),
        windowed_size_choices(pixel_size(monitor.physical_size())),
    )
}

pub(super) fn apply_set_display(
    mut requests: MessageReader<SetDisplay>,
    pending: Option<Res<PendingDisplay>>,
    mut settings: ResMut<Settings>,
    mut outdated: ResMut<WindowOutdated>,
    mut commands: Commands,
) {
    let Some(&SetDisplay(wanted)) = requests.read().last() else {
        return;
    };
    // A change on top of an unconfirmed one still reverts to the confirmed one.
    let previous = pending.map_or(settings.values.display, |pending| pending.previous);
    commands.insert_resource(PendingDisplay {
        previous,
        countdown: RevertCountdown::new(CONFIRM_SECONDS),
    });
    settings.values.display = wanted;
    outdated.0 = true;
}

pub(super) fn apply_keep_display(
    mut requests: MessageReader<KeepDisplay>,
    pending: Option<Res<PendingDisplay>>,
    mut dirty: ResMut<Dirty>,
    mut commands: Commands,
) {
    if requests.read().count() > 0 && pending.is_some() {
        commands.remove_resource::<PendingDisplay>();
        dirty.0 = true;
    }
}

/// On [`RevertDisplay`], or when the time to keep the change runs out. The
/// real clock counts, so a paused game still reverts.
pub(super) fn revert_display(
    mut requests: MessageReader<RevertDisplay>,
    time: Res<Time<Real>>,
    pending: Option<ResMut<PendingDisplay>>,
    mut settings: ResMut<Settings>,
    mut outdated: ResMut<WindowOutdated>,
    mut commands: Commands,
) {
    let asked = requests.read().count() > 0;
    let Some(mut pending) = pending else {
        return;
    };
    // A change set (or set again) this frame is not charged the frame's time,
    // which passed before the player could see it.
    let ran_out = !pending.is_changed() && pending.countdown.tick(time.delta_secs());
    if ran_out || asked {
        settings.values.display = pending.previous;
        outdated.0 = true;
        commands.remove_resource::<PendingDisplay>();
    }
}

/// Gives the window its held size once it reports one, which it does when it
/// has left fullscreen, or after [`RESIZE_FALLBACK_SECONDS`]. Runs before
/// [`apply_to_window`], so what was reported before the mode changed is not
/// taken for an answer.
pub(super) fn apply_held_size(
    mut held_size: ResMut<HeldSize>,
    mut resized: MessageReader<WindowResized>,
    time: Res<Time<Real>>,
    mut windows: Query<(Entity, &mut Window), With<PrimaryWindow>>,
) {
    let primary = windows.single_mut().ok();
    let entity = primary.as_ref().map(|&(entity, _)| entity);
    // Reads every message, so none is left for a later frame.
    let reports = resized
        .read()
        .filter(|report| Some(report.window) == entity);
    let reported = reports.count() > 0;
    let (Some(mut held), Some((_, mut window))) = (held_size.0, primary) else {
        return;
    };
    held.waited += time.delta_secs();
    if !reported && held.waited < RESIZE_FALLBACK_SECONDS {
        held_size.0 = Some(held);
        return;
    }
    let PixelSize { width, height } = held.size;
    // A report says the window has the size it claims: no step then, or a window
    // system that answers with the held size would be asked again every frame.
    if !reported && window.resolution.physical_size() == UVec2::new(width, height) {
        // bevy_winit asks only for a size that differs from the last one: ask
        // for one a pixel off now, and for the held one next frame.
        window.resolution.set_physical_resolution(width, height + 1);
        held.waited = RESIZE_FALLBACK_SECONDS;
        held_size.0 = Some(held);
    } else {
        window.resolution.set_physical_resolution(width, height);
        held_size.0 = None;
    }
}

/// Gives the primary window `Settings`' display, once there is a window (and,
/// for fullscreen, a monitor to take the video mode from). `Settings` then
/// holds what is on screen, so a size the monitor cannot show is never kept.
pub(super) fn apply_to_window(
    mut outdated: ResMut<WindowOutdated>,
    mut settings: ResMut<Settings>,
    mut held_size: ResMut<HeldSize>,
    mut windows: Query<(&mut Window, Option<&OnMonitor>), With<PrimaryWindow>>,
    monitors: Query<(&'static Monitor, Has<PrimaryMonitor>)>,
) {
    if !outdated.0 {
        return;
    }
    let Ok((mut window, on_monitor)) = windows.single_mut() else {
        return;
    };
    let monitor = window_monitor(on_monitor, &monitors);
    if monitor.is_none() && settings.values.display.mode == DisplayMode::Fullscreen {
        return;
    }
    let wanted = settings.values.display;
    let (display, warning) = showable(wanted, monitor);
    if let Some(warning) = warning {
        warn!("{warning}");
    }
    let leaving_fullscreen = window.mode != WindowMode::Windowed;
    // By what was asked for: a fullscreen size the monitor lacks selects its
    // current mode.
    set_window(&mut window, wanted, monitor);
    let held = held_size.0.take();
    if display.mode == DisplayMode::Windowed {
        if leaving_fullscreen || held.is_some() {
            held_size.0 = Some(Held {
                size: display.size,
                waited: held.map_or(0.0, |held| held.waited),
            });
        } else {
            let PixelSize { width, height } = display.size;
            window.resolution.set_physical_resolution(width, height);
        }
    }
    settings.values.display = display;
    outdated.0 = false;
}

/// `wanted` as the monitor can show it, and a warning if that is not what was
/// asked for. Borderless takes the monitor's size whatever the setting says.
fn showable(
    wanted: DisplaySettings,
    monitor: Option<&Monitor>,
) -> (DisplaySettings, Option<String>) {
    let Some(monitor) = monitor else {
        return (wanted, None);
    };
    let asked = wanted.size;
    let own = pixel_size(monitor.physical_size());
    let (size, warning) = match wanted.mode {
        DisplayMode::Windowed => {
            let size = fit_windowed_size(asked, own);
            let warning = (size != asked).then(|| {
                format!(
                    "settings: display.size = {asked} does not fit the monitor ({own}); \
                     using {size}"
                )
            });
            (size, warning)
        }
        DisplayMode::Fullscreen if video_mode(monitor, asked).is_none() => {
            let warning = format!(
                "settings: display.size = {asked} is not a video mode of the monitor; \
                 using its current mode ({own})"
            );
            (own, Some(warning))
        }
        DisplayMode::Fullscreen | DisplayMode::Borderless => (asked, None),
    };
    (DisplaySettings { size, ..wanted }, warning)
}

/// Mode and vsync; the size of a window is set apart.
fn set_window(window: &mut Window, display: DisplaySettings, monitor: Option<&Monitor>) {
    window.mode = match display.mode {
        DisplayMode::Windowed => WindowMode::Windowed,
        DisplayMode::Borderless => WindowMode::BorderlessFullscreen(MonitorSelection::Current),
        DisplayMode::Fullscreen => {
            let mode = monitor
                .and_then(|monitor| video_mode(monitor, display.size))
                .map_or(VideoModeSelection::Current, VideoModeSelection::Specific);
            WindowMode::Fullscreen(MonitorSelection::Current, mode)
        }
    };
    window.present_mode = if display.vsync {
        PresentMode::AutoVsync
    } else {
        PresentMode::AutoNoVsync
    };
}

/// The monitor's fastest video mode of this size.
fn video_mode(monitor: &Monitor, size: PixelSize) -> Option<VideoMode> {
    monitor
        .video_modes
        .iter()
        .filter(|mode| pixel_size(mode.physical_size) == size)
        .max_by_key(|mode| mode.refresh_rate_millihertz)
        .copied()
}

fn pixel_size(size: UVec2) -> PixelSize {
    PixelSize {
        width: size.x,
        height: size.y,
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use bevy::time::TimeUpdateStrategy;
    use bevy::window::{OnMonitor, WindowResized};

    use super::super::SetVolume;
    use super::super::tests::{Scratch, app, plugin_for_test, seen, send};
    use super::*;

    const AUTO_VSYNC: PresentMode = PresentMode::AutoVsync;
    const NO_VSYNC: PresentMode = PresentMode::AutoNoVsync;

    fn size(width: u32, height: u32) -> PixelSize {
        PixelSize { width, height }
    }

    fn windowed(width: u32, height: u32) -> DisplaySettings {
        DisplaySettings {
            mode: DisplayMode::Windowed,
            size: size(width, height),
            vsync: true,
        }
    }

    fn mode(width: u32, height: u32, hertz: u32) -> VideoMode {
        VideoMode {
            physical_size: UVec2::new(width, height),
            bit_depth: 32,
            refresh_rate_millihertz: hertz * 1000,
        }
    }

    /// A 1920x1080 monitor, also showing 1280x720.
    fn full_hd() -> Monitor {
        Monitor {
            name: None,
            physical_width: 1920,
            physical_height: 1080,
            physical_position: IVec2::ZERO,
            refresh_rate_millihertz: Some(60_000),
            scale_factor: 1.0,
            video_modes: vec![
                mode(1280, 720, 60),
                mode(1920, 1080, 60),
                mode(1920, 1080, 144),
                mode(1920, 1080, 120),
            ],
        }
    }

    fn spawn_window(app: &mut App) -> Entity {
        app.world_mut()
            .spawn((Window::default(), PrimaryWindow))
            .id()
    }

    fn spawn_monitor(app: &mut App) {
        app.world_mut().spawn((full_hd(), PrimaryMonitor));
    }

    /// An app on `stored`, with its primary window already given that display.
    fn windowed_app(scratch: &Scratch, stored: &str) -> (App, Entity) {
        scratch.put(stored);
        let mut app = app(plugin_for_test(scratch));
        let window = spawn_window(&mut app);
        app.update();
        (app, window)
    }

    fn look(window: &Window) -> (WindowMode, UVec2, PresentMode) {
        (
            window.mode,
            window.resolution.physical_size(),
            window.present_mode,
        )
    }

    fn shown(app: &App, entity: Entity) -> (WindowMode, UVec2, PresentMode) {
        look(app.world().get::<Window>(entity).expect("a window"))
    }

    fn plain(width: u32, height: u32) -> (WindowMode, UVec2, PresentMode) {
        (WindowMode::Windowed, UVec2::new(width, height), AUTO_VSYNC)
    }

    fn display(app: &App) -> DisplaySettings {
        app.world().resource::<Settings>().display()
    }

    fn pending(app: &App) -> Option<(u32, DisplaySettings)> {
        let pending = app.world().get_resource::<PendingDisplay>()?;
        Some((pending.seconds_left(), pending.previous()))
    }

    fn frames_take(app: &mut App, seconds: f32) {
        let step = Duration::from_secs_f32(seconds);
        app.insert_resource(TimeUpdateStrategy::ManualDuration(step));
    }

    const STORED: &str = "display.size = 1600x900\n";

    #[test]
    fn window_from_file_uses_the_stored_mode_size_and_vsync() {
        let scratch = Scratch::new("window_from_file_uses_the_stored_mode_size_and_vsync");
        scratch.put("display.mode = borderless\ndisplay.size = 1600x900\ndisplay.vsync = off\n");
        let base = Window {
            title: "Kept".into(),
            ..default()
        };
        let window = window_from_file(&scratch.file(), base);
        let borderless = WindowMode::BorderlessFullscreen(MonitorSelection::Primary);
        assert_eq!(window.mode, borderless);
        assert_eq!(window.resolution.physical_size(), UVec2::new(1600, 900));
        assert_eq!(window.present_mode, NO_VSYNC);
        assert_eq!(window.title, "Kept");

        // Exclusive fullscreen needs the monitor: the first frame switches.
        scratch.put("display.mode = fullscreen\n");
        let window = window_from_file(&scratch.file(), Window::default());
        assert_eq!(window.mode, borderless);
    }

    #[test]
    fn window_from_file_without_a_file_returns_the_base() {
        let scratch = Scratch::new("window_from_file_without_a_file_returns_the_base");
        let base = Window {
            resolution: (800, 600).into(),
            present_mode: NO_VSYNC,
            ..default()
        };
        let window = window_from_file(&scratch.file(), base);
        assert_eq!(window.mode, WindowMode::Windowed);
        assert_eq!(window.resolution.physical_size(), UVec2::new(800, 600));
        assert_eq!(window.present_mode, NO_VSYNC);
    }

    #[test]
    fn the_stored_display_is_applied_once_the_window_exists() {
        let scratch = Scratch::new("the_stored_display_is_applied_once_the_window_exists");
        scratch.put("display.size = 1600x900\ndisplay.vsync = off\n");
        let mut app = app(plugin_for_test(&scratch));
        app.update();
        let other = app.world_mut().spawn(Window::default()).id();
        let primary = spawn_window(&mut app);
        app.update();
        assert_eq!(
            shown(&app, primary),
            (WindowMode::Windowed, UVec2::new(1600, 900), NO_VSYNC)
        );
        assert_eq!(shown(&app, other), look(&Window::default()));

        // Once: a window the player or the game resizes stays so.
        let mut window = app.world_mut().get_mut::<Window>(primary).expect("there");
        window.resolution.set_physical_resolution(1000, 700);
        app.update();
        assert_eq!(shown(&app, primary).1, UVec2::new(1000, 700));
        // Applying is no change.
        assert_eq!(seen(&app).changes, 0);
    }

    #[test]
    fn stored_fullscreen_waits_for_a_monitor_and_takes_the_fastest_mode() {
        let scratch = Scratch::new("stored_fullscreen_waits_for_a_monitor");
        let stored = "display.mode = fullscreen\ndisplay.size = 1920x1080\n";
        let (mut app, window) = windowed_app(&scratch, stored);
        assert_eq!(shown(&app, window), look(&Window::default()));

        spawn_monitor(&mut app);
        app.update();
        let fastest = VideoModeSelection::Specific(mode(1920, 1080, 144));
        assert_eq!(
            shown(&app, window).0,
            WindowMode::Fullscreen(MonitorSelection::Current, fastest)
        );
    }

    #[test]
    fn a_monitor_serves_where_none_is_primary() {
        // Wayland marks no monitor as the primary one.
        let scratch = Scratch::new("a_monitor_serves_where_none_is_primary");
        scratch.put("display.size = 3840x2160\n");
        let mut app = app(plugin_for_test(&scratch));
        app.world_mut().spawn(full_hd());
        let window = spawn_window(&mut app);
        app.update();
        assert_eq!(shown(&app, window), plain(1920, 1080));
    }

    #[test]
    fn set_display_applies_at_once_and_starts_the_countdown() {
        let scratch = Scratch::new("set_display_applies_at_once_and_starts_the_countdown");
        let (mut app, window) = windowed_app(&scratch, STORED);
        let wanted = DisplaySettings {
            mode: DisplayMode::Borderless,
            vsync: false,
            ..windowed(1600, 900)
        };
        send(&mut app, SetDisplay(wanted));
        assert_eq!(
            shown(&app, window).0,
            WindowMode::BorderlessFullscreen(MonitorSelection::Current)
        );
        assert_eq!(shown(&app, window).2, NO_VSYNC);
        assert_eq!(display(&app), wanted);
        assert_eq!(pending(&app), Some((10, windowed(1600, 900))));
        assert_eq!(scratch.text(), STORED);
        assert_eq!(seen(&app).changes, 0);
    }

    #[test]
    fn keep_display_writes_the_file_and_clears_the_pending_change() {
        let scratch = Scratch::new("keep_display_writes_the_file_and_clears_the_pending_change");
        let (mut app, window) = windowed_app(&scratch, STORED);
        send(&mut app, SetDisplay(windowed(1366, 768)));
        send(&mut app, KeepDisplay);
        assert_eq!(pending(&app), None);
        assert_eq!(shown(&app, window), plain(1366, 768));
        assert!(scratch.text().contains("display.size = 1366x768\n"));
        assert_eq!(seen(&app).changes, 1);

        // Nothing left to run out.
        frames_take(&mut app, 11.0);
        app.update();
        assert_eq!(display(&app), windowed(1366, 768));
    }

    #[test]
    fn the_countdown_reverts_and_the_file_keeps_the_old_display() {
        let scratch = Scratch::new("the_countdown_reverts_and_the_file_keeps_the_old_display");
        let (mut app, window) = windowed_app(&scratch, STORED);
        // A paused game must not keep a mode the player cannot see.
        app.world_mut().resource_mut::<Time<Virtual>>().pause();
        frames_take(&mut app, 9.0);
        send(&mut app, SetDisplay(windowed(1366, 768)));

        app.update();
        assert_eq!(pending(&app), Some((1, windowed(1600, 900))));
        assert_eq!(shown(&app, window), plain(1366, 768));

        app.update();
        assert_eq!(pending(&app), None);
        assert_eq!(display(&app), windowed(1600, 900));
        assert_eq!(shown(&app, window), plain(1600, 900));
        assert_eq!(scratch.text(), STORED);
        assert_eq!(seen(&app).changes, 0);
    }

    #[test]
    fn revert_display_restores_at_once() {
        let scratch = Scratch::new("revert_display_restores_at_once");
        let (mut app, window) = windowed_app(&scratch, STORED);
        send(&mut app, SetDisplay(windowed(1366, 768)));
        send(&mut app, RevertDisplay);
        assert_eq!(pending(&app), None);
        assert_eq!(display(&app), windowed(1600, 900));
        assert_eq!(shown(&app, window), plain(1600, 900));
        assert_eq!(scratch.text(), STORED);
    }

    #[test]
    fn a_second_set_display_restarts_the_countdown_and_keeps_the_first_previous() {
        let scratch = Scratch::new("a_second_set_display_keeps_the_first_previous");
        let (mut app, window) = windowed_app(&scratch, STORED);
        frames_take(&mut app, 6.0);
        send(&mut app, SetDisplay(windowed(1366, 768)));
        app.update();
        send(&mut app, SetDisplay(windowed(1280, 720)));
        assert_eq!(pending(&app), Some((10, windowed(1600, 900))));
        assert_eq!(shown(&app, window), plain(1280, 720));

        send(&mut app, RevertDisplay);
        assert_eq!(shown(&app, window), plain(1600, 900));
    }

    #[test]
    fn keep_and_revert_with_nothing_pending_are_ignored() {
        let scratch = Scratch::new("keep_and_revert_with_nothing_pending_are_ignored");
        let (mut app, _) = windowed_app(&scratch, STORED);
        send(&mut app, KeepDisplay);
        send(&mut app, RevertDisplay);
        assert_eq!(display(&app), windowed(1600, 900));
        assert_eq!(scratch.text(), STORED);
        assert_eq!(seen(&app).changes, 0);

        // Nor are they remembered for the next change.
        send(&mut app, SetDisplay(windowed(1366, 768)));
        assert!(pending(&app).is_some());
    }

    #[test]
    fn another_change_does_not_store_a_pending_display() {
        let scratch = Scratch::new("another_change_does_not_store_a_pending_display");
        let (mut app, _) = windowed_app(&scratch, STORED);
        send(&mut app, SetDisplay(windowed(1366, 768)));
        send(
            &mut app,
            SetVolume {
                channel: "music".into(),
                value: 0.5,
            },
        );
        let text = scratch.text();
        for line in ["display.size = 1600x900\n", "volume.music = 0.50\n"] {
            assert!(text.contains(line), "{line} in:\n{text}");
        }
        assert_eq!(display(&app), windowed(1366, 768));
    }

    #[test]
    fn a_fullscreen_size_the_monitor_lacks_falls_back_to_the_current_mode() {
        let scratch = Scratch::new("a_fullscreen_size_the_monitor_lacks");
        let (mut app, window) = windowed_app(&scratch, STORED);
        spawn_monitor(&mut app);
        let wanted = DisplaySettings {
            mode: DisplayMode::Fullscreen,
            ..windowed(3840, 2160)
        };
        send(&mut app, SetDisplay(wanted));
        assert_eq!(
            shown(&app, window).0,
            WindowMode::Fullscreen(MonitorSelection::Current, VideoModeSelection::Current)
        );
        // What is on screen is what is kept.
        send(&mut app, KeepDisplay);
        assert_eq!(display(&app).size, size(1920, 1080));
        assert!(scratch.text().contains("display.size = 1920x1080\n"));

        assert_eq!(
            showable(wanted, Some(&full_hd())).1.as_deref(),
            Some(
                "settings: display.size = 3840x2160 is not a video mode of the monitor; \
                 using its current mode (1920x1080)"
            )
        );
    }

    #[test]
    fn a_windowed_size_larger_than_the_monitor_is_fitted() {
        let scratch = Scratch::new("a_windowed_size_larger_than_the_monitor_is_fitted");
        scratch.put("display.size = 3840x2160\n");
        let mut app = app(plugin_for_test(&scratch));
        spawn_monitor(&mut app);
        let window = spawn_window(&mut app);
        app.update();
        assert_eq!(shown(&app, window), plain(1920, 1080));
        assert_eq!(display(&app), windowed(1920, 1080));

        // Asked for and kept in one frame, as a screen without a confirm does.
        app.world_mut()
            .write_message(SetDisplay(windowed(2560, 1440)));
        send(&mut app, KeepDisplay);
        assert_eq!(pending(&app), None);
        assert!(scratch.text().contains("display.size = 1920x1080\n"));

        assert_eq!(
            showable(windowed(3840, 2160), Some(&full_hd()))
                .1
                .as_deref(),
            Some(
                "settings: display.size = 3840x2160 does not fit the monitor (1920x1080); \
                 using 1920x1080"
            )
        );
        assert_eq!(showable(windowed(1600, 900), Some(&full_hd())).1, None);
    }

    #[test]
    fn a_long_frame_does_not_count_against_a_new_change() {
        let scratch = Scratch::new("a_long_frame_does_not_count_against_a_new_change");
        let (mut app, window) = windowed_app(&scratch, STORED);
        frames_take(&mut app, 11.0);
        send(&mut app, SetDisplay(windowed(1366, 768)));
        assert_eq!(pending(&app), Some((10, windowed(1600, 900))));
        assert_eq!(shown(&app, window), plain(1366, 768));

        // Asking to revert still works in that first frame.
        app.world_mut()
            .write_message(SetDisplay(windowed(1280, 720)));
        send(&mut app, RevertDisplay);
        assert_eq!(pending(&app), None);
        assert_eq!(shown(&app, window), plain(1600, 900));
    }

    /// What bevy_winit does when the window system gives the window a size.
    fn report_size(app: &mut App, window: Entity, width: u32, height: u32) {
        let mut component = app.world_mut().get_mut::<Window>(window).expect("there");
        component.resolution.set_physical_resolution(width, height);
        app.world_mut().write_message(WindowResized {
            window,
            width: width as f32,
            height: height as f32,
        });
    }

    fn physical(app: &App, window: Entity) -> UVec2 {
        shown(app, window).1
    }

    /// An app on a stored fullscreen mode, its window as large as the monitor.
    fn fullscreen_app(scratch: &Scratch, mode: &str) -> (App, Entity) {
        scratch.put(&format!(
            "display.mode = {mode}\ndisplay.size = 1920x1080\n"
        ));
        let mut app = app(plugin_for_test(scratch));
        spawn_monitor(&mut app);
        let window = spawn_window(&mut app);
        app.update();
        report_size(&mut app, window, 1920, 1080);
        app.update();
        (app, window)
    }

    #[test]
    fn leaving_fullscreen_sets_the_size_once_the_window_is_restored() {
        let scratch = Scratch::new("leaving_fullscreen_sets_the_size_once_restored");
        let (mut app, window) = fullscreen_app(&scratch, "fullscreen");
        let other = app.world_mut().spawn(Window::default()).id();
        frames_take(&mut app, 0.1);

        // A size reported before the mode changes says nothing about it.
        report_size(&mut app, window, 1920, 1080);
        send(&mut app, SetDisplay(windowed(1366, 768)));
        assert_eq!(shown(&app, window).0, WindowMode::Windowed);
        assert_eq!(physical(&app, window), UVec2::new(1920, 1080));
        // Nor does another window's.
        report_size(&mut app, other, 800, 600);
        app.update();
        assert_eq!(physical(&app, window), UVec2::new(1920, 1080));
        assert_eq!(display(&app), windowed(1366, 768));

        // The window system restores the old windowed size.
        report_size(&mut app, window, 1600, 900);
        app.update();
        assert_eq!(shown(&app, window), plain(1366, 768));

        // Once: later sizes are the player's.
        report_size(&mut app, window, 1000, 700);
        frames_take(&mut app, 1.0);
        app.update();
        app.update();
        assert_eq!(physical(&app, window), UVec2::new(1000, 700));
    }

    #[test]
    fn without_a_report_the_size_is_set_after_half_a_second() {
        let scratch = Scratch::new("without_a_report_the_size_is_set_after_half_a_second");
        let (mut app, window) = fullscreen_app(&scratch, "borderless");
        // The frame that changes the mode does not count.
        frames_take(&mut app, 0.2);
        send(&mut app, SetDisplay(windowed(1366, 768)));
        app.update();
        app.update();
        assert_eq!(physical(&app, window), UVec2::new(1920, 1080));
        app.update();
        assert_eq!(shown(&app, window), plain(1366, 768));
    }

    #[test]
    fn a_size_the_window_already_claims_is_still_asked_for() {
        let scratch = Scratch::new("a_size_the_window_already_claims_is_still_asked_for");
        let (mut app, window) = fullscreen_app(&scratch, "borderless");
        send(&mut app, SetDisplay(windowed(1920, 1080)));
        frames_take(&mut app, 0.6);
        app.update();
        // bevy_winit asks only for a size that differs from the last one.
        assert_ne!(physical(&app, window), UVec2::new(1920, 1080));
        frames_take(&mut app, 0.0);
        app.update();
        assert_eq!(shown(&app, window), plain(1920, 1080));
        app.update();
        assert_eq!(shown(&app, window), plain(1920, 1080));
    }

    #[test]
    fn a_reported_held_size_is_not_stepped() {
        // A window system that keeps answering with it would loop every frame.
        let scratch = Scratch::new("a_reported_held_size_is_not_stepped");
        let (mut app, window) = fullscreen_app(&scratch, "borderless");
        send(&mut app, SetDisplay(windowed(1920, 1080)));
        report_size(&mut app, window, 1920, 1080);
        app.update();
        assert!(app.world().resource::<HeldSize>().0.is_none());
        assert_eq!(shown(&app, window), plain(1920, 1080));
    }

    #[test]
    fn a_change_while_the_size_waits_replaces_or_drops_it() {
        let scratch = Scratch::new("a_change_while_the_size_waits_replaces_or_drops_it");
        let (mut app, window) = fullscreen_app(&scratch, "borderless");
        send(&mut app, SetDisplay(windowed(1366, 768)));
        // Already windowed, but the size is no more welcome than before.
        send(&mut app, SetDisplay(windowed(1280, 720)));
        assert_eq!(physical(&app, window), UVec2::new(1920, 1080));
        report_size(&mut app, window, 1600, 900);
        app.update();
        assert_eq!(shown(&app, window), plain(1280, 720));

        // Back to fullscreen before the window answered.
        send(&mut app, RevertDisplay);
        report_size(&mut app, window, 1920, 1080);
        app.update();
        send(&mut app, SetDisplay(windowed(1366, 768)));
        let borderless = DisplaySettings {
            mode: DisplayMode::Borderless,
            ..windowed(1366, 768)
        };
        send(&mut app, SetDisplay(borderless));
        frames_take(&mut app, 1.0);
        app.update();
        app.update();
        assert_eq!(physical(&app, window), UVec2::new(1920, 1080));
    }

    #[test]
    fn the_windows_monitor_comes_before_the_primary_one() {
        let scratch = Scratch::new("the_windows_monitor_comes_before_the_primary_one");
        scratch.put("display.size = 1920x1080\n");
        let small = Monitor {
            physical_width: 1280,
            physical_height: 720,
            video_modes: vec![mode(1280, 720, 75)],
            ..full_hd()
        };

        let mut app = app(plugin_for_test(&scratch));
        spawn_monitor(&mut app);
        let second = app.world_mut().spawn(small).id();
        let window = app
            .world_mut()
            .spawn((Window::default(), PrimaryWindow, OnMonitor(second)))
            .id();
        app.update();
        assert_eq!(shown(&app, window), plain(1280, 720));

        // Its video modes, too.
        let wanted = DisplaySettings {
            mode: DisplayMode::Fullscreen,
            ..windowed(1280, 720)
        };
        send(&mut app, SetDisplay(wanted));
        let its_mode = VideoModeSelection::Specific(mode(1280, 720, 75));
        assert_eq!(
            shown(&app, window).0,
            WindowMode::Fullscreen(MonitorSelection::Current, its_mode)
        );

        // Not yet on a monitor: the primary one.
        app.world_mut().entity_mut(window).remove::<OnMonitor>();
        send(&mut app, SetDisplay(wanted));
        let primary_mode = VideoModeSelection::Specific(mode(1280, 720, 60));
        assert_eq!(
            shown(&app, window).0,
            WindowMode::Fullscreen(MonitorSelection::Current, primary_mode)
        );
    }

    #[test]
    fn display_choices_lists_video_modes_and_fitting_windows() {
        let (fullscreen, window) = display_choices(&full_hd(), size(1600, 900));
        assert_eq!(
            fullscreen,
            [size(1280, 720), size(1600, 900), size(1920, 1080)]
        );
        assert_eq!(
            window,
            [
                size(1280, 720),
                size(1366, 768),
                size(1600, 900),
                size(1920, 1080)
            ]
        );
    }
}
