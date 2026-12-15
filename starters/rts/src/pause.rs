//! The RTS starter's pause page and the frame barrier around gameplay.

use bevy::prelude::*;
use gt_cutscene::cutscene_idle;
use gt_map::map_closed;
use gt_npc::NpcSystems;
use gt_path::PathSystems;
use gt_settings::{
    DialogPlugin, DialogRow, PauseAction, PauseMenu, PauseMenuAction, PauseMenuPlugin,
    PauseSystems, PauseTexts, settings_closed,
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
        .add_systems(PreUpdate, latch_pause_frame)
        .add_systems(
            Update,
            open_pause
                .before(NpcSystems)
                .before(BeforePathPlanning)
                .run_if(in_state(AppState::Playing))
                .run_if(cutscene_idle())
                .run_if(settings_closed())
                .run_if(map_closed()),
        )
        .add_systems(
            Update,
            finish_pause
                .after(PauseSystems::Action)
                .run_if(in_state(AppState::Playing)),
        )
        .add_systems(
            Update,
            crate::input::cancel_drag
                .after(open_pause)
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
