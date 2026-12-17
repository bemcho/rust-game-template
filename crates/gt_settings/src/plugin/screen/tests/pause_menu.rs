use super::*;
use crate::{
    Dialog, DialogCursor, DialogDefaults, DialogDirection, DialogPlugin, DialogRow, DialogRowNode,
    DialogStyle, PauseAction, PauseMenu, PauseMenuAction, PauseMenuPlugin, PausePage, PauseStyles,
    PauseTexts,
};

fn fixture(scratch: &Scratch) -> App {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        InputPlugin,
        plugin_for_test(scratch).screen(ScreenStyle::default()),
        DialogPlugin,
        PauseMenuPlugin,
    ));
    watch_widgets(&mut app);
    app
}

fn texts() -> PauseTexts {
    PauseTexts {
        title: "Paused".into(),
        hint: "Choose".into(),
        resume: "Resume".into(),
        settings: "Settings".into(),
        quit: "Quit".into(),
        question: "Quit?".into(),
        cancel: "Cancel".into(),
        confirm_quit: "Exit".into(),
    }
}

fn spawn(app: &mut App, rows: Vec<DialogRow>, styles: Option<PauseStyles>) -> Entity {
    let world = app.world_mut();
    let menu = PauseMenu::spawn(&mut world.commands(), texts(), rows, styles);
    world.flush();
    menu
}

fn paused(scratch: &Scratch) -> (App, Entity) {
    let mut app = fixture(scratch);
    let menu = spawn(&mut app, vec![], None);
    app.update();
    (app, menu)
}

// Queue the release for the next update, without inserting an idle frame.
fn frame(app: &mut App, code: KeyCode) {
    key(app, code, ButtonState::Pressed);
    app.update();
    key(app, code, ButtonState::Released);
}

fn cursor(app: &App, menu: Entity) -> usize {
    app.world().get::<DialogCursor>(menu).unwrap().lit()
}

fn page(app: &App, menu: Entity) -> PausePage {
    app.world().get::<PauseMenu>(menu).unwrap().page()
}

fn actions(app: &mut App) -> Vec<PauseMenuAction> {
    app.world_mut()
        .resource_mut::<Messages<PauseMenuAction>>()
        .drain()
        .collect()
}

fn cues(app: &mut App) -> Vec<MenuMove> {
    widget_moves(app)
        .into_iter()
        .map(|message| message.kind)
        .collect()
}

fn click_pause(app: &mut App, menu: Entity, row: usize) {
    crate::plugin::dialog::tests::wait_out_a_double_click(app);
    let world = app.world_mut();
    let entity = world
        .query::<(Entity, &DialogRowNode)>()
        .iter(world)
        .find(|(_, node)| node.dialog == menu && node.row == row)
        .unwrap()
        .0;
    world.trigger(click_event(entity, PointerButton::Primary));
}

fn request_settings(app: &mut App, menu: Entity) {
    click_pause(app, menu, 1);
    app.update();
    assert!(!is_open(app));
    assert_eq!(cues(app), [MenuMove::Confirm]);
}

fn focus(app: &App) -> Focus {
    app.world().resource::<Screen<TestAction>>().menu.focus()
}

#[test]
fn opening_down_precedes_next_frame_hover_and_rejects_old_click() {
    let scratch = Scratch::new("opening_down_precedes_next_frame_hover");
    let (mut app, menu) = paused(&scratch);
    request_settings(&mut app, menu);
    click_pause(&mut app, menu, 2);
    frame(&mut app, KeyCode::ArrowDown);
    assert_eq!(focus(&app), (Tab::Display, 1));
    assert_eq!(cues(&mut app), [MenuMove::Step]);
    assert_eq!(cursor(&app, menu), 1);
    hover(&mut app, Target::Row(3));
    assert_eq!(focus(&app), (Tab::Display, 3));
    assert_eq!(page(&app, menu), PausePage::Menu);
    assert!(actions(&mut app).is_empty());
}

#[test]
fn opening_enter_cannot_activate_back_on_the_next_hover() {
    let scratch = Scratch::new("opening_enter_before_hover");
    let (mut app, menu) = paused(&scratch);
    request_settings(&mut app, menu);
    frame(&mut app, KeyCode::Enter);
    assert_eq!(focus(&app), (Tab::Display, 0));
    hover(&mut app, Target::Row(4));
    assert_eq!(focus(&app), (Tab::Display, 4));
    assert!(actions(&mut app).is_empty());
}

#[test]
fn opening_enter_activates_revert_before_hover_can_select_keep() {
    let scratch = Scratch::new("opening_enter_reverts_display");
    let (mut app, menu) = paused(&scratch);
    send(
        &mut app,
        SetDisplay(DisplaySettings {
            mode: DisplayMode::Borderless,
            ..default()
        }),
    );
    request_settings(&mut app, menu);
    frame(&mut app, KeyCode::Enter);
    assert_eq!(focus(&app), (Tab::Display, 1));
    assert_eq!(cues(&mut app), [MenuMove::Confirm]);
    hover(&mut app, Target::Row(0));
    assert!(!app.world().contains_resource::<PendingDisplay>());
    assert!(shows(&mut app, "windowed"));
    assert_eq!(focus(&app), (Tab::Display, 0));
}

#[test]
fn opening_tab_then_down_selects_second_audio_row() {
    let scratch = Scratch::new("opening_tab_then_down");
    let (mut app, menu) = paused(&scratch);
    request_settings(&mut app, menu);
    frame(&mut app, KeyCode::Tab);
    assert_eq!(focus(&app), (Tab::Audio, 0));
    frame(&mut app, KeyCode::ArrowDown);
    assert_eq!(focus(&app), (Tab::Audio, 1));
}

#[test]
fn opening_escape_returns_to_pause_without_resuming() {
    let scratch = Scratch::new("opening_escape_returns_to_pause");
    let (mut app, menu) = paused(&scratch);
    request_settings(&mut app, menu);
    frame(&mut app, KeyCode::Escape);
    assert!(!is_open(&mut app));
    assert_eq!(cursor(&app, menu), 1);
    assert!(actions(&mut app).is_empty());
    assert_eq!(cues(&mut app), [MenuMove::Back]);
}

#[test]
fn quit_then_fresh_escape_restores_quit_and_ignores_old_release() {
    let scratch = Scratch::new("quit_then_fresh_escape");
    let (mut app, menu) = paused(&scratch);
    frame(&mut app, KeyCode::ArrowUp);
    frame(&mut app, KeyCode::Enter);
    click_pause(&mut app, menu, 1);
    frame(&mut app, KeyCode::Escape);
    app.update();
    assert_eq!(page(&app, menu), PausePage::Menu);
    assert_eq!(cursor(&app, menu), 2);
    assert!(actions(&mut app).is_empty());
    assert_eq!(
        cues(&mut app),
        [MenuMove::Step, MenuMove::Confirm, MenuMove::Back]
    );
}

#[test]
fn resume_then_fresh_escape_can_reopen_before_the_fixed_loop() {
    use bevy::input::InputSystems;
    let scratch = Scratch::new("resume_then_fresh_escape");
    let (mut app, menu) = paused(&scratch);
    app.add_systems(
        PreUpdate,
        (|mut commands: Commands, mut keys: ResMut<ButtonInput<KeyCode>>| {
            if keys.clear_just_pressed(KeyCode::Escape) {
                PauseMenu::spawn(&mut commands, texts(), vec![], None);
            }
        })
        .after(InputSystems),
    );
    frame(&mut app, KeyCode::Enter);
    assert_eq!(
        actions(&mut app),
        [PauseMenuAction {
            menu,
            action: PauseAction::Resume
        }]
    );
    app.world_mut().despawn(menu);
    app.add_systems(bevy::app::RunFixedMainLoop, |menus: Query<&PauseMenu>| {
        assert_eq!(menus.single().unwrap().page(), PausePage::Menu);
    });
    key(&mut app, KeyCode::ArrowDown, ButtonState::Pressed);
    frame(&mut app, KeyCode::Escape);
    let world = app.world_mut();
    let reopened = world
        .query_filtered::<Entity, With<PauseMenu>>()
        .single(world)
        .unwrap();
    assert_ne!(reopened, menu);
    assert_eq!(cursor(&app, reopened), 1);
    assert_eq!(cues(&mut app), [MenuMove::Confirm, MenuMove::Step]);
    assert!(actions(&mut app).is_empty());
}

#[test]
fn confirmation_inherits_raised_style_and_only_first_activation_counts() {
    for use_pointer in [false, true] {
        let scratch = Scratch::new("pause_confirmation_inherits_style");
        let mut app = fixture(&scratch);
        let style = DialogStyle {
            raised: raised_fixture(7.),
            ..default()
        };
        app.insert_resource(DialogDefaults(style.clone()));
        let menu = spawn(&mut app, vec![], None);
        app.update();
        assert_eq!(app.world().get::<DialogStyle>(menu), Some(&style));
        click_pause(&mut app, menu, 2);
        app.update();
        app.update();
        assert_eq!(page(&app, menu), PausePage::ConfirmQuit);
        assert_eq!(cursor(&app, menu), 0);
        assert_eq!(app.world().get::<DialogStyle>(menu), Some(&style));
        assert_eq!(
            app.world().get::<Dialog>(menu).unwrap().direction,
            DialogDirection::Row
        );
        frame(&mut app, KeyCode::ArrowRight);
        cues(&mut app);
        if use_pointer {
            click_pause(&mut app, menu, 1);
            click_pause(&mut app, menu, 0);
        }
        frame(&mut app, KeyCode::Enter);
        assert_eq!(
            actions(&mut app),
            [PauseMenuAction {
                menu,
                action: PauseAction::Quit
            }]
        );
        assert_eq!(cues(&mut app), [MenuMove::Confirm]);
    }
}

#[test]
fn game_rows_and_explicit_styles_survive_cancel() {
    let scratch = Scratch::new("pause_game_rows");
    let mut app = fixture(&scratch);
    let styles = PauseStyles {
        menu: DialogStyle { z: 31, ..default() },
        confirm_quit: DialogStyle { z: 32, ..default() },
    };
    let menu = spawn(
        &mut app,
        vec![DialogRow::new("Save"), DialogRow::new("Load")],
        Some(styles),
    );
    app.update();
    let dialog = app.world().get::<Dialog>(menu).unwrap();
    assert_eq!(
        dialog
            .rows
            .iter()
            .map(|row| row.name.as_str())
            .collect::<Vec<_>>(),
        ["Resume", "Save", "Load", "Settings", "Quit"]
    );
    click_pause(&mut app, menu, 4);
    app.update();
    app.update();
    assert_eq!(app.world().get::<DialogStyle>(menu).unwrap().z, 32);
    frame(&mut app, KeyCode::Enter);
    app.update();
    assert_eq!(cursor(&app, menu), 4);
    assert_eq!(app.world().get::<DialogStyle>(menu).unwrap().z, 31);
    click_pause(&mut app, menu, 2);
    app.update();
    assert_eq!(
        actions(&mut app),
        [PauseMenuAction {
            menu,
            action: PauseAction::GameRow(1)
        }]
    );
}

#[test]
fn higher_dialog_owns_escape_then_pause_can_resume() {
    let scratch = Scratch::new("higher_dialog_owns_escape");
    let (mut app, menu) = paused(&scratch);
    let higher =
        crate::plugin::dialog::tests::spawn_dialog(&mut app, 9999, vec![DialogRow::new("Load")]);
    frame(&mut app, KeyCode::Escape);
    assert!(actions(&mut app).is_empty());
    app.world_mut().despawn(higher);
    frame(&mut app, KeyCode::Escape);
    assert_eq!(
        actions(&mut app),
        [PauseMenuAction {
            menu,
            action: PauseAction::Resume
        }]
    );
}

#[test]
fn direct_open_skips_opening_key_and_display_escape_only_reverts() {
    let scratch = Scratch::new("pause_direct_open");
    let (mut app, menu) = paused(&scratch);
    app.world_mut().write_message(OpenSettings);
    frame(&mut app, KeyCode::ArrowDown);
    assert_eq!(focus(&app), (Tab::Display, 0));
    apply_borderless(&mut app);
    tap(&mut app, KeyCode::Escape);
    assert!(!app.world().contains_resource::<PendingDisplay>());
    assert!(is_open(&mut app));
    app.world_mut().write_message(MouseButtonInput {
        button: MouseButton::Left,
        state: ButtonState::Pressed,
        window: Entity::PLACEHOLDER,
    });
    frame(&mut app, KeyCode::Escape);
    assert!(!is_open(&mut app));
    assert!(
        app.world()
            .resource::<ButtonInput<MouseButton>>()
            .just_pressed(MouseButton::Left)
    );
    assert_eq!(cursor(&app, menu), 0);
    assert!(actions(&mut app).is_empty());
}
