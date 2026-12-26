//! The Bevy side: the legs, the unseen rigs and the role pose overlay.

mod feet;
mod legs;
mod overlay;
mod rigs;
mod walk;

pub use legs::{LegBones, aim_end, bind_legs, solve_leg, solve_two_link, turn_joints};
pub use overlay::{
    OverlayPlugin, OverlayRig, OverlaySystems, OverlayTree, RoleBone, RolePose, capture_held,
    lay_bones, lay_roots, posed_bone, posed_root, tag_role_bones,
};
pub use rigs::{
    SeenRigs, UnseenRig, UnseenRigPlugin, UnseenRigSystems, freeze_unseen_rigs, note_seen_rigs,
};

pub use walk::{Ground, WalkRig};
