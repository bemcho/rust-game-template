//! The intro: a flyover of the demo sites on entering the game, which the
//! pause key skips, and what holds still or hides while it plays.

use bevy::camera::visibility::VisibilitySystems;
use bevy::prelude::*;
use bevy::transform::TransformSystems;
use gt_camera::{OrbitCamera, OrbitCameraSystems};
use gt_cutscene::{
    Cutscene, CutsceneEnded, CutscenePlaying, CutscenePlugin, CutsceneSystems, Mark, PlayCutscene,
    Shot, SkipCutscene, cutscene_idle, cutscene_playing,
};
use gt_map::MapSystems;
use gt_settings::{Actions, settings_closed};
use gt_terrain::TerrainFocus;

use crate::intro::{SECONDS, View, views};
use crate::{Action, AppState, FocusMarker, Ring, fine_radius, land};

/// The intro's name in the cut scene's messages.
pub(crate) const INTRO: &str = "intro";

/// The intro is still to be played.
#[derive(Resource)]
pub(crate) struct IntroPending;

/// The game's own UI, the HUD and the minimap, which a scene hides.
#[derive(Component)]
pub(crate) struct GameUi;

/// Plays the intro once, on entering the game, unless `args` has `--no-intro`.
pub(crate) fn add_intro(app: &mut App, args: &[String]) {
    if !args.iter().any(|arg| arg == "--no-intro") {
        app.insert_resource(IntroPending);
    }
    app.add_plugins(CutscenePlugin::new())
        // The scene has the camera and the pointer. The rig takes the camera
        // back in the frame after the scene's last.
        .configure_sets(
            PostUpdate,
            OrbitCameraSystems
                .run_if(cutscene_idle())
                .before(CutsceneSystems::Control),
        )
        .configure_sets(PreUpdate, MapSystems::Input.run_if(cutscene_idle()))
        .add_systems(
            Update,
            (
                play_intro
                    .run_if(in_state(AppState::Playing))
                    .run_if(resource_exists::<IntroPending>),
                skip_intro
                    .run_if(cutscene_playing())
                    .run_if(settings_closed()),
                log_intro,
            ),
        )
        .add_systems(
            PostUpdate,
            (follow_scene, hide_ring)
                .after(CutsceneSystems::Roll)
                .before(TransformSystems::Propagate)
                .run_if(cutscene_playing()),
        )
        // Not only while a scene plays: it also brings the UI back.
        .add_systems(
            PostUpdate,
            hide_game_ui
                .after(CutsceneSystems::Roll)
                .before(VisibilitySystems::VisibilityPropagate),
        );
}

/// A held title card over the whole land, then the town, the compound and the
/// way back to the start.
pub(crate) fn intro_scene([overview, town, compound, start]: [View; 4]) -> Cutscene {
    let mark = |point: [f32; 3]| Mark::at(Vec3::from_array(point));
    let flight = |seconds, from: View, to: View| {
        Shot::moving(
            seconds,
            [from.eye, to.eye].map(mark),
            [from.look, to.look].map(mark),
        )
    };
    let [card, to_town, to_compound, to_start] = SECONDS;
    Cutscene {
        name: INTRO.into(),
        shots: vec![
            Shot::held(card, mark(overview.eye), mark(overview.look))
                .card()
                .saying("rust-game-template: rts"),
            flight(to_town, overview, town)
                .saying("A town: lanes for small units, a street for all"),
            flight(to_compound, town, compound).saying("A compound: one closed square"),
            flight(to_start, compound, start),
        ],
    }
}

/// Starts the intro once there is a camera; it ends on that camera's view.
fn play_intro(
    mut commands: Commands,
    cameras: Query<&OrbitCamera>,
    mut play: MessageWriter<PlayCutscene>,
) {
    let Ok(camera) = cameras.single() else {
        return;
    };
    let start = View {
        eye: camera.0.eye(),
        look: camera.0.focus,
    };
    play.write(PlayCutscene(intro_scene(views(land::height, start))));
    commands.remove_resource::<IntroPending>();
}

/// The pause key skips the scene; the pause menu opens only once it is gone.
fn skip_intro(actions: Res<Actions<Action>>, mut skip: MessageWriter<SkipCutscene>) {
    if actions.just_pressed(Action::Settings) {
        skip.write(SkipCutscene);
    }
}

fn log_intro(mut ended: MessageReader<CutsceneEnded>) {
    for end in ended.read().filter(|end| end.name == INTRO) {
        info!("Intro: {:?}", end.outcome);
    }
}

/// Streams the fine tiles where the scene looks, not where the game's view is.
fn follow_scene(
    playing: Res<CutscenePlaying>,
    mut markers: Query<(&mut Transform, &mut TerrainFocus), With<FocusMarker>>,
) {
    for (mut transform, mut focus) in &mut markers {
        transform.translation = playing.look;
        focus.radius = fine_radius(playing.eye.y - playing.look.y);
    }
}

/// A hidden node is not picked either, so its buttons take no click.
fn hide_game_ui(
    playing: Option<Res<CutscenePlaying>>,
    mut ui: Query<&mut Visibility, With<GameUi>>,
) {
    let wanted = match playing {
        Some(_) => Visibility::Hidden,
        None => Visibility::Inherited,
    };
    for mut visibility in &mut ui {
        visibility.set_if_neq(wanted);
    }
}

/// The ring marks the player's view, which a scene is not.
fn hide_ring(mut rings: Query<&mut Visibility, With<Ring>>) {
    for mut visibility in &mut rings {
        visibility.set_if_neq(Visibility::Hidden);
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::time::Duration;

    use bevy::input::ButtonState;
    use bevy::time::TimeUpdateStrategy;
    use gt_cutscene::Outcome;
    use gt_settings::PauseMenu;

    use super::*;
    use crate::tests::{Scratch, key, orbit, tap, view_app_with};

    /// A scene under way, for the apps that only ask whether one plays.
    pub(crate) fn some_scene() -> CutscenePlaying {
        CutscenePlaying {
            name: "scene".into(),
            shot: 0,
            elapsed: 0.0,
            eye: Vec3::Y,
            look: Vec3::ZERO,
        }
    }

    /// Frames of the test's clock in one second.
    const FRAMES_PER_SECOND: usize = 8;

    /// How the scenes ended, collected every frame so that none expires unread.
    #[derive(Resource, Default)]
    struct Ends(Vec<Outcome>);

    fn collect(mut ends: ResMut<Ends>, mut ended: MessageReader<CutsceneEnded>) {
        ends.0.extend(ended.read().map(|end| end.outcome));
    }

    /// The starter's view with its intro, one update into the game, in frames
    /// of 125 ms; returns the focus marker.
    fn app(scratch: &Scratch, args: &[&str]) -> (App, Entity) {
        let args: Vec<_> = args.iter().map(|arg| arg.to_string()).collect();
        view_app_with(scratch, |app| {
            add_intro(app, &args);
            app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
                125,
            )))
            .init_resource::<Ends>()
            .add_systems(Last, collect);
        })
    }

    fn run(app: &mut App, seconds: usize) {
        for _ in 0..seconds * FRAMES_PER_SECOND {
            app.update();
        }
    }

    fn playing(app: &App) -> Option<&CutscenePlaying> {
        app.world().get_resource()
    }

    fn ends(app: &App) -> &[Outcome] {
        &app.world().resource::<Ends>().0
    }

    fn camera_pose(app: &mut App) -> Transform {
        let world = app.world_mut();
        *world
            .query_filtered::<&Transform, With<OrbitCamera>>()
            .single(world)
            .expect("one camera")
    }

    fn orbit_pose(app: &mut App) -> Transform {
        let orbit = orbit(app);
        Transform::from_translation(Vec3::from_array(orbit.eye()))
            .looking_at(Vec3::from_array(orbit.focus), Vec3::Y)
    }

    #[test]
    fn the_intro_plays_once_on_entering_playing() {
        let scratch = Scratch::new("intro-once");
        let (mut app, _) = app(&scratch, &["rts"]);
        app.update();
        app.update();
        assert_eq!(playing(&app).expect("the intro plays").name, INTRO);

        run(&mut app, 24);
        assert!(playing(&app).is_none());
        assert_eq!(ends(&app), [Outcome::Finished]);
        run(&mut app, 2);
        assert!(playing(&app).is_none(), "no second start");
    }

    #[test]
    fn the_no_intro_flag_alone_keeps_the_intro_off() {
        let cases: [(&[&str], bool); 2] = [(&["rts"], true), (&["rts", "--no-intro"], false)];
        for (args, plays) in cases {
            let scratch = Scratch::new("intro-flag");
            let (mut app, _) = app(&scratch, args);
            // Within the title card, so a scene that started is still on.
            run(&mut app, 2);
            assert_eq!(playing(&app).is_some(), plays, "{args:?}");
            assert!(ends(&app).is_empty());
        }
    }

    #[test]
    fn the_settings_key_skips_and_hands_back() {
        let scratch = Scratch::new("intro-skip");
        let (mut app, _) = app(&scratch, &["rts"]);
        run(&mut app, 5);
        let flying = camera_pose(&mut app);
        assert!(
            flying
                .translation
                .distance(orbit_pose(&mut app).translation)
                > 100.0
        );

        key(&mut app, KeyCode::Escape, ButtonState::Pressed);
        app.update();
        assert_eq!(ends(&app), [Outcome::Skipped]);
        {
            let world = app.world_mut();
            let mut menus = world.query::<&PauseMenu>();
            assert!(menus.iter(world).next().is_none());
        }
        key(&mut app, KeyCode::Escape, ButtonState::Released);
        app.update();
        let (camera, start) = (camera_pose(&mut app), orbit_pose(&mut app));
        assert!(
            camera.translation.abs_diff_eq(start.translation, 1e-3),
            "{camera:?}"
        );
        assert!(
            camera.rotation.abs_diff_eq(start.rotation, 1e-4),
            "{camera:?}"
        );

        tap(&mut app, KeyCode::Escape);
        let world = app.world_mut();
        let mut menus = world.query::<&PauseMenu>();
        assert!(menus.iter(world).next().is_some());
    }

    #[test]
    fn the_view_keys_are_held_during_the_intro() {
        let scratch = Scratch::new("intro-held");
        let (mut app, _) = app(&scratch, &["rts"]);
        app.update();
        let before = orbit(&mut app);
        tap(&mut app, KeyCode::KeyJ);
        tap(&mut app, KeyCode::Home);
        assert!(playing(&app).is_some());
        assert_eq!(orbit(&mut app), before);
    }

    #[test]
    fn the_focus_marker_follows_the_scene_and_the_ring_hides() {
        let scratch = Scratch::new("intro-marker");
        let (mut app, marker) = app(&scratch, &["rts"]);
        run(&mut app, 5);
        let world = app.world_mut();
        let ring = world
            .query_filtered::<Entity, With<Ring>>()
            .single(world)
            .expect("one ring");
        world.entity_mut(ring).insert(Visibility::Inherited);
        app.update();

        let scene = playing(&app).expect("the intro plays");
        // On its way from the pad to the town.
        assert!(scene.look.x > 1.0, "{scene:?}");
        let at = app.world().get::<Transform>(marker).unwrap().translation;
        assert!(at.xz().abs_diff_eq(scene.look.xz(), 1e-3), "{at}");
        let radius = app.world().get::<TerrainFocus>(marker).unwrap().radius;
        assert_eq!(radius, fine_radius(scene.eye.y - scene.look.y));
        assert_eq!(
            *app.world().get::<Visibility>(ring).unwrap(),
            Visibility::Hidden
        );
    }
}
