//! The Bevy side: the legs, the unseen rigs and the role pose overlay.

mod legs;
mod overlay;
mod rigs;

pub use legs::{LegBones, aim_end, bind_legs, solve_leg, solve_two_link, turn_joints};
pub use overlay::{RolePose, posed_bone, posed_root};
pub use rigs::{
    SeenRigs, UnseenRig, UnseenRigPlugin, UnseenRigSystems, freeze_unseen_rigs, note_seen_rigs,
};
