//! The HUD: how many units there are and how many are selected, a panel for the
//! selection with its commands, and a notice line saying what was just done.

use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui::Pressed;
use bevy::ui_widgets::{Activate, Button};
use gt_cutscene::cutscene_idle;
use gt_hud::{HudPlugin, HudSystems, Notice, keys_on_world};
use gt_path::{NavOrder, PathSystems};
use gt_settings::{Actions, OpenSettings, settings_closed};

use crate::input::Selected;
use crate::scene::GameUi;
use crate::units::UnitKind;
use crate::{Action, AppState, BeforePathPlanning};

const PANEL: Color = Color::srgba(0.05, 0.05, 0.07, 0.85);
const BORDER: Color = Color::srgb(0.6, 0.6, 0.6);
const TEXT: Color = Color::srgb(0.92, 0.92, 0.9);
const NOTICE: Color = Color::srgb(1.0, 0.9, 0.55);
const BUTTON: Color = Color::srgb(0.18, 0.19, 0.23);
const BUTTON_HOVERED: Color = Color::srgb(0.3, 0.32, 0.4);
const BUTTON_PRESSED: Color = Color::srgb(0.5, 0.42, 0.2);
const FONT_SIZE: f32 = 18.0;

/// The notice line's next text. The last one sent in a frame wins.
#[derive(Message, Clone, Debug)]
pub(crate) struct HudNote(pub String);

/// What a button of the panel does.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Command {
    /// Stops the selected units.
    Stop,
    /// Empties the selection.
    Deselect,
    /// Opens the settings screen.
    Settings,
}

/// The node the HUD hangs from.
#[derive(Component)]
pub(crate) struct HudRoot;

/// A line that counts units.
#[derive(Component, Clone, Copy)]
pub(crate) enum Count {
    /// All units, and how many of them are selected.
    All,
    /// The selection, by kind.
    SelectedKinds,
}

/// The units a stop acts on: the selected ones that are under way.
type Stoppable<'w, 's> = Query<'w, 's, Entity, (With<Selected>, With<NavOrder>)>;

/// The HUD, its buttons, the stop key and the notice line.
pub(crate) fn add_hud(app: &mut App) {
    app.add_plugins(HudPlugin)
        .add_message::<HudNote>()
        .add_systems(OnEnter(AppState::Playing), spawn_hud)
        .add_systems(
            Update,
            (
                stop_by_key
                    .before(PathSystems)
                    .in_set(BeforePathPlanning)
                    .run_if(settings_closed())
                    .run_if(cutscene_idle())
                    .run_if(keys_on_world()),
                // Past the traced path span, which ends with `PathSystems`.
                (show_counts, shade_buttons).after(PathSystems),
            )
                .run_if(in_state(AppState::Playing)),
        )
        .add_systems(
            PostUpdate,
            show_notes
                .before(HudSystems::Notices)
                .run_if(cutscene_idle()),
        );
}

/// The text of the top-left corner.
pub fn readout(units: usize, selected: usize) -> String {
    format!("Units {units}   Selected {selected}")
}

/// The text of the panel: the selection by kind.
pub fn by_kind(small: usize, large: usize) -> String {
    format!("Small {small}   Large {large}")
}

/// The count in the top-left corner and, from the bottom up, the panel and the
/// notice line.
fn spawn_hud(mut commands: Commands) {
    let font = TextFont::from_font_size(FONT_SIZE);
    // Layout only: it covers the window, and the pointer goes through it.
    let root = Node {
        width: percent(100),
        height: percent(100),
        flex_direction: FlexDirection::Column,
        justify_content: JustifyContent::FlexEnd,
        align_items: AlignItems::Center,
        padding: UiRect::bottom(px(12)),
        row_gap: px(8),
        ..default()
    };
    let corner = Node {
        position_type: PositionType::Absolute,
        left: px(12),
        top: px(12),
        ..default()
    };
    let panel = Node {
        width: px(420),
        height: px(96),
        flex_direction: FlexDirection::Column,
        justify_content: JustifyContent::SpaceBetween,
        align_items: AlignItems::Center,
        padding: UiRect::all(px(12)),
        border: UiRect::all(px(1)),
        ..default()
    };
    commands
        .spawn((HudRoot, GameUi, root, Pickable::IGNORE))
        .with_children(|hud| {
            hud.spawn((
                Count::All,
                corner,
                Text::default(),
                font.clone(),
                TextColor(TEXT),
                TextShadow::default(),
                Pickable::IGNORE,
            ));
            hud.spawn((Notice::default(), font.clone(), TextColor(NOTICE)));
            hud.spawn((panel, BackgroundColor(PANEL), BorderColor::all(BORDER)))
                .with_children(|panel| {
                    panel.spawn((
                        Count::SelectedKinds,
                        Text::default(),
                        font.clone(),
                        TextColor(TEXT),
                    ));
                    spawn_buttons(panel, &font);
                });
        });
}

/// The panel's row of commands. The buttons take no `TabIndex`: a click leaves
/// the keys with the world.
fn spawn_buttons(panel: &mut ChildSpawnerCommands, font: &TextFont) {
    let row = Node {
        width: percent(100),
        justify_content: JustifyContent::SpaceBetween,
        ..default()
    };
    panel.spawn(row).with_children(|row| {
        for (command, label) in [
            (Command::Stop, "Stop"),
            (Command::Deselect, "Deselect"),
            (Command::Settings, "Settings"),
        ] {
            let node = Node {
                width: px(100),
                height: px(32),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                ..default()
            };
            row.spawn((
                command,
                Button,
                Hovered::default(),
                node,
                BackgroundColor(BUTTON),
            ))
            .with_child((Text::new(label), font.clone(), TextColor(TEXT)))
            .observe(run_command.run_if(cutscene_idle().and_then(crate::pause::gameplay_running)));
        }
    });
}

fn run_command(
    activate: On<Activate>,
    buttons: Query<&Command>,
    selected: Query<Entity, With<Selected>>,
    moving: Stoppable,
    mut commands: Commands,
    mut notes: MessageWriter<HudNote>,
    mut settings: MessageWriter<OpenSettings>,
) {
    let Ok(&command) = buttons.get(activate.entity) else {
        return;
    };
    match command {
        Command::Stop => stop(&moving, &mut commands, &mut notes),
        Command::Deselect => {
            for unit in &selected {
                commands.entity(unit).remove::<Selected>();
            }
        }
        Command::Settings => {
            settings.write(OpenSettings);
        }
    }
}

fn stop_by_key(
    actions: Res<Actions<Action>>,
    moving: Stoppable,
    mut commands: Commands,
    mut notes: MessageWriter<HudNote>,
) {
    if actions.just_pressed(Action::Stop) {
        stop(&moving, &mut commands, &mut notes);
    }
}

/// Takes the orders from the selected units, and says how many had one.
fn stop(moving: &Stoppable, commands: &mut Commands, notes: &mut MessageWriter<HudNote>) {
    let mut count = 0;
    for unit in moving {
        commands.entity(unit).remove::<NavOrder>();
        count += 1;
    }
    if count > 0 {
        let text = format!("Stopped {count} units");
        info!("{text}");
        notes.write(HudNote(text));
    }
}

/// Writes the counting lines when a number in them changes.
fn show_counts(
    units: Query<(&UnitKind, Has<Selected>)>,
    mut lines: Query<(&Count, &mut Text)>,
    mut shown: Local<Option<[usize; 3]>>,
) {
    let [mut all, mut small, mut large] = [0; 3];
    for (kind, selected) in &units {
        all += 1;
        if selected {
            match kind {
                UnitKind::Small => small += 1,
                UnitKind::Large => large += 1,
            }
        }
    }
    if lines.is_empty() || *shown == Some([all, small, large]) {
        return;
    }
    *shown = Some([all, small, large]);
    for (line, mut text) in &mut lines {
        text.0 = match line {
            Count::All => readout(all, small + large),
            Count::SelectedKinds => by_kind(small, large),
        };
    }
}

fn shade_buttons(
    mut buttons: Query<(&Hovered, Has<Pressed>, &mut BackgroundColor), With<Command>>,
) {
    for (hovered, pressed, mut background) in &mut buttons {
        let colour = if pressed {
            BUTTON_PRESSED
        } else if hovered.get() {
            BUTTON_HOVERED
        } else {
            BUTTON
        };
        background.set_if_neq(BackgroundColor(colour));
    }
}

fn show_notes(mut notes: MessageReader<HudNote>, mut lines: Query<&mut Text, With<Notice>>) {
    let Some(HudNote(note)) = notes.read().last() else {
        return;
    };
    for mut text in &mut lines {
        text.0.clone_from(note);
    }
}

#[cfg(test)]
mod tests {
    use bevy::input::ButtonState;
    use gt_cutscene::CutscenePlaying;
    use gt_path::MoveOrder;

    use super::*;
    use crate::input::tests::{app, selected, unit};
    use crate::scene::add_intro;
    use crate::scene::tests::some_scene;
    use crate::tests::{Scratch, key};

    /// Activates the panel's button for `command`, as a click on it does. The
    /// flush applies what the observer queued: in the game the click's `Activate`
    /// is itself a command, whose flush does that.
    fn activate(app: &mut App, command: Command) {
        let world = app.world_mut();
        let (entity, _) = world
            .query::<(Entity, &Command)>()
            .iter(world)
            .find(|&(_, &of)| of == command)
            .expect("a button for the command");
        world.trigger(Activate { entity });
        world.flush();
    }

    fn notice(app: &mut App) -> String {
        let world = app.world_mut();
        let mut lines = world.query_filtered::<&Text, With<Notice>>();
        lines.single(world).expect("one notice").0.clone()
    }

    /// Three units under way, the first two of them selected.
    fn under_way(app: &mut App) -> [Entity; 3] {
        let units = [0.0, 10.0, -10.0].map(|x| unit(app, Vec2::new(x, 0.0)));
        app.update();
        app.world_mut().write_message(MoveOrder {
            units: units.to_vec(),
            to: Vec2::new(30.0, 30.0),
        });
        app.update();
        for unit in units {
            assert!(app.world().get::<NavOrder>(unit).is_some());
        }
        for unit in &units[..2] {
            app.world_mut().entity_mut(*unit).insert(Selected);
        }
        units
    }

    fn ordered(app: &App, units: [Entity; 3]) -> [bool; 3] {
        units.map(|unit| app.world().get::<NavOrder>(unit).is_some())
    }

    #[test]
    fn the_texts_read_as_the_hud_shows_them() {
        assert_eq!(readout(200, 12), "Units 200   Selected 12");
        assert_eq!(by_kind(10, 2), "Small 10   Large 2");
    }

    #[test]
    fn the_counts_follow_the_selection() {
        let scratch = Scratch::new("hud-counts");
        let mut app = app(&scratch);
        let a = unit(&mut app, Vec2::ZERO);
        unit(&mut app, Vec2::new(10.0, 0.0));
        let lines = |app: &mut App| {
            let world = app.world_mut();
            let mut query = world.query::<(&Count, &Text)>();
            let mut lines: Vec<String> =
                query.iter(world).map(|(_, text)| text.0.clone()).collect();
            lines.sort();
            lines
        };
        app.update();
        assert_eq!(lines(&mut app), [by_kind(0, 0), readout(2, 0)]);
        app.world_mut().entity_mut(a).insert(Selected);
        app.update();
        assert_eq!(lines(&mut app), [by_kind(1, 0), readout(2, 1)]);
    }

    #[test]
    fn rts_pause_rejects_hud_activations_during_opening_picking() {
        use bevy::ecs::schedule::common_conditions::run_once;
        use bevy::picking::PickingSystems;
        let scratch = Scratch::new("pause-hud");
        let mut app = app(&scratch);
        let units = under_way(&mut app);
        app.add_systems(
            PreUpdate,
            (|buttons: Query<Entity, With<Command>>, mut commands: Commands| {
                for entity in &buttons {
                    commands.trigger(Activate { entity });
                }
            })
            .in_set(PickingSystems::Hover)
            .run_if(run_once),
        );
        key(&mut app, KeyCode::Escape, ButtonState::Pressed);
        app.update();
        let unchanged = |app: &mut App| {
            assert_eq!(ordered(app, units), [true; 3]);
            assert_eq!(selected(app).len(), 2);
            assert!(!app.world().contains_resource::<gt_settings::SettingsOpen>());
        };
        unchanged(&mut app);
        key(&mut app, KeyCode::Escape, ButtonState::Released);
        app.update();
        crate::tests::tap(&mut app, KeyCode::Escape);
        unchanged(&mut app);
    }

    #[test]
    fn stop_stops_the_selection_and_says_so() {
        let scratch = Scratch::new("hud-stop");
        let mut app = app(&scratch);
        let units = under_way(&mut app);
        activate(&mut app, Command::Stop);
        app.update();
        assert_eq!(ordered(&app, units), [false, false, true]);
        assert_eq!(notice(&mut app), "Stopped 2 units");
    }

    #[test]
    fn the_stop_key_stops_as_the_button_does() {
        let scratch = Scratch::new("hud-stop-key");
        let mut app = app(&scratch);
        let units = under_way(&mut app);
        key(&mut app, KeyCode::KeyH, ButtonState::Pressed);
        app.update();
        assert_eq!(ordered(&app, units), [false, false, true]);
        assert_eq!(notice(&mut app), "Stopped 2 units");
    }

    #[test]
    fn deselect_and_settings_do_what_they_say() {
        let scratch = Scratch::new("hud-commands");
        let mut app = app(&scratch);
        let a = unit(&mut app, Vec2::ZERO);
        app.world_mut().entity_mut(a).insert(Selected);
        app.update();
        activate(&mut app, Command::Deselect);
        assert!(selected(&mut app).is_empty());
        activate(&mut app, Command::Settings);
        let sent = app
            .world_mut()
            .resource_mut::<Messages<OpenSettings>>()
            .drain()
            .count();
        assert_eq!(sent, 1);
    }

    #[test]
    fn a_cut_scene_hides_the_hud_and_gives_it_back() {
        let scratch = Scratch::new("hud-scene-hidden");
        let mut app = app(&scratch);
        add_intro(&mut app, &["--no-intro".into()]);
        let shown = |app: &mut App| {
            app.update();
            let world = app.world_mut();
            let mut roots = world.query_filtered::<&Visibility, With<HudRoot>>();
            *roots.single(world).expect("one HUD")
        };
        assert_eq!(shown(&mut app), Visibility::Inherited);
        app.insert_resource(some_scene());
        assert_eq!(shown(&mut app), Visibility::Hidden);
        app.world_mut().remove_resource::<CutscenePlaying>();
        assert_eq!(shown(&mut app), Visibility::Inherited);
    }

    #[test]
    fn a_cut_scene_holds_the_stop_key_and_the_buttons() {
        let scratch = Scratch::new("hud-scene-held");
        let mut app = app(&scratch);
        let units = under_way(&mut app);
        app.insert_resource(some_scene());
        key(&mut app, KeyCode::KeyH, ButtonState::Pressed);
        app.update();
        assert_eq!(ordered(&app, units), [true; 3]);
        for command in [Command::Stop, Command::Deselect, Command::Settings] {
            activate(&mut app, command);
        }
        assert_eq!(ordered(&app, units), [true; 3]);
        assert_eq!(selected(&mut app).len(), 2);
        assert!(app.world().resource::<Messages<OpenSettings>>().is_empty());
    }

    #[test]
    fn a_cut_scene_holds_the_notice_line() {
        let scratch = Scratch::new("hud-scene-notice");
        let mut app = app(&scratch);
        app.update();
        app.insert_resource(some_scene());
        app.world_mut()
            .write_message(HudNote("Placed a building".into()));
        app.update();
        assert_eq!(notice(&mut app), "");
    }
}
