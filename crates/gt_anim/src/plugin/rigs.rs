//! Rigs nobody sees skip Bevy's bone animation. `animate_targets` evaluates every bone of
//! every rig each frame (most of them out of sight in a big scene), and skips a bone only
//! when its player has no animation graph. So a rig none of whose skinned meshes any view
//! (camera or shadow cascade) saw this frame lends its graph to [`UnseenRig`] until one is
//! seen again: its clips hold still meanwhile, which nothing on screen shows. A player no
//! skinned mesh is known to belong to always runs.
//!
//! The change takes effect at the next frame's animation, so a rig coming into view shows
//! its last pose for one frame.

use bevy::animation::{AnimatedBy, AnimationPlayer};
use bevy::camera::visibility::VisibilitySystems;
use bevy::ecs::entity::EntityHashSet;
use bevy::light::SimulationLightSystems;
use bevy::mesh::skinning::SkinnedMesh;
use bevy::prelude::*;

/// A rig's animation graph, held aside while none of its meshes is in a view.
#[derive(Component)]
pub struct UnseenRig(AnimationGraphHandle);

impl UnseenRig {
    /// The graph the rig runs again when it is seen.
    pub fn graph(&self) -> &AnimationGraphHandle {
        &self.0
    }
}

/// The animation players whose skinned meshes the views saw this frame, and every player
/// some skinned mesh is known to belong to.
///
/// A game whose rig copies another's `AnimationPlayer` marks the source seen while the
/// copy is, in a system between [`UnseenRigSystems::Note`] and [`UnseenRigSystems::Freeze`].
#[derive(Resource, Default)]
pub struct SeenRigs {
    seen: EntityHashSet,
    known: EntityHashSet,
}

impl SeenRigs {
    /// Whether a view saw one of the player's skinned meshes this frame.
    pub fn is_seen(&self, player: Entity) -> bool {
        self.seen.contains(&player)
    }

    /// Counts the player as seen this frame.
    pub fn mark_seen(&mut self, player: Entity) {
        self.seen.insert(player);
    }

    /// Whether some skinned mesh is known to belong to the player.
    pub fn is_known(&self, player: Entity) -> bool {
        self.known.contains(&player)
    }
}

/// Notes which players' skinned meshes are in a view, after visibility checks.
pub fn note_seen_rigs(
    meshes: Query<(&SkinnedMesh, &ViewVisibility)>,
    bones: Query<&AnimatedBy>,
    mut rigs: ResMut<SeenRigs>,
) {
    rigs.seen.clear();
    rigs.known.clear();
    for (mesh, sight) in &meshes {
        let Some(&AnimatedBy(player)) = mesh.joints.iter().find_map(|&bone| bones.get(bone).ok())
        else {
            continue;
        };
        rigs.known.insert(player);
        if sight.get() {
            rigs.seen.insert(player);
        }
    }
}

/// Lends unseen rigs' graphs aside and gives seen ones theirs back; the change takes
/// effect at the next frame's animation.
pub fn freeze_unseen_rigs(
    mut commands: Commands,
    rigs: Res<SeenRigs>,
    running: Query<(Entity, &AnimationGraphHandle), With<AnimationPlayer>>,
    frozen: Query<(Entity, &UnseenRig)>,
) {
    for (player, graph) in &running {
        if rigs.known.contains(&player) && !rigs.seen.contains(&player) {
            commands
                .entity(player)
                .remove::<AnimationGraphHandle>()
                .insert(UnseenRig(graph.clone()));
        }
    }
    for (player, UnseenRig(graph)) in &frozen {
        if rigs.seen.contains(&player) || !rigs.known.contains(&player) {
            commands
                .entity(player)
                .remove::<UnseenRig>()
                .insert(graph.clone());
        }
    }
}

/// The two steps of the freeze, in `PostUpdate`, once every view has marked what it sees.
#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UnseenRigSystems {
    /// [`note_seen_rigs`]: which rigs a view saw.
    Note,
    /// [`freeze_unseen_rigs`]: lend the unseen ones aside, give the seen ones back.
    Freeze,
}

/// Rigs no view sees stop costing bone animation: see the module's account. Both steps run
/// in `PostUpdate`, `Note` then `Freeze`, after the camera views' and the lights' (the
/// shadow cascades') visibility checks, so a rig whose shadow is seen counts as seen. A
/// game's own system can run between them.
pub struct UnseenRigPlugin;

impl Plugin for UnseenRigPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<SeenRigs>()
            .configure_sets(
                PostUpdate,
                (UnseenRigSystems::Note, UnseenRigSystems::Freeze)
                    .chain()
                    .after(VisibilitySystems::CheckVisibility)
                    .after(SimulationLightSystems::CheckLightVisibility),
            )
            .add_systems(
                PostUpdate,
                (
                    note_seen_rigs.in_set(UnseenRigSystems::Note),
                    freeze_unseen_rigs.in_set(UnseenRigSystems::Freeze),
                ),
            );
    }
}

#[cfg(test)]
mod tests {
    use bevy::asset::uuid_handle;
    use bevy::ecs::schedule::{LogLevel, ScheduleBuildSettings};

    use super::*;

    /// A player with `graph`, one bone it animates and a skinned mesh on that bone.
    fn rig_with(
        app: &mut App,
        sight: ViewVisibility,
        graph: AnimationGraphHandle,
    ) -> (Entity, Entity) {
        let world = app.world_mut();
        let player = world.spawn((AnimationPlayer::default(), graph)).id();
        let bone = world.spawn(AnimatedBy(player)).id();
        let mesh = world
            .spawn((
                SkinnedMesh {
                    inverse_bindposes: Handle::default(),
                    joints: vec![bone],
                },
                sight,
            ))
            .id();
        (player, mesh)
    }

    fn rig(app: &mut App, sight: ViewVisibility) -> (Entity, Entity) {
        rig_with(app, sight, AnimationGraphHandle::default())
    }

    fn app() -> App {
        let mut app = App::new();
        app.add_plugins(UnseenRigPlugin);
        app
    }

    fn running(app: &App, player: Entity) -> bool {
        let entity = app.world().entity(player);
        assert!(entity.contains::<UnseenRig>() != entity.contains::<AnimationGraphHandle>());
        entity.contains::<AnimationGraphHandle>()
    }

    fn set_sight(app: &mut App, mesh: Entity, sight: ViewVisibility) {
        *app.world_mut().get_mut::<ViewVisibility>(mesh).unwrap() = sight;
    }

    #[test]
    fn an_unseen_rig_freezes_and_thaws_when_seen() {
        let mut app = app();
        let (player, mesh) = rig(&mut app, ViewVisibility::HIDDEN);
        let (shown, _) = rig(&mut app, ViewVisibility::VISIBLE);
        app.update();
        assert!(!running(&app, player));
        assert!(running(&app, shown));

        set_sight(&mut app, mesh, ViewVisibility::VISIBLE);
        app.update();
        assert!(running(&app, player));
    }

    #[test]
    fn a_player_without_a_known_mesh_keeps_running() {
        let mut app = app();
        let player = app
            .world_mut()
            .spawn((AnimationPlayer::default(), AnimationGraphHandle::default()))
            .id();
        app.update();
        assert!(running(&app, player));
    }

    #[test]
    fn one_seen_mesh_keeps_its_rig_running() {
        let mut app = app();
        let (player, _) = rig(&mut app, ViewVisibility::HIDDEN);
        let bone = app.world_mut().spawn(AnimatedBy(player)).id();
        app.world_mut().spawn((
            SkinnedMesh {
                inverse_bindposes: Handle::default(),
                joints: vec![bone],
            },
            ViewVisibility::VISIBLE,
        ));
        app.update();
        assert!(running(&app, player));
    }

    #[test]
    fn a_thawed_rig_gets_its_own_graph_back() {
        let original = uuid_handle!("6f1c0c1e-52e7-4f0a-9c1d-0d6c3e8a2b41");
        let mut app = app();
        let (player, mesh) = rig_with(
            &mut app,
            ViewVisibility::HIDDEN,
            AnimationGraphHandle(original.clone()),
        );
        app.update();
        let frozen = app.world().get::<UnseenRig>(player).unwrap();
        assert_eq!(frozen.graph().0.id(), original.id());

        set_sight(&mut app, mesh, ViewVisibility::VISIBLE);
        app.update();
        let thawed = app.world().get::<AnimationGraphHandle>(player).unwrap();
        assert_eq!(thawed.0.id(), original.id());
    }

    #[test]
    fn a_rig_whose_meshes_are_gone_runs_again() {
        let mut app = app();
        let (player, mesh) = rig(&mut app, ViewVisibility::HIDDEN);
        app.update();
        assert!(!running(&app, player));

        app.world_mut().despawn(mesh);
        app.update();
        assert!(running(&app, player));
        assert!(!app.world().entity(player).contains::<UnseenRig>());
    }

    /// Two rigs, `copy` hidden and `leader` seen; a game system that lets the copy share
    /// its leader's sight when `share` is set, in the gap between the two steps.
    fn app_with_a_copy(share: bool) -> (App, Entity) {
        let mut app = app();
        let (copy, _) = rig(&mut app, ViewVisibility::HIDDEN);
        let (leader, _) = rig(&mut app, ViewVisibility::VISIBLE);
        if share {
            app.add_systems(
                PostUpdate,
                (move |mut rigs: ResMut<SeenRigs>| {
                    if rigs.is_seen(leader) {
                        rigs.mark_seen(copy);
                    }
                })
                .after(UnseenRigSystems::Note)
                .before(UnseenRigSystems::Freeze),
            );
        }
        (app, copy)
    }

    #[test]
    fn the_gap_between_note_and_freeze_lets_a_game_share_sight() {
        let (mut app, copy) = app_with_a_copy(true);
        app.update();
        assert!(running(&app, copy), "kept running through the gap");

        let (mut app, copy) = app_with_a_copy(false);
        app.update();
        assert!(!running(&app, copy), "frozen without the sharing");
    }

    /// Without its `.after(..)` lines the plugin's `note_seen_rigs` (reads `ViewVisibility`)
    /// and a system in either visibility set (writes it) conflict with no order between
    /// them. Bevy picks one by its own toposort, which a passing run does not show, so the
    /// test makes the unordered conflict an error: the schedule fails to build and `update`
    /// panics. With the lines in place no pair in `PostUpdate` conflicts unordered.
    #[test]
    fn the_plugin_runs_after_both_visibility_checks() {
        fn shows_in(set: impl SystemSet) {
            let mut app = app();
            let (player, mesh) = rig(&mut app, ViewVisibility::HIDDEN);
            app.add_systems(
                PostUpdate,
                (move |mut sights: Query<&mut ViewVisibility>| {
                    *sights.get_mut(mesh).unwrap() = ViewVisibility::VISIBLE;
                })
                .in_set(set),
            );
            app.edit_schedule(PostUpdate, |schedule| {
                schedule.set_build_settings(ScheduleBuildSettings {
                    ambiguity_detection: LogLevel::Error,
                    ..default()
                });
            });
            app.update();
            assert!(running(&app, player));
        }
        shows_in(VisibilitySystems::CheckVisibility);
        shows_in(SimulationLightSystems::CheckLightVisibility);
    }

    #[test]
    fn a_rig_is_never_both_frozen_and_running() {
        let mut app = app();
        let rigs = [
            rig(&mut app, ViewVisibility::HIDDEN),
            rig(&mut app, ViewVisibility::VISIBLE),
            rig(&mut app, ViewVisibility::HIDDEN),
        ];
        for step in 0..20 {
            for (index, &(_, mesh)) in rigs.iter().enumerate() {
                let sight = if (step + index) % 3 == 0 {
                    ViewVisibility::VISIBLE
                } else {
                    ViewVisibility::HIDDEN
                };
                set_sight(&mut app, mesh, sight);
            }
            app.update();
            for &(player, _) in &rigs {
                // `running` asserts that exactly one of the two is there.
                running(&app, player);
            }
        }
    }
}
