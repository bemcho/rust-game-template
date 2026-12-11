//! A role pose laid over the pose a body was holding when the pose began: the maths that
//! lays it, and the systems that hold the pose, lay it each frame and give it back.

use bevy::prelude::*;

use crate::{BoneRole, RoleNames};

/// A pose for a body's model: the turn of each [`BoneRole`], and where the model's
/// root goes, laid over the pose it held when this component appeared.
///
/// While this component is on a body, `OverlayPlugin` holds and poses its model; the game
/// writes it each frame.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct RolePose {
    /// The turn the pose's own axes have in the body's space: `offset` and `turn` are
    /// read in it.
    pub frame: Quat,
    /// How far the model's origin moves, in `frame`'s axes.
    pub offset: Vec3,
    /// The whole model's turn about its origin, in `frame`'s axes.
    pub turn: Quat,
    /// The model's scale, times its own.
    pub scale: Vec3,
    /// A model already lying (turned more than 45 degrees) keeps its place and lie and
    /// only scales, instead of being moved and turned again.
    pub keeps_lie: bool,
    /// Each role's turn, in the model's axes, indexed by `role as usize`.
    pub roles: [Quat; BoneRole::COUNT],
}

impl RolePose {
    /// The pose that moves nothing: identity turns, no offset, the model's own scale.
    pub const STILL: Self = Self {
        frame: Quat::IDENTITY,
        offset: Vec3::ZERO,
        turn: Quat::IDENTITY,
        scale: Vec3::ONE,
        keeps_lie: false,
        roles: [Quat::IDENTITY; BoneRole::COUNT],
    };

    /// A role's turn, in the model's axes.
    pub fn role(&self, role: BoneRole) -> Quat {
        self.roles[role as usize]
    }
}

/// The model's transform under its body: `pose` laid over `base`, the model as the pose
/// found it (standing, or lying prone), turned about the axes of `pose.frame`. A model
/// already lying is not toppled again when the pose `keeps_lie`: it keeps its place and
/// lie, and only scales.
pub fn posed_root(base: &Transform, pose: &RolePose) -> Transform {
    let scale = base.scale * pose.scale;
    let lying = base.rotation.angle_between(Quat::IDENTITY) > std::f32::consts::FRAC_PI_4;
    if lying && pose.keeps_lie {
        return Transform { scale, ..*base };
    }
    Transform {
        translation: base.translation + pose.frame * pose.offset,
        rotation: pose.frame * pose.turn * pose.frame.inverse() * base.rotation,
        scale,
    }
}

/// A bone's local turn: `turn`, in model axes, applied to the bone as the pose found it
/// (`base`, under a parent turned `frame` in the model).
pub fn posed_bone(frame: Quat, base: Quat, turn: Quat) -> Quat {
    frame.inverse() * turn * frame * base
}

/// On a model (the child of a body): the names of its role bones, and, while the body's
/// [`RolePose`] is laid, the model's transform as the pose found it.
#[derive(Component, Debug)]
pub struct OverlayRig {
    names: RoleNames,
    base: Option<Transform>,
}

impl OverlayRig {
    pub fn new(names: RoleNames) -> Self {
        Self { names, base: None }
    }
}

/// A bone playing a [`BoneRole`] in an [`OverlayRig`]'s model, tagged by [`tag_role_bones`].
#[derive(Component, Debug)]
pub struct RoleBone {
    body: Entity,
    model: Entity,
    role: BoneRole,
    held: Option<Held>,
}

impl RoleBone {
    pub fn role(&self) -> BoneRole {
        self.role
    }

    /// The body whose [`RolePose`] poses this bone.
    pub fn body(&self) -> Entity {
        self.body
    }

    /// Whether the bone's pose is held: a [`RolePose`] has been laid over it and not yet
    /// given back.
    pub fn is_held(&self) -> bool {
        self.held.is_some()
    }
}

/// A role bone as the pose found it: its parent's turn in the model, and its own.
#[derive(Clone, Copy, Debug)]
struct Held {
    frame: Quat,
    base: Quat,
}

/// What tagging a model's role bones reads.
pub type OverlayTree<'w, 's> = (
    Query<'w, 's, &'static OverlayRig>,
    Query<'w, 's, &'static ChildOf>,
    Query<'w, 's, &'static Children>,
    Query<'w, 's, &'static Name>,
);

/// Tags the role bones of an [`OverlayRig`] model once its scene is in. The game calls it
/// from its scene-ready observer.
pub fn tag_role_bones(
    commands: &mut Commands,
    model: Entity,
    (rigs, parents, children, names): &OverlayTree,
) {
    let (Ok(rig), Ok(body)) = (rigs.get(model), parents.get(model)) else {
        return;
    };
    for entity in children.iter_descendants(model) {
        let Some(role) = names.get(entity).ok().and_then(|n| rig.names.role(n)) else {
            continue;
        };
        commands.entity(entity).insert(RoleBone {
            body: body.parent(),
            model,
            role,
            held: None,
        });
    }
}

/// The order of the overlay inside a frame: `Capture`, then `Lay`.
///
/// The game orders them: its writer of [`RolePose`] runs before `Capture` (with a sync
/// point between), and everything that writes the model's or a role bone's transform
/// before `Capture` too.
#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum OverlaySystems {
    Capture,
    Lay,
}

/// Registers [`capture_held`], [`lay_roots`] and [`lay_bones`] in [`PostUpdate`], in
/// [`OverlaySystems`].
pub struct OverlayPlugin;

impl Plugin for OverlayPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            PostUpdate,
            OverlaySystems::Capture.before(OverlaySystems::Lay),
        )
        .add_systems(
            PostUpdate,
            (
                capture_held.in_set(OverlaySystems::Capture),
                (lay_roots, lay_bones).chain().in_set(OverlaySystems::Lay),
            ),
        );
    }
}

/// Holds the pose each newly posed body had: its model's transform and each role bone's
/// turn, with the turn of its parent in the model.
pub fn capture_held(
    posed: Query<(), With<RolePose>>,
    mut rigs: Query<(&mut OverlayRig, &Transform, &ChildOf)>,
    mut bones: Query<(Entity, &mut RoleBone)>,
    tree: Query<(&ChildOf, &Transform)>,
) {
    for (mut rig, transform, body) in &mut rigs {
        if rig.base.is_none() && posed.contains(body.parent()) {
            rig.base = Some(*transform);
        }
    }
    for (entity, mut bone) in &mut bones {
        if bone.held.is_some() || !posed.contains(bone.body) {
            continue;
        }
        let Ok((parent, transform)) = tree.get(entity) else {
            continue;
        };
        bone.held = Some(Held {
            frame: turn_in_model(&tree, parent.parent(), bone.model),
            base: transform.rotation,
        });
    }
}

/// `entity`'s turn in `model`'s space: its own and its ancestors' below it.
fn turn_in_model(tree: &Query<(&ChildOf, &Transform)>, mut entity: Entity, model: Entity) -> Quat {
    let mut turn = Quat::IDENTITY;
    while entity != model {
        let Ok((parent, transform)) = tree.get(entity) else {
            break;
        };
        turn = transform.rotation * turn;
        entity = parent.parent();
    }
    turn
}

/// Moves, turns and scales each posed body's model; gives a model whose body no longer
/// has a [`RolePose`] the transform it was held with.
pub fn lay_roots(
    poses: Query<&RolePose>,
    mut rigs: Query<(&mut OverlayRig, &mut Transform, &ChildOf)>,
) {
    for (mut rig, mut transform, body) in &mut rigs {
        let Some(base) = rig.base else {
            continue;
        };
        match poses.get(body.parent()) {
            Ok(pose) => *transform = posed_root(&base, pose),
            Err(_) => {
                *transform = base;
                rig.base = None;
            }
        }
    }
}

/// Turns each posed body's role bones; gives a bone whose body no longer has a
/// [`RolePose`] the turn it was held with.
pub fn lay_bones(poses: Query<&RolePose>, mut bones: Query<(&mut RoleBone, &mut Transform)>) {
    for (mut bone, mut transform) in &mut bones {
        let Some(held) = bone.held else {
            continue;
        };
        match poses.get(bone.body) {
            Ok(pose) => {
                transform.rotation = posed_bone(held.frame, held.base, pose.role(bone.role));
            }
            Err(_) => {
                transform.rotation = held.base;
                bone.held = None;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn same(a: Quat, b: Quat) -> bool {
        a.dot(b).abs() > 1.0 - 1e-6
    }

    /// A model lying on its back, as a prone body leaves it.
    fn prone() -> Transform {
        Transform {
            translation: Vec3::new(0.0, 0.22, -0.85),
            rotation: Quat::from_rotation_x(1.4),
            scale: Vec3::splat(1.84),
        }
    }

    #[test]
    fn a_lying_model_keeps_its_place_and_lie_and_only_scales_when_the_pose_keeps_the_lie() {
        let frame = Quat::from_rotation_y(2.0);
        let base = prone();
        // A pose that moves and turns the model is ignored but for its scale.
        let toppling = RolePose {
            frame,
            offset: Vec3::new(0.0, -0.4, -3.0),
            turn: Quat::from_rotation_x(1.5),
            keeps_lie: true,
            ..RolePose::STILL
        };
        assert_eq!(posed_root(&base, &toppling), base);
        let flattened = RolePose {
            scale: Vec3::new(1.0, 0.04, 1.0),
            ..toppling
        };
        let squashed = posed_root(&base, &flattened);
        assert_eq!(squashed.translation, base.translation);
        assert_eq!(squashed.rotation, base.rotation);
        assert_eq!(squashed.scale, base.scale * flattened.scale);

        // A pose that does not keep the lie sinks it, and keeps its turn.
        let sinking = RolePose {
            frame,
            offset: Vec3::new(0.0, -1.2, 0.0),
            keeps_lie: false,
            ..RolePose::STILL
        };
        let sunk = posed_root(&base, &sinking);
        assert!(same(sunk.rotation, base.rotation));
        assert!((sunk.translation.y - (0.22 - 1.2)).abs() < 1e-4);
    }

    #[test]
    fn a_standing_model_is_turned_about_the_pose_frame() {
        let standing = Transform::from_scale(Vec3::splat(1.84));
        let frame = Quat::from_rotation_y(2.0);

        // Pressed flat: only the scale moves.
        let flat = RolePose {
            scale: Vec3::new(1.0, 0.04, 1.0),
            keeps_lie: true,
            ..RolePose::STILL
        };
        let pressed = posed_root(&standing, &flat);
        assert!((pressed.scale.y - 1.84 * 0.04).abs() < 1e-4);

        // Any heading: a pose at its start leaves the model where it stood.
        let start = posed_root(
            &standing,
            &RolePose {
                frame,
                keeps_lie: true,
                ..RolePose::STILL
            },
        );
        assert!(start.translation.length() < 1e-4);
        assert!(same(start.rotation, Quat::IDENTITY));

        // Thrown back along the frame's heading, not the model's own back.
        let thrown = RolePose {
            frame,
            offset: Vec3::new(0.0, 0.0, -2.0),
            keeps_lie: true,
            ..RolePose::STILL
        };
        let landed = posed_root(&standing, &thrown);
        let back = frame * Vec3::NEG_Z;
        assert!(landed.translation.xz().dot(back.xz()) > 1.0);

        // A turn is about the frame's axes: conjugated by it.
        let fallen = RolePose {
            frame,
            turn: Quat::from_rotation_x(1.2),
            keeps_lie: true,
            ..RolePose::STILL
        };
        let turned = posed_root(&standing, &fallen);
        assert!(same(turned.rotation, frame * fallen.turn * frame.inverse()));
    }

    #[test]
    fn a_bone_turns_in_model_space() {
        let frame = Quat::from_euler(EulerRot::YXZ, 0.7, -1.1, 0.4);
        let base = Quat::from_euler(EulerRot::YXZ, -0.3, 0.5, 1.2);
        let turn = Quat::from_rotation_x(0.9);
        let posed = posed_bone(frame, base, turn);
        assert!(same(frame * posed, turn * frame * base));
        assert!(same(posed_bone(frame, base, Quat::IDENTITY), base));
    }

    #[test]
    fn posed_bone_with_an_identity_frame_is_turn_times_base() {
        let seeds = [(0.3, -0.7, 1.1), (-1.4, 0.2, 0.5), (2.2, 1.3, -0.9)];
        let quat = |(y, x, z): (f32, f32, f32)| Quat::from_euler(EulerRot::YXZ, y, x, z);
        for (i, seed) in seeds.into_iter().enumerate() {
            let base = quat(seed);
            let turn = quat(seeds[(i + 1) % seeds.len()]);
            let posed = posed_bone(Quat::IDENTITY, base, turn);
            // The inverse of the identity is the identity, which multiplies as itself.
            assert_eq!(posed, Quat::IDENTITY * turn * Quat::IDENTITY * base);
        }
    }

    #[test]
    fn a_pose_that_is_still_leaves_the_root_unchanged_but_for_scale() {
        let bases = [Transform::from_scale(Vec3::splat(1.84)), prone()];
        for base in bases {
            let same_root = posed_root(&base, &RolePose::STILL);
            assert!(same(same_root.rotation, base.rotation));
            assert!(same_root.translation.distance(base.translation) < 1e-6);
            assert_eq!(same_root.scale, base.scale);

            let scaled = posed_root(
                &base,
                &RolePose {
                    scale: Vec3::new(2.0, 0.5, 1.0),
                    ..RolePose::STILL
                },
            );
            assert_eq!(scaled.scale, base.scale * Vec3::new(2.0, 0.5, 1.0));
            assert!(scaled.translation.distance(base.translation) < 1e-6);
        }
    }

    #[test]
    fn a_role_pose_reads_its_turn_by_role() {
        let mut pose = RolePose::STILL;
        pose.roles[BoneRole::ThighL as usize] = Quat::from_rotation_x(0.5);
        assert_eq!(pose.role(BoneRole::ThighL), Quat::from_rotation_x(0.5));
        assert_eq!(pose.role(BoneRole::ThighR), Quat::IDENTITY);
    }

    // ---- the systems, on a hand-built rig ----

    use bevy::ecs::system::RunSystemOnce;

    const NAMES: [&str; BoneRole::COUNT] = [
        "hips",
        "spine",
        "chest",
        "head",
        "upper_arm.L",
        "forearm.L",
        "upper_arm.R",
        "forearm.R",
        "thigh.L",
        "shin.L",
        "foot.L",
        "thigh.R",
        "shin.R",
        "foot.R",
    ];

    /// What the game's writer would do this frame: lay a pose on a body, or take it off.
    #[derive(Resource, Default)]
    struct Writes(Vec<(Entity, Option<RolePose>)>);

    fn write_poses(writes: Res<Writes>, mut commands: Commands) {
        for &(body, pose) in &writes.0 {
            let mut body = commands.entity(body);
            match pose {
                Some(pose) => {
                    body.insert(pose);
                }
                None => {
                    body.remove::<RolePose>();
                }
            }
        }
    }

    struct Rigged {
        body: Entity,
        model: Entity,
        hips: Entity,
        thigh: Entity,
        hand: Entity,
    }

    /// The game's order: its writer, then `Capture`, then `Lay`, a sync point between each.
    fn app_with_writer() -> App {
        let mut app = App::new();
        app.init_resource::<Writes>().add_systems(
            Update,
            (write_poses, capture_held, lay_roots, lay_bones).chain(),
        );
        app
    }

    /// A body with a model (an [`OverlayRig`] when `with_rig`) holding the hips, a thigh
    /// under them and a hand that is no role; no bone is tagged yet.
    fn spawn_rig(world: &mut World, at: Vec3, with_rig: bool) -> Rigged {
        let body = world.spawn(Transform::from_translation(at)).id();
        let model = world
            .spawn((Transform::from_scale(Vec3::splat(1.84)), ChildOf(body)))
            .id();
        if with_rig {
            world
                .entity_mut(model)
                .insert(OverlayRig::new(RoleNames::new(NAMES)));
        }
        let bone = |world: &mut World, name: &str, turn: Quat, parent: Entity| {
            world
                .spawn((
                    Name::new(name.to_owned()),
                    Transform::from_rotation(turn),
                    ChildOf(parent),
                ))
                .id()
        };
        let hips = bone(world, "hips", Quat::from_rotation_y(0.3), model);
        let thigh = bone(world, "thigh.L", Quat::from_rotation_x(3.0), hips);
        let hand = bone(world, "hand.L", Quat::from_rotation_z(0.2), hips);
        Rigged {
            body,
            model,
            hips,
            thigh,
            hand,
        }
    }

    fn tag(world: &mut World, model: Entity) {
        world
            .run_system_once(move |mut commands: Commands, tree: OverlayTree| {
                tag_role_bones(&mut commands, model, &tree);
            })
            .expect("tags the rig");
    }

    fn rigged_app() -> (App, Rigged) {
        let mut app = app_with_writer();
        let rig = spawn_rig(app.world_mut(), Vec3::new(5.0, 1.0, -3.0), true);
        tag(app.world_mut(), rig.model);
        app.update();
        (app, rig)
    }

    fn transform(app: &App, entity: Entity) -> Transform {
        *app.world().get::<Transform>(entity).expect("spawned")
    }

    fn snapshot(app: &App, rig: &Rigged) -> [Transform; 4] {
        [rig.model, rig.hips, rig.thigh, rig.hand].map(|e| transform(app, e))
    }

    fn is_held(app: &App, bone: Entity) -> bool {
        app.world().get::<RoleBone>(bone).expect("tagged").is_held()
    }

    fn set_pose(app: &mut App, body: Entity, pose: Option<RolePose>) {
        app.world_mut().resource_mut::<Writes>().0 = vec![(body, pose)];
    }

    /// Lifts the model by `height` and turns the hips and a thigh.
    fn lifted(height: f32) -> RolePose {
        let mut pose = RolePose {
            offset: Vec3::new(0.0, height, 0.0),
            ..RolePose::STILL
        };
        pose.roles[BoneRole::Hips as usize] = Quat::from_rotation_x(0.8);
        pose.roles[BoneRole::ThighL as usize] = Quat::from_rotation_z(0.4);
        pose
    }

    #[test]
    fn only_the_roles_are_tagged() {
        let (app, rig) = rigged_app();
        let hips = app.world().get::<RoleBone>(rig.hips).expect("hips");
        assert_eq!(hips.role(), BoneRole::Hips);
        assert_eq!(hips.body(), rig.body);
        let thigh = app.world().get::<RoleBone>(rig.thigh).expect("thigh");
        assert_eq!(thigh.role(), BoneRole::ThighL);
        assert!(app.world().get::<RoleBone>(rig.hand).is_none());
        assert!(app.world().get::<RoleBone>(rig.model).is_none());
    }

    #[test]
    fn the_living_keep_their_pose() {
        let (mut app, rig) = rigged_app();
        let before = snapshot(&app, &rig);
        app.update();
        app.update();
        assert_eq!(before, snapshot(&app, &rig));
        assert!(!is_held(&app, rig.hips));
    }

    #[test]
    fn a_pose_lays_over_the_rig_and_its_removal_restores_it() {
        let (mut app, rig) = rigged_app();
        let before = snapshot(&app, &rig);
        set_pose(&mut app, rig.body, Some(lifted(1.5)));
        app.update();
        let model = transform(&app, rig.model);
        assert!(
            (model.translation.y - 1.5).abs() < 1e-4,
            "lifted: {model:?}"
        );
        assert_ne!(transform(&app, rig.hips).rotation, before[1].rotation);
        assert_eq!(transform(&app, rig.hand), before[3], "an unrelated bone");
        app.update();

        // The clip writes a new frame; the pose stays on top of the pose the body held.
        let pressed = [rig.hips, rig.thigh].map(|e| transform(&app, e));
        app.world_mut()
            .get_mut::<Transform>(rig.hips)
            .expect("spawned")
            .rotation = Quat::IDENTITY;
        app.update();
        assert_eq!([rig.hips, rig.thigh].map(|e| transform(&app, e)), pressed);

        set_pose(&mut app, rig.body, None);
        app.update();
        assert_eq!(before, snapshot(&app, &rig));
    }

    #[test]
    fn a_pose_inserted_this_frame_is_held_this_frame() {
        let (mut app, rig) = rigged_app();
        let before = snapshot(&app, &rig);
        // The writer inserts the pose in the very update `Capture` and `Lay` run in.
        set_pose(&mut app, rig.body, Some(lifted(1.5)));
        app.update();
        assert!(is_held(&app, rig.hips));
        assert!(is_held(&app, rig.thigh));
        let model = transform(&app, rig.model);
        assert!((model.translation.y - 1.5).abs() < 1e-4, "{model:?}");
        let hips = transform(&app, rig.hips).rotation;
        assert_eq!(
            hips,
            posed_bone(
                Quat::IDENTITY,
                before[1].rotation,
                lifted(1.5).role(BoneRole::Hips)
            )
        );
        set_pose(&mut app, rig.body, None);
        app.update();
        assert_eq!(before, snapshot(&app, &rig));
    }

    #[test]
    fn a_pose_removed_this_frame_restores_this_frame() {
        let (mut app, rig) = rigged_app();
        let before = snapshot(&app, &rig);
        set_pose(&mut app, rig.body, Some(lifted(1.5)));
        app.update();
        assert_ne!(before, snapshot(&app, &rig));

        set_pose(&mut app, rig.body, None);
        app.update();
        assert_eq!(before, snapshot(&app, &rig), "restored in the same update");
        assert!(!is_held(&app, rig.hips));
        assert!(!is_held(&app, rig.thigh));
    }

    #[test]
    fn a_pose_replaced_in_one_frame_is_not_restored_and_held_twice() {
        let (mut app, rig) = rigged_app();
        let before = snapshot(&app, &rig);
        set_pose(&mut app, rig.body, Some(lifted(1.5)));
        app.update();
        app.world_mut().resource_mut::<Writes>().0.clear();

        // Taken off and put on again before the systems run: the model stays held as it
        // was first found, and is posed by the new pose.
        let second = lifted(3.0);
        app.world_mut().entity_mut(rig.body).remove::<RolePose>();
        app.world_mut().entity_mut(rig.body).insert(second);
        app.update();
        assert_eq!(transform(&app, rig.model), posed_root(&before[0], &second));
        assert_eq!(
            transform(&app, rig.hips).rotation,
            posed_bone(
                Quat::IDENTITY,
                before[1].rotation,
                second.role(BoneRole::Hips)
            )
        );
        assert!(is_held(&app, rig.hips));

        // So one removal gives back the pose the body began with, not the first lift.
        app.world_mut().entity_mut(rig.body).remove::<RolePose>();
        app.update();
        assert_eq!(before, snapshot(&app, &rig));
    }

    #[test]
    fn a_model_without_an_overlay_rig_is_ignored() {
        let mut app = app_with_writer();
        let rig = spawn_rig(app.world_mut(), Vec3::ZERO, false);
        tag(app.world_mut(), rig.model);
        app.update();
        assert!(app.world().get::<RoleBone>(rig.hips).is_none());
        let before = snapshot(&app, &rig);
        set_pose(&mut app, rig.body, Some(lifted(1.5)));
        app.update();
        app.update();
        assert_eq!(before, snapshot(&app, &rig));
    }

    #[test]
    fn a_bone_whose_body_is_despawned_gets_its_held_pose_back() {
        let (mut app, rig) = rigged_app();
        let before = snapshot(&app, &rig);
        set_pose(&mut app, rig.body, Some(lifted(1.5)));
        app.update();
        let posed = transform(&app, rig.model);
        assert!(is_held(&app, rig.hips));

        // A despawned body takes its children with it: leave the model behind first.
        app.world_mut().resource_mut::<Writes>().0.clear();
        app.world_mut().entity_mut(rig.model).remove::<ChildOf>();
        app.world_mut().despawn(rig.body);
        app.update();
        assert_eq!(transform(&app, rig.hips), before[1]);
        assert_eq!(transform(&app, rig.thigh), before[2]);
        assert!(!is_held(&app, rig.hips));
        // The model has no body to read, so it is left as it was.
        assert_eq!(transform(&app, rig.model), posed);
        app.update();
    }

    #[test]
    fn two_bodies_hold_their_own_poses() {
        let mut app = app_with_writer();
        let first = spawn_rig(app.world_mut(), Vec3::new(5.0, 1.0, -3.0), true);
        let second = spawn_rig(app.world_mut(), Vec3::new(-8.0, 0.0, 2.0), true);
        for rig in [&first, &second] {
            tag(app.world_mut(), rig.model);
        }
        app.update();
        let before = [snapshot(&app, &first), snapshot(&app, &second)];

        app.world_mut().resource_mut::<Writes>().0 = vec![
            (first.body, Some(lifted(1.5))),
            (second.body, Some(lifted(3.0))),
        ];
        app.update();
        let (a, b) = (transform(&app, first.model), transform(&app, second.model));
        assert!((a.translation.y - 1.5).abs() < 1e-4, "{a:?}");
        assert!((b.translation.y - 3.0).abs() < 1e-4, "{b:?}");

        app.world_mut().resource_mut::<Writes>().0 = vec![(first.body, None)];
        app.update();
        assert_eq!(snapshot(&app, &first), before[0]);
        let b = transform(&app, second.model);
        assert!((b.translation.y - 3.0).abs() < 1e-4, "{b:?}");
        assert!(is_held(&app, second.hips));
        assert!(!is_held(&app, first.hips));
    }

    #[test]
    fn a_rig_tagged_after_the_pose_began_is_held_from_then_on() {
        let mut app = app_with_writer();
        let rig = spawn_rig(app.world_mut(), Vec3::ZERO, true);
        app.update();
        let before = snapshot(&app, &rig);
        set_pose(&mut app, rig.body, Some(lifted(1.5)));
        app.update();
        assert!(app.world().get::<RoleBone>(rig.hips).is_none());
        assert_eq!(
            transform(&app, rig.hips),
            before[1],
            "no bone is tagged yet"
        );

        tag(app.world_mut(), rig.model);
        assert!(!is_held(&app, rig.hips));
        app.update();
        assert!(is_held(&app, rig.hips));
        assert!(is_held(&app, rig.thigh));
        assert_ne!(transform(&app, rig.hips).rotation, before[1].rotation);

        set_pose(&mut app, rig.body, None);
        app.update();
        assert_eq!(before, snapshot(&app, &rig));
    }

    #[test]
    fn the_plugin_lays_and_restores_in_post_update() {
        let mut app = App::new();
        app.add_plugins(OverlayPlugin);
        let rig = spawn_rig(app.world_mut(), Vec3::ZERO, true);
        tag(app.world_mut(), rig.model);
        let before = snapshot(&app, &rig);
        app.world_mut().entity_mut(rig.body).insert(lifted(1.5));
        app.update();
        assert!((transform(&app, rig.model).translation.y - 1.5).abs() < 1e-4);
        assert!(is_held(&app, rig.hips));
        app.world_mut().entity_mut(rig.body).remove::<RolePose>();
        app.update();
        assert_eq!(before, snapshot(&app, &rig));
    }
}
