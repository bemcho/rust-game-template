//! A role pose laid over the pose a body was holding when the pose began, and the
//! maths that lays it.

use bevy::prelude::*;

use crate::BoneRole;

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
}
