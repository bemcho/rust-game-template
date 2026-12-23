//! The built-in settings screen: the menu model drawn with Bevy UI, fed with
//! raw keys and picking's clicks, its effects sent as the crate's messages.
//! It covers the window, so it takes the input focus while it is open.

use std::collections::HashSet;
use std::time::Duration;

use bevy::ecs::entity::Entities;
use bevy::ecs::entity_disabling::Disabled;
use bevy::ecs::query::Allow;
use bevy::ecs::system::SystemParam;
use bevy::input::keyboard::KeyboardInput;
use bevy::input::mouse::MouseScrollPixelsPerLine;
use bevy::input_focus::tab_navigation::TabIndex;
use bevy::input_focus::{FocusCause, FocusedInput, InputFocus, InputFocusSystems};
use bevy::picking::pointer::PointerInput;
use bevy::prelude::*;
use bevy::ui::{FocusPolicy, InteractionDisabled, Pressed, UiGlobalTransform, UiSystems};
use bevy::window::{Monitor, OnMonitor, PrimaryMonitor, PrimaryWindow};

use super::conditions::RowConditions;
use super::dialog::DialogSystems;
use super::display::window_monitor;
use super::hover::{self, CursorHover, HoverSystems, WidgetHover};
use super::motion::{Motion, MotionClock, Tween};
use super::pause::SettingsHandoff;
use super::raised::{
    HeldBy, LiftVisual, OutlineBase, Raised, RaisedNode, SelectionLook, lift_content,
    paint_outline, surface,
};
use super::row_scroll::{RowScroll, scroll_limit};
use super::tooltip::{self, RowHelps, ScreenTooltip, ValueSide};
use super::{
    ApplyBindings, Binding, Bindings, Capture, CaptureStart, GameRows, GameTabArea, GameTabs,
    HoverItem, Hoverable, KeepDisplay, MenuMoved, OpenSettings, PendingDisplay, Rebind,
    RevertDisplay, SetDisplay, SetGameValue, SetPreset, SetVolume, Settings, SettingsClosed,
    SettingsOpen, WidgetMoved, WidgetSystems, display_choices, display_name, menu_keys,
};
use crate::dialog::{MenuKey, MenuMove};
use crate::menu::{
    DisplayChoices, Effect, Focus, Menu, MenuChoices, MenuInput, MenuTexts, Row, RowKind, Tab,
    moved, preset_problems,
};
use crate::values::PixelSize;

/// Over the game's own UI.
const SCREEN_Z: i32 = 1000;
/// The selected row's band: `ScreenStyle::selected`, faint.
const BAND_ALPHA: f32 = 0.06;
/// The shown tab's underline, in logical pixels.
const TAB_UNDERLINE: f32 = 3.0;
/// The size of a grey row's reason, against the screen's text.
const REASON_SCALE: f32 = 0.8;

/// Every text the built-in screen shows. The defaults are neutral English.
#[derive(Clone, Debug, PartialEq)]
pub struct ScreenTexts {
    pub display: String,
    pub audio: String,
    pub graphics: String,
    pub controls: String,
    /// The tab for registered game choices.
    pub game: String,
    pub mode: String,
    pub resolution: String,
    pub vsync: String,
    pub reduce_motion: String,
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
            game: "Game".into(),
            mode: "Mode".into(),
            resolution: "Resolution".into(),
            vsync: "VSync".into(),
            reduce_motion: "Reduce motion".into(),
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
            reduce_motion: self.reduce_motion.clone(),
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

    fn tab<'a>(&'a self, tab: Tab, areas: &'a [TabArea]) -> &'a str {
        match tab {
            Tab::Display => &self.display,
            Tab::Audio => &self.audio,
            Tab::Graphics => &self.graphics,
            Tab::Controls => &self.controls,
            Tab::Game => &self.game,
            Tab::Custom(index) => &areas[index].label,
        }
    }
}

/// How the built-in settings screen looks, and what it says.
#[derive(Resource, Clone, Debug, PartialEq)]
pub struct ScreenStyle {
    /// `None` is Bevy's default font (its `default_font` feature).
    pub font: Option<Handle<Font>>,
    /// Tabs and group headings. Falls back to `font`.
    pub heading_font: Option<Handle<Font>>,
    /// Button labels and other click targets (arrows, Reset). Falls back to `font`.
    pub button_font: Option<Handle<Font>>,
    /// Numbers and bindings. Falls back to `font`.
    pub mono_font: Option<Handle<Font>>,
    pub font_size: f32,
    /// In logical pixels.
    pub panel_width: f32,
    /// Between rows, in logical pixels.
    pub row_gap: f32,
    /// Snap the scrolling lists (Controls, Game and a Graphics tab with rows)
    /// to row tops or the list end. Off by default.
    /// Size the viewport and column padding to fit whole rows at the bottom too.
    pub whole_rows: bool,
    pub panel: Color,
    pub panel_border: Color,
    /// In logical pixels.
    pub panel_border_width: f32,
    pub motion: Motion,
    pub raised: Raised,
    /// Padding inside each tab's hit area.
    pub tab_padding: UiRect,
    /// Padding inside each value arrow's hit area.
    pub arrow_padding: UiRect,
    /// Padding inside each binding reset's hit area.
    pub reset_padding: UiRect,
    /// Padding inside value and binding rows.
    pub row_padding: UiRect,
    /// Layout of the closing actions. The default uses the stock row layout.
    pub button_node: Node,
    /// Idle material for secondary actions, including Back and clickable tabs.
    pub button: Raised,
    /// Idle material for Apply and Keep.
    pub button_primary: Raised,
    pub button_hover: Option<Raised>,
    pub button_primary_hover: Option<Raised>,
    /// Held material for both roles unless `button_primary_pressed` overrides it.
    /// An empty material falls back to the unpressed look.
    pub button_pressed: Raised,
    pub button_primary_pressed: Option<Raised>,
    /// Material and ink for the active tab and the selected row or action.
    /// Hovering and pressing keep this material, with motion if enabled.
    pub selection: Option<SelectionLook>,
    /// Keyboard focus outline. Replaces the stock row highlight when
    /// `selection` is absent, and accompanies the selected material otherwise.
    pub focus_outline: Option<Outline>,
    /// Flat fill for Apply and Keep. Setting it selects `on_accent` ink even
    /// when a primary gradient supplies the visible face.
    pub button_background: Option<Color>,
    /// Apply and Keep ink when `button_background` is set.
    pub on_accent: Color,
    pub text: Color,
    /// The selected row and tab: their text, the row's faint band and the
    /// tab's underline.
    pub selected: Color,
    /// Group headers, the other tabs and the click targets beside a value.
    pub dim: Color,
    /// How long the pointer or the selection rests on a row, or on a node with
    /// a [`Tooltip`](crate::Tooltip), before its box shows (see [`RowHelps`]).
    pub tooltip_delay: Duration,
    /// In logical pixels; never wider than the window.
    pub tooltip_width: f32,
    /// `None` is `panel`.
    pub tooltip_background: Option<Color>,
    /// `None` is `panel_border`. The width is `panel_border_width`.
    pub tooltip_border: Option<Color>,
    /// `None` is `text`.
    pub tooltip_text: Option<Color>,
    /// `None` is `font_size`, the size of the note under the rows.
    pub tooltip_font_size: Option<f32>,
    pub texts: ScreenTexts,
}

impl Default for ScreenStyle {
    fn default() -> Self {
        Self {
            font: None,
            heading_font: None,
            button_font: None,
            mono_font: None,
            font_size: 20.0,
            panel_width: 560.0,
            row_gap: 6.0,
            whole_rows: false,
            panel: Color::srgba(0.08, 0.08, 0.1, 0.99),
            panel_border: Color::NONE,
            panel_border_width: 0.0,
            motion: Motion::default(),
            raised: Raised::default(),
            tab_padding: UiRect::ZERO,
            arrow_padding: UiRect::ZERO,
            reset_padding: UiRect::ZERO,
            row_padding: UiRect::ZERO,
            button_node: Node::default(),
            button: Raised::default(),
            button_primary: Raised::default(),
            button_hover: None,
            button_primary_hover: None,
            button_pressed: Raised::default(),
            button_primary_pressed: None,
            selection: None,
            focus_outline: None,
            button_background: None,
            on_accent: Color::srgb(1.0, 0.8, 0.35),
            text: Color::srgb(0.88, 0.88, 0.88),
            selected: Color::srgb(1.0, 0.8, 0.35),
            dim: Color::srgb(0.55, 0.55, 0.6),
            tooltip_delay: Duration::from_millis(400),
            tooltip_width: 420.0,
            tooltip_background: None,
            tooltip_border: None,
            tooltip_text: None,
            tooltip_font_size: None,
            texts: ScreenTexts::default(),
        }
    }
}

impl ScreenStyle {
    fn styles_tabs(&self) -> bool {
        self.secondary_chrome() || self.separates_surfaces()
    }

    fn separates_surfaces(&self) -> bool {
        self.motion.moves_widgets() || self.selection.is_some()
    }

    fn secondary_chrome(&self) -> bool {
        self.button != Raised::default()
            || self.button_hover.is_some()
            || self.button_pressed != Raised::default()
    }

    fn paints_widgets(&self) -> bool {
        self.separates_surfaces()
            || self.secondary_chrome()
            || self.button_primary != Raised::default()
            || self.button_primary_hover.is_some()
            || self.button_primary_pressed.is_some()
            || self.focus_outline.is_some()
    }

    fn same_tree(&self, new: &Self) -> bool {
        if self.motion.moves_widgets() != new.motion.moves_widgets()
            || self.secondary_chrome() != new.secondary_chrome()
            || self.selection.is_some() != new.selection.is_some()
        {
            return false;
        }
        let mut old = self.clone();
        old.motion = new.motion;
        old.focus_outline = new.focus_outline;
        old.selection.clone_from(&new.selection);
        old.raised.clone_from(&new.raised);
        old.button.clone_from(&new.button);
        old.button_primary.clone_from(&new.button_primary);
        old.button_hover.clone_from(&new.button_hover);
        old.button_primary_hover
            .clone_from(&new.button_primary_hover);
        old.button_pressed.clone_from(&new.button_pressed);
        old.button_primary_pressed
            .clone_from(&new.button_primary_pressed);
        old.take_tooltip_look(new);
        old == *new
    }

    /// The tooltip follows these by itself: no row is drawn with them.
    fn take_tooltip_look(&mut self, new: &Self) {
        self.tooltip_delay = new.tooltip_delay;
        self.tooltip_width = new.tooltip_width;
        self.tooltip_background = new.tooltip_background;
        self.tooltip_border = new.tooltip_border;
        self.tooltip_text = new.tooltip_text;
        self.tooltip_font_size = new.tooltip_font_size;
    }
}

/// The screen's root node. Despawning it closes the screen.
#[derive(Component)]
pub(super) struct SettingsScreen {
    /// Who had the input focus before the screen took it.
    previous_focus: Option<Entity>,
}

/// A button, and what a click on it does.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
#[require(Node, Pickable)]
pub(super) enum Target {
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

#[derive(Clone, Copy)]
enum ScreenInput {
    Hover(Target, Option<Entity>),
    Click(Target, bool),
    Key(MenuInput),
}

struct TabArea {
    entity: Entity,
    label: String,
}

/// The open screen.
#[derive(Resource)]
pub(super) struct Screen<A: Send + Sync + 'static> {
    pub(super) menu: Menu<A, Binding>,
    pub(super) root: Entity,
    panel: Entity,
    /// Holds the tabs and the rows, drawn again when the menu changed.
    body: Entity,
    areas: Vec<TabArea>,
    /// The line under the rows.
    note: Entity,
    drawn_note: Option<Note>,
    #[cfg(test)]
    note_builds: std::sync::atomic::AtomicUsize,
    drawn_rows: Option<DrawnRows>,
    drawn_style: ScreenStyle,
    /// The active tab's scrolling viewport, whose offset survives redraws.
    pub(super) viewport: Option<(Tab, Entity)>,
    scroll: RowScroll,
    pub(super) tooltip: ScreenTooltip,
    /// Skip the opening press for direct requests. Pause already consumed it last frame.
    just_opened: bool,
    /// False while a layer over the screen holds the input focus.
    pub(super) has_keys: bool,
    focus_visible: bool,
    pub(super) capture: Option<CaptureStart>,
    /// Pointer inputs in the order the observers received them.
    pointer: Vec<ScreenInput>,
    /// Whether the menu shows Keep and Revert.
    confirming: bool,
    redraw: bool,
}

/// The messages the screen sends.
#[derive(SystemParam)]
struct Outbox<'w, A: Send + Sync + 'static> {
    reduce_motion: MessageWriter<'w, super::SetReduceMotion>,
    volume: MessageWriter<'w, SetVolume>,
    display: MessageWriter<'w, SetDisplay>,
    preset: MessageWriter<'w, SetPreset>,
    game_value: MessageWriter<'w, SetGameValue>,
    rebind: MessageWriter<'w, Rebind<A>>,
    bindings: MessageWriter<'w, ApplyBindings<A>>,
    keep: MessageWriter<'w, KeepDisplay>,
    revert: MessageWriter<'w, RevertDisplay>,
    focus: MessageWriter<'w, MenuMoved>,
    widgets: MessageWriter<'w, WidgetMoved>,
}

impl<A: Copy + Send + Sync + 'static> Outbox<'_, A> {
    /// Says what an input moved, if it moved anything.
    fn focus_moved(&mut self, before: Focus, after: Focus, widget: Option<Entity>) {
        if let Some(kind) = moved(before, after) {
            self.focus.write(MenuMoved { kind });
            if let Some(widget) = widget {
                self.widget_move(widget, kind);
            }
        }
    }

    fn widget_move(&mut self, widget: Entity, kind: MenuMove) {
        self.widgets.write(WidgetMoved { widget, kind });
    }

    /// The same for the pointer: a row it lit is a hover, not a step.
    fn hover_moved(&mut self, before: Focus, after: Focus) {
        if moved(before, after).is_some() {
            self.focus.write(MenuMoved {
                kind: MenuMove::Hover,
            });
        }
    }

    /// The effects that are messages; the screen carries out the others.
    fn send(&mut self, effect: Effect<A, Binding>) {
        match effect {
            Effect::SetVolume { channel, value } => {
                self.volume.write(SetVolume { channel, value });
            }
            Effect::SetReduceMotion(value) => {
                self.reduce_motion.write(super::SetReduceMotion(value));
            }
            Effect::SetDisplay(display) => {
                self.display.write(SetDisplay(display));
            }
            Effect::SetPreset(preset) => {
                self.preset.write(SetPreset(preset));
            }
            Effect::SetGameValue { key, value } => {
                self.game_value.write(SetGameValue { key, value });
            }
            Effect::Rebind(action, binding) => {
                self.rebind.write(Rebind { action, binding });
            }
            Effect::SetBindings(targets) => {
                self.bindings.write(ApplyBindings(targets));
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

#[derive(Resource)]
pub(super) struct ShowReduceMotion(pub(super) bool);

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct OpenScreen;

/// Adds the screen for the game's actions `A`.
pub(super) fn add<A: Copy + Eq + Send + Sync + 'static>(
    app: &mut App,
    style: ScreenStyle,
    reduce_motion_row: bool,
) {
    hover::ensure(app);
    app.insert_resource(style)
        .insert_resource(ShowReduceMotion(reduce_motion_row))
        .add_observer(note_click::<A>)
        .add_observer(note_press::<A>)
        .add_observer(note_hover::<A>)
        .add_observer(close_screen::<A>)
        .init_resource::<WarnedProblems>()
        .add_observer(warn_preset_problems)
        // Also picking's and `UiPlugin`'s to add: a screen without them hears
        // no pointer and has no scale.
        .add_message::<PointerInput>()
        .init_resource::<UiScale>()
        .add_systems(
            PreUpdate,
            hold_keys::<A>
                .after(bevy::picking::PickingSystems::Hover)
                .before(InputFocusSystems::Dispatch),
        )
        .add_systems(
            Update,
            (
                // A request written by a dialog's choice (`.after(Input)`) is read in
                // the next frame, always: unordered, the two raced, and the screen
                // opened in either frame depending on how busy the threads were.
                open_screen::<A>
                    .after(HoverSystems::Track)
                    .in_set(OpenScreen)
                    .before(DialogSystems::Input),
                (
                    run_screen::<A>.in_set(WidgetSystems::Moved),
                    // Before the draw, while the rows picking saw still stand.
                    (tooltip::hear_input::<A>, tooltip::show_box::<A>)
                        .chain()
                        .run_if(tooltip::any_row_described),
                    draw_screen::<A>,
                    light_hover::<A>,
                    apply_pressed_look::<A>,
                )
                    .chain()
                    .after(open_screen::<A>),
            ),
        )
        .add_systems(PostUpdate, reveal_selected::<A>.after(UiSystems::Layout));
}

#[expect(
    clippy::too_many_arguments,
    reason = "Bevy injects the screen resources and input state"
)]
fn open_screen<A: Copy + Eq + Send + Sync + 'static>(
    mut requests: MessageReader<OpenSettings>,
    (screen, handoff): (Option<Res<Screen<A>>>, Option<ResMut<SettingsHandoff>>),
    (settings, pending, reduce_motion): (
        Res<Settings>,
        Option<Res<PendingDisplay>>,
        Res<ShowReduceMotion>,
    ),
    (bindings, style): (Res<Bindings<A>>, Res<ScreenStyle>),
    (game_rows, conditions, game_tabs): (Res<GameRows>, Res<RowConditions>, Res<GameTabs>),
    (helps, mut warned): (Res<RowHelps>, ResMut<WarnedProblems>),
    monitor: WindowMonitor,
    mut focus: Option<ResMut<InputFocus>>,
    mut commands: Commands,
) {
    let requested = requests.read().count() != 0;
    let from_pause = handoff.is_some_and(|mut handoff| {
        handoff.covered = screen.is_some() || requested;
        std::mem::take(&mut handoff.requested)
    });
    if !requested || screen.is_some() {
        return;
    }
    let mut menu = settings_menu(
        &settings,
        &bindings,
        (&game_rows, &conditions),
        game_tabs.0.len(),
        reduce_motion.0,
        monitor.choices(settings.display().size),
        &style.texts,
    );
    let problems = [helps.problems_of(&menu), conditions.problems_of(&menu)].concat();
    for problem in warned.take_new(problems) {
        warn!("{problem}");
    }
    if let Some(pending) = pending {
        menu.not_kept(pending.previous());
    }
    let previous_focus = focus.as_ref().and_then(|focus| focus.get());
    let screen = SettingsScreen { previous_focus };
    let (root, panel, body, note) = spawn_panel(&mut commands, screen, &style);
    if let Some(focus) = &mut focus {
        focus.set(root, FocusCause::Navigated);
    }
    let areas = spawn_game_tab_areas(&mut commands, body, &game_tabs);
    commands.insert_resource(Screen {
        areas,
        menu,
        root,
        panel,
        body,
        note,
        drawn_note: None,
        #[cfg(test)]
        note_builds: default(),
        drawn_rows: None,
        drawn_style: (*style).clone(),
        viewport: None,
        scroll: RowScroll::default(),
        tooltip: ScreenTooltip::default(),
        // Pause chose Settings last update. This update's keys already
        // belong to Settings, before any later pointer movement.
        just_opened: !from_pause,
        has_keys: true,
        focus_visible: true,
        capture: None,
        pointer: Vec::new(),
        confirming: false,
        redraw: true,
    });
    commands.insert_resource(SettingsOpen);
}

/// The menu as the screen opens it.
pub(super) fn settings_menu<A: Copy + Eq + Send + Sync + 'static>(
    settings: &Settings,
    bindings: &Bindings<A>,
    (game_rows, conditions): (&GameRows, &RowConditions),
    game_tab_count: usize,
    reduce_motion_row: bool,
    display: DisplayChoices,
    texts: &ScreenTexts,
) -> Menu<A, Binding> {
    // Auto is always the first preset.
    let mut presets = settings.preset_labels().to_vec();
    presets[0].clone_from(&texts.auto);
    Menu::open(
        &settings.values,
        &bindings.table,
        MenuChoices {
            channels: settings.channels(),
            presets: &presets,
            preset_values: &settings.preset_values,
            display,
            game_rows: &game_rows.game,
            graphics_rows: &game_rows.graphics,
            game_tab_count,
            reduce_motion_row,
            conditions: conditions.book(),
        },
        |binding: &Binding| display_name(*binding),
        texts.menu_texts(),
    )
}

/// Says once what a preset sets that no row can show. Rows are registered after
/// `build`, so this is first known when the screen opens.
fn warn_preset_problems(
    _: On<Add<SettingsScreen>>,
    settings: Res<Settings>,
    rows: Res<GameRows>,
    mut warned: ResMut<WarnedProblems>,
) {
    let row_for = |key: &str| rows.row(key);
    let labels = settings.preset_labels();
    let problems = preset_problems(&settings.preset_values, labels, row_for);
    for problem in warned.take_new(problems) {
        warn!("{problem}");
    }
}

/// The problems of presets, tooltips and row conditions logged so far, each
/// once however often the screen opens.
#[derive(Resource, Default)]
struct WarnedProblems(HashSet<String>);

impl WarnedProblems {
    /// The problems not seen before, which count as seen from now on.
    fn take_new(&mut self, problems: Vec<String>) -> Vec<String> {
        let new = |problem: &String| self.0.insert(problem.clone());
        problems.into_iter().filter(new).collect()
    }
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

/// Notes a click on a button, for `run_screen`: the primary button pressed and
/// released on the same node. It bubbles up from a label to the innermost
/// button, and stops there.
fn note_click<A: Send + Sync + 'static>(
    mut click: On<PointerClick>,
    targets: Query<(&Target, Option<&Hoverable>)>,
    screen: Option<ResMut<Screen<A>>>,
) {
    let Ok((&target, hoverable)) = targets.get(click.entity) else {
        return;
    };
    click.propagate(false);
    if click.button == PointerButton::Primary
        && let Some(mut screen) = screen
    {
        screen.pointer.push(ScreenInput::Click(
            target,
            hoverable.is_none_or(|item| item.live),
        ));
    }
}

type PressTargets = (
    Option<&'static ActionLook>,
    Option<&'static CursorHover>,
    Option<&'static Hoverable>,
);

fn note_press<A: Send + Sync + 'static>(
    mut press: On<PointerPress>,
    targets: Query<PressTargets, (With<Target>, Without<InteractionDisabled>)>,
    screen: Option<Res<Screen<A>>>,
    style: Res<ScreenStyle>,
    mut commands: Commands,
) {
    let Ok((Some(action), cursor, item)) = targets.get(press.entity) else {
        return;
    };
    let Some(screen) = screen else { return };
    let item = item.copied().or_else(|| cursor.map(|cursor| cursor.0));
    if press.button == PointerButton::Primary
        && screen.has_keys
        && screen.capture.is_none()
        && !screen.just_opened
        && item.is_some_and(|item| item.live && item.owner == screen.root)
        && ((style.motion.moves_widgets() && style.motion.press_px != 0.0)
            || action.pressed_look(&style) != &Raised::default())
    {
        press.propagate(false);
        commands
            .entity(press.entity)
            .insert((Pressed, HeldBy(press.pointer.id)));
    }
}

/// Notes the pointer moving over a button, for `run_screen`. It bubbles up from
/// a label, and from an arrow to its row: each is noted, the row's last.
/// Moving, not entering: a row drawn again under a resting pointer must not
/// take the selection from the keys.
fn note_hover<A: Send + Sync + 'static>(
    event: On<PointerMove>,
    targets: Query<&Target>,
    screen: Option<ResMut<Screen<A>>>,
    widgets: WidgetHover,
    mut hover: ResMut<HoverItem>,
) {
    if let Ok(&target) = targets.get(event.entity)
        && let Some(mut screen) = screen
    {
        let entry = widgets.entered(&event, &mut hover);
        screen
            .pointer
            .push(ScreenInput::Hover(target, entry.then_some(event.entity)));
    }
}

/// Keeps the keys while the screen is open. A focus nobody holds (none, the
/// window, a despawned entity) comes back to the screen, so no key goes on to
/// the window while the screen reads it. Another entity holding it is a layer
/// over the screen, and the keys are that layer's. Decided before Bevy
/// dispatches them, so a layer that closes on one of them and hands the focus
/// back does not leave that key to the screen too.
fn hold_keys<A: Send + Sync + 'static>(
    screen: Option<ResMut<Screen<A>>>,
    focus: Option<ResMut<InputFocus>>,
    windows: Query<(), With<Window>>,
    entities: &Entities,
) {
    let (Some(mut screen), Some(mut focus)) = (screen, focus) else {
        return;
    };
    // Snapshot before dispatch. TextInput clears focus on Escape, but that
    // press still belongs to the field when run_screen reads the raw keys.
    let layer_over = focus.get().is_some_and(|holder| {
        holder != screen.root && entities.contains_spawned(holder) && !windows.contains(holder)
    });
    screen.has_keys = !layer_over;
    if !layer_over && focus.get() != Some(screen.root) {
        focus.set(screen.root, FocusCause::Navigated);
    }
}

/// Feeds the menu the screen's keys, read raw, and the clicks, and carries out
/// what it asks for.
fn run_screen<A: Copy + Eq + Send + Sync + 'static>(
    screen: Option<ResMut<Screen<A>>>,
    keys: Res<ButtonInput<KeyCode>>,
    mouse: Res<ButtonInput<MouseButton>>,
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
    // Taken first: pointer inputs are only for this frame.
    let pointer = std::mem::take(&mut screen.pointer);
    if std::mem::take(&mut screen.just_opened) {
        return;
    }
    // While a capture waits, every press is the capture's, Esc included.
    if let Some(capture) = &mut screen.capture {
        if !screen.has_keys {
            return;
        }
        let binding = match capture.read(&keys, &mouse) {
            Capture::Got(binding) => Some(binding),
            Capture::Cancelled => {
                outbox.widget_move(screen.root, MenuMove::Back);
                None
            }
            Capture::Waiting | Capture::Refused => return,
        };
        screen.capture = None;
        screen.redraw = true;
        screen.scroll.reveal_selected = true;
        let effects = screen.menu.captured(binding);
        carry_out(screen, effects, &mut outbox, &mut commands);
        return;
    }
    // Light hovered rows before applying keys and clicks. A tab or small
    // button has its own stock tick, so its moves keep the row tick silent.
    let own_tick = pointer
        .iter()
        .any(|input| matches!(input, ScreenInput::Hover(target, _) if target.has_own_tick()));
    for input in &pointer {
        let ScreenInput::Hover(target, _) = input else {
            continue;
        };
        let Some(row) = target.row() else {
            continue;
        };
        screen.focus_visible = false;
        let before = screen.menu.focus();
        screen.menu.input(MenuInput::Select(row));
        let after = screen.menu.focus();
        if !own_tick {
            outbox.hover_moved(before, after);
        }
        screen.redraw |= before != after;
    }
    let typed = if screen.has_keys {
        key_inputs(&keys)
    } else {
        Vec::new()
    };
    screen.scroll.reveal_selected |= !typed.is_empty();
    // Emit pointer cues in observer order, with keyboard actions before the
    // clicks as usual. The hover pass above already accepted the entries.
    let first_click = pointer
        .iter()
        .position(|input| matches!(input, ScreenInput::Click(..)))
        .unwrap_or(pointer.len());
    let (leading_hovers, rest) = pointer.split_at(first_click);
    let inputs = leading_hovers
        .iter()
        .copied()
        .chain(typed.into_iter().map(ScreenInput::Key))
        .chain(rest.iter().copied());
    let mut go_on = true;
    for input in inputs {
        let (first, next, live, cue) = match input {
            ScreenInput::Hover(_, entry) => {
                if let Some(widget) = entry {
                    outbox.widget_move(widget, MenuMove::Hover);
                }
                continue;
            }
            ScreenInput::Click(target, live) => {
                let (first, next) = target.inputs();
                // A grey row accepts nothing, so it has nothing to confirm.
                let grey = target.row().is_some_and(|row| screen.menu.blocked_at(row));
                let cue = (live && !grey).then_some(MenuMove::Confirm);
                (first, next, live, cue)
            }
            ScreenInput::Key(input) => {
                let cue = match input {
                    MenuInput::Enter => Some(MenuMove::Confirm),
                    MenuInput::Back => Some(MenuMove::Back),
                    _ => None,
                };
                (input, None, true, cue)
            }
        };
        if !go_on {
            continue;
        }
        let mut accepted = false;
        screen.focus_visible = matches!(input, ScreenInput::Key(_));
        for input in [Some(first), next].into_iter().flatten() {
            screen.redraw = true;
            screen.scroll.reveal_selected |= matches!(input, MenuInput::Tab(_) | MenuInput::Row(_));
            let before = screen.menu.focus();
            let (effects, changed) = if cue == Some(MenuMove::Confirm) {
                screen.menu.activate(input)
            } else {
                (screen.menu.input(input), false)
            };
            let after = screen.menu.focus();
            accepted |= changed || before != after || !effects.is_empty();
            outbox.focus_moved(before, after, live.then_some(screen.root));
            go_on = carry_out(screen, effects, &mut outbox, &mut commands);
            if !go_on {
                break;
            }
        }
        if accepted && let Some(kind) = cue {
            outbox.widget_move(screen.root, kind);
        }
    }
    // A capture reads from the frame it begins; that first read only waits.
    if go_on && let Some(capture) = &mut screen.capture {
        capture.read(&keys, &mouse);
    }
}

/// The screen's own keys. They are never actions.
fn key_inputs(keys: &ButtonInput<KeyCode>) -> Vec<MenuInput> {
    menu_keys(keys)
        .into_iter()
        .map(|key| match key {
            MenuKey::Up => MenuInput::Up,
            MenuKey::Down => MenuInput::Down,
            MenuKey::Left => MenuInput::Left,
            MenuKey::Right => MenuInput::Right,
            MenuKey::Next => MenuInput::NextTab,
            MenuKey::Previous => MenuInput::PrevTab,
            MenuKey::Confirm => MenuInput::Enter,
            MenuKey::Back => MenuInput::Back,
            MenuKey::Delete => MenuInput::Delete,
        })
        .collect()
}

impl Target {
    /// The row a button belongs to; a tab belongs to none.
    pub(super) fn row(self) -> Option<usize> {
        match self {
            Target::Tab(_) => None,
            Target::Row(row) | Target::Step { row, .. } | Target::Reset(row) => Some(row),
        }
    }

    /// Whether the button ticks by itself, as a [`Hoverable`].
    fn has_own_tick(self) -> bool {
        !matches!(self, Target::Row(_))
    }

    /// Which item of the screen a button is, for the hover: a different number
    /// for each. The tabs take the first slots, the rows' buttons follow.
    /// A cursor row uses its slot to track entry without changing its lit look.
    fn slot(self, tab_count: usize) -> u32 {
        let tabs = tab_count as u32;
        match self {
            Target::Tab(one) => tab_index(one) as u32,
            Target::Step { row, forward } => tabs + row as u32 * 4 + u32::from(forward),
            Target::Reset(row) => tabs + row as u32 * 4 + 2,
            Target::Row(row) => tabs + row as u32 * 4 + 3,
        }
    }

    fn inputs(self) -> (MenuInput, Option<MenuInput>) {
        match self {
            Target::Tab(tab) => (MenuInput::Tab(tab), None),
            Target::Row(row) => (MenuInput::Row(row), None),
            Target::Step { row, forward } => {
                let step = if forward {
                    MenuInput::Right
                } else {
                    MenuInput::Left
                };
                (MenuInput::Select(row), Some(step))
            }
            Target::Reset(row) => (MenuInput::Select(row), Some(MenuInput::Delete)),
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

/// What closing the screen reads about an entity: whether it is still in the
/// world, whether it is the window, and whether it is under the screen's root.
/// All of it past the default filters: a game disables an entity instead of
/// despawning it, and a disabled entity is still in the world, holding what it
/// holds.
#[derive(SystemParam)]
struct Presence<'w, 's> {
    windows: Query<'w, 's, (), (With<Window>, Allow<Disabled>)>,
    parents: Query<'w, 's, &'static ChildOf, Allow<Disabled>>,
    entities: &'w Entities,
}

impl Presence<'_, '_> {
    /// Whether the entity is still in the world.
    fn lives(&self, entity: Entity) -> bool {
        self.entities.contains_spawned(entity)
    }

    fn is_window(&self, entity: Entity) -> bool {
        self.windows.contains(entity)
    }

    /// Whether `entity` is `root` or a node under it.
    fn is_under(&self, root: Entity, entity: Entity) -> bool {
        entity == root
            || self
                .parents
                .iter_ancestors::<ChildOf>(entity)
                .any(|it| it == root)
    }
}

/// Closes the screen when its root goes, whoever despawns it, and gives the
/// focus back to who had it, if that is still there.
fn close_screen<A: Send + Sync + 'static>(
    gone: On<Remove<SettingsScreen>>,
    screens: Query<&SettingsScreen>,
    presence: Presence,
    focus: Option<ResMut<InputFocus>>,
    mut closed: MessageWriter<SettingsClosed>,
    mut commands: Commands,
) {
    commands.remove_resource::<Screen<A>>();
    commands.remove_resource::<SettingsOpen>();
    closed.write(SettingsClosed);
    let (Some(mut focus), Ok(screen)) = (focus, screens.get(gone.entity)) else {
        return;
    };
    // A dialog opened above the screen, or anything else live that took the
    // focus meanwhile, keeps it: the screen gives back only its own.
    if let Some(holder) = focus.get()
        && !takes_focus_with_it(gone.entity, holder, &presence)
    {
        return;
    }
    match screen.previous_focus.filter(|&it| presence.lives(it)) {
        Some(previous) => focus.set(previous, FocusCause::Navigated),
        None => focus.clear(),
    }
}

/// Whether the focus goes with the screen as it closes: it is on the screen or a
/// node under it, or on nobody (the window, an entity that is gone). Another
/// live entity holds a layer's focus, which the screen leaving must not take.
fn takes_focus_with_it(root: Entity, holder: Entity, presence: &Presence) -> bool {
    if !presence.lives(holder) {
        // Gone: nobody holds the focus anymore.
        return true;
    }
    if presence.is_window(holder) {
        // The window: the focus nobody took.
        return true;
    }
    // The screen itself, or a node inside it. Any other live entity is above
    // the screen, and keeps what it took.
    presence.is_under(root, holder)
}

/// Updates the line under the rows each frame, and draws the tabs and rows
/// again when the menu changed.
#[expect(
    clippy::too_many_arguments,
    reason = "Bevy injects the screen state and UI queries"
)]
fn draw_screen<A: Copy + Eq + Send + Sync + 'static>(
    screen: Option<ResMut<Screen<A>>>,
    style: Res<ScreenStyle>,
    pending: Option<Res<PendingDisplay>>,
    mut texts: Query<(&mut Text, &mut TextFont, &mut TextColor)>,
    mut nodes: Query<&mut Node>,
    scrolls: Query<&ScrollPosition>,
    children: Query<&Children>,
    mut commands: Commands,
) {
    let Some(mut screen) = screen else {
        return;
    };
    // While a key is awaited the buttons are not hovered, and tick nothing.
    let hover = Hovering {
        tab_count: Tab::ALL.len() + screen.areas.len(),
        root: screen.root,
        live: screen.capture.is_none(),
        tab: screen.menu.tab(),
        confirming: screen.confirming,
    };
    if let Some(note) = changed_note(&screen, &style, pending.as_deref(), style.is_changed()) {
        if let Ok((mut text, mut font, mut color)) = texts.get_mut(screen.note) {
            font.set_if_neq(text_font(&style, None));
            color.set_if_neq(TextColor(style.text));
            draw_note(&mut commands, screen.note, &mut text, &note, &style);
        }
        screen.drawn_note = Some(note);
    }
    let scrollable = screen.menu.scrolls_rows() && !screen.confirming;
    let clearance_changed = style.is_changed()
        && scrollable
        && scroll_clearance(&screen.drawn_style) != scroll_clearance(&style);
    let style_changed =
        style.is_changed() && (!screen.drawn_style.same_tree(&style) || clearance_changed);
    if style.is_changed() {
        screen.drawn_style.clone_from(&style);
    }
    if !std::mem::take(&mut screen.redraw) && !style_changed {
        return;
    }
    let menu = &screen.menu;
    let tab = menu.tab();
    let drawn = DrawnRows {
        tab,
        revision: menu.row_revision(),
        live: hover.live,
        confirming: hover.confirming,
    };
    if style.separates_surfaces() && !style_changed && screen.drawn_rows == Some(drawn) {
        return;
    }
    let rows = menu.rows();
    // Let the list shrink to the available height while the tabs, note and
    // closing buttons keep their natural sizes.
    if let Ok(mut panel) = nodes.get_mut(screen.panel) {
        if style_changed {
            panel.width = px(style.panel_width);
            panel.padding = UiRect::all(px(style.font_size));
            panel.row_gap = px(style.font_size);
            panel.border = UiRect::all(px(style.panel_border_width));
            commands.entity(screen.panel).insert((
                BackgroundColor(style.panel),
                BorderColor::all(style.panel_border),
            ));
        }
        panel.max_height = if scrollable { percent(100) } else { Val::Auto };
    }
    if let Ok(mut body) = nodes.get_mut(screen.body) {
        body.min_height = if scrollable { px(0) } else { Val::Auto };
    }
    if let Ok(mut note) = nodes.get_mut(screen.note) {
        note.flex_shrink = if scrollable { 0.0 } else { 1.0 };
    }
    let previous_viewport = screen.viewport.filter(|&(previous, _)| previous == tab);
    let offset = previous_viewport
        .and_then(|(_, viewport)| scrolls.get(viewport).ok())
        .cloned()
        .unwrap_or_default();
    let mut viewport = None;
    // Only the tab strip and menu rows belong to the redraw.
    if let Ok(children) = children.get(screen.body) {
        for child in children.iter() {
            if !screen.areas.iter().any(|area| area.entity == child) {
                commands.entity(child).despawn();
            }
        }
    }
    for (index, area) in screen.areas.iter().enumerate() {
        if let Ok(mut node) = nodes.get_mut(area.entity) {
            node.display = if tab == Tab::Custom(index) && !hover.confirming {
                Display::Flex
            } else {
                Display::None
            };
        }
    }
    let strip = spawn_tabs(
        &mut commands,
        &menu.tabs(),
        &screen.areas,
        &style,
        hover,
        scrollable,
    );
    commands
        .entity(screen.body)
        .insert_child(0, strip)
        .with_children(|body| {
            let selected = menu.selected();
            if scrollable {
                let list = spawn_scrollable_rows::<A>(body, rows, selected, &style, hover, offset);
                viewport = Some((tab, list));
            } else {
                for (index, row) in rows.into_iter().enumerate() {
                    spawn_row(body, index, row, index == selected, &style, hover);
                }
            }
        });
    if previous_viewport.is_none() {
        screen.scroll.rest_at(0.0);
    }
    screen.scroll.reveal_selected |= viewport.is_some()
        && (previous_viewport.is_none() || (clearance_changed && !style.whole_rows));
    screen.viewport = viewport;
    screen.drawn_rows = Some(drawn);
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct DrawnRows {
    tab: Tab,
    revision: usize,
    live: bool,
    confirming: bool,
}

#[derive(PartialEq, Eq)]
enum Note {
    Plain(String),
    Countdown(u32),
}

/// The capture prompt, the confirm countdown, or what the last input has to say.
fn changed_note<A: Copy + Eq + Send + Sync + 'static>(
    screen: &Screen<A>,
    style: &ScreenStyle,
    pending: Option<&PendingDisplay>,
    style_changed: bool,
) -> Option<Note> {
    let previous = screen.drawn_note.as_ref().filter(|_| !style_changed);
    if screen.capture.is_none()
        && let Some(pending) = pending
    {
        let seconds = pending.seconds_left();
        return (previous != Some(&Note::Countdown(seconds))).then_some(Note::Countdown(seconds));
    }
    let words = if screen.capture.is_some() {
        &style.texts.press_a_key
    } else {
        screen.menu.note().unwrap_or_default()
    };
    if matches!(previous, Some(Note::Plain(old)) if old == words) {
        return None;
    }
    #[cfg(test)]
    screen
        .note_builds
        .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    Some(Note::Plain(words.to_owned()))
}

fn draw_note(
    commands: &mut Commands,
    entity: Entity,
    text: &mut Text,
    note: &Note,
    style: &ScreenStyle,
) {
    let mut entity = commands.entity(entity);
    entity.despawn_children();
    match note {
        Note::Plain(words) => text.0.clone_from(words),
        Note::Countdown(seconds) if style.mono_font.is_none() => {
            text.0 = style.texts.confirm.replace("{n}", &seconds.to_string());
        }
        Note::Countdown(seconds) => {
            let mut pieces = style.texts.confirm.split("{n}");
            text.0 = pieces.next().unwrap_or_default().to_owned();
            let seconds = seconds.to_string();
            let body = text_font(style, None);
            let mono = text_font(style, style.mono_font.as_ref());
            entity.with_children(|note| {
                for piece in pieces {
                    note.spawn((
                        TextSpan::new(seconds.clone()),
                        mono.clone(),
                        TextColor(style.text),
                        Pickable::IGNORE,
                    ));
                    if !piece.is_empty() {
                        note.spawn((
                            TextSpan::new(piece),
                            body.clone(),
                            TextColor(style.text),
                            Pickable::IGNORE,
                        ));
                    }
                }
            });
        }
    }
}

/// A full-screen root with the panel in its middle; returns the root, panel,
/// body and note line.
fn spawn_panel(
    commands: &mut Commands,
    screen: SettingsScreen,
    style: &ScreenStyle,
) -> (Entity, Entity, Entity, Entity) {
    let mut panel_entity = Entity::PLACEHOLDER;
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
        border: UiRect::all(px(style.panel_border_width)),
        ..default()
    };
    let column = Node {
        flex_direction: FlexDirection::Column,
        row_gap: px(style.row_gap),
        ..default()
    };
    // Both block, so a click between the rows does not reach what is behind:
    // `Pickable` for picking (also when it requires markers), `FocusPolicy` for
    // a game's UI still on Bevy's deprecated `Interaction`, the only thing that
    // reads it.
    let blocks = (Pickable::default(), FocusPolicy::Block);
    // A press inside asks for the focus: the `TabIndex` takes it, or Bevy would
    // clear it. Negative, so Tab navigation passes the screen by.
    let mut root = commands.spawn((screen, root, blocks, TabIndex(-1), GlobalZIndex(SCREEN_Z)));
    // Its keys stop here: they do not bubble on to the window, where a game's
    // and Bevy's Tab observers wait.
    root.observe(|mut key: On<FocusedInput<KeyboardInput>>| key.propagate(false));
    stop_pointer_events(&mut root);
    let root = root
        .with_children(|root| {
            panel_entity = root
                .spawn((
                    panel,
                    blocks,
                    BackgroundColor(style.panel),
                    BorderColor::all(style.panel_border),
                ))
                .with_children(|panel| {
                    body = panel.spawn(column).id();
                    note = panel.spawn(label("", style.text, style, None)).id();
                })
                .id();
        })
        .id();
    (root, panel_entity, body, note)
}

/// Stops the pointer events of everything inside `root`, after whatever is
/// under the pointer has had them: a game watching the window for clicks, drags
/// or scrolls must not act on one made inside a covering layer. Hovering stays:
/// a game may still read where the pointer is.
pub(super) fn stop_pointer_events(root: &mut EntityCommands) {
    root.observe(|mut press: On<PointerPress>| press.propagate(false))
        .observe(|mut release: On<PointerRelease>| release.propagate(false))
        .observe(|mut click: On<PointerClick>| click.propagate(false))
        .observe(|mut start: On<PointerDragStart>| start.propagate(false))
        .observe(|mut drag: On<PointerDrag>| drag.propagate(false))
        .observe(|mut end: On<PointerDragEnd>| end.propagate(false))
        .observe(|mut scroll: On<PointerScroll>| scroll.propagate(false));
}

/// What the small buttons need of the hover when they are drawn: whose they
/// are, and whether they are live (not while a key is awaited). The painting is
/// `light_hover`'s, when hover or the targets change.
#[derive(Clone, Copy)]
struct Hovering {
    tab_count: usize,
    root: Entity,
    live: bool,
    tab: Tab,
    confirming: bool,
}

fn tab_index(tab: Tab) -> usize {
    match tab {
        Tab::Custom(index) => Tab::ALL.len() + index,
        _ => Tab::ALL
            .iter()
            .position(|&built_in| built_in == tab)
            .expect("built-in tab"),
    }
}

impl Hovering {
    fn item(self, target: Target) -> Hoverable {
        Hoverable {
            live: self.live,
            ..Hoverable::new(self.root, target.slot(self.tab_count))
        }
    }
}

/// A small button's text: the selected colour while lit, else its own.
fn small_color(lit: bool, plain: Color, style: &ScreenStyle) -> Color {
    if lit { style.selected } else { plain }
}

/// Lights the tabs and small buttons under the pointer, and puts the others
/// back; the rows are lit by the selection. Runs after the draw in the same
/// frame, so a button drawn again under the pointer is never seen dim.
fn light_hover<A: Copy + Eq + Send + Sync + 'static>(
    screen: Option<Res<Screen<A>>>,
    (hover, style): (Res<HoverItem>, Res<ScreenStyle>),
    buttons: Query<(Entity, &Target, &Hoverable, Has<ActionLook>)>,
    new_buttons: Query<(), (With<Target>, Changed<Hoverable>)>,
    children: Query<&Children>,
    visuals: Query<(), With<LiftVisual>>,
    mut labels: Query<&mut TextColor>,
) {
    let Some(screen) = screen else {
        return;
    };
    if !hover.is_changed() && !style.is_changed() && new_buttons.is_empty() {
        return;
    }
    for (entity, &target, item, action) in &buttons {
        let wanted = match target {
            Target::Tab(tab) if tab == screen.menu.tab() => style
                .selection
                .as_ref()
                .map_or(style.selected, |look| look.text),
            _ if action && style.button_hover.is_some() => style.text,
            _ => small_color(hover.is_over(*item), style.dim, &style),
        };
        let face = surface(entity, &children, &visuals);
        if let Ok(parts) = children.get(face) {
            for &child in parts {
                if let Ok(mut color) = labels.get_mut(child) {
                    color.set_if_neq(TextColor(wanted));
                }
            }
        }
    }
}

#[derive(Component)]
struct RowInk;

fn row_colors(primary: bool, selected: bool, style: &ScreenStyle) -> (Color, Color) {
    if selected && let Some(look) = &style.selection {
        (look.text, look.background)
    } else if let Some(fill) = style.button_background.filter(|_| primary) {
        (style.on_accent, fill)
    } else if selected && style.focus_outline.is_none() {
        (style.selected, style.selected.with_alpha(BAND_ALPHA))
    } else {
        (style.text, Color::NONE)
    }
}

#[derive(Component, Clone, Copy, PartialEq, Eq)]
enum ActionLook {
    Primary,
    Secondary,
}

impl ActionLook {
    fn pressed_look(self, style: &ScreenStyle) -> &Raised {
        match self {
            Self::Primary => style
                .button_primary_pressed
                .as_ref()
                .unwrap_or(&style.button_pressed),
            Self::Secondary => &style.button_pressed,
        }
    }
}

#[derive(bevy::ecs::query::QueryData)]
#[query_data(mutable)]
struct ScreenWidget {
    entity: Entity,
    target: &'static Target,
    action: Option<&'static ActionLook>,
    cursor: Option<&'static CursorHover>,
    item: Option<&'static Hoverable>,
    pressed: Has<Pressed>,
    disabled: Has<InteractionDisabled>,
    grey: Has<GreyRow>,
    painted: Option<&'static mut PaintedWidget>,
}

impl ScreenWidgetItem<'_, '_> {
    fn state(&self, selection: PaintSelection, hover: &HoverItem) -> PaintState {
        let item = self
            .item
            .copied()
            .or_else(|| self.cursor.map(|cursor| cursor.0));
        let live = selection.live
            && !self.disabled
            && item.is_some_and(|item| item.live && item.owner == selection.root);
        let selected_row = *self.target == Target::Row(selection.selected);
        let selected = selected_row || *self.target == Target::Tab(selection.tab);
        PaintState {
            live,
            selected,
            focused: live && selection.focused && selected_row,
            hovered: live && item.is_some_and(|item| hover.is_over_widget(item)),
            pressed: live && self.pressed,
        }
    }
}

#[derive(Component, Default, PartialEq, Eq)]
struct PaintedWidget(Option<PaintState>);

#[derive(Clone, Copy, PartialEq, Eq)]
struct PaintState {
    live: bool,
    selected: bool,
    focused: bool,
    hovered: bool,
    pressed: bool,
}

#[derive(SystemParam)]
struct ScreenLooks<'w, 's> {
    dirty: Query<'w, 's, (), (With<PaintedWidget>, PaintChanges)>,
    raised: Query<'w, 's, RaisedNode>,
    outlines: Query<'w, 's, (Option<&'static Outline>, Option<&'static OutlineBase>)>,
    visuals: Query<'w, 's, (), With<LiftVisual>>,
    transforms: Query<'w, 's, (&'static mut UiTransform, Option<&'static Tween>), With<LiftVisual>>,
    bands: Query<'w, 's, &'static mut BackgroundColor>,
    inks: Query<'w, 's, &'static mut TextColor, With<RowInk>>,
    children: Query<'w, 's, &'static Children>,
}

type PaintChanges = Or<(
    // A widget is born with its target. Reading Added<PaintedWidget>
    // here would conflict with the painter's mutable widget query.
    Added<Target>,
    Changed<Pressed>,
    Changed<InteractionDisabled>,
    Changed<Hoverable>,
    Changed<CursorHover>,
)>;

#[derive(Clone, Copy, PartialEq, Eq)]
struct PaintSelection {
    root: Entity,
    tab: Tab,
    selected: usize,
    focused: bool,
    live: bool,
}

fn apply_pressed_look<A: Copy + Eq + Send + Sync + 'static>(
    screen: Option<Res<Screen<A>>>,
    (style, hover): (Res<ScreenStyle>, Res<HoverItem>),
    mut widgets: Query<ScreenWidget>,
    (mut releases, mut enabled): (
        RemovedComponents<Pressed>,
        RemovedComponents<InteractionDisabled>,
    ),
    mut looks: ScreenLooks,
    clock: MotionClock,
    (mut previous, mut commands): (Local<Option<PaintSelection>>, Commands),
) {
    let Some(screen) = screen else { return };
    if (style.is_changed() || previous.is_none_or(|prev| prev.root != screen.root))
        && let Ok(mut panel) = looks.raised.get_mut(screen.panel)
    {
        panel.paint(&mut commands, &style.raised);
    }
    let selection = PaintSelection {
        root: screen.root,
        tab: screen.menu.tab(),
        selected: screen.menu.selected(),
        focused: screen.focus_visible,
        live: screen.has_keys && screen.capture.is_none(),
    };
    let selection_changed = previous.replace(selection) != Some(selection);
    let opted_in = style.paints_widgets();
    if !opted_in && !style.is_changed() {
        return;
    }
    let removed = releases.read().count() + enabled.read().count();
    let preference_changed = style.motion.moves_widgets() && clock.preference_changed();
    if !style.is_changed()
        && !hover.is_changed()
        && !selection_changed
        && !preference_changed
        && removed == 0
        && looks.dirty.is_empty()
    {
        return;
    }
    for widget in &mut widgets {
        if widget.grey {
            let selected = widget.state(selection, &hover).selected;
            looks.paint_grey_cursor(&mut commands, widget.entity, selected, &style);
            continue;
        }
        let row = matches!(widget.target, Target::Row(_));
        if widget.painted.is_none() && (!opted_in || !row) {
            continue;
        }
        let entity = widget.entity;
        let state = widget.state(selection, &hover);
        if !state.live && widget.pressed {
            commands.entity(entity).remove::<(Pressed, HeldBy)>();
        }
        let old = widget.painted.as_deref().and_then(|painted| painted.0);
        if old == Some(state) && !preference_changed && !style.is_changed() {
            continue;
        }
        if !opted_in {
            commands.entity(entity).remove::<PaintedWidget>();
        } else if let Some(mut painted) = widget.painted {
            painted.set_if_neq(PaintedWidget(Some(state)));
        } else {
            commands.entity(entity).insert(PaintedWidget(Some(state)));
        }

        let face = surface(entity, &looks.children, &looks.visuals);
        let primary = widget.action == Some(&ActionLook::Primary);
        let selected = style.selection.as_ref().filter(|_| state.selected);
        if row && (style.is_changed() || old.is_none_or(|old| old.selected != state.selected)) {
            looks.paint_row(entity, face, row_colors(primary, state.selected, &style));
        } else if matches!(widget.target, Target::Tab(_))
            && let Some(selected) = selected
        {
            looks.paint_band(face, selected.background);
        }
        if let Ok((outline, base)) = looks.outlines.get(face) {
            let next = state.outline(widget.action, &style);
            paint_outline(commands.entity(face), outline, base, next.as_ref());
        }
        looks.move_widget(&mut commands, &clock, (entity, face), state, &style);
        if let Ok(mut node) = looks.raised.get_mut(face) {
            let material = selected
                .map(|look| &look.raised)
                .or_else(|| widget.action.map(|action| state.material(*action, &style)));
            node.paint(&mut commands, material.unwrap_or(&Raised::default()));
        }
    }
}

impl ScreenLooks<'_, '_> {
    fn move_widget(
        &mut self,
        commands: &mut Commands,
        clock: &MotionClock,
        (entity, face): (Entity, Entity),
        state: PaintState,
        style: &ScreenStyle,
    ) {
        if style.motion.moves_widgets() {
            let row_ink = self
                .children
                .iter_descendants(entity)
                .filter(|&child| self.inks.contains(child));
            let target = state.offset(style);
            for visual in std::iter::once(face).chain(row_ink) {
                if let Ok((transform, tween)) = self.transforms.get_mut(visual) {
                    clock.offset(
                        commands.entity(visual),
                        transform,
                        tween,
                        style.motion,
                        target,
                        state.live,
                    );
                }
            }
        }
    }

    /// All a grey row wears of the selection: no fill, material or lift.
    /// The outline is meant for a pointer's selection too, not the keys' alone.
    fn paint_grey_cursor(
        &self,
        commands: &mut Commands,
        row: Entity,
        selected: bool,
        style: &ScreenStyle,
    ) {
        if let Ok((outline, base)) = self.outlines.get(row) {
            let next = selected.then(|| grey_cursor(style));
            paint_outline(commands.entity(row), outline, base, next.as_ref());
        }
    }

    fn paint_band(&mut self, face: Entity, band: Color) {
        if let Ok(mut background) = self.bands.get_mut(face) {
            background.set_if_neq(BackgroundColor(band));
        }
    }

    fn paint_row(&mut self, entity: Entity, face: Entity, (ink, band): (Color, Color)) {
        self.paint_band(face, band);
        for child in self.children.iter_descendants(entity) {
            if let Ok(mut color) = self.inks.get_mut(child) {
                color.set_if_neq(TextColor(ink));
            }
        }
    }
}

impl PaintState {
    fn outline(self, action: Option<&ActionLook>, style: &ScreenStyle) -> Option<Outline> {
        if let Some(focus) = style.focus_outline {
            return self.focused.then_some(focus);
        }
        (self.selected && action == Some(&ActionLook::Primary) && style.button_background.is_some())
            .then(|| Outline::new(px(1), px(1), style.selected))
    }

    fn offset(self, style: &ScreenStyle) -> f32 {
        if self.pressed {
            style.motion.press_px
        } else if self.hovered || (self.focused && style.focus_outline.is_some()) {
            -style.motion.lift_px
        } else {
            0.0
        }
    }

    fn material(self, action: ActionLook, style: &ScreenStyle) -> &Raised {
        let (idle, over) = match action {
            ActionLook::Primary => (&style.button_primary, &style.button_primary_hover),
            ActionLook::Secondary => (&style.button, &style.button_hover),
        };
        let held = action.pressed_look(style);
        if self.pressed && held != &Raised::default() {
            held
        } else if self.hovered {
            over.as_ref().unwrap_or(idle)
        } else {
            idle
        }
    }
}

fn spawn_game_tab_areas(commands: &mut Commands, body: Entity, tabs: &GameTabs) -> Vec<TabArea> {
    tabs.0
        .iter()
        .map(|tab| {
            let area = GameTabArea {
                key: tab.key.clone(),
            };
            let column = Node {
                display: Display::None,
                flex_direction: FlexDirection::Column,
                ..default()
            };
            TabArea {
                entity: commands.spawn((area, column, ChildOf(body))).id(),
                label: tab.label.clone(),
            }
        })
        .collect()
}

fn spawn_tabs(
    commands: &mut Commands,
    tabs: &[Tab],
    areas: &[TabArea],
    style: &ScreenStyle,
    hover: Hovering,
    fixed: bool,
) -> Entity {
    let shown = hover.tab;
    let line = Node {
        flex_shrink: if fixed { 0.0 } else { 1.0 },
        column_gap: px(style.font_size),
        margin: UiRect::bottom(px(style.row_gap)),
        ..default()
    };
    let mut strip = commands.spawn(line);
    strip.with_children(|line| {
        for &tab in tabs {
            let target = Target::Tab(tab);
            let selected = style.selection.as_ref().filter(|_| tab == shown);
            let (color, underline) = if tab == shown {
                (
                    selected.map_or(style.selected, |look| look.text),
                    style.selected,
                )
            } else {
                (style.dim, Color::NONE)
            };
            let themed = style.styles_tabs();
            let item = Hoverable {
                live: hover.live && tab != shown && (!themed || !hover.confirming),
                ..hover.item(target)
            };
            // Reserve the same space on both tabs so switching moves nothing.
            let mut tab_border = if themed {
                style.button_node.border
            } else {
                UiRect::bottom(px(TAB_UNDERLINE))
            };
            if matches!(tab_border.bottom, Val::Px(px) if px < TAB_UNDERLINE)
                || tab_border.bottom == Val::ZERO
            {
                tab_border.bottom = px(TAB_UNDERLINE);
            }
            let button = Node {
                padding: style.tab_padding,
                border: tab_border,
                ..default()
            };
            let border = BorderColor {
                bottom: underline,
                ..BorderColor::DEFAULT
            };
            let label = label(
                style.texts.tab(tab, areas),
                color,
                style,
                style.heading_font.as_ref(),
            );
            let mut hit = line.spawn((target, item));
            let secondary = tab != shown && themed;
            if secondary {
                hit.insert(ActionLook::Secondary);
            }
            if selected.is_some() || secondary {
                hit.insert(PaintedWidget::default());
            }
            if style.separates_surfaces() && (selected.is_some() || secondary) {
                let background = selected.map_or(Color::NONE, |look| look.background);
                lift_content(
                    &mut hit,
                    button,
                    (border, BackgroundColor(background)),
                    |face| {
                        face.spawn((label, Pickable::IGNORE));
                    },
                );
            } else {
                hit.insert((button, border)).with_child(label);
            }
        }
    });
    strip.id()
}

/// List rows scroll at their natural height. Apply and Back stay outside
/// the viewport. The same row gap inside and between these columns
/// preserves the short-list layout.
fn spawn_scrollable_rows<A: Send + Sync + 'static>(
    body: &mut ChildSpawnerCommands,
    rows: Vec<Row>,
    selected: usize,
    style: &ScreenStyle,
    hover: Hovering,
    offset: ScrollPosition,
) -> Entity {
    let clearance = scroll_clearance(style);
    let column = Node {
        flex_direction: FlexDirection::Column,
        row_gap: px(style.row_gap),
        padding: UiRect::vertical(px(clearance)),
        flex_shrink: 0.0,
        ..default()
    };
    let viewport = Node {
        flex_direction: FlexDirection::Column,
        overflow: Overflow::scroll_y(),
        min_height: px(0),
        ..default()
    };
    let list_len = rows.len() - 2;
    let mut rows = rows.into_iter().enumerate();
    let viewport = body
        .spawn((viewport, offset, Pickable::default()))
        .observe(scroll_rows::<A>)
        .with_children(|viewport| {
            viewport.spawn(column.clone()).with_children(|list| {
                for (index, row) in rows.by_ref().take(list_len) {
                    spawn_row(list, index, row, index == selected, style, hover);
                }
            });
        })
        .id();
    body.spawn(column).with_children(|footer| {
        for (index, row) in rows {
            spawn_row(footer, index, row, index == selected, style, hover);
        }
    });
    viewport
}

/// Wheel and trackpad events bubble from the row under the pointer to the
/// viewport, not from the tabs or footer. Bevy lays out the scroll in pixels.
fn scroll_rows<A: Send + Sync + 'static>(
    mut event: On<PointerScroll>,
    mut screen: ResMut<Screen<A>>,
    mut viewports: Query<(&ComputedNode, &mut ScrollPosition)>,
    conversion: Res<MouseScrollPixelsPerLine>,
) {
    let Ok((node, mut scroll)) = viewports.get_mut(event.entity) else {
        return;
    };
    event.propagate(false);
    let limit = scroll_limit(node);
    let delta = event.to_pixels(&conversion).y;
    if screen.drawn_style.whole_rows {
        screen.scroll.wheel(delta, limit);
    } else {
        scroll.y = (scroll.y.clamp(0.0, limit) - delta).clamp(0.0, limit);
    }
}

/// Space each scroll end by the greatest selected effect that can extend
/// beyond a row. Values are logical pixels, like the style tokens.
fn scroll_clearance(style: &ScreenStyle) -> f32 {
    let outline = style.focus_outline.as_ref().map_or(0.0, |outline| {
        val_px(outline.width).max(0.0) + val_px(outline.offset).max(0.0)
    });
    let shadow = style.selection.as_ref().map_or(0.0, |selection| {
        selection
            .raised
            .shadows
            .iter()
            .map(|shadow| {
                val_px(shadow.y_offset).abs()
                    // Bevy draws three blur radii on each side of the shadow.
                    + 3.0 * val_px(shadow.blur_radius).max(0.0)
                    + val_px(shadow.spread_radius).max(0.0)
            })
            .fold(0.0, f32::max)
    });
    let lift = if style.selection.is_some() && style.motion.moves_widgets() {
        style.motion.lift_px.max(0.0)
    } else {
        0.0
    };
    lift + outline.max(shadow)
}

fn val_px(value: Val) -> f32 {
    match value {
        Val::Px(value) => value,
        _ => 0.0,
    }
}

/// After layout the new selected row has its real height and position, even
/// with a custom font or a note that has changed the available viewport.
/// Bevy applies this offset at the next layout.
fn reveal_selected<A: Copy + Eq + Send + Sync + 'static>(
    screen: Option<ResMut<Screen<A>>>,
    mut viewports: Query<(
        &ComputedNode,
        &UiGlobalTransform,
        &Children,
        &mut ScrollPosition,
    )>,
    children: Query<&Children>,
    layout: Query<(&ComputedNode, &UiGlobalTransform)>,
) {
    let Some(mut screen) = screen else {
        return;
    };
    let Some((_, viewport)) = screen.viewport else {
        screen.scroll.settle();
        return;
    };
    let Ok((node, transform, column, mut scroll)) = viewports.get_mut(viewport) else {
        return;
    };
    // A resize can shrink the scroll range; do not leave a stale offset.
    let limit = scroll_limit(node);
    let clamped = scroll.y.clamp(0.0, limit);
    let column = column[0];
    let Ok(rows) = children.get(column) else {
        return;
    };
    let offset = if screen.drawn_style.whole_rows {
        let Ok(column) = layout.get(column) else {
            return;
        };
        let selected = screen.menu.selected();
        let Some(offset) = screen
            .scroll
            .offset(selected, node, column, rows, &layout, scroll.y)
        else {
            return;
        };
        offset
    } else if screen.scroll.reveal_selected
        && let Some(&entity) = rows.get(screen.menu.selected())
        && let Ok((row, row_transform)) = layout.get(entity)
    {
        let view_top = transform.translation.y - node.size().y / 2.0;
        let view_bottom = transform.translation.y + node.size().y / 2.0;
        let clearance = scroll_clearance(&screen.drawn_style) / node.inverse_scale_factor;
        // Keep the hit area visible if there is only room for part of its chrome.
        let clearance = clearance.min(((node.size().y - row.size().y) / 2.0).max(0.0));
        let row_top = row_transform.translation.y - row.size().y / 2.0 - clearance;
        let row_bottom = row_transform.translation.y + row.size().y / 2.0 + clearance;
        let delta = if row_top < view_top {
            row_top - view_top
        } else {
            (row_bottom - view_bottom).max(0.0)
        };
        ((node.scroll_position.y + delta) * node.inverse_scale_factor).clamp(0.0, limit)
    } else {
        clamped
    };
    if !screen.drawn_style.whole_rows {
        screen.scroll.rest_at(offset);
    }
    screen.scroll.settle();
    if scroll.y != offset {
        scroll.y = offset;
    }
}

pub(super) fn row_layout(style: &ScreenStyle, button: bool) -> Node {
    Node {
        justify_content: if button {
            JustifyContent::Center
        } else {
            JustifyContent::SpaceBetween
        },
        ..if button {
            style.button_node.clone()
        } else {
            Node {
                padding: style.row_padding,
                ..default()
            }
        }
    }
}

/// A row: its label, and on the right a value between arrows, or a binding
/// with its Reset. Standalone buttons are centred; headers are labels alone.
fn spawn_row(
    body: &mut ChildSpawnerCommands,
    index: usize,
    row: Row,
    selected: bool,
    style: &ScreenStyle,
    hover: Hovering,
) {
    if row.kind == RowKind::Header {
        body.spawn(label(
            row.label,
            style.dim,
            style,
            style.heading_font.as_ref(),
        ));
        return;
    }
    if row.blocked.is_some() {
        spawn_grey_row(body, index, &row, selected, style, hover);
        return;
    }
    let button = matches!(row.kind, RowKind::Button | RowKind::PrimaryButton);
    let (color, band) = row_colors(row.kind == RowKind::PrimaryButton, selected, style);
    let line = row_layout(style, button);
    let step = |right: &mut ChildSpawnerCommands, forward| {
        let target = Target::Step {
            row: index,
            forward,
        };
        spawn_click_target(right, target, arrow_text(forward), style, hover);
    };
    let mut node = body.spawn((Target::Row(index), row_item(index, hover)));
    if style.paints_widgets() {
        node.insert(PaintedWidget::default());
    } else if selected && row.kind == RowKind::PrimaryButton && style.button_background.is_some() {
        // This outline belongs to Settings even before live painting starts.
        node.insert((
            Outline::new(px(1), px(1), style.selected),
            OutlineBase::default(),
        ));
    }
    if button {
        node.insert(if row.kind == RowKind::PrimaryButton {
            ActionLook::Primary
        } else {
            ActionLook::Secondary
        });
    }
    let font = if button {
        style.button_font.as_ref()
    } else {
        None
    };
    let content = |line: &mut ChildSpawnerCommands| {
        let mut ink = line.spawn((RowInk, label(row.label, color, style, font)));
        if style.motion.moves_widgets() {
            ink.insert(Pickable::IGNORE);
            if !button {
                ink.insert(LiftVisual);
            }
        }
        match row.kind {
            RowKind::Value | RowKind::Number | RowKind::GameChoice => {
                let font = if row.kind == RowKind::Number {
                    style.mono_font.as_ref()
                } else {
                    None
                };
                let value = label(row.value, color, style, font);
                spawn_stepped_value(line, style, step, |side| {
                    let mut ink = side.spawn((RowInk, value));
                    if style.motion.moves_widgets() {
                        ink.insert(LiftVisual);
                    }
                });
            }
            RowKind::Action => {
                let binding = label(row.value, color, style, style.mono_font.as_ref());
                line.spawn(value_side(style)).with_children(|right| {
                    let mut ink = right.spawn((RowInk, binding));
                    if style.motion.moves_widgets() {
                        ink.insert(LiftVisual);
                    }
                    spawn_click_target(
                        right,
                        Target::Reset(index),
                        &style.texts.reset,
                        style,
                        hover,
                    );
                });
            }
            RowKind::Header | RowKind::Button | RowKind::PrimaryButton => {}
        }
    };
    if !style.separates_surfaces() {
        node.insert((line, BackgroundColor(band)))
            .with_children(content);
    } else if button {
        lift_content(&mut node, line, BackgroundColor(band), content);
    } else {
        // The small buttons keep their own hit nodes in the row layout.
        node.insert(line).with_children(|row| {
            row.spawn((
                LiftVisual,
                Node {
                    position_type: PositionType::Absolute,
                    left: px(0),
                    top: px(0),
                    width: percent(100),
                    height: percent(100),
                    border: if style.selection.is_some() {
                        style.button_node.border
                    } else {
                        UiRect::ZERO
                    },
                    ..default()
                },
                BackgroundColor(band),
            ));
            content(row);
        });
    }
}

/// The cursor's item for the row at `index`.
fn row_item(index: usize, hover: Hovering) -> CursorHover {
    // The row at the same index on another tab or on the confirmation page
    // is a different widget. Small buttons keep their stock slots.
    let page = if hover.confirming {
        hover.tab_count
    } else {
        tab_index(hover.tab)
    };
    CursorHover(hover.item(Target::Row(index * (hover.tab_count + 1) + page)))
}

/// The right end of a row, which holds its value or binding and their buttons.
fn value_side(style: &ScreenStyle) -> (Node, ValueSide) {
    let side = Node {
        column_gap: px(style.font_size / 2.0),
        ..default()
    };
    (side, ValueSide)
}

/// A value between its two arrows. The normal and the grey row both lay it out
/// here, so that neither their heights nor their places can drift apart.
fn spawn_stepped_value(
    line: &mut ChildSpawnerCommands,
    style: &ScreenStyle,
    arrow: impl Fn(&mut ChildSpawnerCommands, bool),
    value: impl FnOnce(&mut ChildSpawnerCommands),
) {
    line.spawn(value_side(style)).with_children(|side| {
        arrow(side, false);
        value(side);
        arrow(side, true);
    });
}

/// A row that has no effect now. The painter gives it the cursor's outline and
/// nothing else.
#[derive(Component)]
#[require(InteractionDisabled)]
struct GreyRow;

/// What shows the cursor on a grey row: the game's focus outline, else a line
/// inside the row, which a scrolling list cannot clip.
fn grey_cursor(style: &ScreenStyle) -> Outline {
    style
        .focus_outline
        .unwrap_or_else(|| Outline::new(px(1), px(-1), style.selected))
}

/// A value row that has no effect now: dim, its arrows gone but for the room
/// they take, and the reason between the label and the value. Its height and
/// the places of its label and value are those of the normal row.
fn spawn_grey_row(
    body: &mut ChildSpawnerCommands,
    index: usize,
    row: &Row,
    selected: bool,
    style: &ScreenStyle,
    hover: Hovering,
) {
    let mut node = body.spawn((
        Target::Row(index),
        row_item(index, hover),
        GreyRow,
        row_layout(style, false),
        BackgroundColor(Color::NONE),
    ));
    if selected {
        node.insert((grey_cursor(style), OutlineBase::default()));
    }
    node.with_children(|line| {
        line.spawn(label(&row.label, style.dim, style, None));
        if let Some(reason) = &row.blocked {
            spawn_reason(line, reason, style);
        }
        spawn_dead_value(line, index, &row.value, style, hover);
    });
}

/// The reason, in the room the row leaves free: cut off rather than wrapped, so
/// it never makes the row taller or moves the value.
fn spawn_reason(line: &mut ChildSpawnerCommands, reason: &str, style: &ScreenStyle) {
    let room = Node {
        flex_basis: px(0),
        flex_grow: 1.0,
        min_width: px(0),
        overflow: Overflow::clip_x(),
        align_self: AlignSelf::Center,
        ..default()
    };
    let apart = Node {
        margin: UiRect::horizontal(px(style.font_size / 2.0)),
        ..default()
    };
    let (text, font, color) = label(reason, style.dim, style, None);
    let font = font.with_font_size(style.font_size * REASON_SCALE);
    line.spawn(room).with_children(|room| {
        room.spawn((text, font, color, TextLayout::no_wrap(), apart));
    });
}

/// The value between the room of its arrows, which are not drawn or picked.
fn spawn_dead_value(
    line: &mut ChildSpawnerCommands,
    index: usize,
    value: &str,
    style: &ScreenStyle,
    hover: Hovering,
) {
    let hover = Hovering {
        live: false,
        ..hover
    };
    let gone = |side: &mut ChildSpawnerCommands, forward| {
        let target = Target::Step {
            row: index,
            forward,
        };
        spawn_click_target(side, target, arrow_text(forward), style, hover)
            .insert((Visibility::Hidden, InteractionDisabled));
    };
    spawn_stepped_value(line, style, gone, |side| {
        side.spawn(label(value, style.dim, style, None));
    });
}

fn arrow_text(forward: bool) -> &'static str {
    if forward { ">" } else { "<" }
}

/// A small button beside a value.
fn spawn_click_target<'a>(
    line: &'a mut ChildSpawnerCommands,
    target: Target,
    text: &str,
    style: &ScreenStyle,
    hover: Hovering,
) -> EntityCommands<'a> {
    let mut button = line.spawn((target, hover.item(target), ActionLook::Secondary));
    if style.secondary_chrome() || style.motion.moves_widgets() {
        button.insert(PaintedWidget::default());
    }
    let layout = Node {
        padding: match target {
            Target::Step { .. } => style.arrow_padding,
            Target::Reset(_) => style.reset_padding,
            _ => UiRect::ZERO,
        },
        border: if style.secondary_chrome() {
            style.button_node.border
        } else {
            UiRect::ZERO
        },
        ..default()
    };
    let label = label(text, style.dim, style, style.button_font.as_ref());
    if style.motion.moves_widgets() {
        lift_content(&mut button, layout, (), |face| {
            face.spawn((label, Pickable::IGNORE));
        });
    } else {
        if layout.padding != UiRect::ZERO || style.secondary_chrome() {
            button.insert(layout);
        }
        button.with_child(label);
    }
    button
}

pub(super) fn label(
    text: impl Into<String>,
    color: Color,
    style: &ScreenStyle,
    role_font: Option<&Handle<Font>>,
) -> (Text, TextFont, TextColor) {
    (
        Text::new(text),
        text_font(style, role_font),
        TextColor(color),
    )
}

pub(super) fn text_font(style: &ScreenStyle, role_font: Option<&Handle<Font>>) -> TextFont {
    let mut font = TextFont::from_font_size(style.font_size);
    if let Some(handle) = role_font.or(style.font.as_ref()) {
        font = font.with_font(handle.clone());
    }
    font
}

#[cfg(test)]
pub(super) mod tests {
    mod conditions;
    mod pause_menu;
    mod tooltip;

    use std::time::Duration;

    use bevy::app::Plugins;
    use bevy::camera::{
        CameraPlugin, ComputedCameraValues, NormalizedRenderTarget, RenderTargetInfo,
    };
    use bevy::ecs::entity_disabling::Disabled;
    use bevy::image::{ImagePlugin, TextureAtlasPlugin};
    use bevy::input::keyboard::KeyboardInput;
    use bevy::input::mouse::{MouseButtonInput, MouseScrollUnit, MouseWheel};
    use bevy::input::touch::TouchPhase;
    use bevy::input::{ButtonState, InputPlugin};
    use bevy::input_focus::pointer_focus::PointerFocusPlugin;
    use bevy::input_focus::{
        FocusCause, FocusLost, FocusedInput, InputDispatchPlugin, InputFocus, InputFocusPlugin,
    };
    use bevy::mesh::MeshPlugin;
    use bevy::picking::DefaultPickingPlugins;
    use bevy::picking::backend::HitData;
    use bevy::picking::events::Pointer;
    use bevy::picking::hover::HoverMap;
    use bevy::picking::pointer::{Location, PointerId};
    use bevy::text::{FontSize, TextPlugin};
    use bevy::time::TimeUpdateStrategy;
    use bevy::ui::{UiGlobalTransform, UiPlugin};
    use bevy::window::{ExitCondition, WindowEvent};

    use super::super::tests::{
        Scratch, TestAction, app, key, plugin_for_test, preset_plugin, send, watch_widgets,
        widget_moves,
    };
    use super::super::{
        Bindings, OpenSettings, PendingDisplay, SetDisplay, SettingsClosed, SettingsOpen,
        SettingsPlugin,
    };
    use super::*;
    use crate::dialog::MenuMove;
    use crate::values::{DisplayMode, DisplaySettings};
    use crate::{GameChoice, GameRow, GameTab};

    use super::super::raised::tests::{
        RaisedNodes, cancel, drag_end, lit_fixture, look_of, press, raised_fixture, raised_of,
        release,
    };

    #[test]
    fn raised_default_keeps_stock_nodes() {
        let scratch = Scratch::new("raised_default_keeps_stock_nodes");
        let mut app = screen_app(&scratch);
        open(&mut app);
        let panel = app.world().resource::<Screen<TestAction>>().panel;
        assert_eq!(raised_of(&app, panel), RaisedNodes::default());
        let world = app.world_mut();
        let mut targets = world.query_filtered::<Entity, With<Target>>();
        let widgets: Vec<_> = targets.iter(world).collect();
        for widget in widgets {
            assert_eq!(raised_of(&app, widget), RaisedNodes::default());
        }
    }

    #[test]
    fn screen_style_raised_reaches_panel_and_actions() {
        let scratch = Scratch::new("screen_style_raised_reaches_panel_and_actions");
        let style = ScreenStyle {
            raised: raised_fixture(9.),
            button: raised_fixture(6.),
            button_primary: lit_fixture(),
            button_primary_hover: Some(raised_fixture(8.)),
            button_hover: Some(raised_fixture(3.)),
            button_node: Node {
                border: UiRect::all(px(1)),
                ..default()
            },
            ..distinctive_screen_style()
        };
        let mut app = styled_pointer_app(&scratch, &style);
        open(&mut app);
        let panel = app.world().resource::<Screen<TestAction>>().panel;
        assert_eq!(raised_of(&app, panel), look_of(&style.raised));
        let apply = Target::Row(3);
        let back = Target::Row(4);
        for (target, look) in [(apply, &style.button_primary), (back, &style.button)] {
            let action = button(&mut app, target);
            assert_eq!(raised_of(&app, action), look_of(look));
        }
        apply_borderless(&mut app);
        for _ in 0..2 {
            let keep = button(&mut app, Target::Row(0));
            assert_eq!(raised_of(&app, keep), look_of(&style.button_primary));
            tap(&mut app, KeyCode::ArrowDown);
        }
        app.world_mut().resource_mut::<ScreenStyle>().raised = default();
        app.update();
        assert_eq!(raised_of(&app, panel), RaisedNodes::default());
    }

    #[test]
    fn screen_style_raised_focus_and_hover_keep_action_roles() {
        let scratch = Scratch::new("screen_style_raised_focus_and_hover_keep_action_roles");
        let outline = Outline::new(px(3), px(4), Color::WHITE);
        let style = ScreenStyle {
            focus_outline: Some(outline),
            button: raised_fixture(6.),
            button_primary: lit_fixture(),
            button_hover: Some(lit_fixture()),
            button_primary_hover: Some(raised_fixture(8.)),
            button_node: Node {
                border: UiRect::all(px(1)),
                ..default()
            },
            ..distinctive_screen_style()
        };
        let mut app = styled_pointer_app(&scratch, &style);
        open(&mut app);
        let row = button(&mut app, Target::Row(0));
        assert_eq!(app.world().get::<Outline>(row), Some(&outline));
        assert_eq!(
            app.world().get::<BackgroundColor>(row),
            Some(&BackgroundColor(Color::NONE))
        );
        for _ in 0..4 {
            tap(&mut app, KeyCode::ArrowDown);
        }
        let back = button(&mut app, Target::Row(4));
        assert_eq!(app.world().get::<Outline>(back), Some(&outline));
        assert_eq!(raised_of(&app, back), look_of(&style.button));
        for (target, look) in [
            (Target::Row(3), style.button_primary_hover.as_ref().unwrap()),
            (Target::Row(4), style.button_hover.as_ref().unwrap()),
        ] {
            let position = centre(&mut app, target);
            move_to(&mut app, position);
            let widget = button(&mut app, target);
            assert_eq!(raised_of(&app, widget), look_of(look));
        }
    }

    #[test]
    fn pressed_button_wears_the_pressed_look() {
        let scratch = Scratch::new("pressed_button_wears_the_pressed_look");
        let style = ScreenStyle {
            button: raised_fixture(6.),
            button_primary: lit_fixture(),
            button_pressed: raised_fixture(3.),
            button_node: Node {
                border: UiRect::all(px(1)),
                ..default()
            },
            ..default()
        };
        let mut app = screen_app_with(plugin_for_test(&scratch).screen(style.clone()));
        open(&mut app);
        let back = button(&mut app, Target::Row(4));
        press(&mut app, back, PointerButton::Secondary);
        assert!(app.world().get::<Pressed>(back).is_none());
        for clear in [release, cancel, drag_end] {
            press(&mut app, back, PointerButton::Primary);
            assert!(app.world().get::<Pressed>(back).is_some());
            assert_eq!(raised_of(&app, back), look_of(&style.button_pressed));
            clear(&mut app, back);
            assert!(app.world().get::<Pressed>(back).is_none());
            assert_eq!(raised_of(&app, back), look_of(&style.button));
        }
        let step = button(
            &mut app,
            Target::Step {
                row: 0,
                forward: true,
            },
        );
        app.world_mut().get_mut::<Hoverable>(step).unwrap().live = false;
        press(&mut app, step, PointerButton::Primary);
        assert!(app.world().get::<Pressed>(step).is_none());
        app.world_mut().entity_mut(back).insert(Disabled);
        press(&mut app, back, PointerButton::Primary);
        assert!(app.world().get::<Pressed>(back).is_none());
        app.world_mut().resource_mut::<ScreenStyle>().button_pressed = default();
        app.update();
        let apply = button(&mut app, Target::Row(3));
        press(&mut app, apply, PointerButton::Primary);
        assert!(app.world().get::<Pressed>(apply).is_none());
    }

    fn quick_motion() -> crate::Motion {
        crate::Motion {
            quick: Duration::from_millis(120),
            lift_px: 2.,
            press_px: 1.,
            ease: [Vec2::new(0.2, 0.7), Vec2::new(0.3, 1.)],
            ..default()
        }
    }

    #[test]
    fn selected_tab_value_and_action_keep_their_material_as_focus_and_press_change() {
        let scratch = Scratch::new("persistent_screen_selection");
        let selection = SelectionLook {
            raised: raised_fixture(8.),
            background: Color::srgb(0.7, 0.9, 0.9),
            text: Color::BLACK,
        };
        let outline = Outline::new(px(1), px(2), Color::WHITE);
        let style = ScreenStyle {
            selection: Some(selection.clone()),
            focus_outline: Some(outline),
            button_node: Node {
                border: UiRect::all(px(1)),
                ..default()
            },
            button_primary: raised_fixture(4.),
            button_primary_hover: Some(lit_fixture()),
            button_primary_pressed: Some(raised_fixture(3.)),
            motion: quick_motion(),
            ..default()
        };
        let mut app = screen_app_with(plugin_for_test(&scratch).screen(style.clone()));
        open(&mut app);
        let display = button(&mut app, Target::Tab(Tab::Display));
        let display_face = lift_face(&app, display);
        let mode = button(&mut app, Target::Row(0));
        let mode_face = lift_face(&app, mode);
        let mode_label = text_node(&mut app, "Mode");
        let mode_value = text_node(&mut app, "windowed");
        let step = button(
            &mut app,
            Target::Step {
                row: 0,
                forward: true,
            },
        );
        let step_label = app.world().get::<Children>(lift_face(&app, step)).unwrap()[0];

        assert_selected_face(&app, display_face, &selection);
        assert_selected_face(&app, mode_face, &selection);
        assert_eq!(app.world().get::<Node>(mode).unwrap().border, UiRect::ZERO);
        let face_node = app.world().get::<Node>(mode_face).unwrap();
        assert_eq!(face_node.position_type, PositionType::Absolute);
        assert_eq!(face_node.border, style.button_node.border);
        assert!(app.world().get::<Outline>(display_face).is_none());
        assert_eq!(app.world().get::<Outline>(mode_face), Some(&outline));
        for label in [text_node(&mut app, "Display"), mode_label, mode_value] {
            assert_eq!(
                app.world().get::<TextColor>(label),
                Some(&TextColor(selection.text))
            );
        }
        assert_eq!(
            app.world().get::<TextColor>(step_label),
            Some(&TextColor(style.dim))
        );

        for _ in 0..3 {
            tap(&mut app, KeyCode::ArrowDown);
        }
        assert_eq!(button(&mut app, Target::Row(0)), mode);
        assert_eq!(raised_of(&app, mode_face), RaisedNodes::default());
        assert_eq!(
            app.world().get::<TextColor>(mode_label),
            Some(&TextColor(style.text))
        );
        assert!(app.world().get::<Outline>(mode_face).is_none());
        assert_selected_face(&app, display_face, &selection);

        let target = Target::Row(3);
        let apply = button(&mut app, target);
        let apply_face = lift_face(&app, apply);
        let apply_label = text_node(&mut app, "Apply");
        assert_selected_face(&app, apply_face, &selection);
        assert_eq!(app.world().get::<Outline>(apply_face), Some(&outline));
        app.world_mut()
            .resource_mut::<crate::ReduceMotion>()
            .setting = true;
        hover(&mut app, target);
        rest_on(&mut app, Some(target));
        assert!(app.world().get::<Outline>(apply_face).is_none());
        assert_eq!(transform(&app, apply_face).translation.y, px(-2));
        assert_selected_face(&app, apply_face, &selection);
        press(&mut app, apply, PointerButton::Primary);
        assert!(app.world().get::<Pressed>(apply).is_some());
        assert!(app.world().get::<Pressed>(apply_face).is_none());
        assert_eq!(transform(&app, apply_face).translation.y, px(1));
        assert_eq!(transform(&app, apply), UiTransform::IDENTITY);
        assert_selected_face(&app, apply_face, &selection);
        assert_eq!(
            app.world().get::<TextColor>(apply_label),
            Some(&TextColor(selection.text))
        );
        release(&mut app, apply);

        tap(&mut app, KeyCode::Tab);
        let audio = button(&mut app, Target::Tab(Tab::Audio));
        assert_selected_face(&app, lift_face(&app, audio), &selection);
        let display = button(&mut app, Target::Tab(Tab::Display));
        assert_eq!(
            raised_of(&app, lift_face(&app, display)),
            RaisedNodes::default()
        );
    }

    fn assert_selected_face(app: &App, face: Entity, selection: &SelectionLook) {
        assert_eq!(raised_of(app, face), look_of(&selection.raised));
        assert_eq!(
            app.world().get::<BackgroundColor>(face),
            Some(&BackgroundColor(selection.background))
        );
    }

    #[test]
    fn selection_chrome_keeps_rectangular_settings_hits_without_motion() {
        let scratch = Scratch::new("selection_chrome_rectangular_hit");
        let selection = SelectionLook {
            raised: raised_fixture(8.),
            background: Color::WHITE,
            text: Color::BLACK,
        };
        let style = ScreenStyle {
            row_padding: UiRect::all(px(8)),
            button_node: Node {
                border: UiRect::all(px(1)),
                ..default()
            },
            selection: Some(selection.clone()),
            focus_outline: Some(Outline::new(px(2), px(3), Color::WHITE)),
            ..default()
        };
        let mut app = pointer_app_with(plugin_for_test(&scratch).screen(style), uvec2(1280, 720));
        open(&mut app);
        click(&mut app, Target::Tab(Tab::Controls));
        let hit = button(&mut app, Target::Row(0));
        let face = lift_face(&app, hit);
        let hit_node = app.world().get::<Node>(hit).unwrap();
        let face_node = app.world().get::<Node>(face).unwrap();
        assert_eq!(hit_node.padding, UiRect::all(px(8)));
        assert_eq!(hit_node.border, UiRect::ZERO);
        assert_eq!(hit_node.border_radius, BorderRadius::ZERO);
        assert_eq!(face_node.position_type, PositionType::Absolute);
        assert_eq!(face_node.border, UiRect::all(px(1)));
        assert_eq!(face_node.border_radius, BorderRadius::all(px(8)));
        assert_eq!(app.world().get::<Pickable>(face), Some(&Pickable::IGNORE));
        assert!(app.world().get::<BorderGradient>(face).is_some());

        let hit_bounds = bounds(&app, hit);
        assert_eq!(bounds(&app, face), hit_bounds);
        let corner = Vec2::new(hit_bounds.min.x + 1.0, hit_bounds.min.y + 1.0);
        move_to(&mut app, corner);
        let hits = &app.world().resource::<HoverMap>()[&PointerId::Mouse];
        assert!(hits.contains_key(&hit));
        assert!(!hits.contains_key(&face));
        mouse(&mut app, MouseButton::Left, ButtonState::Pressed);
        assert_eq!(bounds(&app, hit), hit_bounds);
        mouse(&mut app, MouseButton::Left, ButtonState::Released);
        assert!(shows(&mut app, "Press a key (Esc cancels)"));
    }

    #[test]
    fn padding_extends_hit_areas_with_and_without_motion() {
        let scratch = Scratch::new("padded_screen_hit_areas");
        let arrow = Target::Step {
            row: 2,
            forward: true,
        };
        let controls = Target::Tab(Tab::Controls);
        let reset = Target::Reset(1);
        for motion in [Motion::default(), quick_motion()] {
            let style = ScreenStyle {
                tab_padding: UiRect::all(px(5)),
                arrow_padding: UiRect::all(px(8)),
                reset_padding: UiRect::all(px(9)),
                row_padding: UiRect::all(px(3)),
                selection: Some(SelectionLook {
                    raised: Raised::default(),
                    background: Color::WHITE,
                    text: Color::BLACK,
                }),
                button_node: Node {
                    padding: UiRect::all(px(7)),
                    ..default()
                },
                motion,
                ..default()
            };
            let mut app = styled_pointer_app(&scratch, &style);
            open(&mut app);
            for (target, padding, lifted) in [
                (controls, style.tab_padding, true),
                (arrow, style.arrow_padding, motion.moves_widgets()),
                (Target::Row(3), style.button_node.padding, true),
            ] {
                assert_button_padding(&mut app, target, padding, lifted);
            }
            let value = button(&mut app, Target::Row(2));
            assert_eq!(
                app.world().get::<Node>(value).unwrap().padding,
                style.row_padding
            );
            let face = lift_face(&app, value);
            let face_node = app.world().get::<Node>(face).unwrap();
            assert_eq!(face_node.padding, UiRect::ZERO);
            assert_eq!(face_node.position_type, PositionType::Absolute);

            let first = button(&mut app, Target::Row(0));
            let first_bounds = bounds(&app, first);
            tap(&mut app, KeyCode::ArrowDown);
            assert_eq!(button(&mut app, Target::Row(0)), first);
            assert_eq!(bounds(&app, first), first_bounds);
            let area = button_bounds(&mut app, arrow);
            let edge = Vec2::new(area.center().x, area.min.y + 1.);
            move_to(&mut app, edge);
            mouse(&mut app, MouseButton::Left, ButtonState::Pressed);
            assert_eq!(button_bounds(&mut app, arrow), area);
            mouse(&mut app, MouseButton::Left, ButtonState::Released);
            assert!(shows(&mut app, "off"));

            let area = button_bounds(&mut app, controls);
            press_and_release(&mut app, Vec2::new(area.min.x + 1., area.center().y));
            assert_button_padding(&mut app, reset, style.reset_padding, motion.moves_widgets());
            click(&mut app, Target::Row(1));
            tap(&mut app, KeyCode::KeyJ);
            assert!(shows(&mut app, "J"));
            let area = button_bounds(&mut app, reset);
            press_and_release(&mut app, Vec2::new(area.max.x - 1., area.center().y));
            assert!(shows(&mut app, "C"));
            assert!(!shows(&mut app, "J") && !shows(&mut app, "Press a key (Esc cancels)"));
        }
    }

    fn assert_button_padding(app: &mut App, target: Target, padding: UiRect, lifted: bool) {
        let hit = button(app, target);
        let face = visual_child(app, hit);
        assert_eq!(face.is_some(), lifted, "{target:?}");
        assert_eq!(
            app.world()
                .get::<Node>(face.unwrap_or(hit))
                .unwrap()
                .padding,
            padding
        );
        if lifted {
            assert_eq!(app.world().get::<Node>(hit).unwrap().padding, UiRect::ZERO);
        }
    }

    #[test]
    fn elevation_review_edge_click_uses_stationary_hit_bounds() {
        let scratch = Scratch::new("elevation_review_edge_click");
        let mut app = pointer_app_with(
            plugin_for_test(&scratch).screen(ScreenStyle {
                motion: quick_motion(),
                ..default()
            }),
            uvec2(1280, 720),
        );
        app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
            30,
        )));
        open(&mut app);
        let target = Target::Row(4);
        let hit = button(&mut app, target);
        let center = centre(&mut app, target);
        let half_height = app.world().get::<ComputedNode>(hit).unwrap().size().y / 2.;
        let bottom = center + Vec2::Y * (half_height - 0.5);
        move_to(&mut app, bottom);
        for _ in 0..8 {
            motion_step(&mut app, 1);
            assert!(
                app.world()
                    .resource::<HoverMap>()
                    .get(&PointerId::Mouse)
                    .is_some_and(|hits| hits.contains_key(&hit))
            );
        }
        assert_eq!(transform(&app, hit), UiTransform::IDENTITY);

        assert_eq!(transform(&app, lift_face(&app, hit)).translation.y, px(-2));

        let top = center - Vec2::Y * (half_height - 0.5);
        move_to(&mut app, top);
        mouse(&mut app, MouseButton::Left, ButtonState::Pressed);
        assert!(app.world().get::<Pressed>(hit).is_some());
        motion_step(&mut app, 5);
        assert!(
            app.world()
                .resource::<HoverMap>()
                .get(&PointerId::Mouse)
                .is_some_and(|hits| hits.contains_key(&hit))
        );
        assert_eq!(transform(&app, lift_face(&app, hit)).translation.y, px(1));
        assert_eq!(transform(&app, hit), UiTransform::IDENTITY);
        mouse(&mut app, MouseButton::Left, ButtonState::Released);
        assert!(!app.world().contains_resource::<Screen<TestAction>>());
    }

    #[test]
    fn elevation_review_confirmation_keeps_tabs_still_and_unpressed() {
        let scratch = Scratch::new("elevation_review_confirmation_tabs");
        let style = ScreenStyle {
            button: raised_fixture(6.),
            button_hover: Some(lit_fixture()),
            button_pressed: raised_fixture(3.),
            motion: quick_motion(),
            ..default()
        };
        let mut app = screen_app_with(plugin_for_test(&scratch).screen(style.clone()));
        app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
            30,
        )));
        open(&mut app);
        apply_borderless(&mut app);
        let target = Target::Tab(Tab::Audio);
        let hit = button(&mut app, target);
        let face = lift_face(&app, hit);
        let assert_idle = |app: &App| {
            assert!(app.world().contains_resource::<PendingDisplay>());
            assert!(app.world().get::<Pressed>(hit).is_none());
            assert!(app.world().get::<Tween>(face).is_none());
            assert_eq!(transform(app, face), UiTransform::IDENTITY);
            assert_eq!(raised_of(app, face), look_of(&style.button));
        };
        assert_idle(&app);
        rest_on(&mut app, Some(target));
        assert_idle(&app);
        press(&mut app, hit, PointerButton::Primary);
        assert_idle(&app);
        motion_step(&mut app, 4);
        assert_idle(&app);
        release(&mut app, hit);
        assert_idle(&app);
    }

    #[test]
    fn elevation_review_clickable_tabs_use_the_secondary_look() {
        let scratch = Scratch::new("elevation_review_clickable_tabs");
        let style = ScreenStyle {
            button: raised_fixture(6.),
            button_primary: raised_fixture(8.),
            button_background: Some(Color::WHITE),
            on_accent: Color::BLACK,
            button_node: Node {
                border: UiRect::all(px(1)),
                ..default()
            },
            button_hover: Some(lit_fixture()),
            button_pressed: raised_fixture(3.),
            motion: quick_motion(),
            ..default()
        };
        let mut app = screen_app_with(plugin_for_test(&scratch).screen(style.clone()));
        open(&mut app);
        let apply = button(&mut app, Target::Row(3));
        let brass = visual_child(&app, apply).unwrap_or(apply);
        let caption = app.world().get::<Children>(brass).unwrap()[0];
        assert_eq!(
            app.world().get::<TextColor>(caption),
            Some(&TextColor(style.on_accent))
        );
        assert_eq!(raised_of(&app, brass), look_of(&style.button_primary));
        press(&mut app, apply, PointerButton::Primary);
        assert_eq!(raised_of(&app, brass), look_of(&style.button_pressed));
        release(&mut app, apply);

        let target = Target::Tab(Tab::Audio);
        let hit = button(&mut app, target);
        let face = visual_child(&app, hit).unwrap_or(hit);
        assert_eq!(raised_of(&app, face), look_of(&style.button));
        rest_on(&mut app, Some(target));
        assert_eq!(
            raised_of(&app, face),
            look_of(style.button_hover.as_ref().unwrap())
        );
        press(&mut app, hit, PointerButton::Primary);
        assert!(app.world().get::<Pressed>(hit).is_some());
        assert_eq!(raised_of(&app, face), look_of(&style.button_pressed));
        click(&mut app, target);
        let active = button(&mut app, target);
        press(&mut app, active, PointerButton::Primary);
        assert!(app.world().get::<Pressed>(active).is_none());
    }

    #[test]
    fn elevation_review_real_settings_schedule_initializes() {
        let scratch = Scratch::new("elevation_review_real_settings_schedule");
        let mut app = screen_app(&scratch);
        open(&mut app);
        assert!(app.world().contains_resource::<Screen<TestAction>>());
    }

    #[test]
    fn elevation_review_idle_capture_reuses_note() {
        let scratch = Scratch::new("elevation_review_idle_capture");
        let mut app = screen_app(&scratch);
        open(&mut app);
        for _ in 0..3 {
            tap(&mut app, KeyCode::Tab);
        }
        tap(&mut app, KeyCode::Enter);
        assert!(shows(&mut app, "Press a key (Esc cancels)"));
        let builds = |app: &App| {
            app.world()
                .resource::<Screen<TestAction>>()
                .note_builds
                .load(std::sync::atomic::Ordering::Relaxed)
        };
        let initial = builds(&app);
        assert!(initial > 0);
        for _ in 0..3 {
            app.update();
        }
        assert_eq!(builds(&app), initial);
    }

    #[test]
    fn elevation_review_live_focus_releases_legacy_apply_outline() {
        let scratch = Scratch::new("elevation_review_legacy_apply");
        let mut app = screen_app_with(plugin_for_test(&scratch).screen(distinctive_screen_style()));
        open(&mut app);
        for _ in 0..3 {
            tap(&mut app, KeyCode::ArrowDown);
        }
        let apply = button(&mut app, Target::Row(3));
        assert!(app.world().get::<Outline>(apply).is_some());
        let focus = Outline::new(px(2), px(3), Color::WHITE);
        app.world_mut().resource_mut::<ScreenStyle>().focus_outline = Some(focus);
        app.update();
        assert_eq!(button(&mut app, Target::Row(3)), apply);
        assert_eq!(app.world().get::<Outline>(apply), Some(&focus));

        // Exercise the painter on the same nodes. A flat keyboard redraw
        // would despawn Apply and hide a stale restored outline.
        app.world_mut()
            .resource_mut::<Screen<TestAction>>()
            .menu
            .input(MenuInput::Select(4));
        app.update();
        assert_eq!(button(&mut app, Target::Row(3)), apply);
        assert!(app.world().get::<Outline>(apply).is_none());
        let back = button(&mut app, Target::Row(4));
        assert_eq!(app.world().get::<Outline>(back), Some(&focus));
    }

    #[test]
    fn elevation_review_focus_does_not_format_rows_again() {
        let scratch = Scratch::new("elevation_review_focus_does_not_format_rows");
        let mut app = motion_app(&scratch, quick_motion());
        let builds = |app: &App| {
            app.world()
                .resource::<Screen<TestAction>>()
                .menu
                .row_builds()
        };
        let initial = builds(&app);
        tap(&mut app, KeyCode::ArrowDown);
        tap(&mut app, KeyCode::ArrowDown);
        assert_eq!(builds(&app), initial);
        tap(&mut app, KeyCode::ArrowRight);
        assert_eq!(builds(&app), initial + 1);
    }

    #[test]
    fn elevation_review_idle_and_unrelated_focus_leave_the_panel_alone() {
        let scratch = Scratch::new("elevation_review_idle");
        let style = ScreenStyle {
            raised: raised_fixture(9.),
            button: raised_fixture(6.),
            motion: quick_motion(),
            ..default()
        };
        let mut app = screen_app_with(plugin_for_test(&scratch).screen(style));
        open(&mut app);
        let panel = app.world().resource::<Screen<TestAction>>().panel;
        let back = button(&mut app, Target::Row(4));
        let back = visual_child(&app, back).unwrap_or(back);
        let shadow = BoxShadow(vec![bevy::ui::ShadowStyle::default()]);
        for entity in [panel, back] {
            app.world_mut().entity_mut(entity).insert(shadow.clone());
        }
        app.update();
        tap(&mut app, KeyCode::ArrowDown);
        for entity in [panel, back] {
            assert_eq!(app.world().get::<BoxShadow>(entity), Some(&shadow));
        }
    }

    #[test]
    fn elevation_review_style_removal_restores_live_screen_chrome() {
        let scratch = Scratch::new("elevation_review_style_removal");
        let mut app = screen_app(&scratch);
        open(&mut app);
        let hit = button(&mut app, Target::Row(3));
        let face = visual_child(&app, hit).unwrap_or(hit);
        let shadow = BoxShadow(vec![bevy::ui::ShadowStyle::default()]);
        app.world_mut().entity_mut(face).insert(shadow.clone());
        app.world_mut().resource_mut::<ScreenStyle>().button_primary = raised_fixture(8.);
        app.update();
        assert_eq!(button(&mut app, Target::Row(3)), hit);
        assert_ne!(app.world().get::<BoxShadow>(face), Some(&shadow));
        assert!(raised_of(&app, face).fill.is_some());
        app.world_mut().resource_mut::<ScreenStyle>().button_primary = default();
        app.update();
        assert_eq!(button(&mut app, Target::Row(3)), hit);
        assert_eq!(app.world().get::<BoxShadow>(face), Some(&shadow));
        assert!(raised_of(&app, face).fill.is_none());
    }

    fn motion_app(scratch: &Scratch, motion: crate::Motion) -> App {
        let mut app = screen_app_with(plugin_for_test(scratch).screen(ScreenStyle {
            motion,
            ..default()
        }));
        app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
            30,
        )));
        open(&mut app);
        app
    }

    fn transform(app: &App, entity: Entity) -> UiTransform {
        *app.world().get::<UiTransform>(entity).unwrap()
    }

    fn visual_child(app: &App, hit: Entity) -> Option<Entity> {
        app.world()
            .get::<Children>(hit)?
            .iter()
            .find(|&child| app.world().get::<LiftVisual>(child).is_some())
    }

    fn lift_face(app: &App, hit: Entity) -> Entity {
        visual_child(app, hit).expect("styled widget has a visual child")
    }

    fn motion_step(app: &mut App, frames: usize) {
        for _ in 0..frames {
            app.update();
            assert_eq!(
                app.world().resource::<Time<Real>>().delta(),
                Duration::from_millis(30)
            );
        }
    }

    #[test]
    fn motion_default_is_instant_and_still() {
        let scratch = Scratch::new("screen_motion_default");
        let motion = crate::Motion::default();
        assert_eq!(
            (motion.quick, motion.standard),
            (Duration::ZERO, Duration::ZERO)
        );
        assert_eq!(motion.scale_from, 1.);
        assert_eq!(motion.ease, [Vec2::ZERO, Vec2::ONE]);
        let mut app = motion_app(&scratch, motion);
        let target = Target::Row(4);
        rest_on(&mut app, Some(target));
        let entity = button(&mut app, target);
        assert_eq!(transform(&app, entity), UiTransform::IDENTITY);
        press(&mut app, entity, PointerButton::Primary);
        assert!(app.world().get::<Pressed>(entity).is_none());
        motion_step(&mut app, 10);
        assert_eq!(transform(&app, entity), UiTransform::IDENTITY);
        assert!(
            app.world()
                .get::<super::super::motion::Tween>(entity)
                .is_none()
        );
    }

    #[test]
    fn button_lift_and_press_follow_hover_and_press() {
        let scratch = Scratch::new("button_lift_and_press_follow_hover_and_press");
        let mut app = motion_app(&scratch, quick_motion());
        let target = Target::Row(4);
        let entity = button(&mut app, target);
        let face = lift_face(&app, entity);
        let layout = app.world().get::<Node>(entity).unwrap().clone();
        rest_on(&mut app, Some(target));
        assert_eq!(transform(&app, face), UiTransform::IDENTITY);
        motion_step(&mut app, 4);
        assert_eq!(transform(&app, face).translation.y, px(-2));
        press(&mut app, entity, PointerButton::Primary);
        assert!(app.world().get::<Pressed>(entity).is_some());
        motion_step(&mut app, 4);
        assert_eq!(transform(&app, face).translation.y, px(1));
        release(&mut app, entity);
        motion_step(&mut app, 4);
        assert_eq!(transform(&app, face).translation.y, px(-2));
        rest_on(&mut app, None);
        motion_step(&mut app, 4);
        assert_eq!(transform(&app, face), UiTransform::IDENTITY);
        rest_on(&mut app, Some(target));
        motion_step(&mut app, 2);
        let Val::Px(y) = transform(&app, face).translation.y else {
            panic!("expected pixels")
        };
        assert!((y + 1.82).abs() < 0.01, "{y}");
        motion_step(&mut app, 2);
        assert_eq!(transform(&app, face).translation.y, px(-2));
        assert_eq!(app.world().get::<Node>(entity), Some(&layout));
        app.world_mut()
            .entity_mut(entity)
            .insert(InteractionDisabled);
        motion_step(&mut app, 1);
        assert_eq!(transform(&app, face), UiTransform::IDENTITY);
        let arrow = Target::Step {
            row: 0,
            forward: true,
        };
        let arrow_entity = button(&mut app, arrow);
        app.world_mut()
            .get_mut::<Hoverable>(arrow_entity)
            .unwrap()
            .live = false;
        rest_on(&mut app, Some(arrow));
        motion_step(&mut app, 4);
        assert_eq!(
            transform(&app, lift_face(&app, arrow_entity)),
            UiTransform::IDENTITY
        );

        rest_on(&mut app, None);
        let outline = Outline::new(px(2), px(3), Color::srgb_u8(0xea, 0xd0, 0x94));
        app.world_mut().resource_mut::<ScreenStyle>().focus_outline = Some(outline);
        motion_step(&mut app, 1);
        let row = button(&mut app, Target::Row(0));
        let arrow = button(&mut app, arrow);
        let arrow_transform = *app.world().get::<UiGlobalTransform>(arrow).unwrap();

        motion_step(&mut app, 4);
        assert_eq!(transform(&app, lift_face(&app, row)).translation.y, px(-2));
        assert_eq!(
            *app.world().get::<UiGlobalTransform>(arrow).unwrap(),
            arrow_transform
        );
        // The live outline change preserves Back, including its disabled state.
        let back = button(&mut app, target);
        assert_eq!(back, entity);
        assert!(app.world().get::<InteractionDisabled>(back).is_some());
        app.world_mut()
            .entity_mut(back)
            .remove::<InteractionDisabled>();
        for _ in 0..4 {
            tap(&mut app, KeyCode::ArrowDown);
        }
        motion_step(&mut app, 4);
        assert_eq!(button(&mut app, target), back);
        assert_eq!(transform(&app, lift_face(&app, row)), UiTransform::IDENTITY);
        assert_eq!(transform(&app, lift_face(&app, back)).translation.y, px(-2));
        assert_eq!(transform(&app, back), UiTransform::IDENTITY);
        assert_eq!(app.world().get::<Node>(back), Some(&layout));
        assert_eq!(
            app.world().get::<Outline>(lift_face(&app, back)),
            Some(&outline)
        );
    }

    #[test]
    fn reduce_motion_finishes_a_tween_in_progress() {
        let scratch = Scratch::new("screen_reduce_motion_finishes_a_tween_in_progress");
        let mut app = motion_app(&scratch, quick_motion());
        let target = Target::Row(4);
        let entity = button(&mut app, target);
        let face = lift_face(&app, entity);
        rest_on(&mut app, Some(target));
        motion_step(&mut app, 2);
        assert_ne!(transform(&app, face).translation.y, px(-2));
        app.world_mut()
            .resource_mut::<crate::ReduceMotion>()
            .setting = true;
        motion_step(&mut app, 1);
        assert_eq!(transform(&app, face).translation.y, px(-2));
        assert!(
            app.world()
                .get::<super::super::motion::Tween>(face)
                .is_none()
        );
    }

    #[test]
    fn reduce_motion_row_is_off_by_default() {
        let scratch = Scratch::new("reduce_motion_row_is_off_by_default");
        let mut app = screen_app(&scratch);
        open(&mut app);
        let rows = app.world().resource::<Screen<TestAction>>().menu.rows();
        assert!(rows.iter().all(|row| row.label != "Reduce motion"));
        send(
            &mut app,
            crate::SetVolume {
                channel: "master".into(),
                value: 0.5,
            },
        );
        app.update();
        assert!(!scratch.text().contains("reduce_motion"));
    }

    #[test]
    fn reduce_motion_row_applies_persists_and_reloads() {
        let scratch = Scratch::new("reduce_motion_row_applies_persists_and_reloads");
        let fresh = || {
            screen_app_with(
                plugin_for_test(&scratch)
                    .reduce_motion_row(true)
                    .screen(default()),
            )
        };
        let mut app = fresh();
        open(&mut app);
        let row = |app: &App| {
            app.world()
                .resource::<Screen<TestAction>>()
                .menu
                .rows()
                .remove(3)
        };
        assert_eq!(row(&app).label, "Reduce motion");
        assert_eq!(row(&app).kind, RowKind::Value);
        assert_eq!(row(&app).value, "off");
        for _ in 0..3 {
            tap(&mut app, KeyCode::ArrowDown);
        }
        tap(&mut app, KeyCode::ArrowRight);
        assert_eq!(row(&app).value, "on");
        assert!(!app.world().resource::<crate::ReduceMotion>().setting);
        assert!(!scratch.file().exists());
        tap(&mut app, KeyCode::ArrowDown);
        tap(&mut app, KeyCode::Enter);
        assert!(!app.world().contains_resource::<PendingDisplay>());
        assert!(app.world().resource::<crate::ReduceMotion>().setting);
        assert!(scratch.text().contains("display.reduce_motion = on"));
        assert_eq!(super::super::tests::seen(&app).changes, 1);
        let mut app = fresh();
        open(&mut app);
        assert!(app.world().resource::<crate::ReduceMotion>().setting);
        assert_eq!(row(&app).value, "on");
        for _ in 0..3 {
            tap(&mut app, KeyCode::ArrowDown);
        }
        tap(&mut app, KeyCode::ArrowRight);
        tap(&mut app, KeyCode::Escape);
        assert!(scratch.text().contains("display.reduce_motion = on"));
    }

    /// The app after its first frame, with the screen, counting `SettingsClosed`.
    fn screen_app(scratch: &Scratch) -> App {
        screen_app_with(plugin_for_test(scratch).screen(ScreenStyle::default()))
    }

    fn screen_app_with(plugin: SettingsPlugin<TestAction>) -> App {
        let mut app = app(plugin);
        app.init_resource::<Closed>()
            .init_resource::<Moves>()
            .add_systems(
                Update,
                (count_closed, collect_moves.after(run_screen::<TestAction>)),
            );
        app
    }

    /// What the screen said moved, collected every frame. Ordered after the
    /// screen, so that what a one-frame click said is in by the frame's end.
    #[derive(Resource, Default)]
    struct Moves(Vec<MenuMove>);

    fn collect_moves(mut moves: ResMut<Moves>, mut messages: MessageReader<MenuMoved>) {
        moves.0.extend(messages.read().map(|message| message.kind));
    }

    /// What the screen said moved, and forgets it.
    fn moves(app: &mut App) -> Vec<MenuMove> {
        std::mem::take(&mut app.world_mut().resource_mut::<Moves>().0)
    }

    #[derive(Resource, Default)]
    struct GameValueMessages(Vec<(String, String)>);

    fn collect_game_values(app: &mut App) {
        app.init_resource::<GameValueMessages>().add_systems(
            Update,
            (|mut seen: ResMut<GameValueMessages>, mut values: MessageReader<SetGameValue>| {
                seen.0.extend(
                    values
                        .read()
                        .map(|value| (value.key.clone(), value.value.clone())),
                );
            })
            .after(run_screen::<TestAction>),
        );
    }

    fn game_value_messages(app: &mut App) -> Vec<(String, String)> {
        std::mem::take(&mut app.world_mut().resource_mut::<GameValueMessages>().0)
    }

    fn game_row() -> GameRow {
        GameRow {
            key: "mode".into(),
            label: "News sources".into(),
            choices: [("world", "World"), ("europe", "Europe")]
                .into_iter()
                .map(|(value, label)| GameChoice {
                    value: value.into(),
                    label: label.into(),
                })
                .collect(),
            default: "world".into(),
        }
    }

    fn register_test_game_row(app: &mut App) {
        app.world_mut()
            .resource_mut::<GameRows>()
            .register_game_row(game_row())
            .unwrap();
    }

    fn register_mode_and_reports(app: &mut App) {
        register_test_game_row(app);
        app.world_mut()
            .resource_mut::<GameRows>()
            .register_game_row(GameRow {
                key: "reports".into(),
                label: "Reports".into(),
                choices: vec![
                    GameChoice {
                        value: "on".into(),
                        label: "On".into(),
                    },
                    GameChoice {
                        value: "off".into(),
                        label: "Off".into(),
                    },
                ],
                default: "on".into(),
            })
            .unwrap();
    }

    fn screen_without_bindings(scratch: &Scratch) -> App {
        screen_app_with(SettingsPlugin::new("test-game").file(scratch.file()))
    }

    fn tab_labels(app: &App) -> Vec<String> {
        let world = app.world();
        let body = world.resource::<Screen<TestAction>>().body;
        let tabs = world.get::<Children>(body).unwrap()[0];
        world
            .get::<Children>(tabs)
            .unwrap()
            .iter()
            .filter_map(|tab| match world.get::<Target>(tab) {
                Some(Target::Tab(_)) => Some(child_text(world, tab, 0).0.clone()),
                _ => None,
            })
            .collect()
    }

    fn child_text(world: &World, parent: Entity, index: usize) -> &Text {
        let child = world.get::<Children>(parent).unwrap()[index];
        world.get::<Text>(child).unwrap()
    }

    fn row_label(app: &mut App, index: usize) -> String {
        let row = button(app, Target::Row(index));
        child_text(app.world(), row, 0).0.clone()
    }

    fn row_text(app: &mut App, index: usize) -> (String, Handle<Font>) {
        let row = button(app, Target::Row(index));
        let world = app.world();
        let controls = world.get::<Children>(row).unwrap()[1];
        let value = world.get::<Children>(controls).unwrap()[1];
        (
            world.get::<Text>(value).unwrap().0.clone(),
            font_handle(world, value),
        )
    }

    fn selected_tab(app: &App) -> Tab {
        app.world().resource::<Screen<TestAction>>().menu.tab()
    }

    fn keyboard_game_tab(app: &mut App) {
        // Opening starts at Display. Pass each built-in visible tab.
        for _ in 1..tab_labels(app).len() {
            tap(app, KeyCode::Tab);
        }
        assert_eq!(selected_tab(app), Tab::Game);
    }

    fn game_tab(key: &str, label: &str) -> GameTab {
        GameTab {
            key: key.into(),
            label: label.into(),
        }
    }

    #[test]
    fn register_game_tab_refuses_duplicate_or_blank() {
        let mut tabs = GameTabs::default();
        tabs.register_game_tab(game_tab("news", "News")).unwrap();
        for tab in [
            game_tab("news", "Other"),
            game_tab("mods", "  "),
            game_tab("bad key", "Bad"),
        ] {
            assert!(tabs.register_game_tab(tab).is_err());
        }
    }

    #[test]
    fn game_tab_follows_game_in_registration_order() {
        let scratch = Scratch::new("game-tab-order");
        let plugin = SettingsPlugin::<TestAction>::new("test-game")
            .file(scratch.file())
            .screen(ScreenStyle::default());
        let mut app = pointer_app_with(plugin, uvec2(1280, 720));
        register_test_game_row(&mut app);
        for tab in [game_tab("news", "News"), game_tab("mods", "Mods")] {
            app.world_mut()
                .resource_mut::<GameTabs>()
                .register_game_tab(tab)
                .unwrap();
        }
        open(&mut app);
        assert_eq!(
            tab_labels(&app),
            ["Display", "Audio", "Graphics", "Game", "News", "Mods"]
        );
        pointer_click(&mut app, Target::Tab(Tab::Game));
        assert_eq!(selected_tab(&app), Tab::Game);
        for (index, key) in ["news", "mods"].into_iter().enumerate() {
            pointer_click(&mut app, Target::Tab(Tab::Custom(index)));
            assert_eq!(selected_tab(&app), Tab::Custom(index));
            let world = app.world_mut();
            let visible: Vec<_> = world
                .query::<(&GameTabArea, &Node)>()
                .iter(world)
                .filter(|(_, node)| node.display == Display::Flex)
                .map(|(area, _)| area.key.as_str())
                .collect();
            assert_eq!(visible, [key]);
        }
        key(&mut app, KeyCode::ShiftLeft, ButtonState::Pressed);
        tap(&mut app, KeyCode::Tab);
        key(&mut app, KeyCode::ShiftLeft, ButtonState::Released);
        assert_eq!(selected_tab(&app), Tab::Custom(0));
        tap(&mut app, KeyCode::Tab);
        assert_eq!(selected_tab(&app), Tab::Custom(1));
    }

    pub(in crate::plugin) fn panel_bounds(app: &App) -> Rect {
        bounds(app, app.world().resource::<Screen<TestAction>>().panel)
    }

    pub(in crate::plugin) fn menu_focus(app: &App) -> Focus {
        app.world().resource::<Screen<TestAction>>().menu.focus()
    }

    pub(in crate::plugin) fn show_news(app: &mut App) {
        pointer_click(app, Target::Tab(Tab::Custom(0)));
    }

    pub(in crate::plugin) fn open_news(scratch: &Scratch) -> (App, Entity) {
        styled_news(scratch, &ScreenStyle::default())
    }

    pub(in crate::plugin) fn styled_news(scratch: &Scratch, style: &ScreenStyle) -> (App, Entity) {
        let mut app = styled_pointer_app(scratch, style);
        app.world_mut()
            .resource_mut::<GameTabs>()
            .register_game_tab(game_tab("news", "News"))
            .unwrap();
        open(&mut app);
        let world = app.world_mut();
        let (entity, area) = world
            .query::<(Entity, &GameTabArea)>()
            .single(world)
            .unwrap();
        assert_eq!(area.key, "news");
        (app, entity)
    }

    #[test]
    fn game_tab_area_survives_redraw() {
        let scratch = Scratch::new("game-tab-redraw");
        let (mut app, area) = open_news(&scratch);
        let child = app.world_mut().spawn((Node::default(), ChildOf(area))).id();
        pointer_click(&mut app, Target::Tab(Tab::Custom(0)));
        assert_eq!(selected_tab(&app), Tab::Custom(0));
        pointer_click(&mut app, Target::Tab(Tab::Audio));
        tap(&mut app, KeyCode::ArrowLeft);
        assert!(shows(&mut app, "95%"));
        assert_eq!(app.world().get::<ChildOf>(child).unwrap().parent(), area);
    }

    #[test]
    fn game_tab_area_hidden_on_other_tabs() {
        let scratch = Scratch::new("game-tab-display");
        let (mut app, area) = open_news(&scratch);
        assert_eq!(
            app.world().get::<Node>(area).unwrap().display,
            Display::None
        );
        pointer_click(&mut app, Target::Tab(Tab::Custom(0)));
        assert_eq!(selected_tab(&app), Tab::Custom(0));
        assert_eq!(
            app.world().get::<Node>(area).unwrap().display,
            Display::Flex
        );
        pointer_click(&mut app, Target::Tab(Tab::Display));
        assert_eq!(
            app.world().get::<Node>(area).unwrap().display,
            Display::None
        );
    }

    #[test]
    fn closing_settings_despawns_game_tab_area() {
        let scratch = Scratch::new("game-tab-close");
        let (mut app, _) = open_news(&scratch);
        pointer_click(&mut app, Target::Tab(Tab::Custom(0)));
        assert_eq!(selected_tab(&app), Tab::Custom(0));
        pointer_click(&mut app, Target::Row(1));
        let world = app.world_mut();
        assert_eq!(world.query::<&GameTabArea>().iter(world).count(), 0);
    }

    #[test]
    fn game_tab_child_receives_a_real_click() {
        #[derive(Resource, Default)]
        struct NewsClicks(usize);

        let scratch = Scratch::new("game-tab-child-click");
        let (mut app, area) = open_news(&scratch);
        app.init_resource::<NewsClicks>();
        let layout = Node {
            width: px(160),
            height: px(40),
            ..default()
        };
        let child = app
            .world_mut()
            .spawn((layout, Pickable::default(), ChildOf(area)))
            .with_child((Text::new("Read news"), Pickable::IGNORE))
            .observe(|_: On<PointerClick>, mut clicks: ResMut<NewsClicks>| clicks.0 += 1)
            .id();

        pointer_click(&mut app, Target::Tab(Tab::Custom(0)));
        let rect = bounds(&app, child);
        let panel = bounds(&app, app.world().resource::<Screen<TestAction>>().panel);
        assert!(panel.contains(rect.min) && panel.contains(rect.max));
        for action in [Target::Row(0), Target::Row(1)] {
            let button = button_bounds(&mut app, action);
            assert!(
                rect.intersect(button).is_empty(),
                "{rect:?} overlaps {button:?}"
            );
        }

        press_and_release(&mut app, rect.center());
        assert_eq!(app.world().resource::<NewsClicks>().0, 1);
    }

    // Expected baseline PASS: the stock screen already hides Controls without bindings.
    #[test]
    fn game_rows_empty_retains_builtin_tabs() {
        let scratch = Scratch::new("game-rows-empty");
        let mut with_bindings = screen_app(&scratch);
        open(&mut with_bindings);
        assert_eq!(
            tab_labels(&with_bindings),
            ["Display", "Audio", "Graphics", "Controls"]
        );
        let mut without_bindings = screen_without_bindings(&scratch);
        open(&mut without_bindings);
        assert_eq!(
            tab_labels(&without_bindings),
            ["Display", "Audio", "Graphics"]
        );
    }

    // Expected RED: no Game tab or themed choice row, and Apply sends no game value.
    #[test]
    fn game_rows_keyboard_renders_theme_and_applies() {
        let scratch = Scratch::new("game-rows-keyboard");
        let style = distinctive_screen_style();
        let mut app = screen_app_with(plugin_for_test(&scratch).screen(style.clone()));
        collect_game_values(&mut app);
        register_test_game_row(&mut app);
        open(&mut app);
        assert_eq!(
            tab_labels(&app),
            ["Display", "Audio", "Graphics", "Controls", "Game"]
        );
        keyboard_game_tab(&mut app);
        assert_eq!(row_label(&mut app, 0), "News sources");
        assert_eq!(
            row_text(&mut app, 0),
            ("World".into(), style.font.clone().unwrap())
        );
        let panel = app.world().resource::<Screen<TestAction>>().panel;
        assert_eq!(
            app.world().get::<BackgroundColor>(panel).unwrap().0,
            style.panel
        );
        let apply = button(&mut app, Target::Row(1));
        assert_eq!(
            app.world().get::<BackgroundColor>(apply).unwrap().0,
            style.button_background.unwrap()
        );
        tap(&mut app, KeyCode::ArrowRight);
        assert_eq!(row_text(&mut app, 0).0, "Europe");
        assert_eq!(app.world().resource::<Settings>().game_value("mode"), None);
        tap(&mut app, KeyCode::ArrowDown);
        tap(&mut app, KeyCode::Enter);
        app.update();
        assert_eq!(
            game_value_messages(&mut app),
            [("mode".to_owned(), "europe".to_owned())]
        );
        assert_eq!(
            app.world().resource::<Settings>().game_value("mode"),
            Some("europe")
        );
    }

    // Expected RED: there are no Game click targets, Apply message, or draft to reload.
    #[test]
    fn game_rows_pointer_applies_and_reloads() {
        let scratch = Scratch::new("game-rows-pointer");
        scratch.put("game.mode = retired\n");
        let mut app = pointer_app(&scratch);
        register_mode_and_reports(&mut app);
        collect_game_values(&mut app);
        open(&mut app);
        let game_tab = centre(&mut app, Target::Tab(Tab::Game));
        press_and_release(&mut app, game_tab);
        assert_eq!(row_text(&mut app, 0).0, "World");
        for target in [
            Target::Step {
                row: 1,
                forward: true,
            },
            Target::Row(2),
        ] {
            let at = centre(&mut app, target);
            press_and_release(&mut app, at);
        }
        app.update();
        assert_eq!(
            game_value_messages(&mut app),
            [("reports".to_owned(), "off".to_owned())]
        );
        drop(app);
        let mut reloaded = screen_app(&scratch);
        register_mode_and_reports(&mut reloaded);
        collect_game_values(&mut reloaded);
        let settings = reloaded.world().resource::<Settings>();
        assert_eq!(
            settings.game_value("mode"),
            Some("retired"),
            "applying Reports must preserve the unknown saved mode"
        );
        assert_eq!(settings.game_value("reports"), Some("off"));
        open(&mut reloaded);
        keyboard_game_tab(&mut reloaded);
        assert_eq!(row_text(&mut reloaded, 0).0, "World");
        assert_eq!(row_text(&mut reloaded, 1).0, "Off");
        tap(&mut reloaded, KeyCode::ArrowDown);
        tap(&mut reloaded, KeyCode::ArrowLeft);
        assert_eq!(row_text(&mut reloaded, 1).0, "On");
        tap(&mut reloaded, KeyCode::Escape);
        open(&mut reloaded);
        keyboard_game_tab(&mut reloaded);
        assert_eq!(row_text(&mut reloaded, 0).0, "World");
        assert_eq!(row_text(&mut reloaded, 1).0, "Off");
        assert!(game_value_messages(&mut reloaded).is_empty());
    }

    // Expected RED: there is no Game tab, and stepping assumes only the final tab can be absent.
    #[test]
    fn game_rows_tab_wraps_when_controls_is_absent() {
        let scratch = Scratch::new("game-rows-wrap");
        let mut app = screen_without_bindings(&scratch);
        register_test_game_row(&mut app);
        open(&mut app);
        assert_eq!(tab_labels(&app), ["Display", "Audio", "Graphics", "Game"]);
        keyboard_game_tab(&mut app);
        assert_eq!(row_label(&mut app, 0), "News sources");
        tap(&mut app, KeyCode::Tab);
        assert_eq!(selected_tab(&app), Tab::Display);
        key(&mut app, KeyCode::ShiftLeft, ButtonState::Pressed);
        tap(&mut app, KeyCode::Tab);
        key(&mut app, KeyCode::ShiftLeft, ButtonState::Released);
        assert_eq!(selected_tab(&app), Tab::Game);
    }

    // Expected RED: the registry and its descriptor validation do not exist.
    #[test]
    fn game_rows_registry_rejects_bad_descriptors() {
        let mut rows = GameRows::default();
        let mut invalid = game_row();
        invalid.default = "missing".into();
        assert!(rows.register_game_row(invalid).is_err());
        rows.register_game_row(game_row()).unwrap();
        assert!(rows.register_game_row(game_row()).is_err());
        let mut invalid = game_row();
        invalid.key = "other".into();
        invalid.choices.push(GameChoice {
            value: "world".into(),
            label: "Duplicate".into(),
        });
        assert!(rows.register_game_row(invalid).is_err());
        let mut invalid = game_row();
        invalid.key = "other".into();
        invalid.label.clear();
        assert!(rows.register_game_row(invalid).is_err());
        let mut invalid = game_row();
        invalid.key = "other".into();
        invalid.choices[0].label.clear();
        assert!(rows.register_game_row(invalid).is_err());
        let mut invalid = game_row();
        invalid.key = "other".into();
        invalid.choices.clear();
        assert!(rows.register_game_row(invalid).is_err());
    }

    #[test]
    fn game_rows_registry_names_forbidden_key_characters() {
        let mut rows = GameRows::default();
        for key in ["", "two words", "a=b", "a#b", "a\tb"] {
            let mut invalid = game_row();
            invalid.key = key.into();
            assert_eq!(
                rows.register_game_row(invalid).unwrap_err(),
                format!(
                    "game settings key {key:?} must be nonempty and contain no `=`, `#` or whitespace"
                )
            );
        }
    }

    #[test]
    fn game_rows_registry_distinguishes_choice_codec_rules() {
        let mut rows = GameRows::default();
        let errors = ["a#b", "two\nlines", " leading", "trailing "].map(|value| {
            let mut invalid = game_row();
            invalid.choices[1].value = value.into();
            rows.register_game_row(invalid).unwrap_err()
        });
        assert_eq!(
            errors,
            [
                "game settings row \"mode\" choice \"a#b\" must not contain `#` or a newline",
                "game settings row \"mode\" choice \"two\\nlines\" must not contain `#` or a newline",
                "game settings row \"mode\" choice \" leading\" must not have surrounding whitespace",
                "game settings row \"mode\" choice \"trailing \" must not have surrounding whitespace",
            ]
        );
    }

    fn graphics_row(key: &str, label: &str) -> GameRow {
        GameRow {
            key: key.into(),
            label: label.into(),
            ..game_row()
        }
    }

    /// Rows `gfx.0`, `gfx.1`, ... labelled `Feature 0`, `Feature 1`, ...
    fn register_graphics_rows(app: &mut App, count: usize) {
        let mut rows = app.world_mut().resource_mut::<GameRows>();
        for index in 0..count {
            let row = graphics_row(&format!("gfx.{index}"), &format!("Feature {index}"));
            rows.register_graphics_row(row).unwrap();
        }
    }

    fn keyboard_graphics_tab(app: &mut App) {
        // Opening starts at Display; Audio is next.
        tap(app, KeyCode::Tab);
        tap(app, KeyCode::Tab);
        assert_eq!(selected_tab(app), Tab::Graphics);
    }

    fn scrolling_lists(app: &mut App) -> usize {
        let world = app.world_mut();
        let mut nodes = world.query::<&Node>();
        nodes
            .iter(world)
            .filter(|node| node.overflow == Overflow::scroll_y())
            .count()
    }

    #[test]
    fn graphics_row_keys_are_unique_across_both_kinds() {
        let mut rows = GameRows::default();
        rows.register_game_row(graphics_row("mode", "Mode"))
            .unwrap();
        rows.register_graphics_row(graphics_row("bloom", "Bloom"))
            .unwrap();
        let again = graphics_row("mode", "Again");
        assert!(rows.register_graphics_row(again).is_err());
        let again = graphics_row("bloom", "Again");
        assert!(rows.register_game_row(again.clone()).is_err());
        assert!(rows.register_graphics_row(again).is_err());
    }

    #[test]
    fn graphics_rows_are_checked_as_game_rows_are() {
        let mut rows = GameRows::default();
        let mut invalid = graphics_row("ao", "AO");
        invalid.default = "missing".into();
        assert!(rows.register_graphics_row(invalid).is_err());
        let spaced = graphics_row("a o", "AO");
        assert_eq!(
            rows.register_graphics_row(spaced.clone()).unwrap_err(),
            rows.register_game_row(spaced).unwrap_err()
        );
    }

    #[test]
    fn graphics_rows_show_under_preset_in_registration_order() {
        let scratch = Scratch::new("graphics-rows-order");
        let mut app = screen_app(&scratch);
        register_graphics_rows(&mut app, 2);
        open(&mut app);
        assert!(!tab_labels(&app).contains(&"Game".to_owned()));
        keyboard_graphics_tab(&mut app);
        let labels = [0, 1, 2, 3, 4].map(|index| row_label(&mut app, index));
        assert_eq!(
            labels,
            ["Preset", "Feature 0", "Feature 1", "Apply", "Back"]
        );
    }

    #[test]
    fn an_applied_graphics_row_is_saved_under_its_game_key() {
        let scratch = Scratch::new("graphics-rows-save");
        let mut app = screen_app(&scratch);
        register_graphics_rows(&mut app, 2);
        open(&mut app);
        keyboard_graphics_tab(&mut app);
        for key in [
            KeyCode::ArrowDown,
            KeyCode::ArrowRight,
            KeyCode::ArrowDown,
            KeyCode::ArrowDown,
            KeyCode::Enter,
        ] {
            tap(&mut app, key);
        }
        app.update();
        let settings = app.world().resource::<Settings>();
        assert_eq!(settings.game_value("gfx.0"), Some("europe"));
        assert_eq!(settings.game_value("gfx.1"), None);
        assert!(scratch.text().contains("game.gfx.0 = europe\n"));
    }

    #[test]
    fn a_graphics_tab_without_rows_does_not_scroll() {
        let scratch = Scratch::new("graphics-tab-plain");
        let mut app = screen_app(&scratch);
        open(&mut app);
        keyboard_graphics_tab(&mut app);
        assert_eq!(scrolling_lists(&mut app), 0);
    }

    #[test]
    fn long_graphics_list_scrolls_to_the_selected_row_on_a_small_window() {
        const ROW_COUNT: usize = 24;
        let scratch = Scratch::new("long-graphics-list");
        let size = uvec2(640, 360);
        let plugin = plugin_for_test(&scratch).screen(ScreenStyle::default());
        let mut app = pointer_app_with(plugin, size);
        register_graphics_rows(&mut app, ROW_COUNT);
        open(&mut app);
        keyboard_graphics_tab(&mut app);

        // Preset is row 0, so the last feature is row ROW_COUNT.
        for index in 1..=ROW_COUNT {
            tap(&mut app, KeyCode::ArrowDown);
            let viewport = list_viewport(&mut app);
            let view = bounds(&app, viewport);
            let row = button_bounds(&mut app, Target::Row(index));
            assert!(
                row.min.y >= view.min.y - 1.0 && row.max.y <= view.max.y + 1.0,
                "selected row {index}: {row:?} is outside {view:?}"
            );
        }
        assert!(scroll_y(&mut app) > 0.0);
        for action in [Target::Row(ROW_COUNT + 1), Target::Row(ROW_COUNT + 2)] {
            let rect = button_bounds(&mut app, action);
            assert!(rect.max.y <= size.y as f32, "{action:?}: {rect:?}");
        }
        tap(&mut app, KeyCode::ArrowRight);
        let apply = centre(&mut app, Target::Row(ROW_COUNT + 1));
        press_and_release(&mut app, apply);
        app.update();
        let settings = app.world().resource::<Settings>();
        assert_eq!(settings.game_value("gfx.23"), Some("europe"));
    }

    #[test]
    fn the_wheel_scrolls_a_long_graphics_list() {
        let scratch = Scratch::new("graphics-wheel");
        let plugin = plugin_for_test(&scratch).screen(ScreenStyle::default());
        let mut app = pointer_app_with(plugin, uvec2(640, 360));
        register_graphics_rows(&mut app, 24);
        open(&mut app);
        keyboard_graphics_tab(&mut app);
        let first = button_bounds(&mut app, Target::Row(0));
        move_to(&mut app, first.center());
        scroll(&mut app, -4.0);
        assert!(scroll_y(&mut app) > 0.0);
        assert!(button_bounds(&mut app, Target::Row(0)).min.y < first.min.y);
    }

    fn feature_row(key: &str, choices: [&str; 2]) -> GameRow {
        GameRow {
            key: key.into(),
            label: key.into(),
            choices: choices
                .into_iter()
                .map(|value| GameChoice {
                    value: value.into(),
                    label: value.into(),
                })
                .collect(),
            default: choices[0].into(),
        }
    }

    /// The screen over `preset_plugin`, with its two rows (`bloom`, on by
    /// default, and `ao`, off) shown on the Graphics tab.
    fn open_preset_screen(plugin: SettingsPlugin<TestAction>) -> App {
        let mut app = screen_app_with(plugin.screen(ScreenStyle::default()));
        let mut rows = app.world_mut().resource_mut::<GameRows>();
        for row in [
            feature_row("bloom", ["on", "off"]),
            feature_row("ao", ["off", "high"]),
        ] {
            rows.register_graphics_row(row).unwrap();
        }
        open(&mut app);
        keyboard_graphics_tab(&mut app);
        app
    }

    /// The Preset row and both feature rows, as shown.
    fn graphics_values(app: &mut App) -> [String; 3] {
        [0, 1, 2].map(|row| row_text(app, row).0)
    }

    fn taps(app: &mut App, keys: &[KeyCode]) {
        for &key in keys {
            tap(app, key);
        }
    }

    /// From the Preset row to Apply, press it, and come back.
    fn apply_from_preset_row(app: &mut App) {
        use KeyCode::{ArrowDown, ArrowUp, Enter};
        taps(app, &[ArrowDown, ArrowDown, ArrowDown, Enter]);
        taps(app, &[ArrowUp, ArrowUp, ArrowUp]);
        app.update();
    }

    /// The file of `preset_plugin` with nothing else changed, around these lines.
    fn preset_file(preset: &str, game_lines: &str) -> String {
        format!(
            "# Written by the game; safe to edit while it is not running.\n\
             version = 1\n\
             display.mode = windowed\n\
             display.size = 1280x720\n\
             display.vsync = on\n\
             volume.master = 1.00\n\
             volume.music = 1.00\n\
             graphics.preset = {preset}\n\
             keys.jump = Space\n\
             keys.crouch = KeyC\n\
             keys.drive.forward = KeyW\n{game_lines}"
        )
    }

    #[test]
    fn the_file_keeps_the_players_own_values_through_the_presets() {
        use KeyCode::{ArrowDown, ArrowLeft, ArrowRight, ArrowUp};
        let scratch = Scratch::new("preset-file-bytes");
        let mut app = open_preset_screen(preset_plugin(&scratch));

        tap(&mut app, ArrowRight);
        apply_from_preset_row(&mut app);
        assert_eq!(scratch.text(), preset_file("Low", ""));

        taps(&mut app, &[ArrowDown, ArrowRight, ArrowUp]);
        assert_eq!(graphics_values(&mut app), ["Custom", "on", "off"]);
        apply_from_preset_row(&mut app);
        let own = "game.bloom = on\ngame.ao = off\n";
        assert_eq!(scratch.text(), preset_file("Custom", own));

        taps(&mut app, &[ArrowLeft, ArrowLeft]);
        assert_eq!(graphics_values(&mut app), ["Low", "off", "off"]);
        apply_from_preset_row(&mut app);
        assert_eq!(scratch.text(), preset_file("Low", own));
    }

    #[test]
    fn a_custom_setup_made_in_the_menu_is_there_after_a_restart() {
        use KeyCode::{ArrowDown, ArrowRight, ArrowUp};
        let scratch = Scratch::new("preset-restart");
        let mut app = open_preset_screen(preset_plugin(&scratch));
        // High, then ao turned off.
        taps(&mut app, &[ArrowRight, ArrowRight, ArrowDown, ArrowDown]);
        taps(&mut app, &[ArrowRight, ArrowUp, ArrowUp]);
        apply_from_preset_row(&mut app);
        drop(app);

        let mut again = open_preset_screen(preset_plugin(&scratch));
        assert_eq!(graphics_values(&mut again), ["Custom", "on", "off"]);
        let settings = again.world().resource::<Settings>();
        assert_eq!(settings.game_value("bloom"), Some("on"));
        assert_eq!(settings.game_value("ao"), Some("off"));
    }

    #[test]
    fn a_preset_value_its_row_does_not_offer_shows_the_default_on_screen() {
        let scratch = Scratch::new("preset-bad-value");
        let plugin = plugin_for_test(&scratch).graphics_preset_values("Low", &[("ao", "huge")]);
        let mut app = open_preset_screen(plugin);
        tap(&mut app, KeyCode::ArrowRight);
        assert_eq!(graphics_values(&mut app), ["Low", "on", "off"]);
    }

    #[test]
    fn opening_settings_reports_a_preset_value_its_row_does_not_offer() {
        let scratch = Scratch::new("preset-bad-value-warns");
        let plugin = plugin_for_test(&scratch).graphics_preset_values("Low", &[("ao", "huge")]);
        let app = open_preset_screen(plugin);
        let warned: Vec<_> = app.world().resource::<WarnedProblems>().0.iter().collect();
        assert_eq!(warned.len(), 1);
        assert!(warned[0].contains("Low sets game.ao = huge"), "{warned:?}");
    }

    #[test]
    fn a_preset_problem_is_reported_once() {
        let mut warned = WarnedProblems::default();
        let problems = || vec!["one".to_owned(), "two".to_owned()];
        assert_eq!(warned.take_new(problems()), problems());
        assert!(warned.take_new(problems()).is_empty());
    }

    #[test]
    fn without_the_new_calls_the_graphics_tab_and_file_are_as_before() {
        use KeyCode::{ArrowDown, ArrowRight, Enter};
        let scratch = Scratch::new("presets-unused");
        let mut app = screen_app(&scratch);
        open(&mut app);
        keyboard_graphics_tab(&mut app);
        let labels = [0, 1, 2].map(|index| row_label(&mut app, index));
        assert_eq!(labels, ["Preset", "Apply", "Back"]);
        let shown = [(); 3].map(|()| {
            tap(&mut app, ArrowRight);
            row_text(&mut app, 0).0
        });
        assert_eq!(shown, ["Low", "High", "Auto"]);
        taps(&mut app, &[ArrowRight, ArrowDown, Enter]);
        app.update();
        assert_eq!(scratch.text(), preset_file("Low", ""));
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
    pub(in crate::plugin) fn tap(app: &mut App, key_code: KeyCode) {
        key(app, key_code, ButtonState::Pressed);
        app.update();
        key(app, key_code, ButtonState::Released);
        app.update();
    }

    /// The button with this target.
    fn button(app: &mut App, target: Target) -> Entity {
        let world = app.world_mut();
        let mut buttons = world.query::<(Entity, &Target)>();
        buttons
            .iter(world)
            .find_map(|(entity, button)| (*button == target).then_some(entity))
            .unwrap_or_else(|| panic!("no button {target:?}"))
    }

    /// Clicks the button with this target, as picking would report it, and
    /// runs a frame.
    fn click(app: &mut App, target: Target) {
        click_with(app, target, PointerButton::Primary);
    }

    fn click_with(app: &mut App, target: Target, pointer_button: PointerButton) {
        let entity = button(app, target);
        app.world_mut().trigger(click_event(entity, pointer_button));
        app.update();
    }

    fn click_event(entity: Entity, button: PointerButton) -> PointerClick {
        let nowhere = NormalizedRenderTarget::None {
            width: 0,
            height: 0,
        };
        let location = Location {
            target: nowhere,
            position: Vec2::ZERO,
        };
        PointerClick {
            entity,
            pointer: Pointer::new(PointerId::Mouse, location),
            button,
            hit: HitData::new(Entity::PLACEHOLDER, 0.0, None, None),
            duration: Duration::ZERO,
            count: 1,
        }
    }

    /// The screen in a 1280x720 window with a camera, UI layout and picking,
    /// headless: what `DefaultPlugins` gives it, without winit and a renderer.
    fn pointer_app(scratch: &Scratch) -> App {
        pointer_app_with(
            plugin_for_test(scratch).screen(ScreenStyle::default()),
            uvec2(1280, 720),
        )
    }

    pub(in crate::plugin) fn pointer_app_with<M>(plugins: impl Plugins<M>, size: UVec2) -> App {
        let window = WindowPlugin {
            primary_window: Some(Window {
                resolution: (size.x, size.y).into(),
                ..default()
            }),
            exit_condition: ExitCondition::DontExit,
            ..default()
        };
        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            InputPlugin,
            window,
            AssetPlugin::default(),
            ImagePlugin::default(),
            TextureAtlasPlugin,
            MeshPlugin,
            TransformPlugin,
            CameraPlugin,
            TextPlugin,
            UiPlugin,
            DefaultPickingPlugins,
        ))
        .add_plugins(plugins);
        // The size of its window, which the renderer would tell it.
        let target_info = Some(RenderTargetInfo {
            physical_size: size,
            scale_factor: 1.0,
        });
        app.world_mut().spawn(Camera {
            computed: ComputedCameraValues {
                target_info,
                ..default()
            },
            ..default()
        });
        app.update();
        app
    }

    pub(in crate::plugin) fn primary_window(app: &mut App) -> Entity {
        let world = app.world_mut();
        let mut windows = world.query_filtered::<Entity, With<PrimaryWindow>>();
        windows.single(world).expect("one window")
    }

    pub(in crate::plugin) fn move_to(app: &mut App, position: Vec2) {
        let window = primary_window(app);
        app.world_mut()
            .write_message(WindowEvent::CursorMoved(CursorMoved {
                window,
                position,
                delta: None,
            }));
        app.update();
    }

    /// A mouse button going down or up for a frame, as winit reports it.
    pub(in crate::plugin) fn mouse(app: &mut App, button: MouseButton, state: ButtonState) {
        let input = MouseButtonInput {
            button,
            state,
            window: primary_window(app),
        };
        app.world_mut()
            .write_message(WindowEvent::MouseButtonInput(input));
        app.world_mut().write_message(input);
        app.update();
    }

    pub(in crate::plugin) fn press_and_release(app: &mut App, position: Vec2) {
        move_to(app, position);
        click_here(app);
    }

    /// A left click where the pointer is.
    pub(in crate::plugin) fn click_here(app: &mut App) {
        mouse(app, MouseButton::Left, ButtonState::Pressed);
        mouse(app, MouseButton::Left, ButtonState::Released);
    }

    /// A wheel turn over the cursor's position, for a frame.
    fn scroll(app: &mut App, lines: f32) {
        let window = primary_window(app);
        app.world_mut()
            .write_message(WindowEvent::MouseWheel(MouseWheel {
                unit: MouseScrollUnit::Line,
                x: 0.0,
                y: lines,
                window,
                phase: TouchPhase::Moved,
            }));
        app.update();
    }

    fn pointer_click(app: &mut App, target: Target) {
        let position = centre(app, target);
        press_and_release(app, position);
    }

    /// Where the button with this target is laid out.
    fn centre(app: &mut App, target: Target) -> Vec2 {
        let entity = button(app, target);
        let transform = app.world().get::<UiGlobalTransform>(entity);
        transform.expect("laid out").translation
    }

    /// Three groups of nine actions, as in a game with a long Controls tab.
    fn long_controls(scratch: &Scratch, size: UVec2) -> App {
        long_controls_with_style(scratch, size, ScreenStyle::default(), 1.0)
    }

    fn long_controls_with_style(
        scratch: &Scratch,
        size: UVec2,
        style: ScreenStyle,
        scale: f32,
    ) -> App {
        let mut plugin = SettingsPlugin::new("test-game")
            .file(scratch.file())
            .defaults(crate::values::Defaults {
                display: DisplaySettings {
                    size: PixelSize {
                        width: size.x,
                        height: size.y,
                    },
                    ..default()
                },
                ..default()
            })
            .screen(style);
        let keys = [
            KeyCode::KeyA,
            KeyCode::KeyB,
            KeyCode::KeyC,
            KeyCode::KeyD,
            KeyCode::KeyE,
            KeyCode::KeyF,
            KeyCode::KeyG,
            KeyCode::KeyH,
            KeyCode::KeyI,
        ];
        for (group, label) in ["On foot", "View", "In a vehicle"].into_iter().enumerate() {
            for (i, key) in keys.into_iter().enumerate() {
                let action = group * keys.len() + i;
                plugin = plugin.action_in(
                    label,
                    &format!("action.{action}"),
                    action,
                    Binding::Key(key),
                );
            }
        }
        let mut app = pointer_app_with(plugin, size);
        app.insert_resource(UiScale(scale));
        open(&mut app);
        click(&mut app, Target::Tab(Tab::Controls));
        app
    }

    pub(in crate::plugin) fn bounds(app: &App, entity: Entity) -> Rect {
        let world = app.world();
        let node = world.get::<ComputedNode>(entity).expect("laid out");
        let transform = world.get::<UiGlobalTransform>(entity).expect("laid out");
        assert!(
            node.size().x > 0.0 && node.size().y > 0.0,
            "{entity}: {node:?}"
        );
        Rect::from_center_size(transform.translation, node.size())
    }

    fn button_bounds(app: &mut App, target: Target) -> Rect {
        let entity = button(app, target);
        bounds(app, entity)
    }

    fn list_viewport(app: &mut App) -> Entity {
        let world = app.world_mut();
        let mut nodes = world.query::<(Entity, &Node)>();
        nodes
            .iter(world)
            .find_map(|(entity, node)| (node.overflow == Overflow::scroll_y()).then_some(entity))
            .expect("scrolling settings list")
    }

    fn scroll_y(app: &mut App) -> f32 {
        let viewport = list_viewport(app);
        app.world().get::<ScrollPosition>(viewport).unwrap().y
    }

    // The game fits five rows (four with a message) and leaves room for the ring.
    fn fit_rows(
        screen: Option<Res<Screen<usize>>>,
        children: Query<&Children>,
        mut nodes: Query<&mut Node>,
    ) {
        let Some(screen) = screen else { return };
        let Some((tab, viewport)) = screen.viewport else {
            return;
        };
        let message = matches!(&screen.drawn_note, Some(Note::Plain(text)) if !text.is_empty());
        let mut view = nodes.get_mut(viewport).unwrap();
        view.height = px(if message { 204 } else { 252 });
        view.flex_shrink = 0.0;
        let column = children.get(viewport).unwrap()[0];
        nodes.get_mut(column).unwrap().padding = UiRect::vertical(px(8));
        for (i, &row) in children.get(column).unwrap().into_iter().enumerate() {
            let mut node = nodes.get_mut(row).unwrap();
            node.height = px(match (tab, i) {
                (Tab::Controls, 0) => 32,
                (Tab::Controls, 10) => 44,
                _ => 36,
            });
            node.flex_shrink = 0.0;
        }
    }

    fn whole_rows_app(scratch: &Scratch, scale: f32) -> App {
        let mut raised = raised_fixture(8.);
        raised.shadows[0].blur_radius = px(22);
        let style = ScreenStyle {
            whole_rows: true,
            row_gap: 12.,
            focus_outline: Some(Outline::new(px(2), px(3), Color::WHITE)),
            selection: Some(SelectionLook {
                raised,
                background: Color::WHITE,
                text: Color::BLACK,
            }),
            ..default()
        };
        let mut plugin = SettingsPlugin::new("test-game")
            .file(scratch.file())
            .screen(style);
        let keys = [
            KeyCode::KeyA,
            KeyCode::KeyB,
            KeyCode::KeyC,
            KeyCode::KeyD,
            KeyCode::KeyE,
            KeyCode::KeyF,
            KeyCode::KeyG,
            KeyCode::KeyH,
            KeyCode::KeyI,
        ];
        for (i, key) in keys.into_iter().enumerate() {
            plugin = plugin.action_in("Group", &format!("action.{i}"), i, Binding::Key(key));
        }
        let mut app = pointer_app_with(plugin, uvec2(2560, 1800));
        app.insert_resource(UiScale(scale))
            .add_systems(PostUpdate, fit_rows.before(UiSystems::Layout));
        for i in 0..10 {
            let mut row = game_row();
            row.key = format!("mode.{i}");
            app.world_mut()
                .resource_mut::<GameRows>()
                .register_game_row(row)
                .unwrap();
        }
        open(&mut app);
        let tab = centre(&mut app, Target::Tab(Tab::Controls));
        press_and_release(&mut app, tab);
        app.update();
        app
    }

    fn assert_whole(app: &mut App, index: usize) {
        assert_eq!(
            app.world().resource::<Screen<usize>>().menu.selected(),
            index
        );
        let viewport = list_viewport(app);
        let view = bounds(app, viewport);
        let row = button_bounds(app, Target::Row(index));
        let padding = 8. * app.world().resource::<UiScale>().0;
        assert!(
            row.min.y >= view.min.y + padding && row.max.y <= view.max.y - padding,
            "row {index} {row:?} outside {view:?} with padding {padding}"
        );
    }

    #[test]
    fn whole_rows_keys_move_once_and_reselecting_controls_reveals_the_first_binding() {
        let scratch = Scratch::new("whole_rows_keys");
        for scale in [1., 2.] {
            let mut app = whole_rows_app(&scratch, scale);
            for (key, index) in (2..=10)
                .map(|i| (KeyCode::ArrowDown, i))
                .chain((1..10).rev().map(|i| (KeyCode::ArrowUp, i)))
            {
                let before = scroll_y(&mut app);
                tap(&mut app, key);
                assert_whole(&mut app, index);
                let after = scroll_y(&mut app);
                assert!((after - before).abs() <= 48.);
                assert!(after == 0. || (after - 44.) % 48. == 0.);
                let viewport = list_viewport(&mut app);
                let changed = |app: &mut App| {
                    let world = app.world_mut();
                    world
                        .query::<Ref<ScrollPosition>>()
                        .get(world, viewport)
                        .unwrap()
                        .last_changed()
                };
                let tick = changed(&mut app);
                app.update();
                app.update();
                assert_eq!(changed(&mut app), tick);
                assert_whole(&mut app, index);
            }
            for _ in 0..9 {
                tap(&mut app, KeyCode::ArrowDown);
            }
            let tab = centre(&mut app, Target::Tab(Tab::Controls));
            press_and_release(&mut app, tab);
            tap(&mut app, KeyCode::Enter);
            assert_whole(&mut app, 1);
            assert!(app.world().resource::<Screen<usize>>().capture.is_some());
        }
    }

    #[test]
    fn whole_rows_click_and_hover_then_enter_keep_the_last_visible_binding() {
        let scratch = Scratch::new("whole_rows_capture");
        for scale in [1., 2.] {
            let mut app = whole_rows_app(&scratch, scale);
            let last = centre(&mut app, Target::Row(4));
            press_and_release(&mut app, last);
            app.update();
            assert_whole(&mut app, 4);
            assert_eq!(scroll_y(&mut app), 44.);
            tap(&mut app, KeyCode::Escape);
            tap(&mut app, KeyCode::ArrowUp);
            let last = centre(&mut app, Target::Row(5));
            move_to(&mut app, last);
            assert_whole(&mut app, 5);
            tap(&mut app, KeyCode::Enter);
            assert_whole(&mut app, 5);
            assert_eq!(scroll_y(&mut app), 92.);
        }
    }

    pub(in crate::plugin) fn trackpad(app: &mut App, y: f32) {
        trackpad_delta(app, 0., y);
    }

    fn trackpad_delta(app: &mut App, x: f32, y: f32) {
        let window = primary_window(app);
        send(
            app,
            WindowEvent::MouseWheel(MouseWheel {
                unit: MouseScrollUnit::Pixel,
                x,
                y,
                window,
                phase: TouchPhase::Moved,
            }),
        );
    }

    #[test]
    fn whole_rows_wheel_and_down_share_a_frame() {
        let scratch = Scratch::new("whole_rows_wheel_and_down");
        for scale in [1., 2.] {
            let mut app = whole_rows_app(&scratch, scale);
            let first = centre(&mut app, Target::Row(1));
            move_to(&mut app, first);
            key(&mut app, KeyCode::ArrowDown, ButtonState::Pressed);
            trackpad(&mut app, -48.);
            key(&mut app, KeyCode::ArrowDown, ButtonState::Released);
            app.update();
            assert_eq!(scroll_y(&mut app), 44.);
            assert_whole(&mut app, 2);
        }
    }

    fn capture_prompt(app: &mut App, text: &str) {
        app.world_mut()
            .resource_mut::<ScreenStyle>()
            .texts
            .press_a_key = text.into();
    }

    #[test]
    fn whole_rows_follow_capture_through_small_scrolls_and_row_growth() {
        let scratch = Scratch::new("whole_rows_capture_growth");
        for scale in [1., 2.] {
            for (x, y) in [(0., -1.), (48., 0.)] {
                let mut app = whole_rows_app(&scratch, scale);
                capture_prompt(&mut app, "");
                app.update();
                let last = centre(&mut app, Target::Row(4));
                press_and_release(&mut app, last);
                assert_eq!(scroll_y(&mut app), 0.);
                capture_prompt(&mut app, "Waiting");
                trackpad_delta(&mut app, x, y);
                app.update();
                assert_whole(&mut app, 4);
                assert_eq!(scroll_y(&mut app), 44.);

                let viewport = list_viewport(&mut app);
                let column = app.world().get::<Children>(viewport).unwrap()[0];
                let earlier = app.world().get::<Children>(column).unwrap()[2];
                app.world_mut().get_mut::<Node>(earlier).unwrap().min_height = px(60);
                app.update();
                app.update();
                assert!(app.world().resource::<Screen<usize>>().capture.is_some());
                assert_whole(&mut app, 4);
                assert_eq!(scroll_y(&mut app), 92.);
            }
        }
    }

    #[test]
    fn whole_rows_accumulate_and_reverse_at_both_ends_under_a_resting_pointer() {
        let scratch = Scratch::new("whole_rows_trackpad");
        for scale in [1., 2.] {
            let mut app = whole_rows_app(&scratch, scale);
            let at = centre(&mut app, Target::Row(2));
            move_to(&mut app, at);
            assert_whole(&mut app, 2);
            for (direction, end) in [(1., 0.), (-1., 284.)] {
                for delta in [-20., 20., -10.] {
                    trackpad(&mut app, direction * delta);
                }
                assert_eq!(scroll_y(&mut app), end);
                app.update();
                trackpad(&mut app, direction * -16.);
                assert_ne!(scroll_y(&mut app), end);
                scroll(&mut app, -100.);
                app.update();
                assert_eq!(scroll_y(&mut app), 284.);
                assert_eq!(app.world().resource::<Screen<usize>>().menu.selected(), 2);
            }
        }
    }

    #[test]
    fn whole_rows_keep_the_last_row_visible_when_resizing_after_a_small_scroll() {
        let scratch = Scratch::new("whole_rows_resize_after_scroll");
        for scale in [1., 2.] {
            let mut app = whole_rows_app(&scratch, scale);
            let first = centre(&mut app, Target::Row(1));
            move_to(&mut app, first);
            for _ in 1..10 {
                tap(&mut app, KeyCode::ArrowDown);
            }
            let viewport = list_viewport(&mut app);
            app.world_mut()
                .get_mut::<Node>(viewport)
                .unwrap()
                .min_height = px(268);
            app.update();
            app.update();
            assert_whole(&mut app, 10);
            assert_eq!(scroll_y(&mut app), 268.);
            trackpad(&mut app, 15.);
            assert_eq!(app.world().resource::<Screen<usize>>().scroll.wheel_y, 253.);
            assert_eq!(scroll_y(&mut app), 268.);

            app.world_mut()
                .get_mut::<Node>(viewport)
                .unwrap()
                .min_height = px(264);
            app.update();
            app.update();
            assert_eq!(scroll_y(&mut app), 272.);
            assert_whole(&mut app, 10);
        }
    }

    #[test]
    fn whole_rows_resize_during_capture_follows_only_a_visible_selection() {
        let scratch = Scratch::new("whole_rows_resize");
        for scale in [1., 2.] {
            let mut app = whole_rows_app(&scratch, scale);
            let message = |app: &mut App, text: &str| {
                capture_prompt(app, text);
                app.update();
                app.update();
            };
            message(&mut app, "");
            let last = centre(&mut app, Target::Row(4));
            press_and_release(&mut app, last);
            assert_eq!(scroll_y(&mut app), 0.);
            message(&mut app, "Press a key");
            assert_whole(&mut app, 4);
            assert_eq!(scroll_y(&mut app), 44.);
            let viewport = list_viewport(&mut app);
            let at = bounds(&app, viewport).center();
            move_to(&mut app, at);
            trackpad(&mut app, -192.);
            app.update();
            assert_eq!(scroll_y(&mut app), 236.);
            for text in ["", "Waiting", ""] {
                message(&mut app, text);
                assert_eq!(scroll_y(&mut app), 236.);
            }
            tap(&mut app, KeyCode::Escape);
            assert_whole(&mut app, 4);
            tap(&mut app, KeyCode::Tab);
            assert_whole(&mut app, 0);
            assert_eq!(scroll_y(&mut app), 0.);
            for _ in 0..5 {
                tap(&mut app, KeyCode::ArrowDown);
            }
            assert_whole(&mut app, 5);
            assert_eq!(scroll_y(&mut app), 48.);
            for _ in 0..4 {
                tap(&mut app, KeyCode::ArrowDown);
            }
            assert_whole(&mut app, 9);
            app.world_mut().resource_mut::<ScreenStyle>().row_gap = 16.;
            app.update();
            app.update();
            assert_whole(&mut app, 9);
            // The new end is between row tops and is the smallest possible move.
            assert_eq!(scroll_y(&mut app), 268.);
        }
    }

    #[test]
    fn long_game_list_keeps_chrome_and_keyboard_selection_visible() {
        const ROW_COUNT: usize = 24;
        let scratch = Scratch::new("long-game-list");
        let size = uvec2(640, 360);
        let plugin = plugin_for_test(&scratch).screen(ScreenStyle::default());
        let mut app = pointer_app_with(plugin, size);
        let mut game_rows = app.world_mut().resource_mut::<GameRows>();
        for index in 0..ROW_COUNT {
            let mut row = game_row();
            row.key = format!("mode.{index}");
            row.label = format!("Game option {index}");
            game_rows.register_game_row(row).unwrap();
        }
        open(&mut app);
        keyboard_game_tab(&mut app);

        let apply = Target::Row(ROW_COUNT);
        let back = Target::Row(ROW_COUNT + 1);
        let tabs = app.world().resource::<Screen<TestAction>>().menu.tabs();
        for target in [apply, back]
            .into_iter()
            .chain(tabs.into_iter().map(Target::Tab))
        {
            let rect = button_bounds(&mut app, target);
            assert!(
                rect.min.cmpge(Vec2::ZERO).all() && rect.max.cmple(size.as_vec2()).all(),
                "{target:?} is outside the window: {rect:?}"
            );
        }
        let viewport = list_viewport(&mut app);
        let view = bounds(&app, viewport);
        let tab = button_bounds(&mut app, Target::Tab(Tab::Game));
        let apply_bounds = button_bounds(&mut app, apply);
        assert!(tab.max.y <= view.min.y && view.max.y <= apply_bounds.min.y);

        for index in 0..ROW_COUNT {
            assert_eq!(
                app.world().resource::<Screen<TestAction>>().menu.selected(),
                index
            );
            let row = button_bounds(&mut app, Target::Row(index));
            assert!(
                row.min.y >= view.min.y - 1.0 && row.max.y <= view.max.y + 1.0,
                "selected row {index}: {row:?} is outside {view:?}"
            );
            if index + 1 < ROW_COUNT {
                tap(&mut app, KeyCode::ArrowDown);
            }
        }
        tap(&mut app, KeyCode::ArrowRight);
        press_and_release(&mut app, apply_bounds.center());
        app.update();
        assert_eq!(
            app.world().resource::<Settings>().game_value("mode.23"),
            Some("europe")
        );
        let back_at = centre(&mut app, back);
        press_and_release(&mut app, back_at);
        assert!(!is_open(&mut app));
    }

    #[test]
    fn long_controls_keeps_fixed_parts_inside_both_window_sizes() {
        for size in [uvec2(1280, 720), uvec2(640, 360)] {
            let scratch = Scratch::new(&format!("long_controls_keeps_fixed_parts_inside_{size}"));
            let mut app = long_controls(&scratch, size);
            let tabs = app.world().resource::<Screen<usize>>().menu.tabs();
            for target in tabs
                .into_iter()
                .map(Target::Tab)
                .chain([Target::Row(31), Target::Row(32)])
            {
                let rect = button_bounds(&mut app, target);
                assert!(
                    rect.min.cmpge(Vec2::ZERO).all() && rect.max.cmple(size.as_vec2()).all(),
                    "{size}: {target:?} is outside the window: {rect:?}"
                );
            }
            let panel = app.world().resource::<Screen<usize>>().body;
            let panel = app.world().get::<ChildOf>(panel).unwrap().parent();
            let rect = bounds(&app, panel);
            assert!(rect.min.cmpge(Vec2::ZERO).all() && rect.max.cmple(size.as_vec2()).all());
            let viewport = list_viewport(&mut app);
            let view = bounds(&app, viewport);
            let tabs = button_bounds(&mut app, Target::Tab(Tab::Controls));
            let apply = button_bounds(&mut app, Target::Row(31));
            assert!(tabs.max.y <= view.min.y && view.max.y <= apply.min.y);
            let computed = app.world().get::<ComputedNode>(viewport).unwrap();
            assert!(computed.content_size().y > computed.size().y);
            // The capture prompt also has room, and Apply really is reachable.
            tap(&mut app, KeyCode::Enter);
            let note = app.world().resource::<Screen<usize>>().note;
            let note = bounds(&app, note);
            assert!(note.min.cmpge(Vec2::ZERO).all() && note.max.cmple(size.as_vec2()).all());
            tap(&mut app, KeyCode::KeyZ);
            assert!(shows(&mut app, "Z"));
            let apply = centre(&mut app, Target::Row(31));
            press_and_release(&mut app, apply);
            app.update();
            assert_eq!(
                app.world().resource::<Bindings<usize>>().binding(0),
                Binding::Key(KeyCode::KeyZ)
            );
            assert!(is_open(&mut app));
            let back = centre(&mut app, Target::Row(32));
            press_and_release(&mut app, back);
            assert!(!is_open(&mut app));
        }
    }

    fn assert_selected_visible(app: &mut App) {
        let selected = app.world().resource::<Screen<usize>>().menu.selected();
        // Apply and Back are fixed, not in the scrolling list.
        if selected >= 31 {
            return;
        }
        let viewport = list_viewport(app);
        let view = bounds(app, viewport);
        let row = button_bounds(app, Target::Row(selected));
        assert!(
            row.min.y >= view.min.y - 1.0 && row.max.y <= view.max.y + 1.0,
            "row {selected}: {row:?} is outside {view:?}"
        );
    }

    #[test]
    fn long_controls_keyboard_follows_selection_down_and_up() {
        let scratch = Scratch::new("long_controls_keyboard_follows_selection_down_and_up");
        for size in [uvec2(1280, 720), uvec2(640, 360)] {
            let mut app = long_controls(&scratch, size);
            assert_selected_visible(&mut app);
            // Down through the actions, skipping headers, to Reset all.
            for _ in 0..27 {
                tap(&mut app, KeyCode::ArrowDown);
                assert_selected_visible(&mut app);
            }
            let bottom_offset = scroll_y(&mut app);
            assert!(bottom_offset > 0.0);
            assert_eq!(app.world().resource::<Screen<usize>>().menu.selected(), 30);
            // Across the fixed buttons and back to the list.
            for key in [
                KeyCode::ArrowDown,
                KeyCode::ArrowDown,
                KeyCode::ArrowUp,
                KeyCode::ArrowUp,
            ] {
                tap(&mut app, key);
                assert_selected_visible(&mut app);
            }
            for _ in 0..27 {
                tap(&mut app, KeyCode::ArrowUp);
                assert_selected_visible(&mut app);
            }
            assert_eq!(app.world().resource::<Screen<usize>>().menu.selected(), 1);
            assert!(scroll_y(&mut app) < bottom_offset);
        }
    }

    #[test]
    fn selected_controls_keep_focus_and_shadow_clearance_at_both_scroll_ends() {
        // Keep the list's logical height the same so the full chrome fits at both scales.
        for (scale, size) in [(1.0, uvec2(1280, 720)), (2.0, uvec2(2560, 1440))] {
            let scratch = Scratch::new(&format!("controls_chrome_clearance_{scale}"));
            let outline = Outline::new(px(2), px(3), Color::WHITE);
            let style = ScreenStyle {
                selection: Some(SelectionLook {
                    raised: raised_fixture(8.),
                    background: Color::WHITE,
                    text: Color::BLACK,
                }),
                focus_outline: Some(outline),
                button_node: Node {
                    border: UiRect::all(px(1)),
                    ..default()
                },
                motion: quick_motion(),
                ..default()
            };
            let mut app = long_controls_with_style(&scratch, size, style, scale);

            let assert_clearance = |app: &mut App, selected, clearance| {
                assert_eq!(
                    app.world().resource::<Screen<usize>>().menu.selected(),
                    selected
                );
                let hit = button(app, Target::Row(selected));
                let face = lift_face(app, hit);
                assert_eq!(app.world().get::<Outline>(face), Some(&outline));
                let row = bounds(app, hit);
                let viewport = list_viewport(app);
                let view = bounds(app, viewport);
                let node = app.world().get::<ComputedNode>(viewport).unwrap();
                assert_eq!(node.inverse_scale_factor, 1.0 / scale);
                assert!(node.content_size().y > node.size().y);
                let scale_clearance = clearance * scale;
                assert!(row.height() + 2.0 * scale_clearance <= view.height());
                assert!(
                    row.min.y - scale_clearance >= view.min.y - 1.0
                        && row.max.y + scale_clearance <= view.max.y + 1.0,
                    "scale {scale}, selected row {selected}: row {row:?}, view {view:?}, clearance {scale_clearance}"
                );
            };

            // Click opens Controls with mouse focus. Use navigation to reveal the first binding.
            tap(&mut app, KeyCode::ArrowDown);
            tap(&mut app, KeyCode::ArrowUp);
            // The dominant shadow reaches 17 + 3 * 31 pixels, with 2 pixels of lift.
            assert_clearance(&mut app, 1, 112.0);
            let top_offset = scroll_y(&mut app);
            for _ in 0..27 {
                tap(&mut app, KeyCode::ArrowDown);
            }
            assert_clearance(&mut app, 30, 112.0);
            assert!(scroll_y(&mut app) > top_offset);

            let viewport = list_viewport(&mut app);
            app.world_mut()
                .resource_mut::<ScreenStyle>()
                .selection
                .as_mut()
                .unwrap()
                .raised
                .shadows[0]
                .blur_radius = px(35);
            app.update();
            app.update();
            assert_ne!(list_viewport(&mut app), viewport);
            assert_clearance(&mut app, 30, 124.0);
        }
    }

    #[test]
    fn long_controls_wheel_moves_only_the_list_and_survives_redraw() {
        let scratch = Scratch::new("long_controls_wheel_moves_only_the_list_and_survives_redraw");
        for size in [uvec2(1280, 720), uvec2(640, 360)] {
            let mut app = long_controls(&scratch, size);
            watch_window(&mut app);
            let tabs = button_bounds(&mut app, Target::Tab(Tab::Controls));
            let apply = button_bounds(&mut app, Target::Row(31));
            let first = button_bounds(&mut app, Target::Row(1));
            move_to(&mut app, first.center());
            scroll(&mut app, -4.0);
            let offset = scroll_y(&mut app);
            assert!(offset > 0.0, "wheel over the list must scroll");
            assert!(button_bounds(&mut app, Target::Row(1)).min.y < first.min.y);
            assert_eq!(button_bounds(&mut app, Target::Tab(Tab::Controls)), tabs);
            assert_eq!(button_bounds(&mut app, Target::Row(31)), apply);
            // Moving the pointer selects another row and rebuilds the contents.
            let viewport = list_viewport(&mut app);
            let view = bounds(&app, viewport);
            move_to(&mut app, view.center());
            assert_eq!(scroll_y(&mut app), offset);
            move_to(&mut app, apply.center());
            scroll(&mut app, -2.0);
            assert_eq!(scroll_y(&mut app), offset, "wheel over fixed buttons");
            move_to(&mut app, view.center());
            scroll(&mut app, 100.0);
            assert_eq!(scroll_y(&mut app), 0.0);
            assert_eq!(button_bounds(&mut app, Target::Row(1)), first);
            assert!(heard_on_window(&app).is_empty());
        }
    }

    #[test]
    fn short_controls_list_does_not_scroll_or_leave_empty_space() {
        let scratch = Scratch::new("short_controls_list_does_not_scroll_or_leave_empty_space");
        let mut app = pointer_app(&scratch);
        open(&mut app);
        click(&mut app, Target::Tab(Tab::Controls));
        let first = button_bounds(&mut app, Target::Row(0));
        let last = button_bounds(&mut app, Target::Row(4)); // Reset all
        let apply = button_bounds(&mut app, Target::Row(5));
        let viewport = list_viewport(&mut app);
        let view = bounds(&app, viewport);
        assert_eq!(view.min.y, first.min.y);
        assert_eq!(view.max.y, last.max.y);
        assert_eq!(apply.min.y - last.max.y, ScreenStyle::default().row_gap);
        let computed = app.world().get::<ComputedNode>(viewport).unwrap();
        assert_eq!(computed.size().y, computed.content_size().y);
        assert_eq!(computed.scrollbar_size, Vec2::ZERO);
        move_to(&mut app, first.center());
        scroll(&mut app, -20.0);
        assert_eq!(scroll_y(&mut app), 0.0);
        assert_eq!(button_bounds(&mut app, Target::Row(0)), first);
    }

    /// Every text on screen.
    fn texts(app: &mut App) -> Vec<String> {
        let world = app.world_mut();
        let mut texts = world.query::<(&Text, Option<&Children>)>();
        texts
            .iter(world)
            .map(|(text, children)| {
                let mut words = text.0.clone();
                for &child in children.into_iter().flatten() {
                    if let Some(span) = world.get::<TextSpan>(child) {
                        words.push_str(&span.0);
                    }
                }
                words
            })
            .collect()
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

    /// A dialog's choice is acted on `.after(DialogSystems::Input)`: the screen it
    /// asks for opens in the next frame, whatever the threads' load (`open_screen`
    /// is ordered before the input; unordered it raced the writer).
    #[test]
    fn a_request_a_dialog_choice_writes_opens_the_screen_in_the_next_frame() {
        let scratch =
            Scratch::new("a_request_a_dialog_choice_writes_opens_the_screen_in_the_next_frame");
        for round in 0..40 {
            let mut app = screen_app(&scratch);
            app.add_systems(
                Update,
                (|mut once: Local<bool>, mut requests: MessageWriter<OpenSettings>| {
                    if !*once {
                        *once = true;
                        requests.write(OpenSettings);
                    }
                })
                .after(DialogSystems::Input),
            );
            app.update();
            assert!(
                !is_open(&mut app),
                "round {round}: opened in the same frame"
            );
            app.update();
            assert!(
                is_open(&mut app),
                "round {round}: not open in the next frame"
            );
        }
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
    fn the_screen_takes_no_reserved_game_key_as_a_binding() {
        let scratch = Scratch::new("the_screen_takes_no_reserved_game_key_as_a_binding");
        let reserved = [Binding::Key(KeyCode::KeyK)];
        let mut app = screen_app_with(
            plugin_for_test(&scratch)
                .screen(ScreenStyle::default())
                .reserve(&reserved),
        );
        open(&mut app);
        for _ in 0..3 {
            tap(&mut app, KeyCode::Tab);
        }
        tap(&mut app, KeyCode::Enter);
        assert!(shows(&mut app, "Press a key (Esc cancels)"));
        // As for a key that is bound by no one, the capture ends on it, and the
        // binding stays as it was.
        tap(&mut app, KeyCode::KeyK);
        assert!(!shows(&mut app, "Press a key (Esc cancels)"));
        for _ in 0..4 {
            tap(&mut app, KeyCode::ArrowDown);
        }
        tap(&mut app, KeyCode::Enter);
        app.update();
        let bindings = app.world().resource::<Bindings<TestAction>>();
        assert_eq!(
            bindings.binding(TestAction::Jump),
            Binding::Key(KeyCode::Space)
        );
        assert!(!scratch.text().contains("KeyK"));
    }

    #[test]
    fn the_screen_says_nothing_when_it_opens() {
        let scratch = Scratch::new("the_screen_says_nothing_when_it_opens");
        let mut app = screen_app(&scratch);
        // The press that opened it is in the opening frame, and is not its own.
        key(&mut app, KeyCode::ArrowDown, ButtonState::Pressed);
        open(&mut app);
        app.update();
        assert!(moves(&mut app).is_empty());
    }

    #[test]
    fn a_key_that_lit_another_row_says_step_and_a_wrap_says_it_too() {
        let scratch = Scratch::new("a_key_that_lit_another_row_says_step_and_a_wrap_says_it_too");
        let mut app = screen_app(&scratch);
        open(&mut app);
        tap(&mut app, KeyCode::ArrowDown);
        assert_eq!(moves(&mut app), [MenuMove::Step]);
        // From the first row up round to the last.
        tap(&mut app, KeyCode::ArrowUp);
        tap(&mut app, KeyCode::ArrowUp);
        assert_eq!(moves(&mut app), [MenuMove::Step; 2]);
    }

    #[test]
    fn changing_a_value_moves_no_focus() {
        let scratch = Scratch::new("changing_a_value_moves_no_focus");
        let mut app = screen_app(&scratch);
        open(&mut app);
        tap(&mut app, KeyCode::ArrowRight);
        tap(&mut app, KeyCode::ArrowLeft);
        assert!(shows(&mut app, "windowed"));
        assert!(moves(&mut app).is_empty());
    }

    #[test]
    fn another_tab_says_tab_by_key_and_by_click_and_the_same_tab_nothing() {
        let scratch = Scratch::new("another_tab_says_tab_by_key_and_by_click");
        let mut app = screen_app(&scratch);
        open(&mut app);
        tap(&mut app, KeyCode::Tab);
        assert_eq!(moves(&mut app), [MenuMove::Tab]);
        click(&mut app, Target::Tab(Tab::Graphics));
        assert_eq!(moves(&mut app), [MenuMove::Tab]);
        click(&mut app, Target::Tab(Tab::Graphics));
        assert!(moves(&mut app).is_empty());
    }

    fn screen_actions(app: &mut App) {
        open(app);
        tap(app, KeyCode::ArrowDown);
        tap(app, KeyCode::Tab);
        tap(app, KeyCode::Enter); // A value row ignores Enter.
        tap(app, KeyCode::ArrowUp); // Wrap from the first audio row to Back.
        tap(app, KeyCode::Enter);
        open(app);
        tap(app, KeyCode::Escape);
    }

    #[test]
    fn widget_moved_follows_the_screen_actions() {
        let scratch = Scratch::new("widget_moved_follows_the_screen_actions");
        let mut app = focus_app(&scratch);
        watch_widgets(&mut app);
        open(&mut app);
        let screen = root(&mut app);
        let expected = |kind| {
            [WidgetMoved {
                widget: screen,
                kind,
            }]
        };
        assert!(widget_moves(&mut app).is_empty());
        click(
            &mut app,
            Target::Step {
                row: 0,
                forward: true,
            },
        );
        assert_eq!(widget_moves(&mut app), expected(MenuMove::Confirm));
        tap(&mut app, KeyCode::ArrowDown);
        assert_eq!(widget_moves(&mut app), expected(MenuMove::Step));
        tap(&mut app, KeyCode::Tab);
        assert_eq!(widget_moves(&mut app), expected(MenuMove::Tab));
        tap(&mut app, KeyCode::Enter);
        assert!(widget_moves(&mut app).is_empty());
        tap(&mut app, KeyCode::ArrowUp);
        assert_eq!(widget_moves(&mut app), expected(MenuMove::Step));
        tap(&mut app, KeyCode::Space);
        assert!(
            is_open(&mut app),
            "Space leaves the selected Back action alone"
        );
        assert!(widget_moves(&mut app).is_empty());
        tap(&mut app, KeyCode::Enter);
        assert!(!is_open(&mut app), "Enter activates Back");
        assert_eq!(widget_moves(&mut app), expected(MenuMove::Confirm));
        open(&mut app);
        let screen = root(&mut app);
        let layer = app.world_mut().spawn_empty().id();
        focus_on(&mut app, layer);
        tap(&mut app, KeyCode::Escape);
        assert!(widget_moves(&mut app).is_empty());
        focus_on(&mut app, screen);
        tap(&mut app, KeyCode::Escape);
        assert_eq!(
            widget_moves(&mut app),
            [WidgetMoved {
                widget: screen,
                kind: MenuMove::Back
            }]
        );
    }

    #[test]
    fn widget_moved_leaves_menu_moved_alone() {
        let scratch = Scratch::new("widget_moved_leaves_menu_moved_alone");
        let mut app = screen_app(&scratch);
        screen_actions(&mut app);
        assert_eq!(
            moves(&mut app),
            [MenuMove::Step, MenuMove::Tab, MenuMove::Step]
        );
    }

    #[test]
    fn widget_moved_reaches_a_reader_in_the_same_frame() {
        use super::super::dialog::tests::{drawn_row, spawn_dialog};
        use crate::{DialogPlugin, DialogRow};
        use bevy::ecs::schedule::SingleThreadedExecutor;
        use bevy::input::InputPlugin;

        let scratch = Scratch::new("widget_moved_reaches_a_reader_in_the_same_frame");
        let mut app = App::new();
        app.edit_schedule(Update, |schedule| {
            schedule.set_executor(SingleThreadedExecutor::new());
        });
        // Make the writers reachable from the first system in the graph so
        // insertion order cannot accidentally give the reader a late slot.
        app.add_systems(Update, (|| {}).before(WidgetSystems::Moved));
        watch_widgets(&mut app);
        app.add_plugins((
            MinimalPlugins,
            InputPlugin,
            plugin_for_test(&scratch).screen(ScreenStyle::default()),
            DialogPlugin,
        ));
        app.update();
        open(&mut app);
        let screen = root(&mut app);
        let cue = |widget, kind| WidgetMoved { widget, kind };
        key(&mut app, KeyCode::ArrowDown, ButtonState::Pressed);
        app.update();
        assert_eq!(widget_moves(&mut app), [cue(screen, MenuMove::Step)]);
        key(&mut app, KeyCode::ArrowDown, ButtonState::Released);
        app.update();
        let tab = button(&mut app, Target::Tab(Tab::Audio));
        move_in_pre_update(&mut app, [tab]);
        app.update();
        assert_eq!(widget_moves(&mut app), [cue(tab, MenuMove::Hover)]);
        let row = button(&mut app, Target::Row(1));
        hover(&mut app, Target::Row(1));
        assert_eq!(widget_moves(&mut app), [cue(row, MenuMove::Hover)]);
        click(&mut app, Target::Tab(Tab::Audio));
        assert_eq!(
            widget_moves(&mut app),
            [cue(screen, MenuMove::Tab), cue(screen, MenuMove::Confirm)]
        );
        tap(&mut app, KeyCode::Escape);
        widget_moves(&mut app);
        let dialog = spawn_dialog(
            &mut app,
            20,
            vec![DialogRow::new("One"), DialogRow::new("Two")],
        );
        app.update();
        let row = drawn_row(&mut app, dialog, 0);
        move_over(&mut app, row);
        app.update();
        assert_eq!(widget_moves(&mut app), [cue(row, MenuMove::Hover)]);
        key(&mut app, KeyCode::ArrowDown, ButtonState::Pressed);
        app.update();
        assert_eq!(widget_moves(&mut app), [cue(dialog, MenuMove::Step)]);
        super::super::dialog::tests::click(&mut app, row);
        app.update();
        assert_eq!(widget_moves(&mut app), [cue(dialog, MenuMove::Confirm)]);
    }

    #[test]
    fn settings_tab_click_then_row_hover_reaches_reader_in_order() {
        use bevy::ecs::schedule::common_conditions::run_once;

        let scratch = Scratch::new("settings_tab_click_then_row_hover_reaches_reader_in_order");
        let mut app = screen_app(&scratch);
        watch_widgets(&mut app);
        open(&mut app);
        let screen = root(&mut app);
        let tab = button(&mut app, Target::Tab(Tab::Audio));
        let row = button(&mut app, Target::Row(1));
        app.add_systems(
            PreUpdate,
            (move |mut commands: Commands| {
                commands.trigger(click_event(tab, PointerButton::Primary));
                commands.trigger(move_event(row));
            })
            .run_if(run_once),
        );
        app.update();

        let cue = |widget, kind| WidgetMoved { widget, kind };
        assert_eq!(moves(&mut app), [MenuMove::Hover, MenuMove::Tab]);
        assert_eq!(
            widget_moves(&mut app),
            [
                cue(screen, MenuMove::Tab),
                cue(screen, MenuMove::Confirm),
                cue(row, MenuMove::Hover),
            ]
        );
    }

    #[test]
    fn settings_row_and_arrow_hover_precede_key_in_input_order() {
        let scratch = Scratch::new("settings_row_and_arrow_hover_precede_key_in_input_order");
        let mut app = screen_app(&scratch);
        watch_widgets(&mut app);
        open(&mut app);
        let screen = root(&mut app);
        let row = button(&mut app, Target::Row(1));
        let arrow = button(
            &mut app,
            Target::Step {
                row: 1,
                forward: true,
            },
        );
        move_in_pre_update(&mut app, [row, arrow]);
        key(&mut app, KeyCode::ArrowDown, ButtonState::Pressed);
        app.update();

        let cue = |widget, kind| WidgetMoved { widget, kind };
        assert_eq!(
            widget_moves(&mut app),
            [
                cue(row, MenuMove::Hover),
                cue(arrow, MenuMove::Hover),
                cue(screen, MenuMove::Step)
            ]
        );
    }

    #[test]
    fn settings_opening_covers_a_dialog_delete_hover_in_the_same_frame() {
        use super::super::dialog::tests::dialog_with_delete;
        use crate::DialogPlugin;

        let scratch =
            Scratch::new("settings_opening_covers_a_dialog_delete_hover_in_the_same_frame");
        let mut app = screen_app(&scratch);
        app.add_plugins(DialogPlugin);
        watch_widgets(&mut app);
        let (_, delete) = dialog_with_delete(&mut app, 0);
        move_in_pre_update(&mut app, [delete]);
        open(&mut app);

        assert!(is_open(&mut app));
        assert_eq!(moves(&mut app), [MenuMove::Hover]);
        assert_eq!(widget_moves(&mut app), []);
    }

    #[test]
    fn settings_screen_hover_ticks_once_per_entry() {
        let scratch = Scratch::new("settings_screen_hover_ticks_once_per_entry");
        let mut app = screen_app(&scratch);
        watch_widgets(&mut app);
        open(&mut app);
        for target in [
            Target::Row(0),
            Target::Row(1),
            Target::Row(0),
            Target::Tab(Tab::Audio),
            Target::Step {
                row: 0,
                forward: true,
            },
            Target::Row(3), // Apply.
        ] {
            let widget = button(&mut app, target);
            move_over(&mut app, widget);
            rest_on(&mut app, Some(target));
            assert_eq!(
                widget_moves(&mut app),
                [WidgetMoved {
                    widget,
                    kind: MenuMove::Hover
                }]
            );
            for _ in 0..10 {
                let redrawn = button(&mut app, target);
                move_over(&mut app, redrawn);
                rest_on(&mut app, Some(target));
            }
            assert!(widget_moves(&mut app).is_empty());
            if target == Target::Row(1) {
                rest_on(&mut app, None);
            }
        }
    }

    #[test]
    fn settings_screen_hover_then_key_moves_in_order() {
        let scratch = Scratch::new("settings_screen_hover_then_key_moves_in_order");
        let mut app = screen_app(&scratch);
        watch_widgets(&mut app);
        open(&mut app);
        let screen = root(&mut app);
        let first = button(&mut app, Target::Row(0));
        hover(&mut app, Target::Row(0));
        assert_eq!(banded(&mut app), [0]);
        tap(&mut app, KeyCode::ArrowDown);
        assert_eq!(banded(&mut app), [1]);
        let last = button(&mut app, Target::Row(2));
        hover(&mut app, Target::Row(2));
        assert_eq!(banded(&mut app), [2]);
        assert_eq!(
            widget_moves(&mut app),
            [
                WidgetMoved {
                    widget: first,
                    kind: MenuMove::Hover
                },
                WidgetMoved {
                    widget: screen,
                    kind: MenuMove::Step
                },
                WidgetMoved {
                    widget: last,
                    kind: MenuMove::Hover
                },
            ]
        );
    }

    #[test]
    fn inactive_and_disabled_screen_items_send_neither_message() {
        let scratch = Scratch::new("inactive_and_disabled_screen_items_send_neither_message");
        let mut app = screen_app(&scratch);
        watch_widgets(&mut app);
        key(&mut app, KeyCode::ArrowDown, ButtonState::Pressed);
        open(&mut app);
        key(&mut app, KeyCode::ArrowDown, ButtonState::Released);
        hover(&mut app, Target::Tab(Tab::Display));
        click(&mut app, Target::Tab(Tab::Display));
        assert!(moves(&mut app).is_empty());
        assert!(widget_moves(&mut app).is_empty());
        for _ in 0..3 {
            tap(&mut app, KeyCode::Tab);
        }
        tap(&mut app, KeyCode::Enter);
        moves(&mut app);
        widget_moves(&mut app);
        hover(&mut app, Target::Row(1));
        click(&mut app, Target::Row(1));
        assert!(moves(&mut app).is_empty());
        assert!(widget_moves(&mut app).is_empty());
        tap(&mut app, KeyCode::Escape);
        let screen = root(&mut app);
        assert_eq!(
            widget_moves(&mut app),
            [WidgetMoved {
                widget: screen,
                kind: MenuMove::Back
            }]
        );
        assert!(moves(&mut app).is_empty());
    }

    /// The pointer moving over the button with this target, as picking reports
    /// it, and a frame.
    fn hover(app: &mut App, target: Target) {
        let entity = button(app, target);
        move_over(app, entity);
        app.update();
    }

    fn move_over(app: &mut App, entity: Entity) {
        app.world_mut().trigger(move_event(entity));
    }

    fn move_in_pre_update<const N: usize>(app: &mut App, widgets: [Entity; N]) {
        use bevy::ecs::schedule::common_conditions::run_once;

        app.add_systems(
            PreUpdate,
            (move |mut commands: Commands| {
                for widget in widgets {
                    commands.trigger(move_event(widget));
                }
            })
            .run_if(run_once),
        );
    }

    fn move_event(entity: Entity) -> PointerMove {
        let nowhere = NormalizedRenderTarget::None {
            width: 0,
            height: 0,
        };
        let location = Location {
            target: nowhere,
            position: Vec2::ZERO,
        };
        PointerMove {
            entity,
            pointer: Pointer::new(PointerId::Mouse, location),
            hit: HitData::new(Entity::PLACEHOLDER, 0.0, None, None),
            delta: Vec2::ONE,
        }
    }

    /// The hover map says the pointer rests on the button with this target
    /// (or on nothing), and a frame.
    fn rest_on(app: &mut App, target: Option<Target>) {
        let entity = target.map(|target| button(app, target));
        let mut map = app.world_mut().resource_mut::<HoverMap>();
        map.clear();
        if let Some(entity) = entity {
            let hit = HitData::new(Entity::PLACEHOLDER, 0.0, None, None);
            map.entry(PointerId::Mouse).or_default().insert(entity, hit);
        }
        app.update();
    }

    /// The colour of a button's label.
    fn label_colour(app: &mut App, target: Target) -> Color {
        let button = button(app, target);
        let label = app.world().get::<Children>(button).expect("a label")[0];
        app.world().get::<TextColor>(label).expect("a text").0
    }

    fn distinctive_screen_style() -> ScreenStyle {
        ScreenStyle {
            panel: Color::srgb(0.1, 0.2, 0.3),
            panel_border: Color::srgb(0.5, 0.6, 0.7),
            panel_border_width: 2.0,
            button_background: Some(Color::srgb(0.7, 0.5, 0.1)),
            on_accent: Color::srgb(0.2, 0.1, 0.3),
            selected: Color::srgb(0.9, 0.7, 0.2),
            text: Color::WHITE,
            dim: Color::srgb(0.4, 0.5, 0.6),
            font: Some(bevy::asset::uuid_handle!(
                "00000000-0000-0000-0000-000000000001"
            )),
            heading_font: Some(bevy::asset::uuid_handle!(
                "00000000-0000-0000-0000-000000000002"
            )),
            button_font: Some(bevy::asset::uuid_handle!(
                "00000000-0000-0000-0000-000000000003"
            )),
            mono_font: Some(bevy::asset::uuid_handle!(
                "00000000-0000-0000-0000-000000000004"
            )),
            ..default()
        }
    }

    fn styled_pointer_app(scratch: &Scratch, style: &ScreenStyle) -> App {
        let mut app = pointer_app_with(
            plugin_for_test(scratch).screen(style.clone()),
            uvec2(1280, 720),
        );
        let mut fonts = app.world_mut().resource_mut::<Assets<Font>>();
        let font = fonts.get(AssetId::default()).unwrap().clone();
        for handle in [
            &style.font,
            &style.heading_font,
            &style.button_font,
            &style.mono_font,
        ]
        .into_iter()
        .flatten()
        {
            fonts.insert(handle.id(), font.clone()).unwrap();
        }
        app
    }

    fn text_node(app: &mut App, words: &str) -> Entity {
        let world = app.world_mut();
        world
            .query::<(Entity, &Text)>()
            .iter(world)
            .find_map(|(entity, text)| (text.0 == words).then_some(entity))
            .unwrap_or_else(|| panic!("missing text {words:?}"))
    }

    fn text_font(app: &mut App, words: &str) -> Handle<Font> {
        let entity = text_node(app, words);
        font_handle(app.world(), entity)
    }

    fn font_handle(world: &World, entity: Entity) -> Handle<Font> {
        let bevy::text::FontSource::Handle(handle) = &world.get::<TextFont>(entity).unwrap().font
        else {
            panic!("expected a font handle");
        };
        handle.clone()
    }

    fn tab_border(app: &mut App, tab: Tab) -> Color {
        let entity = button(app, Target::Tab(tab));
        app.world().get::<BorderColor>(entity).unwrap().bottom
    }

    fn assert_action_nodes(app: &mut App, words: &str, fill: Color, ink: Color, focused: bool) {
        let label = text_node(app, words);
        let world = app.world();
        let row = world.get::<ChildOf>(label).unwrap().parent();
        assert_eq!(world.get::<TextColor>(label).unwrap().0, ink);
        assert_eq!(
            world
                .get::<BackgroundColor>(row)
                .map_or(Color::NONE, |color| color.0),
            fill
        );
        let outline = world.get::<Outline>(row);
        assert_eq!(
            outline.is_some_and(|outline| outline.color.alpha() > 0.0
                && matches!(outline.width, Val::Px(width) if width > 0.0)),
            focused
        );
    }

    fn apply_borderless(app: &mut App) {
        tap(app, KeyCode::ArrowRight);
        assert!(shows(app, "borderless"));
        for _ in 0..3 {
            tap(app, KeyCode::ArrowDown);
        }
        tap(app, KeyCode::Enter);
        assert!(app.world().contains_resource::<PendingDisplay>());
    }

    #[test]
    fn screen_style_default_keeps_stock_nodes() {
        let scratch = Scratch::new("screen_style_default_keeps_stock_nodes");
        let mut app = screen_app(&scratch);
        open(&mut app);
        let screen = app.world().resource::<Screen<TestAction>>();
        let panel = app.world().get::<Node>(screen.panel).unwrap();
        let body = app.world().get::<Node>(screen.body).unwrap();
        assert_eq!(
            (panel.width, panel.row_gap, body.row_gap, panel.border),
            (px(560), px(20), px(6), UiRect::ZERO)
        );
        assert_eq!(
            app.world().get::<BackgroundColor>(screen.panel).unwrap().0,
            Color::srgba(0.08, 0.08, 0.1, 0.99)
        );
        let selected = Color::srgb(1.0, 0.8, 0.35);
        assert_eq!(label_colour(&mut app, Target::Row(0)), selected);
        assert_eq!(
            label_colour(&mut app, Target::Tab(Tab::Audio)),
            Color::srgb(0.55, 0.55, 0.6)
        );
        let row = button(&mut app, Target::Row(0));
        assert_eq!(
            app.world().get::<BackgroundColor>(row).unwrap().0,
            selected.with_alpha(0.06)
        );
        assert_action_nodes(
            &mut app,
            "Apply",
            Color::NONE,
            Color::srgb(0.88, 0.88, 0.88),
            false,
        );
    }

    #[test]
    fn screen_style_custom_reaches_panel_rows_and_fonts() {
        let scratch = Scratch::new("screen_style_custom_reaches_panel_rows_and_fonts");
        let style = distinctive_screen_style();
        let mut app = styled_pointer_app(&scratch, &style);
        open(&mut app);
        let panel = app.world().resource::<Screen<TestAction>>().panel;
        assert_eq!(
            app.world().get::<BackgroundColor>(panel).unwrap().0,
            style.panel
        );
        assert_eq!(
            *app.world().get::<BorderColor>(panel).unwrap(),
            BorderColor::all(style.panel_border)
        );
        assert_eq!(
            app.world().get::<Node>(panel).unwrap().border,
            UiRect::all(px(style.panel_border_width))
        );
        assert_eq!(
            text_font(&mut app, "Display"),
            *style.heading_font.as_ref().unwrap()
        );
        assert_eq!(text_font(&mut app, "Mode"), *style.font.as_ref().unwrap());
        assert_eq!(
            text_font(&mut app, "1280x720"),
            *style.mono_font.as_ref().unwrap()
        );
        assert_eq!(text_font(&mut app, "Apply"), style.button_font.unwrap());
        assert_eq!(tab_border(&mut app, Tab::Display), style.selected);
        tap(&mut app, KeyCode::Tab);
        assert_eq!(tab_border(&mut app, Tab::Audio), style.selected);
        assert_eq!(tab_border(&mut app, Tab::Display), Color::NONE);
        let controls = Target::Tab(Tab::Controls);
        assert_eq!(label_colour(&mut app, controls), style.dim);
        let position = centre(&mut app, controls);
        move_to(&mut app, position);
        assert_eq!(label_colour(&mut app, controls), style.selected);
        press_and_release(&mut app, position);
        assert_eq!(tab_border(&mut app, Tab::Controls), style.selected);
        assert_eq!(text_font(&mut app, "Space"), style.mono_font.unwrap());
    }

    #[test]
    fn screen_style_primary_actions_keep_fill_when_focus_moves() {
        let scratch = Scratch::new("screen_style_primary_actions_keep_fill_when_focus_moves");
        let style = distinctive_screen_style();
        let fill = style.button_background.unwrap();
        let mut app = styled_pointer_app(&scratch, &style);
        open(&mut app);
        assert_action_nodes(&mut app, "Apply", fill, style.on_accent, false);
        for _ in 0..3 {
            tap(&mut app, KeyCode::ArrowDown);
        }
        assert_action_nodes(&mut app, "Apply", fill, style.on_accent, true);
        tap(&mut app, KeyCode::ArrowUp);
        assert_action_nodes(&mut app, "Apply", fill, style.on_accent, false);
        for _ in 0..2 {
            tap(&mut app, KeyCode::ArrowUp);
        }
        apply_borderless(&mut app);
        assert_action_nodes(&mut app, "Keep", fill, style.on_accent, false);
        tap(&mut app, KeyCode::ArrowUp);
        assert_action_nodes(&mut app, "Keep", fill, style.on_accent, true);
        tap(&mut app, KeyCode::ArrowDown);
        assert_action_nodes(&mut app, "Keep", fill, style.on_accent, false);
        assert_action_nodes(
            &mut app,
            "Revert",
            style.selected.with_alpha(0.06),
            style.selected,
            false,
        );
        let position = centre(&mut app, Target::Row(0));
        move_to(&mut app, position);
        assert_action_nodes(&mut app, "Keep", fill, style.on_accent, true);
    }

    #[test]
    fn screen_style_countdown_uses_mono_for_number_only() {
        let scratch = Scratch::new("screen_style_countdown_uses_mono_for_number_only");
        let mut style = distinctive_screen_style();
        style.texts.confirm = "Reverting in {n} seconds".into();
        let mut app = screen_app_with(plugin_for_test(&scratch).screen(style.clone()));
        app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::ZERO));
        open(&mut app);
        apply_borderless(&mut app);
        let seconds = app.world().resource::<PendingDisplay>().seconds_left();
        for remaining in [seconds, seconds - 1] {
            let world = app.world();
            let note = world.resource::<Screen<TestAction>>().note;
            let mut pieces = vec![(
                world.get::<Text>(note).unwrap().0.clone(),
                font_handle(world, note),
            )];
            pieces.extend(world.get::<Children>(note).unwrap().iter().map(|child| {
                (
                    world.get::<TextSpan>(child).unwrap().0.clone(),
                    font_handle(world, child),
                )
            }));
            assert_eq!(
                pieces,
                [
                    ("Reverting in ".into(), style.font.clone().unwrap()),
                    (remaining.to_string(), style.mono_font.clone().unwrap()),
                    (" seconds".into(), style.font.clone().unwrap()),
                ]
            );
            if remaining == seconds {
                app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
                    250,
                )));
                for _ in 0..4 {
                    app.update();
                }
            }
        }
        assert!(shows(
            &mut app,
            &format!("Reverting in {} seconds", seconds - 1)
        ));
    }

    #[test]
    fn screen_style_countdown_refreshes_at_zero_delta() {
        let scratch = Scratch::new("screen_style_countdown_refreshes_at_zero_delta");
        let mut style = distinctive_screen_style();
        style.texts.confirm = "Reverting in {n} seconds".into();
        let mut app = screen_app_with(plugin_for_test(&scratch).screen(style.clone()));
        app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::ZERO));
        open(&mut app);
        apply_borderless(&mut app);
        let seconds = app.world().resource::<PendingDisplay>().seconds_left();
        assert!(shows(&mut app, &format!("Reverting in {seconds} seconds")));

        let body = bevy::asset::uuid_handle!("00000000-0000-0000-0000-000000000005");
        let mono = bevy::asset::uuid_handle!("00000000-0000-0000-0000-000000000006");
        style.font = Some(body.clone());
        style.mono_font = Some(mono.clone());
        style.font_size = 27.0;
        style.text = Color::srgb(0.3, 0.6, 0.9);
        style.texts.confirm = "You have {n} seconds left".into();
        let ink = style.text;
        let size = FontSize::Px(style.font_size);
        app.insert_resource(style);
        app.update();

        let world = app.world();
        assert_eq!(world.resource::<PendingDisplay>().seconds_left(), seconds);
        let note = world.resource::<Screen<TestAction>>().note;
        let spans = world.get::<Children>(note).unwrap();
        assert_eq!(world.get::<Text>(note).unwrap().0, "You have ");
        assert_eq!(spans.len(), 2);
        assert_eq!(
            world.get::<TextSpan>(spans[0]).unwrap().0,
            seconds.to_string()
        );
        assert_eq!(world.get::<TextSpan>(spans[1]).unwrap().0, " seconds left");
        for (entity, font) in [(note, &body), (spans[0], &mono), (spans[1], &body)] {
            assert_eq!(font_handle(world, entity), *font);
            assert_eq!(world.get::<TextFont>(entity).unwrap().font_size, size);
            assert_eq!(world.get::<TextColor>(entity).unwrap().0, ink);
        }
    }

    #[test]
    fn the_pointer_over_another_row_lights_it_and_says_hover_once() {
        let scratch = Scratch::new("the_pointer_over_another_row_lights_it_and_says_hover_once");
        let mut app = screen_app(&scratch);
        open(&mut app);
        assert_eq!(banded(&mut app), [0]);
        hover(&mut app, Target::Row(2));
        hover(&mut app, Target::Row(2));
        assert_eq!(banded(&mut app), [2]);
        assert_eq!(moves(&mut app), [MenuMove::Hover]);
        // The row it was on already, and the key that takes the light back.
        hover(&mut app, Target::Row(2));
        assert!(moves(&mut app).is_empty());
        tap(&mut app, KeyCode::ArrowDown);
        assert_eq!(banded(&mut app), [3]);
        assert_eq!(moves(&mut app), [MenuMove::Step]);
    }

    #[test]
    fn the_pointer_over_an_arrow_lights_its_row_and_the_arrow() {
        let scratch = Scratch::new("the_pointer_over_an_arrow_lights_its_row_and_the_arrow");
        let mut app = screen_app(&scratch);
        open(&mut app);
        let arrow = Target::Step {
            row: 1,
            forward: true,
        };
        let style = ScreenStyle::default();
        assert_eq!(label_colour(&mut app, arrow), style.dim);
        // Bubbling as picking does: the arrow, then the row round it. One tick.
        let (arrow_node, row_node) = (button(&mut app, arrow), button(&mut app, Target::Row(1)));
        move_over(&mut app, arrow_node);
        move_over(&mut app, row_node);
        rest_on(&mut app, Some(arrow));
        assert_eq!(banded(&mut app), [1]);
        assert_eq!(label_colour(&mut app, arrow), style.selected);
        assert_eq!(moves(&mut app), [MenuMove::Hover]);
        // Off it, the arrow is dim again; the row stays lit.
        rest_on(&mut app, None);
        assert_eq!(label_colour(&mut app, arrow), style.dim);
        assert_eq!(banded(&mut app), [1]);
    }

    #[test]
    fn a_tab_under_the_pointer_is_lit_says_hover_and_stays_the_shown_tab() {
        let scratch =
            Scratch::new("a_tab_under_the_pointer_is_lit_says_hover_and_stays_the_shown_tab");
        let mut app = screen_app(&scratch);
        open(&mut app);
        let style = ScreenStyle::default();
        let audio = Target::Tab(Tab::Audio);
        assert_eq!(label_colour(&mut app, audio), style.dim);
        hover(&mut app, audio);
        rest_on(&mut app, Some(audio));
        assert_eq!(label_colour(&mut app, audio), style.selected);
        // Hovering shows nothing else: the underline and the rows stay.
        assert_eq!(underlined(&mut app), [Tab::Display]);
        assert_eq!(banded(&mut app), [0]);
        assert_eq!(moves(&mut app), [MenuMove::Hover]);
        // Another tab: the first goes dim, the second ticks.
        let graphics = Target::Tab(Tab::Graphics);
        hover(&mut app, graphics);
        rest_on(&mut app, Some(graphics));
        assert_eq!(label_colour(&mut app, audio), style.dim);
        assert_eq!(label_colour(&mut app, graphics), style.selected);
        assert_eq!(moves(&mut app), [MenuMove::Hover]);
    }

    #[test]
    fn every_button_of_the_screen_is_a_different_item() {
        let mut slots = std::collections::HashSet::new();
        let mut count = 0;
        for tab in Tab::ALL {
            count += 1;
            slots.insert(Target::Tab(tab).slot(Tab::ALL.len()));
        }
        for row in 0..8 {
            for target in [
                Target::Step {
                    row,
                    forward: false,
                },
                Target::Step { row, forward: true },
                Target::Reset(row),
                Target::Row(row),
            ] {
                count += 1;
                slots.insert(target.slot(Tab::ALL.len()));
            }
        }
        assert_eq!(slots.len(), count, "a slot is used twice");
    }

    #[test]
    fn the_shown_tab_neither_lights_nor_ticks_under_the_pointer() {
        let scratch = Scratch::new("the_shown_tab_neither_lights_nor_ticks_under_the_pointer");
        let mut app = screen_app(&scratch);
        open(&mut app);
        let style = ScreenStyle::default();
        let shown = Target::Tab(Tab::Display);
        hover(&mut app, shown);
        rest_on(&mut app, Some(shown));
        assert_eq!(label_colour(&mut app, shown), style.selected);
        assert_eq!(underlined(&mut app), [Tab::Display]);
        assert!(moves(&mut app).is_empty());
        // Another tab is a change: it ticks, and the shown one still says nothing.
        let audio = Target::Tab(Tab::Audio);
        hover(&mut app, audio);
        rest_on(&mut app, Some(audio));
        assert_eq!(moves(&mut app), [MenuMove::Hover]);
    }

    #[test]
    fn a_button_drawn_again_under_the_resting_pointer_stays_lit_and_ticks_nothing() {
        let scratch = Scratch::new("a_button_drawn_again_under_the_resting_pointer_stays_lit");
        let mut app = screen_app(&scratch);
        open(&mut app);
        let arrow = Target::Step {
            row: 0,
            forward: true,
        };
        rest_on(&mut app, Some(arrow));
        moves(&mut app);
        // A click on it changes the value, and the rows are built again.
        click(&mut app, arrow);
        let rebuilt = button(&mut app, arrow);
        rest_on(&mut app, Some(arrow));
        assert_eq!(
            label_colour(&mut app, arrow),
            ScreenStyle::default().selected
        );
        move_over(&mut app, rebuilt);
        app.update();
        assert!(
            !moves(&mut app).contains(&MenuMove::Hover),
            "the same button"
        );
    }

    #[test]
    fn nothing_is_lit_or_ticked_while_a_key_is_awaited() {
        let scratch = Scratch::new("nothing_is_lit_or_ticked_while_a_key_is_awaited");
        let mut app = screen_app(&scratch);
        open(&mut app);
        tap(&mut app, KeyCode::Tab);
        tap(&mut app, KeyCode::Tab);
        tap(&mut app, KeyCode::Tab);
        // The Controls tab: Enter on its first binding waits for a key.
        tap(&mut app, KeyCode::ArrowDown);
        tap(&mut app, KeyCode::Enter);
        moves(&mut app);
        let before = banded(&mut app);
        hover(&mut app, Target::Row(3));
        hover(&mut app, Target::Tab(Tab::Display));
        assert_eq!(banded(&mut app), before, "the selection stays");
        assert!(moves(&mut app).is_empty());
        let screen = app.world().resource::<Screen<TestAction>>();
        assert!(screen.capture.is_some(), "still waiting");
    }

    #[test]
    fn a_click_that_selected_another_row_says_step() {
        let scratch = Scratch::new("a_click_that_selected_another_row_says_step");
        let mut app = screen_app(&scratch);
        open(&mut app);
        click(&mut app, Target::Row(1));
        assert_eq!(moves(&mut app), [MenuMove::Step]);
        click(&mut app, Target::Row(1));
        assert!(moves(&mut app).is_empty());
    }

    #[derive(Resource, Default)]
    struct Rebinds(usize);

    fn count_rebinds(
        mut rebinds: ResMut<Rebinds>,
        mut messages: MessageReader<Rebind<TestAction>>,
    ) {
        rebinds.0 += messages.read().count();
    }

    #[test]
    fn delete_and_escape_in_one_frame_close_the_screen_and_rebind_nothing() {
        let scratch = Scratch::new("delete_and_escape_in_one_frame");
        let mut app = screen_app(&scratch);
        app.init_resource::<Rebinds>()
            .add_systems(Update, count_rebinds);
        open(&mut app);
        for _ in 0..3 {
            tap(&mut app, KeyCode::Tab);
        }
        // The first action is rebound in the staged table.
        tap(&mut app, KeyCode::Enter);
        tap(&mut app, KeyCode::KeyJ);
        assert!(shows(&mut app, "J"));

        // Escape is read first: it closes, and drops what Delete would only have staged.
        key(&mut app, KeyCode::Delete, ButtonState::Pressed);
        key(&mut app, KeyCode::Escape, ButtonState::Pressed);
        app.update();
        assert!(!is_open(&mut app));
        key(&mut app, KeyCode::Delete, ButtonState::Released);
        key(&mut app, KeyCode::Escape, ButtonState::Released);
        // The close is reported by a message the counters read one frame later.
        app.update();
        assert_eq!(closed(&app), 1);
        assert_eq!(app.world().resource::<Rebinds>().0, 0);
        assert_eq!(
            app.world()
                .resource::<Bindings<TestAction>>()
                .binding(TestAction::Jump),
            Binding::Key(KeyCode::Space)
        );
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

    #[test]
    fn a_secondary_click_does_nothing() {
        let scratch = Scratch::new("a_secondary_click_does_nothing");
        let mut app = screen_app(&scratch);
        open(&mut app);
        click_with(&mut app, Target::Tab(Tab::Audio), PointerButton::Secondary);
        assert!(shows(&mut app, "Mode"));
    }

    #[test]
    fn a_click_while_a_capture_waits_is_dropped() {
        let scratch = Scratch::new("a_click_while_a_capture_waits_is_dropped");
        let mut app = screen_app(&scratch);
        open(&mut app);
        click(&mut app, Target::Tab(Tab::Controls));
        click(&mut app, Target::Row(0));
        click(&mut app, Target::Tab(Tab::Audio));
        assert!(shows(&mut app, "Press a key (Esc cancels)"));
        // Nor is it kept for after the capture.
        tap(&mut app, KeyCode::KeyJ);
        assert!(shows(&mut app, "jump") && !shows(&mut app, "Master"));
    }

    #[test]
    fn a_pointer_press_and_release_reaches_a_button() {
        let scratch = Scratch::new("a_pointer_press_and_release_reaches_a_button");
        let mut app = pointer_app(&scratch);
        open(&mut app);
        // On the tab's label, which is not the button itself.
        let audio = centre(&mut app, Target::Tab(Tab::Audio));
        move_to(&mut app, audio);
        mouse(&mut app, MouseButton::Left, ButtonState::Pressed);
        assert!(shows(&mut app, "Mode"), "a press alone does nothing");
        mouse(&mut app, MouseButton::Left, ButtonState::Released);
        assert!(shows(&mut app, "Master"));

        // Reset is a button inside a row: the row, which would start a capture,
        // does not also act.
        let controls = centre(&mut app, Target::Tab(Tab::Controls));
        press_and_release(&mut app, controls);
        let reset = centre(&mut app, Target::Reset(1));
        press_and_release(&mut app, reset);
        assert!(!shows(&mut app, "Press a key (Esc cancels)"));
    }

    #[derive(Resource, Default)]
    struct Behind(usize);

    /// A game may have UI picking consider only what is marked `Pickable`.
    fn require_markers(app: &mut App) {
        let world = app.world_mut();
        world.resource_mut::<UiPickingSettings>().require_markers = true;
        let mut cameras = world.query_filtered::<Entity, With<Camera>>();
        let camera = cameras.single(world).expect("one camera");
        world.entity_mut(camera).insert(UiPickingCamera);
    }

    #[test]
    fn a_click_on_the_screen_does_not_reach_what_is_behind_it() {
        for markers in [false, true] {
            let scratch = Scratch::new("a_click_on_the_screen_does_not_reach_behind");
            let mut app = pointer_app(&scratch);
            if markers {
                require_markers(&mut app);
            }
            app.init_resource::<Behind>();
            let everywhere = Node {
                position_type: PositionType::Absolute,
                width: percent(100),
                height: percent(100),
                ..default()
            };
            app.world_mut()
                .spawn((everywhere, Pickable::default()))
                .observe(|_: On<PointerClick>, mut behind: ResMut<Behind>| behind.0 += 1);
            app.update();
            let beside_the_panel = vec2(10.0, 10.0);
            press_and_release(&mut app, beside_the_panel);
            assert_eq!(app.world().resource::<Behind>().0, 1, "{markers}");

            open(&mut app);
            press_and_release(&mut app, beside_the_panel);
            // The panel's padding, at its left edge.
            let panel_width = ScreenStyle::default().panel_width;
            press_and_release(&mut app, vec2((1280.0 - panel_width) / 2.0 + 5.0, 360.0));
            let audio = centre(&mut app, Target::Tab(Tab::Audio));
            press_and_release(&mut app, audio);
            assert!(shows(&mut app, "Master"), "{markers}");
            assert_eq!(app.world().resource::<Behind>().0, 1, "{markers}");
        }
    }

    /// What a game watching the window for pointer events would hear.
    #[derive(Resource, Default)]
    struct OnWindow(Vec<&'static str>);

    fn watch_window(app: &mut App) {
        let window = primary_window(app);
        app.init_resource::<OnWindow>();
        app.world_mut()
            .entity_mut(window)
            .observe(|_: On<PointerPress>, mut heard: ResMut<OnWindow>| heard.0.push("press"))
            .observe(|_: On<PointerClick>, mut heard: ResMut<OnWindow>| heard.0.push("click"))
            .observe(|_: On<PointerRelease>, mut heard: ResMut<OnWindow>| heard.0.push("release"))
            .observe(|_: On<PointerDragStart>, mut heard: ResMut<OnWindow>| {
                heard.0.push("drag start");
            })
            .observe(|_: On<PointerDrag>, mut heard: ResMut<OnWindow>| heard.0.push("drag"))
            .observe(|_: On<PointerDragEnd>, mut heard: ResMut<OnWindow>| heard.0.push("drag end"))
            .observe(|_: On<PointerScroll>, mut heard: ResMut<OnWindow>| heard.0.push("scroll"));
    }

    fn heard_on_window(app: &App) -> Vec<&'static str> {
        app.world().resource::<OnWindow>().0.clone()
    }

    #[test]
    fn pointer_events_inside_the_screen_do_not_reach_the_window() {
        let scratch = Scratch::new("pointer_events_inside_the_screen_do_not_reach_the_window");
        let mut app = pointer_app(&scratch);
        watch_window(&mut app);
        // A layer of the game's under the screen, so that before it opens the
        // pointer has something to hit whose events do bubble to the window.
        app.world_mut().spawn((
            Node {
                position_type: PositionType::Absolute,
                width: percent(100),
                height: percent(100),
                ..default()
            },
            Pickable::default(),
        ));
        app.update();
        press_and_release(&mut app, vec2(10.0, 10.0));
        let mut heard = heard_on_window(&app);
        heard.sort_unstable();
        assert_eq!(heard, ["click", "press", "release"]);

        open(&mut app);
        app.world_mut().resource_mut::<OnWindow>().0.clear();
        // On the screen's own background, beside the panel.
        press_and_release(&mut app, vec2(10.0, 10.0));
        assert!(heard_on_window(&app).is_empty(), "a click beside the panel");
        // On the panel's padding.
        let panel_width = ScreenStyle::default().panel_width;
        press_and_release(&mut app, vec2((1280.0 - panel_width) / 2.0 + 5.0, 360.0));
        assert!(heard_on_window(&app).is_empty(), "a click on the panel");
        // On a button, which acts as ever.
        let audio = centre(&mut app, Target::Tab(Tab::Audio));
        press_and_release(&mut app, audio);
        assert!(shows(&mut app, "Master"));
        assert!(heard_on_window(&app).is_empty(), "a click on a button");
        // A drag begun on the screen's background, and a wheel turn over it.
        move_to(&mut app, vec2(10.0, 10.0));
        mouse(&mut app, MouseButton::Left, ButtonState::Pressed);
        move_to(&mut app, vec2(40.0, 10.0));
        mouse(&mut app, MouseButton::Left, ButtonState::Released);
        assert!(heard_on_window(&app).is_empty(), "a drag on the screen");
        scroll(&mut app, 1.0);
        assert!(
            heard_on_window(&app).is_empty(),
            "a wheel turn over the screen"
        );
    }

    #[test]
    fn a_mouse_button_bound_over_a_button_does_not_also_click_it() {
        let scratch = Scratch::new("a_mouse_button_bound_over_a_button");
        let mut app = pointer_app(&scratch);
        open(&mut app);
        let controls = centre(&mut app, Target::Tab(Tab::Controls));
        press_and_release(&mut app, controls);
        let jump = centre(&mut app, Target::Row(0));
        press_and_release(&mut app, jump);
        assert!(shows(&mut app, "Press a key (Esc cancels)"));
        // The press is the capture's; its release must not start another.
        press_and_release(&mut app, jump);
        app.update();
        assert!(!shows(&mut app, "Press a key (Esc cancels)"));
        assert!(!shows(&mut app, "Space"));
    }

    #[test]
    fn a_screen_without_actions_draws_three_tabs() {
        let scratch = Scratch::new("a_screen_without_actions_draws_three_tabs");
        let plugin = SettingsPlugin::<TestAction>::new("test-game")
            .file(scratch.file())
            .screen(ScreenStyle::default());
        let mut app = screen_app_with(plugin);
        open(&mut app);
        let world = app.world_mut();
        let mut buttons = world.query::<&Target>();
        let mut tabs: Vec<Tab> = buttons
            .iter(world)
            .filter_map(|target| match target {
                Target::Tab(tab) => Some(*tab),
                _ => None,
            })
            .collect();
        tabs.sort_by_key(|&tab| tab_index(tab));
        assert_eq!(tabs, [Tab::Display, Tab::Audio, Tab::Graphics]);
    }

    #[test]
    fn standalone_buttons_are_centred_but_settings_keep_their_columns() {
        let scratch = Scratch::new("standalone_buttons_are_centred");
        let mut app = screen_app(&scratch);
        open(&mut app);
        let alignment = |app: &mut App, row| {
            let entity = button(app, Target::Row(row));
            app.world().get::<Node>(entity).unwrap().justify_content
        };
        // Display settings, then Apply and Back.
        for row in 0..3 {
            assert_eq!(alignment(&mut app, row), JustifyContent::SpaceBetween);
        }
        for row in 3..5 {
            assert_eq!(alignment(&mut app, row), JustifyContent::Center);
        }
        click(&mut app, Target::Tab(Tab::Controls));
        // Bindings (row 2 is a group header), then Reset all, Apply and Back.
        for row in [0, 1, 3] {
            assert_eq!(alignment(&mut app, row), JustifyContent::SpaceBetween);
        }
        for row in 4..7 {
            assert_eq!(alignment(&mut app, row), JustifyContent::Center);
        }

        send(
            &mut app,
            SetDisplay(DisplaySettings {
                mode: DisplayMode::Borderless,
                ..default()
            }),
        );
        app.update();
        // Keep and Revert.
        for row in 0..2 {
            assert_eq!(alignment(&mut app, row), JustifyContent::Center);
        }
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

    /// The screen with input focus and its key dispatch, and a primary window.
    fn focus_app(scratch: &Scratch) -> App {
        let mut app = screen_app(scratch);
        app.add_plugins((InputFocusPlugin, InputDispatchPlugin));
        app.world_mut().spawn((Window::default(), PrimaryWindow));
        app
    }

    fn focused(app: &App) -> Option<Entity> {
        app.world().resource::<InputFocus>().get()
    }

    fn focus_on(app: &mut App, entity: Entity) {
        let mut focus = app.world_mut().resource_mut::<InputFocus>();
        focus.set(entity, FocusCause::Navigated);
    }

    pub(in crate::plugin) fn root(app: &mut App) -> Entity {
        let world = app.world_mut();
        let mut roots = world.query_filtered::<Entity, With<SettingsScreen>>();
        roots.single(world).expect("one screen")
    }

    #[test]
    fn opening_takes_the_focus_and_closing_restores_none() {
        let scratch = Scratch::new("opening_takes_the_focus_and_closing_restores_none");
        let mut app = focus_app(&scratch);
        assert_eq!(focused(&app), None);
        open(&mut app);
        assert_eq!(focused(&app), Some(root(&mut app)));
        tap(&mut app, KeyCode::Escape);
        assert!(!is_open(&mut app));
        assert_eq!(focused(&app), None);
    }

    #[test]
    fn back_restores_the_earlier_focus() {
        let scratch = Scratch::new("back_restores_the_earlier_focus");
        let mut app = focus_app(&scratch);
        let earlier = app.world_mut().spawn_empty().id();
        focus_on(&mut app, earlier);
        open(&mut app);
        assert_eq!(focused(&app), Some(root(&mut app)));
        // Up from the first row wraps to Back.
        tap(&mut app, KeyCode::ArrowUp);
        tap(&mut app, KeyCode::Enter);
        assert!(!is_open(&mut app));
        assert_eq!(focused(&app), Some(earlier));
    }

    #[test]
    fn a_despawned_earlier_focus_is_not_restored() {
        let scratch = Scratch::new("a_despawned_earlier_focus_is_not_restored");
        let mut app = focus_app(&scratch);
        // Checked in the closing frame: the next one's dispatch would clear a
        // dead focus by itself.
        let earlier = app.world_mut().spawn_empty().id();
        focus_on(&mut app, earlier);
        open(&mut app);
        app.world_mut().despawn(earlier);
        let screen = root(&mut app);
        assert_eq!(focused(&app), Some(screen));
        click(&mut app, Target::Row(4));
        assert!(!is_open(&mut app));
        assert_eq!(focused(&app), None);
    }

    #[test]
    fn opening_twice_does_not_remember_the_screen_itself() {
        let scratch = Scratch::new("opening_twice_does_not_remember_the_screen_itself");
        let mut app = focus_app(&scratch);
        let earlier = app.world_mut().spawn_empty().id();
        focus_on(&mut app, earlier);
        open(&mut app);
        open(&mut app);
        assert_eq!(focused(&app), Some(root(&mut app)));
        tap(&mut app, KeyCode::Escape);
        assert_eq!(focused(&app), Some(earlier));
    }

    /// As a game's own cleanup on a state change would.
    #[test]
    fn a_screen_despawned_by_the_game_closes_as_any_other() {
        let scratch = Scratch::new("a_screen_despawned_by_the_game_closes_as_any_other");
        let mut app = focus_app(&scratch);
        let earlier = app.world_mut().spawn_empty().id();
        focus_on(&mut app, earlier);
        open(&mut app);
        let screen = root(&mut app);
        app.world_mut().despawn(screen);
        app.update();
        assert!(!is_open(&mut app));
        assert_eq!(closed(&app), 1);
        assert_eq!(focused(&app), Some(earlier));
        open(&mut app);
        assert!(is_open(&mut app));
    }

    /// A dialog the game opened above the screen took the focus; the screen
    /// going away is not its to give back.
    #[test]
    fn a_higher_layer_keeps_the_focus_when_the_screen_is_despawned() {
        let scratch = Scratch::new("a_higher_layer_keeps_the_focus_when_the_screen_is_despawned");
        let mut app = focus_app(&scratch);
        let earlier = app.world_mut().spawn_empty().id();
        focus_on(&mut app, earlier);
        open(&mut app);
        let dialog = app.world_mut().spawn_empty().id();
        focus_on(&mut app, dialog);
        let screen = root(&mut app);
        app.world_mut().despawn(screen);
        app.update();
        assert!(!is_open(&mut app));
        assert_eq!(closed(&app), 1);
        assert_eq!(focused(&app), Some(dialog), "the dialog keeps the keys");
    }

    /// Disabled is not gone: a layer over the screen that the game disabled is
    /// still in the world, so the screen going away leaves the focus with it.
    #[test]
    fn a_disabled_higher_layer_keeps_the_focus_when_the_screen_is_despawned() {
        let scratch = Scratch::new("a_disabled_higher_layer_keeps_the_focus");
        let mut app = focus_app(&scratch);
        let earlier = app.world_mut().spawn_empty().id();
        focus_on(&mut app, earlier);
        open(&mut app);
        let dialog = app.world_mut().spawn_empty().id();
        focus_on(&mut app, dialog);
        app.world_mut().entity_mut(dialog).insert(Disabled);
        let screen = root(&mut app);
        app.world_mut().despawn(screen);
        app.update();
        assert!(!is_open(&mut app));
        assert_eq!(closed(&app), 1);
        assert_eq!(
            focused(&app),
            Some(dialog),
            "the disabled dialog keeps the keys"
        );
    }

    /// The earlier focus holder the game disabled is still in the world, so
    /// closing gives the focus back to it.
    #[test]
    fn a_disabled_earlier_focus_is_restored() {
        let scratch = Scratch::new("a_disabled_earlier_focus_is_restored");
        let mut app = focus_app(&scratch);
        let earlier = app.world_mut().spawn_empty().id();
        focus_on(&mut app, earlier);
        open(&mut app);
        app.world_mut().entity_mut(earlier).insert(Disabled);
        tap(&mut app, KeyCode::Escape);
        assert!(!is_open(&mut app));
        assert_eq!(focused(&app), Some(earlier));
    }

    /// A node inside the screen that holds the focus goes with the screen when
    /// the game despawns it, and the earlier focus comes back.
    #[test]
    fn a_focused_node_under_the_screen_goes_with_it() {
        let scratch = Scratch::new("a_focused_node_under_the_screen_goes_with_it");
        let mut app = focus_app(&scratch);
        let earlier = app.world_mut().spawn_empty().id();
        focus_on(&mut app, earlier);
        open(&mut app);
        // A node under the root, focused as a click on it would.
        let node = app.world().resource::<Screen<TestAction>>().body;
        focus_on(&mut app, node);
        let screen = root(&mut app);
        app.world_mut().despawn(screen);
        app.update();
        assert!(!is_open(&mut app));
        assert_eq!(closed(&app), 1);
        assert_eq!(focused(&app), Some(earlier));
    }

    #[test]
    fn a_game_without_input_focus_opens_and_closes_the_screen() {
        let scratch = Scratch::new("a_game_without_input_focus_opens_and_closes");
        let mut app = screen_app(&scratch);
        open(&mut app);
        tap(&mut app, KeyCode::ArrowDown);
        assert_eq!(banded(&mut app), [1]);
        tap(&mut app, KeyCode::Escape);
        assert!(!is_open(&mut app));
        assert!(!app.world().contains_resource::<InputFocus>());
    }

    #[derive(Resource, Default)]
    struct Heard(Vec<KeyCode>);

    fn hear(key: On<FocusedInput<KeyboardInput>>, mut heard: ResMut<Heard>) {
        if key.input.state == ButtonState::Pressed {
            heard.0.push(key.input.key_code);
        }
    }

    #[test]
    fn the_screen_keys_do_not_bubble_on_to_the_window() {
        let scratch = Scratch::new("the_screen_keys_do_not_bubble_on_to_the_window");
        let mut app = focus_app(&scratch);
        let window = primary_window(&mut app);
        app.init_resource::<Heard>();
        app.world_mut().entity_mut(window).observe(hear);
        tap(&mut app, KeyCode::KeyA);
        open(&mut app);
        for key_code in [KeyCode::Tab, KeyCode::KeyB, KeyCode::Escape] {
            tap(&mut app, key_code);
        }
        assert!(!is_open(&mut app));
        tap(&mut app, KeyCode::KeyC);
        let heard = &app.world().resource::<Heard>().0;
        assert_eq!(heard[..], [KeyCode::KeyA, KeyCode::KeyC]);
    }

    #[test]
    fn the_screen_takes_back_a_focus_that_nobody_holds() {
        let scratch = Scratch::new("the_screen_takes_back_a_focus_that_nobody_holds");
        let mut app = focus_app(&scratch);
        let window = primary_window(&mut app);
        app.init_resource::<Heard>();
        app.world_mut().entity_mut(window).observe(hear);
        open(&mut app);
        let screen = root(&mut app);
        let despawned = app.world_mut().spawn_empty().id();
        app.world_mut().despawn(despawned);
        for nobody in [None, Some(window), Some(despawned)] {
            let mut focus = app.world_mut().resource_mut::<InputFocus>();
            match nobody {
                Some(holder) => focus.set(holder, FocusCause::Navigated),
                None => focus.clear(),
            }
            tap(&mut app, KeyCode::ArrowDown);
            assert_eq!(focused(&app), Some(screen), "{nobody:?}");
        }
        assert_eq!(banded(&mut app), [3]);
        assert!(app.world().resource::<Heard>().0.is_empty());
    }

    #[test]
    fn a_layer_over_the_screen_that_holds_the_focus_keeps_its_keys() {
        let scratch = Scratch::new("a_layer_over_the_screen_keeps_its_keys");
        let mut app = focus_app(&scratch);
        open(&mut app);
        let screen = root(&mut app);
        // A game's dialog, which closes on Escape and gives the focus back.
        let dialog = app
            .world_mut()
            .spawn_empty()
            .observe(
                move |key: On<FocusedInput<KeyboardInput>>,
                      mut focus: ResMut<InputFocus>,
                      mut commands: Commands| {
                    if key.input.key_code == KeyCode::Escape {
                        focus.set(screen, FocusCause::Navigated);
                        commands.entity(key.focused_entity).despawn();
                    }
                },
            )
            .id();
        focus_on(&mut app, dialog);
        tap(&mut app, KeyCode::ArrowDown);
        assert_eq!(banded(&mut app), [0]);
        tap(&mut app, KeyCode::Escape);
        assert!(is_open(&mut app), "the Escape was the dialog's");
        tap(&mut app, KeyCode::Escape);
        assert!(!is_open(&mut app));
    }

    #[test]
    fn a_capture_waits_while_a_layer_over_the_screen_holds_the_focus() {
        let scratch = Scratch::new("a_capture_waits_under_a_layer");
        let mut app = focus_app(&scratch);
        open(&mut app);
        click(&mut app, Target::Tab(Tab::Controls));
        click(&mut app, Target::Row(0));
        let dialog = app.world_mut().spawn_empty().id();
        focus_on(&mut app, dialog);
        tap(&mut app, KeyCode::KeyJ);
        assert!(shows(&mut app, "Press a key (Esc cancels)"));
        // The layer gone, the next key is the capture's.
        app.world_mut().despawn(dialog);
        tap(&mut app, KeyCode::KeyK);
        assert!(shows(&mut app, "K"));
    }

    #[derive(Resource, Default)]
    struct FocusLosses(usize);

    #[test]
    fn a_click_on_the_screen_leaves_it_the_focus() {
        let scratch = Scratch::new("a_click_on_the_screen_leaves_it_the_focus");
        let mut app = pointer_app(&scratch);
        // As `bevy_ui_widgets` does: a press asks for the focus, and clears it
        // when nothing on the way to the window takes it.
        app.add_plugins((InputFocusPlugin, PointerFocusPlugin));
        app.init_resource::<FocusLosses>();
        open(&mut app);
        let screen = root(&mut app);
        // Counted, as the screen would take a cleared focus back next frame.
        app.world_mut()
            .entity_mut(screen)
            .observe(|_: On<FocusLost>, mut losses: ResMut<FocusLosses>| losses.0 += 1);
        press_and_release(&mut app, vec2(10.0, 10.0));
        assert_eq!(focused(&app), Some(screen), "beside the panel");
        let audio = centre(&mut app, Target::Tab(Tab::Audio));
        press_and_release(&mut app, audio);
        assert!(shows(&mut app, "Master"));
        assert_eq!(focused(&app), Some(screen), "on a button");
        assert_eq!(app.world().resource::<FocusLosses>().0, 0);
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
