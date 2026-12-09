//! The Bevy side: the legs and the unseen rigs.

mod legs;
mod rigs;

pub use legs::{LegBones, aim_end, bind_legs, solve_leg, solve_two_link, turn_joints};
pub use rigs::{
    SeenRigs, UnseenRig, UnseenRigPlugin, UnseenRigSystems, freeze_unseen_rigs, note_seen_rigs,
};
