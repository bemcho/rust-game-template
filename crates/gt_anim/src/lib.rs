//! Helpers for skinned characters: rigs no view sees stop costing bone animation, a bounded
//! two-bone solver and its joint write, foot contact and swing curves over a stride phase
//! kept by distance, and the legs found by role names.

mod plugin;
mod roles;
mod stride;

pub use plugin::{
    LegBones, SeenRigs, UnseenRig, UnseenRigPlugin, UnseenRigSystems, aim_end, bind_legs,
    freeze_unseen_rigs, note_seen_rigs, solve_leg, solve_two_link, turn_joints,
};
pub use roles::{BoneRole, RoleNames};
pub use stride::{FootCycle, Stance, StrideRules, advance_phase, contact_weight, swing_lift};
