//! The RTS starter's pause page and the frame barrier around gameplay.

use bevy::picking::PickingSystems;
use bevy::prelude::*;
use gt_cutscene::cutscene_idle;
use gt_map::{MapSystems, map_closed};
use gt_npc::NpcSystems;
use gt_path::PathSystems;
use gt_settings::{
    Binding, Bindings, DialogPlugin, DialogRow, DialogSystems, PauseAction, PauseMenu,
    PauseMenuAction, PauseMenuPlugin, PauseSystems, PauseTexts, SettingsSystems, settings_closed,
};

use crate::{Action, AppState, BeforePathPlanning};

#[derive(Resource)]
struct Paused {
    menu: Entity,
}

#[derive(Resource, Default)]
pub(crate) struct PauseFrame(bool);

pub(crate) fn add_pause(app: &mut App) {
    app.add_plugins((DialogPlugin, PauseMenuPlugin))
        .init_resource::<PauseFrame>()
        // Decide before picking can activate the HUD or publish map clicks.
        .add_systems(
            PreUpdate,
            (
                latch_pause_frame,
                open_pause
                    .run_if(in_state(AppState::Playing))
                    .run_if(cutscene_idle())
                    .run_if(settings_closed())
                    .run_if(map_closed()),
            )
                .chain()
                .after(SettingsSystems::Actions)
                .before(PickingSystems::Hover)
                .before(MapSystems::Input),
        )
        .add_systems(
            Update,
            // A menu opened and resumed in one update must be gone before it is drawn.
            finish_pause
                .after(PauseSystems::Action)
                .before(DialogSystems::Draw)
                .run_if(in_state(AppState::Playing)),
        )
        .add_systems(
            Update,
            crate::input::cancel_drag
                .before(BeforePathPlanning)
                .run_if(not(gameplay_running)),
        )
        .configure_sets(
            Update,
            (BeforePathPlanning, PathSystems, NpcSystems).run_if(gameplay_running),
        );
}

fn latch_pause_frame(paused: Option<Res<Paused>>, mut frame: ResMut<PauseFrame>) {
    frame.0 = paused.is_some();
}

pub(crate) fn gameplay_running(frame: Res<PauseFrame>) -> bool {
    !frame.0
}

fn open_pause(
    mut commands: Commands,
    mut actions: ResMut<gt_settings::Actions<Action>>,
    bindings: Res<Bindings<Action>>,
    mut keys: ResMut<ButtonInput<KeyCode>>,
    mut mouse: ResMut<ButtonInput<MouseButton>>,
    paused: Option<Res<Paused>>,
    mut frame: ResMut<PauseFrame>,
) {
    if paused.is_some() || !actions.just_pressed(Action::Settings) {
        return;
    }
    let menu = PauseMenu::spawn(
        &mut commands,
        PauseTexts {
            title: "Paused".into(),
            hint: "Escape to resume".into(),
            resume: "Resume".into(),
            settings: "Settings".into(),
            quit: "Quit".into(),
            question: "Quit the game?".into(),
            cancel: "Cancel".into(),
            confirm_quit: "Quit".into(),
        },
        Vec::<DialogRow>::new(),
        None,
    );
    commands.insert_resource(Paused { menu });
    actions.consume(Action::Settings);
    // Dialogs read raw input. Leave simultaneous navigation presses intact.
    match bindings.binding(Action::Settings) {
        Binding::Key(key) => keys.clear_just_pressed(key),
        Binding::Mouse(button) => mouse.clear_just_pressed(button),
    };
    frame.0 = true;
}

fn finish_pause(
    mut commands: Commands,
    paused: Option<Res<Paused>>,
    mut actions: MessageReader<PauseMenuAction>,
    mut exit: MessageWriter<AppExit>,
    mut frame: ResMut<PauseFrame>,
) {
    let Some(paused) = paused else {
        return;
    };
    for action in actions.read().filter(|action| action.menu == paused.menu) {
        match action.action {
            PauseAction::Resume => {
                commands.entity(paused.menu).despawn();
                commands.remove_resource::<Paused>();
                // Keep gameplay held for this frame; it resumes on the next one.
                frame.0 = true;
            }
            PauseAction::Quit => {
                exit.write(AppExit::Success);
            }
            PauseAction::GameRow(_) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use bevy::input::ButtonState;
    use gt_settings::DialogCursor;

    use super::*;
    use crate::input::tests::app;
    use crate::tests::{Scratch, key};

    fn pause_cursor(app: &mut App) -> DialogCursor {
        let world = app.world_mut();
        let mut menus = world.query_filtered::<&DialogCursor, With<PauseMenu>>();
        *menus.single(world).expect("one pause menu")
    }

    #[test]
    fn escape_opens_pause_without_resuming() {
        let scratch = Scratch::new("pause-escape");
        let mut app = app(&scratch);
        key(&mut app, KeyCode::Escape, ButtonState::Pressed);
        app.update();
        assert_eq!(pause_cursor(&mut app), DialogCursor::at(0));
        assert!(app.world().contains_resource::<Paused>());
    }

    #[test]
    fn down_with_escape_moves_pause_to_settings_on_the_opening_frame() {
        let scratch = Scratch::new("pause-escape-down");
        let mut app = app(&scratch);
        key(&mut app, KeyCode::Escape, ButtonState::Pressed);
        key(&mut app, KeyCode::ArrowDown, ButtonState::Pressed);
        app.update();
        assert_eq!(pause_cursor(&mut app), DialogCursor::at(1));
    }
}
