//! The built-in settings screen: the menu model drawn with Bevy UI, fed with
//! raw keys and clicks, its effects sent as the crate's messages.

// Bevy 0.20 deprecates `Interaction` for `bevy_ui_widgets` and picking, which
// need more features. It still works through `UiPlugin`. (Its `Button` cannot
// be named outside Bevy, so `Target` requires what it did.)
#![expect(deprecated, reason = "Interaction works without a picking backend")]

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy::ui::FocusPolicy;
use bevy::window::{Monitor, OnMonitor, PrimaryMonitor, PrimaryWindow};

use super::display::window_monitor;
use super::{
    Binding, Bindings, Capture, CaptureStart, KeepDisplay, OpenSettings, PendingDisplay, Rebind,
    RevertDisplay, SetDisplay, SetPreset, SetVolume, Settings, SettingsClosed, SettingsOpen,
    display_choices, display_name,
};
use crate::menu::{DisplayChoices, Effect, Menu, MenuInput, MenuTexts, Row, RowKind, Tab};
use crate::values::PixelSize;

/// Over the game's own UI.
const SCREEN_Z: i32 = 1000;
/// The selected row's band: `ScreenStyle::selected`, faint.
const BAND_ALPHA: f32 = 0.06;
/// The shown tab's underline, in logical pixels.
const TAB_UNDERLINE: f32 = 3.0;

/// Every text the built-in screen shows. The defaults are neutral English.
#[derive(Clone, Debug)]
pub struct ScreenTexts {
    pub display: String,
    pub audio: String,
    pub graphics: String,
    pub controls: String,
    pub mode: String,
    pub resolution: String,
    pub vsync: String,
    pub preset: String,
    /// The resolution of a borderless window.
    pub monitor: String,
    pub on: String,
    pub off: String,
    pub windowed: String,
    pub borderless: String,
    pub fullscreen: String,
    pub master: String,
    /// The graphics preset the game picks itself.
    pub auto: String,
    pub reset_all: String,
    /// Beside each action: gives it its default binding.
    pub reset: String,
    pub apply: String,
    pub back: String,
    pub keep: String,
    pub revert: String,
    pub press_a_key: String,
    /// `{label}` stands for the action that got the other key.
    pub swapped: String,
    /// `{n}` stands for the seconds left.
    pub confirm: String,
}

impl Default for ScreenTexts {
    fn default() -> Self {
        Self {
            display: "Display".into(),
            audio: "Audio".into(),
            graphics: "Graphics".into(),
            controls: "Controls".into(),
            mode: "Mode".into(),
            resolution: "Resolution".into(),
            vsync: "VSync".into(),
            preset: "Preset".into(),
            monitor: "Monitor".into(),
            on: "on".into(),
            off: "off".into(),
            windowed: "windowed".into(),
            borderless: "borderless".into(),
            fullscreen: "fullscreen".into(),
            master: "Master".into(),
            auto: "Auto".into(),
            reset_all: "Reset all".into(),
            reset: "Reset".into(),
            apply: "Apply".into(),
            back: "Back".into(),
            keep: "Keep".into(),
            revert: "Revert".into(),
            press_a_key: "Press a key (Esc cancels)".into(),
            swapped: "Swapped with {label}".into(),
            confirm: "Keep these settings? Reverting in {n} s".into(),
        }
    }
}

impl ScreenTexts {
    fn menu_texts(&self) -> MenuTexts {
        MenuTexts {
            mode: self.mode.clone(),
            resolution: self.resolution.clone(),
            vsync: self.vsync.clone(),
            master: self.master.clone(),
            preset: self.preset.clone(),
            reset_all: self.reset_all.clone(),
            apply: self.apply.clone(),
            back: self.back.clone(),
            keep: self.keep.clone(),
            revert: self.revert.clone(),
            monitor: self.monitor.clone(),
            on: self.on.clone(),
            off: self.off.clone(),
            windowed: self.windowed.clone(),
            borderless: self.borderless.clone(),
            fullscreen: self.fullscreen.clone(),
            swapped: self.swapped.clone(),
        }
    }

    fn tab(&self, tab: Tab) -> &str {
        match tab {
            Tab::Display => &self.display,
            Tab::Audio => &self.audio,
            Tab::Graphics => &self.graphics,
            Tab::Controls => &self.controls,
        }
    }
}

/// How the built-in settings screen looks, and what it says.
#[derive(Resource, Clone, Debug)]
pub struct ScreenStyle {
    /// `None` is Bevy's default font (its `default_font` feature).
    pub font: Option<Handle<Font>>,
    pub font_size: f32,
    /// In logical pixels.
    pub panel_width: f32,
    /// Between rows, in logical pixels.
    pub row_gap: f32,
    pub panel: Color,
    pub text: Color,
    /// The selected row and tab: their text, the row's faint band and the
    /// tab's underline.
    pub selected: Color,
    /// Group headers, the other tabs and the click targets beside a value.
    pub dim: Color,
    pub texts: ScreenTexts,
}

impl Default for ScreenStyle {
    fn default() -> Self {
        Self {
            font: None,
            font_size: 20.0,
            panel_width: 560.0,
            row_gap: 6.0,
            panel: Color::srgba(0.08, 0.08, 0.1, 0.99),
            text: Color::srgb(0.88, 0.88, 0.88),
            selected: Color::srgb(1.0, 0.8, 0.35),
            dim: Color::srgb(0.55, 0.55, 0.6),
            texts: ScreenTexts::default(),
        }
    }
}

/// The screen's root node.
#[derive(Component)]
struct SettingsScreen;

/// A button, and what a click on it does.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
#[require(Node, Interaction, FocusPolicy::Block)]
enum Target {
    Tab(Tab),
    /// Selects the row and acts as Enter.
    Row(usize),
    /// The arrows beside a value.
    Step {
        row: usize,
        forward: bool,
    },
    /// Beside an action: its default binding.
    Reset(usize),
}

/// The open screen.
#[derive(Resource)]
struct Screen<A: Send + Sync + 'static> {
    menu: Menu<A, Binding>,
    root: Entity,
    /// Holds the tabs and the rows, drawn again when the menu changed.
    body: Entity,
    /// The line under the rows.
    note: Entity,
    /// Set in the frame the screen opens: the press that opened it is not for it.
    just_opened: bool,
    capture: Option<CaptureStart>,
    /// Whether the menu shows Keep and Revert.
    confirming: bool,
    redraw: bool,
}

/// The messages the screen sends.
#[derive(SystemParam)]
struct Outbox<'w, A: Send + Sync + 'static> {
    volume: MessageWriter<'w, SetVolume>,
    display: MessageWriter<'w, SetDisplay>,
    preset: MessageWriter<'w, SetPreset>,
    rebind: MessageWriter<'w, Rebind<A>>,
    keep: MessageWriter<'w, KeepDisplay>,
    revert: MessageWriter<'w, RevertDisplay>,
    closed: MessageWriter<'w, SettingsClosed>,
}

impl<A: Copy + Send + Sync + 'static> Outbox<'_, A> {
    /// The effects that are messages; the screen carries out the others.
    fn send(&mut self, effect: Effect<A, Binding>) {
        match effect {
            Effect::SetVolume { channel, value } => {
                self.volume.write(SetVolume { channel, value });
            }
            Effect::SetDisplay(display) => {
                self.display.write(SetDisplay(display));
            }
            Effect::SetPreset(preset) => {
                self.preset.write(SetPreset(preset));
            }
            Effect::Rebind(action, binding) => {
                self.rebind.write(Rebind { action, binding });
            }
            Effect::Keep => {
                self.keep.write(KeepDisplay);
            }
            Effect::Revert => {
                self.revert.write(RevertDisplay);
            }
            Effect::StartCapture | Effect::Close => {}
        }
    }
}

/// Adds the screen for the game's actions `A`.
pub(super) fn add<A: Copy + Eq + Send + Sync + 'static>(app: &mut App, style: ScreenStyle) {
    app.insert_resource(style).add_systems(
        Update,
        (open_screen::<A>, run_screen::<A>, draw_screen::<A>).chain(),
    );
}

fn open_screen<A: Copy + Eq + Send + Sync + 'static>(
    mut requests: MessageReader<OpenSettings>,
    screen: Option<Res<Screen<A>>>,
    (settings, pending): (Res<Settings>, Option<Res<PendingDisplay>>),
    bindings: Res<Bindings<A>>,
    style: Res<ScreenStyle>,
    monitor: WindowMonitor,
    mut commands: Commands,
) {
    if requests.read().count() == 0 || screen.is_some() {
        return;
    }
    let choices = monitor.choices(settings.display().size);
    let texts = &style.texts;
    // Auto is always the first preset.
    let mut presets = settings.preset_labels().to_vec();
    presets[0].clone_from(&texts.auto);
    let mut menu = Menu::open(
        &settings.values,
        settings.channels(),
        &presets,
        &bindings.table,
        choices,
        |binding: &Binding| display_name(*binding),
        texts.menu_texts(),
    );
    if let Some(pending) = pending {
        menu.not_kept(pending.previous());
    }
    let (root, body, note) = spawn_panel(&mut commands, &style);
    commands.insert_resource(Screen {
        menu,
        root,
        body,
        note,
        just_opened: true,
        capture: None,
        confirming: false,
        redraw: true,
    });
    commands.insert_resource(SettingsOpen);
}

/// The primary window's monitor, whose sizes the screen offers.
#[derive(SystemParam)]
struct WindowMonitor<'w, 's> {
    window: Query<'w, 's, Option<&'static OnMonitor>, With<PrimaryWindow>>,
    monitors: Query<'w, 's, (&'static Monitor, Has<PrimaryMonitor>)>,
}

impl WindowMonitor<'_, '_> {
    /// Empty lists without a monitor.
    fn choices(&self, current: PixelSize) -> DisplayChoices {
        let on_monitor = self.window.single().ok().flatten();
        let (fullscreen, windowed) = window_monitor(on_monitor, &self.monitors)
            .map(|monitor| display_choices(monitor, current))
            .unwrap_or_default();
        DisplayChoices {
            fullscreen,
            windowed,
        }
    }
}

/// Feeds the menu the screen's keys, read raw, and the clicks, and carries out
/// what it asks for.
fn run_screen<A: Copy + Eq + Send + Sync + 'static>(
    screen: Option<ResMut<Screen<A>>>,
    keys: Res<ButtonInput<KeyCode>>,
    mouse: Res<ButtonInput<MouseButton>>,
    clicks: Query<(&Interaction, &Target), Changed<Interaction>>,
    pending: Option<Res<PendingDisplay>>,
    mut outbox: Outbox<A>,
    mut commands: Commands,
) {
    let Some(mut screen) = screen else {
        return;
    };
    let screen = &mut *screen;
    if screen.confirming != pending.is_some() {
        screen.confirming = pending.is_some();
        screen.menu.confirming(screen.confirming);
        screen.redraw = true;
    }
    if std::mem::take(&mut screen.just_opened) {
        return;
    }
    // While a capture waits, every press is the capture's, Esc included.
    if let Some(capture) = &mut screen.capture {
        let binding = match capture.read(&keys, &mouse) {
            Capture::Got(binding) => Some(binding),
            Capture::Cancelled => None,
            Capture::Waiting | Capture::Refused => return,
        };
        screen.capture = None;
        screen.redraw = true;
        let effects = screen.menu.captured(binding);
        carry_out(screen, effects, &mut outbox, &mut commands);
        return;
    }
    let pressed = clicks
        .iter()
        .filter(|&(interaction, _)| *interaction == Interaction::Pressed);
    let inputs = key_inputs(&keys)
        .into_iter()
        .chain(pressed.flat_map(|(_, target)| target.inputs()));
    for input in inputs {
        screen.redraw = true;
        let effects = screen.menu.input(input);
        if !carry_out(screen, effects, &mut outbox, &mut commands) {
            return;
        }
    }
    // A capture reads from the frame it begins; that first read only waits.
    if let Some(capture) = &mut screen.capture {
        capture.read(&keys, &mouse);
    }
}

/// The screen's own keys. They are never actions.
fn key_inputs(keys: &ButtonInput<KeyCode>) -> Vec<MenuInput> {
    let shift = keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]);
    let tab = if shift {
        MenuInput::PrevTab
    } else {
        MenuInput::NextTab
    };
    [
        (KeyCode::ArrowUp, MenuInput::Up),
        (KeyCode::ArrowDown, MenuInput::Down),
        (KeyCode::ArrowLeft, MenuInput::Left),
        (KeyCode::ArrowRight, MenuInput::Right),
        (KeyCode::Tab, tab),
        (KeyCode::Enter, MenuInput::Enter),
        (KeyCode::NumpadEnter, MenuInput::Enter),
        (KeyCode::Delete, MenuInput::Delete),
        (KeyCode::Escape, MenuInput::Back),
    ]
    .into_iter()
    .filter(|&(key, _)| keys.just_pressed(key))
    .map(|(_, input)| input)
    .collect()
}

impl Target {
    fn inputs(self) -> Vec<MenuInput> {
        match self {
            Target::Tab(tab) => vec![MenuInput::Tab(tab)],
            Target::Row(row) => vec![MenuInput::Row(row)],
            Target::Step { row, forward } => {
                let step = if forward {
                    MenuInput::Right
                } else {
                    MenuInput::Left
                };
                vec![MenuInput::Select(row), step]
            }
            Target::Reset(row) => vec![MenuInput::Select(row), MenuInput::Delete],
        }
    }
}

/// Carries out the menu's effects. False if the rest of this frame's inputs are
/// not for the menu: the screen has closed, or a display change is on its way
/// and the confirm comes first.
fn carry_out<A: Copy + Send + Sync + 'static>(
    screen: &mut Screen<A>,
    effects: Vec<Effect<A, Binding>>,
    outbox: &mut Outbox<A>,
    commands: &mut Commands,
) -> bool {
    let mut go_on = true;
    for effect in effects {
        match effect {
            Effect::StartCapture => screen.capture = Some(CaptureStart::begin()),
            Effect::Close => {
                commands.entity(screen.root).despawn();
                commands.remove_resource::<Screen<A>>();
                commands.remove_resource::<SettingsOpen>();
                outbox.closed.write(SettingsClosed);
                return false;
            }
            effect => {
                go_on &= !matches!(effect, Effect::SetDisplay(_));
                outbox.send(effect);
            }
        }
    }
    go_on
}

/// Updates the line under the rows each frame, and draws the tabs and rows
/// again when the menu changed.
fn draw_screen<A: Copy + Eq + Send + Sync + 'static>(
    screen: Option<ResMut<Screen<A>>>,
    style: Res<ScreenStyle>,
    pending: Option<Res<PendingDisplay>>,
    mut texts: Query<&mut Text>,
    mut commands: Commands,
) {
    let Some(mut screen) = screen else {
        return;
    };
    let note = note(&screen, &style.texts, pending.as_deref());
    if let Ok(mut text) = texts.get_mut(screen.note)
        && text.0 != note
    {
        text.0 = note;
    }
    if !std::mem::take(&mut screen.redraw) {
        return;
    }
    let menu = &screen.menu;
    commands
        .entity(screen.body)
        .despawn_children()
        .with_children(|body| {
            spawn_tabs(body, menu.tab(), &style);
            let selected = menu.selected();
            for (index, row) in menu.rows().into_iter().enumerate() {
                spawn_row(body, index, row, index == selected, &style);
            }
        });
}

/// The capture prompt, the confirm countdown, or what the last input has to
/// say.
fn note<A: Copy + Eq + Send + Sync + 'static>(
    screen: &Screen<A>,
    texts: &ScreenTexts,
    pending: Option<&PendingDisplay>,
) -> String {
    if screen.capture.is_some() {
        texts.press_a_key.clone()
    } else if let Some(pending) = pending {
        let seconds = pending.seconds_left().to_string();
        texts.confirm.replace("{n}", &seconds)
    } else {
        screen.menu.note().unwrap_or_default().to_owned()
    }
}

/// A full-screen root with the panel in its middle; returns the root, the body
/// and the note line.
fn spawn_panel(commands: &mut Commands, style: &ScreenStyle) -> (Entity, Entity, Entity) {
    let mut body = Entity::PLACEHOLDER;
    let mut note = Entity::PLACEHOLDER;
    let root = Node {
        position_type: PositionType::Absolute,
        width: percent(100),
        height: percent(100),
        justify_content: JustifyContent::Center,
        align_items: AlignItems::Center,
        ..default()
    };
    let panel = Node {
        width: px(style.panel_width),
        flex_direction: FlexDirection::Column,
        padding: UiRect::all(px(style.font_size)),
        row_gap: px(style.font_size),
        ..default()
    };
    let column = Node {
        flex_direction: FlexDirection::Column,
        row_gap: px(style.row_gap),
        ..default()
    };
    // Both block, so a click between the rows does not reach the game's UI.
    let root = commands
        .spawn((
            SettingsScreen,
            root,
            FocusPolicy::Block,
            GlobalZIndex(SCREEN_Z),
        ))
        .with_children(|root| {
            root.spawn((panel, FocusPolicy::Block, BackgroundColor(style.panel)))
                .with_children(|panel| {
                    body = panel.spawn(column).id();
                    note = panel.spawn(label("", style.text, style)).id();
                });
        })
        .id();
    (root, body, note)
}

fn spawn_tabs(body: &mut ChildSpawnerCommands, shown: Tab, style: &ScreenStyle) {
    let line = Node {
        column_gap: px(style.font_size),
        margin: UiRect::bottom(px(style.row_gap)),
        ..default()
    };
    body.spawn(line).with_children(|line| {
        for tab in Tab::ALL {
            let (color, underline) = if tab == shown {
                (style.selected, style.selected)
            } else {
                (style.dim, Color::NONE)
            };
            // Every tab has the border's room, so switching moves nothing.
            let button = Node {
                border: UiRect::bottom(px(TAB_UNDERLINE)),
                ..default()
            };
            let border = BorderColor {
                bottom: underline,
                ..BorderColor::DEFAULT
            };
            line.spawn((Target::Tab(tab), button, border))
                .with_child(label(style.texts.tab(tab), color, style));
        }
    });
}

/// A row: its label, and on the right a value between arrows, or a binding
/// with its Reset. A header is a label alone, and no button.
fn spawn_row(
    body: &mut ChildSpawnerCommands,
    index: usize,
    row: Row,
    selected: bool,
    style: &ScreenStyle,
) {
    if row.kind == RowKind::Header {
        body.spawn(label(row.label, style.dim, style));
        return;
    }
    let (color, band) = if selected {
        (style.selected, style.selected.with_alpha(BAND_ALPHA))
    } else {
        (style.text, Color::NONE)
    };
    let line = Node {
        justify_content: JustifyContent::SpaceBetween,
        ..default()
    };
    let right = Node {
        column_gap: px(style.font_size / 2.0),
        ..default()
    };
    let step = |forward| {
        let arrow = if forward { ">" } else { "<" };
        click_target(
            Target::Step {
                row: index,
                forward,
            },
            arrow,
            style,
        )
    };
    body.spawn((Target::Row(index), line, BackgroundColor(band)))
        .with_children(|line| {
            line.spawn(label(row.label, color, style));
            match row.kind {
                RowKind::Value => {
                    let value = label(row.value, color, style);
                    line.spawn((right, children![step(false), value, step(true)]));
                }
                RowKind::Action => {
                    let binding = label(row.value, color, style);
                    let reset = click_target(Target::Reset(index), &style.texts.reset, style);
                    line.spawn((right, children![binding, reset]));
                }
                RowKind::Header | RowKind::Button => {}
            }
        });
}

/// A small button beside a value.
fn click_target(target: Target, text: &str, style: &ScreenStyle) -> impl Bundle + use<> {
    (target, children![label(text, style.dim, style)])
}

fn label(
    text: impl Into<String>,
    color: Color,
    style: &ScreenStyle,
) -> (Text, TextFont, TextColor) {
    let mut font = TextFont::from_font_size(style.font_size);
    if let Some(handle) = &style.font {
        font = font.with_font(handle.clone());
    }
    (Text::new(text), font, TextColor(color))
}

#[cfg(test)]
mod tests {
    use bevy::input::ButtonState;

    use super::super::tests::{Scratch, TestAction, app, key, plugin_for_test, send};
    use super::super::{
        Bindings, OpenSettings, PendingDisplay, SetDisplay, SettingsClosed, SettingsOpen,
        SettingsPlugin,
    };
    use super::*;
    use crate::values::{DisplayMode, DisplaySettings};

    /// The app after its first frame, with the screen, counting `SettingsClosed`.
    fn screen_app(scratch: &Scratch) -> App {
        screen_app_with(plugin_for_test(scratch).screen(ScreenStyle::default()))
    }

    fn screen_app_with(plugin: SettingsPlugin<TestAction>) -> App {
        let mut app = app(plugin);
        app.init_resource::<Closed>()
            .add_systems(Update, count_closed);
        app
    }

    #[derive(Resource, Default)]
    struct Closed(usize);

    fn count_closed(mut closed: ResMut<Closed>, mut messages: MessageReader<SettingsClosed>) {
        closed.0 += messages.read().count();
    }

    /// Opens the screen and runs the frame after it.
    fn open(app: &mut App) {
        send(app, OpenSettings);
        app.update();
    }

    /// Presses `key_code` for a frame and lets it go in the next.
    fn tap(app: &mut App, key_code: KeyCode) {
        key(app, key_code, ButtonState::Pressed);
        app.update();
        key(app, key_code, ButtonState::Released);
        app.update();
    }

    /// Presses the button with this target, for a frame.
    fn click(app: &mut App, target: Target) {
        let world = app.world_mut();
        let mut buttons = world.query::<(&Target, &mut Interaction)>();
        let mut found = false;
        for (button, mut interaction) in buttons.iter_mut(world) {
            if *button == target {
                *interaction = Interaction::Pressed;
                found = true;
            }
        }
        assert!(found, "no button {target:?}");
        app.update();
    }

    /// Every text on screen.
    fn texts(app: &mut App) -> Vec<String> {
        let world = app.world_mut();
        let mut texts = world.query::<&Text>();
        texts.iter(world).map(|text| text.0.clone()).collect()
    }

    fn shows(app: &mut App, text: &str) -> bool {
        texts(app).iter().any(|shown| shown == text)
    }

    fn is_open(app: &mut App) -> bool {
        let world = app.world_mut();
        let roots = world.query::<&SettingsScreen>().iter(world).count();
        let marked = world.contains_resource::<SettingsOpen>();
        assert_eq!(roots == 1, marked, "the panel and SettingsOpen go together");
        marked
    }

    fn closed(app: &App) -> usize {
        app.world().resource::<Closed>().0
    }

    #[test]
    fn open_settings_spawns_the_panel_and_inserts_settings_open() {
        let scratch = Scratch::new("open_settings_spawns_the_panel_and_inserts_settings_open");
        let mut app = screen_app(&scratch);
        assert!(!is_open(&mut app));
        send(&mut app, OpenSettings);
        assert!(is_open(&mut app));
        for text in ["Display", "Audio", "Graphics", "Controls"] {
            assert!(shows(&mut app, text), "{text}");
        }
        for text in ["Mode", "windowed", "Resolution", "1280x720", "VSync", "on"] {
            assert!(shows(&mut app, text), "{text}");
        }
        assert!(shows(&mut app, "Apply") && shows(&mut app, "Back"));
        // A second request opens no second panel.
        send(&mut app, OpenSettings);
        assert!(is_open(&mut app));
    }

    #[test]
    fn escape_closes_and_sends_settings_closed() {
        let scratch = Scratch::new("escape_closes_and_sends_settings_closed");
        let mut app = screen_app(&scratch);
        open(&mut app);
        tap(&mut app, KeyCode::Escape);
        assert!(!is_open(&mut app));
        assert_eq!(closed(&app), 1);
        assert!(texts(&mut app).is_empty());
        // It opens again.
        open(&mut app);
        assert!(is_open(&mut app));
    }

    #[test]
    fn the_opening_key_does_not_close_the_screen() {
        let scratch = Scratch::new("the_opening_key_does_not_close_the_screen");
        let mut app = screen_app(&scratch);
        // As in a game where Esc is the action that opens the screen.
        key(&mut app, KeyCode::Escape, ButtonState::Pressed);
        send(&mut app, OpenSettings);
        assert!(is_open(&mut app));
        app.update();
        assert!(is_open(&mut app));
        assert_eq!(closed(&app), 0);
    }

    #[test]
    fn tab_switches_to_controls_and_enter_then_a_key_rebinds_after_apply() {
        let scratch =
            Scratch::new("tab_switches_to_controls_and_enter_then_a_key_rebinds_after_apply");
        let mut app = screen_app(&scratch);
        open(&mut app);
        for _ in 0..3 {
            tap(&mut app, KeyCode::Tab);
        }
        // Jump, Crouch, the drive group's header and its action.
        assert!(shows(&mut app, "jump") && shows(&mut app, "Space"));
        assert!(shows(&mut app, "drive") && shows(&mut app, "W"));

        tap(&mut app, KeyCode::Enter);
        assert!(shows(&mut app, "Press a key (Esc cancels)"));
        // F12 is refused: the capture goes on waiting.
        tap(&mut app, KeyCode::F12);
        assert!(shows(&mut app, "Press a key (Esc cancels)"));
        tap(&mut app, KeyCode::KeyJ);
        assert!(!shows(&mut app, "Press a key (Esc cancels)"));
        assert!(shows(&mut app, "J"));
        // Staged only: nothing is written before Apply.
        assert_eq!(scratch.text(), "");

        // Down to Apply, passing over the header.
        for _ in 0..4 {
            tap(&mut app, KeyCode::ArrowDown);
        }
        tap(&mut app, KeyCode::Enter);
        app.update();
        assert!(scratch.text().contains("keys.jump = KeyJ\n"));
        let bindings = app.world().resource::<Bindings<TestAction>>();
        assert_eq!(
            bindings.binding(TestAction::Jump),
            Binding::Key(KeyCode::KeyJ)
        );
        assert!(is_open(&mut app));
    }

    #[test]
    fn escape_cancelling_a_capture_does_not_close_the_screen() {
        let scratch = Scratch::new("escape_cancelling_a_capture_does_not_close_the_screen");
        let mut app = screen_app(&scratch);
        open(&mut app);
        // Shift+Tab goes back round to Controls.
        key(&mut app, KeyCode::ShiftLeft, ButtonState::Pressed);
        tap(&mut app, KeyCode::Tab);
        key(&mut app, KeyCode::ShiftLeft, ButtonState::Released);
        tap(&mut app, KeyCode::Enter);
        assert!(shows(&mut app, "Press a key (Esc cancels)"));

        key(&mut app, KeyCode::Escape, ButtonState::Pressed);
        app.update();
        assert!(!shows(&mut app, "Press a key (Esc cancels)"));
        // Held into the next frame too.
        app.update();
        assert!(is_open(&mut app));
        assert!(shows(&mut app, "Space"));
        key(&mut app, KeyCode::Escape, ButtonState::Released);
        app.update();
        tap(&mut app, KeyCode::Escape);
        assert!(!is_open(&mut app));
    }

    #[test]
    fn a_display_apply_shows_the_confirm_and_keep_writes() {
        let scratch = Scratch::new("a_display_apply_shows_the_confirm_and_keep_writes");
        let mut app = screen_app(&scratch);
        open(&mut app);
        tap(&mut app, KeyCode::ArrowRight);
        assert!(shows(&mut app, "borderless"));
        // Down to Apply.
        for _ in 0..3 {
            tap(&mut app, KeyCode::ArrowDown);
        }
        tap(&mut app, KeyCode::Enter);
        assert!(app.world().contains_resource::<PendingDisplay>());
        assert!(shows(&mut app, "Keep these settings? Reverting in 10 s"));
        assert!(shows(&mut app, "Keep") && shows(&mut app, "Revert"));
        assert!(!shows(&mut app, "Mode"));
        assert_eq!(scratch.text(), "");

        click(&mut app, Target::Row(0));
        app.update();
        assert!(!app.world().contains_resource::<PendingDisplay>());
        assert!(scratch.text().contains("display.mode = borderless\n"));
        assert!(!shows(&mut app, "Keep these settings? Reverting in 10 s"));
        assert!(shows(&mut app, "Mode") && shows(&mut app, "borderless"));
    }

    #[test]
    fn the_screen_blocks_clicks_to_what_is_under_it() {
        let scratch = Scratch::new("the_screen_blocks_clicks_to_what_is_under_it");
        let mut app = screen_app(&scratch);
        open(&mut app);
        let world = app.world_mut();
        let mut roots = world.query_filtered::<(&FocusPolicy, &Children), With<SettingsScreen>>();
        let (policy, children) = roots.single(world).expect("one screen");
        assert_eq!(*policy, FocusPolicy::Block);
        let panel = children[0];
        assert_eq!(world.get::<FocusPolicy>(panel), Some(&FocusPolicy::Block));
    }

    #[test]
    fn a_screen_opened_on_a_pending_display_shows_the_old_one_after_a_revert() {
        let scratch = Scratch::new("a_screen_opened_on_a_pending_display");
        let mut app = screen_app(&scratch);
        let borderless = DisplaySettings {
            mode: DisplayMode::Borderless,
            ..default()
        };
        send(&mut app, SetDisplay(borderless));
        open(&mut app);
        assert!(shows(&mut app, "Keep") && shows(&mut app, "Revert"));
        tap(&mut app, KeyCode::Escape);
        assert!(!app.world().contains_resource::<PendingDisplay>());
        assert!(shows(&mut app, "Mode") && shows(&mut app, "windowed"));
    }

    #[test]
    fn inputs_after_a_display_apply_in_the_same_frame_are_dropped() {
        let scratch = Scratch::new("inputs_after_a_display_apply_are_dropped");
        let mut app = screen_app(&scratch);
        open(&mut app);
        tap(&mut app, KeyCode::ArrowRight);
        for _ in 0..3 {
            tap(&mut app, KeyCode::ArrowDown);
        }
        // Apply and Back at once.
        key(&mut app, KeyCode::Enter, ButtonState::Pressed);
        key(&mut app, KeyCode::Escape, ButtonState::Pressed);
        app.update();
        app.update();
        assert!(is_open(&mut app));
        assert_eq!(closed(&app), 0);
        assert!(shows(&mut app, "Keep") && shows(&mut app, "Revert"));
    }

    #[test]
    fn numpad_enter_acts_as_enter() {
        let scratch = Scratch::new("numpad_enter_acts_as_enter");
        let mut app = screen_app(&scratch);
        open(&mut app);
        // Up from the first row wraps to Back.
        tap(&mut app, KeyCode::ArrowUp);
        tap(&mut app, KeyCode::NumpadEnter);
        assert!(!is_open(&mut app));
    }

    #[test]
    fn the_arrows_and_reset_take_clicks() {
        let scratch = Scratch::new("the_arrows_and_reset_take_clicks");
        let mut app = screen_app(&scratch);
        open(&mut app);
        // VSync, by its arrow, without moving there first.
        click(
            &mut app,
            Target::Step {
                row: 2,
                forward: true,
            },
        );
        assert!(shows(&mut app, "off"));
        // The master volume plays at once.
        click(&mut app, Target::Tab(Tab::Audio));
        click(
            &mut app,
            Target::Step {
                row: 0,
                forward: false,
            },
        );
        assert!(shows(&mut app, "95%"));
        app.update();
        let settings = app.world().resource::<super::super::Settings>();
        assert_eq!(settings.volume("master"), Some(0.95));

        // Crouch takes Space from Jump, then Jump's Reset takes it back.
        click(&mut app, Target::Tab(Tab::Controls));
        click(&mut app, Target::Row(1));
        tap(&mut app, KeyCode::Space);
        assert!(shows(&mut app, "Swapped with jump"));
        click(&mut app, Target::Reset(0));
        assert!(shows(&mut app, "Space") && shows(&mut app, "C"));
    }

    /// The rows with a band behind them, each in the band's colour.
    fn banded(app: &mut App) -> Vec<usize> {
        let band = ScreenStyle::default().selected.with_alpha(BAND_ALPHA);
        let world = app.world_mut();
        let mut buttons = world.query::<(&Target, &BackgroundColor)>();
        buttons
            .iter(world)
            .filter_map(|(target, background)| match target {
                Target::Row(row) if background.0 != Color::NONE => {
                    assert_eq!(background.0, band);
                    Some(*row)
                }
                _ => None,
            })
            .collect()
    }

    /// The tabs with an underline, each in the selected colour.
    fn underlined(app: &mut App) -> Vec<Tab> {
        let selected = ScreenStyle::default().selected;
        let world = app.world_mut();
        let mut buttons = world.query::<(&Target, &Node, &BorderColor)>();
        buttons
            .iter(world)
            .filter_map(|(target, node, border)| match target {
                Target::Tab(tab) => {
                    // Every tab keeps the room, so switching moves nothing.
                    assert_eq!(node.border, UiRect::bottom(px(TAB_UNDERLINE)));
                    (border.bottom != Color::NONE).then(|| {
                        assert_eq!(border.bottom, selected);
                        *tab
                    })
                }
                _ => None,
            })
            .collect()
    }

    #[test]
    fn the_selection_is_marked_by_more_than_its_colour() {
        let scratch = Scratch::new("the_selection_is_marked_by_more_than_its_colour");
        let mut app = screen_app(&scratch);
        open(&mut app);
        assert_eq!(banded(&mut app), [0]);
        assert_eq!(underlined(&mut app), [Tab::Display]);
        tap(&mut app, KeyCode::ArrowDown);
        assert_eq!(banded(&mut app), [1]);
        // Up from the first row wraps to Back.
        tap(&mut app, KeyCode::ArrowUp);
        tap(&mut app, KeyCode::ArrowUp);
        assert_eq!(banded(&mut app), [4]);
        tap(&mut app, KeyCode::Tab);
        assert_eq!(underlined(&mut app), [Tab::Audio]);

        // The confirm's Keep and Revert.
        let borderless = DisplaySettings {
            mode: DisplayMode::Borderless,
            ..default()
        };
        send(&mut app, SetDisplay(borderless));
        app.update();
        assert!(shows(&mut app, "Keep"));
        // It starts on Revert.
        assert_eq!(banded(&mut app), [1]);
        tap(&mut app, KeyCode::ArrowUp);
        assert_eq!(banded(&mut app), [0]);
    }

    #[test]
    fn no_screen_adds_nothing() {
        let scratch = Scratch::new("no_screen_adds_nothing");
        let mut app = screen_app_with(plugin_for_test(&scratch));
        send(&mut app, OpenSettings);
        app.update();
        assert!(!app.world().contains_resource::<SettingsOpen>());
        assert!(!app.world().contains_resource::<ScreenStyle>());
        let world = app.world_mut();
        assert_eq!(world.query::<&Node>().iter(world).count(), 0);
    }
}
